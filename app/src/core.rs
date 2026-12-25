//! App state and every operation behind the commands, tray, hotkey and debug driver.

use std::collections::{BTreeMap, HashMap, HashSet};
#[cfg(not(target_os = "macos"))]
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak, mpsc};
use std::time::{Duration, Instant};

use sc_core::journal::StopReason;
use sc_core::project::{ProjectV1, Via};
use sc_export::probe::ProbeV1;
use sc_export::{ExportJob, ExportObserver, ExportProgress, ExportState, QuickExportRequest};
#[cfg(debug_assertions)]
use sc_geometry::RectPt;
use sc_geometry::SizePx;
use sc_platform::{
    AudioBuffer, DeviceStream, FrameSink, OverlayRole, PermissionKind, PermissionStatus,
    PickedSource, PickerRequest, Platform, Resolution, SharedCamera, SourceEvent, VideoFrame,
    WindowId, WithSharedCamera,
};
use sc_record::recovery::RecoveryReport;
use sc_record::{HealthSnapshot, Notice, Session, SessionObserver, SessionState};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager};

use crate::dto::{self, RecordRequestDto, RequestEnv, SourceSpecDto};
use crate::preview::StagePage;
use crate::settings::{CanvasDto, RecorderSettings, SettingsStore};
use crate::state::{Input, Phase};
use crate::still::{self, StillCache};

/// Windows that make the app a regular app (Dock icon, menu bar, focus) while they are open.
pub const FULL_WINDOWS: [&str; 4] = ["editor", "library", "diagnostics", "about"];

pub const WINDOWS: [(&str, OverlayRole); 14] = [
    ("panel", OverlayRole::Panel),
    ("onboarding", OverlayRole::Onboarding),
    ("bar", OverlayRole::FloatingBar),
    ("switcher", OverlayRole::Popover),
    ("traymenu", OverlayRole::Popover),
    ("region", OverlayRole::RegionOverlay),
    ("pick", OverlayRole::PickOverlay),
    ("saved", OverlayRole::Saved),
    ("stage", OverlayRole::Stage),
    ("notes", OverlayRole::Panel),
    ("editor", OverlayRole::Editor),
    ("library", OverlayRole::Editor),
    ("diagnostics", OverlayRole::Editor),
    ("about", OverlayRole::Editor),
];

pub type Reply = Result<Value, String>;

/// Pointer and window positions (global points) when a bar drag began.
type BarDrag = ((f64, f64), (f64, f64));

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub struct Core {
    pub app: AppHandle,
    pub platform: Arc<dyn Platform>,
    pub camera: Arc<SharedCamera>,
    /// The plugged-in device screen the panel or Preview shows (iPhone, iPad).
    pub screens: Arc<SharedCamera>,
    mic_meter: Mutex<Option<(String, Box<dyn sc_platform::DeviceStream>)>>,
    pub live: crate::live::LiveHub,
    pub preview: Mutex<crate::preview::PreviewState>,
    pub editor: crate::editor::EditorHost,
    bar_drag: Mutex<Option<BarDrag>>,
    pub data_dir: PathBuf,
    pub diagnostics_busy: std::sync::atomic::AtomicBool,
    projects_dir: PathBuf,
    pub notes_placed: std::sync::atomic::AtomicBool,
    pub(crate) settings: SettingsStore,
    settings_write: Mutex<()>,
    phase: Mutex<Phase>,
    pub(crate) session: Mutex<Option<Session>>,
    rec_started: Mutex<Option<Instant>>,
    paused_total: Mutex<std::time::Duration>,
    paused_since: Mutex<Option<Instant>>,
    /// The number of the recording start in progress (its countdown included), 0 when none.
    start_claim: AtomicU64,
    start_seq: AtomicU64,
    /// The number of the start whose countdown was cancelled.
    countdown_cancel: AtomicU64,
    last_request: Mutex<Option<RecordRequestDto>>,
    /// The camera and the microphone this recording uses.
    recording_devices: Mutex<(Option<String>, Option<String>)>,
    raw_after_export: Mutex<HashMap<String, PathBuf>>,
    /// Files this session's exports wrote: with the license files, all `open_file` launches.
    exported: Mutex<HashSet<PathBuf>>,
    window_ids: Mutex<Vec<(String, WindowId)>>,
    picks: Mutex<HashMap<String, PickedSource>>,
    stills: Mutex<StillCache>,
    exports: Mutex<HashMap<String, ExportJob>>,
    recovery: Mutex<Vec<RecoveryReport>>,
    probe: Mutex<Option<ProbeV1>>,
    overlay_purpose: Mutex<String>,
    watcher: Mutex<Option<Box<dyn DeviceStream>>>,
    last_health: Mutex<Option<(Instant, i64)>>,
    last_project: Mutex<Option<PathBuf>>,
    shortcut_errors: Mutex<BTreeMap<String, String>>,
    shortcuts_paused: AtomicBool,
    camera_hidden_for_switch: AtomicBool,
    folder_moves: Mutex<Vec<(PathBuf, String)>>,
    /// Held while a project is being opened, an export starts, or a project another device sent
    /// back takes its original's place, so none of them sees another half done.
    pub(crate) opening: Mutex<()>,
    last_export: Mutex<Option<String>>,
    ui_log: Mutex<Vec<String>>,
    exiting: AtomicBool,
    /// The system picker was switched on (macOS then lists the app in its Sharing menu).
    picker_on: AtomicBool,
    pub launch_done: AtomicBool,
    pub exit_done: AtomicBool,
    pub no_key_windows: bool,
    pub tray: OnceLock<crate::tray::Tray>,
    #[cfg(target_os = "macos")]
    pub(crate) link: OnceLock<Arc<crate::link::Link>>,
    pub(crate) remote: crate::remote::RemoteNotes,
    pub(crate) cloud: crate::icloud::Slot,
}

impl Core {
    pub fn new(
        app: AppHandle,
        platform: Arc<dyn Platform>,
        data_dir: PathBuf,
        projects_dir: PathBuf,
        no_key_windows: bool,
    ) -> Core {
        let (platform, camera) = WithSharedCamera::new(platform);
        let screens = platform.screens();
        let settings = SettingsStore::new(&data_dir);
        #[cfg(target_os = "linux")]
        settings.keep_only_restorable_pick(sc_capture_linux::has_last_pick());
        Core {
            settings,
            settings_write: Mutex::new(()),
            app,
            platform,
            camera,
            screens,
            mic_meter: Mutex::new(None),
            live: crate::live::LiveHub::default(),
            preview: Mutex::new(crate::preview::PreviewState::default()),
            editor: crate::editor::EditorHost::default(),
            bar_drag: Mutex::new(None),
            data_dir,
            diagnostics_busy: std::sync::atomic::AtomicBool::new(false),
            projects_dir,
            notes_placed: std::sync::atomic::AtomicBool::new(false),
            phase: Mutex::new(Phase::Idle),
            session: Mutex::new(None),
            rec_started: Mutex::new(None),
            paused_total: Mutex::new(std::time::Duration::ZERO),
            paused_since: Mutex::new(None),
            start_claim: AtomicU64::new(0),
            start_seq: AtomicU64::new(0),
            countdown_cancel: AtomicU64::new(0),
            last_request: Mutex::new(None),
            recording_devices: Mutex::default(),
            raw_after_export: Mutex::new(HashMap::new()),
            exported: Mutex::new(HashSet::new()),
            window_ids: Mutex::new(Vec::new()),
            picks: Mutex::new(HashMap::new()),
            stills: Mutex::new(StillCache::default()),
            exports: Mutex::new(HashMap::new()),
            recovery: Mutex::new(Vec::new()),
            probe: Mutex::new(None),
            overlay_purpose: Mutex::new("start".into()),
            watcher: Mutex::new(None),
            last_health: Mutex::new(None),
            last_project: Mutex::new(None),
            shortcut_errors: Mutex::new(BTreeMap::new()),
            shortcuts_paused: AtomicBool::new(false),
            camera_hidden_for_switch: AtomicBool::new(false),
            folder_moves: Mutex::new(Vec::new()),
            opening: Mutex::new(()),
            last_export: Mutex::new(None),
            ui_log: Mutex::new(Vec::new()),
            exiting: AtomicBool::new(false),
            picker_on: AtomicBool::new(false),
            launch_done: AtomicBool::new(false),
            exit_done: AtomicBool::new(false),
            no_key_windows,
            tray: OnceLock::new(),
            #[cfg(target_os = "macos")]
            link: OnceLock::new(),
            remote: crate::remote::RemoteNotes::default(),
            cloud: crate::icloud::Slot::default(),
        }
    }

    pub fn phase(&self) -> Phase {
        lock(&self.phase).clone()
    }

    fn advance(&self, input: Input) -> Result<Phase, String> {
        let (before, next) = {
            let mut p = lock(&self.phase);
            let next = p.next(input)?;
            (std::mem::replace(&mut *p, next.clone()), next)
        };
        if is_recording(&before) != is_recording(&next)
            && let Err(e) = self.refresh_camera()
        {
            tracing::warn!("camera after {next:?}: {e}");
        }
        Ok(next)
    }

    pub fn emit(&self, event: &str, payload: Value) {
        if self.no_key_windows {
            eprintln!(
                "{}",
                json!({"event": event, "rec_ns": self.rec_ns_now(), "payload": payload})
            );
        }
        self.remote_note(event, &payload);
        if let Err(e) = self.app.emit(event, payload) {
            tracing::warn!(event, "emit failed: {e}");
        }
    }

    /// The source of the recording started last.
    pub(crate) fn last_request_source(&self) -> Option<SourceSpecDto> {
        lock(&self.last_request).as_ref().map(|r| r.source.clone())
    }

    /// The camera of the recording started last.
    pub(crate) fn last_request_camera(&self) -> Option<String> {
        lock(&self.last_request)
            .as_ref()
            .and_then(|r| r.settings.camera.clone())
    }

    /// Recording time now, extrapolated from the last 1 Hz health snapshot.
    pub fn rec_ns_now(&self) -> Option<i64> {
        if !self.phase().is_recording() {
            return None;
        }
        lock(&self.last_health).map(|(at, rec)| {
            rec.saturating_add(i64::try_from(at.elapsed().as_nanos()).unwrap_or(i64::MAX))
        })
    }

    pub fn projects_dir(&self) -> PathBuf {
        self.projects_dir.clone()
    }

    pub fn last_project(&self) -> Option<PathBuf> {
        lock(&self.last_project).clone()
    }

    #[cfg(debug_assertions)]
    pub fn last_export(&self) -> Option<String> {
        lock(&self.last_export).clone()
    }

    /// A console line the UI forwarded (`ui-log` event): CSP violations, errors, driver probes.
    pub fn on_ui_log(&self, line: String) {
        tracing::warn!(target: "ui", "{line}");
        let mut log = lock(&self.ui_log);
        if log.len() < 1000 {
            log.push(line);
        }
    }

    #[cfg(debug_assertions)]
    pub fn take_ui_log(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.ui_log))
    }

    /// Recorded time so far, paused time left out (what the bar and tray show).
    pub fn elapsed_ns(&self) -> i64 {
        let Some(t) = *lock(&self.rec_started) else {
            return 0;
        };
        let paused = *lock(&self.paused_total)
            + lock(&self.paused_since).map_or(std::time::Duration::ZERO, |p| p.elapsed());
        i64::try_from(t.elapsed().saturating_sub(paused).as_nanos()).unwrap_or(i64::MAX)
    }

    pub fn is_paused(&self) -> bool {
        lock(&self.paused_since).is_some()
    }

    pub fn pause_recording(&self) -> Reply {
        let guard = lock(&self.session);
        let s = guard.as_ref().ok_or("not recording")?;
        let at = s.pause().map_err(|e| e.to_string())?;
        lock(&self.paused_since).get_or_insert_with(Instant::now);
        drop(guard);
        #[cfg(target_os = "macos")]
        self.capture_event(crate::link::CaptureEvent::Pause(at));
        #[cfg(not(target_os = "macos"))]
        let _ = at;
        self.emit(
            "recording-paused",
            json!({ "paused": true, "elapsed_ns": self.elapsed_ns() }),
        );
        self.refresh_tray();
        Ok(Value::Null)
    }

    pub fn resume_recording(&self) -> Reply {
        let guard = lock(&self.session);
        let s = guard.as_ref().ok_or("not recording")?;
        let at = s.resume().map_err(|e| e.to_string())?;
        if let Some(p) = lock(&self.paused_since).take() {
            *lock(&self.paused_total) += p.elapsed();
        }
        drop(guard);
        #[cfg(target_os = "macos")]
        self.capture_event(crate::link::CaptureEvent::Resume(at));
        #[cfg(not(target_os = "macos"))]
        let _ = at;
        self.emit(
            "recording-paused",
            json!({ "paused": false, "elapsed_ns": self.elapsed_ns() }),
        );
        self.refresh_tray();
        Ok(Value::Null)
    }

    pub fn toggle_pause(&self) -> Reply {
        if self.is_paused() {
            self.resume_recording()
        } else {
            self.pause_recording()
        }
    }

    /// Flags this moment of the recording (the Mark hotkey, or `source`, a paired device).
    pub fn mark(&self, label: Option<String>, source: Option<String>) -> Reply {
        let guard = lock(&self.session);
        let s = guard.as_ref().ok_or("not recording")?;
        let m = s.mark(label, source).map_err(|e| e.to_string())?;
        let count = s.markers();
        drop(guard);
        let out = json!({
            "id": m.id,
            "t_rec_ns": m.t_rec_ns,
            "label": m.label,
            "markers": count,
        });
        self.emit("recording-marked", out.clone());
        Ok(out)
    }

    /// The recorder's phase as a paired device sees it: `idle`, `countdown`, `recording`,
    /// `paused` or `stopping`.
    pub fn recorder_phase(&self) -> &'static str {
        match self.phase() {
            Phase::Stopping => "stopping",
            Phase::Recording | Phase::Switching if self.is_paused() => "paused",
            Phase::Recording | Phase::Switching => "recording",
            _ if self.starting() => "countdown",
            _ => "idle",
        }
    }

    /// Throws the current recording away and starts a new one with the same request.
    pub fn restart_recording(self: &Arc<Self>) -> Reply {
        let req = lock(&self.last_request)
            .clone()
            .ok_or("nothing to restart")?;
        let _claim = self.claim_start()?;
        self.discard_recording()?;
        self.start_recording_now(req)
    }

    pub fn cancel_countdown(&self) -> Reply {
        let id = self.start_claim.load(Ordering::SeqCst);
        if id != 0 {
            self.countdown_cancel.store(id, Ordering::SeqCst);
        }
        Ok(Value::Null)
    }

    /// A recording start (its countdown included) is under way.
    pub fn starting(&self) -> bool {
        self.start_claim.load(Ordering::SeqCst) != 0
    }

    /// Makes this the one recording start until the returned claim drops.
    fn claim_start(&self) -> Result<StartClaim<'_>, String> {
        let id = self.start_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.start_claim
            .compare_exchange(0, id, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "A recording is already starting.".to_string())?;
        Ok(StartClaim { core: self, id })
    }

    /// Hotkey: hide or show the camera in the recording from now on.
    pub fn toggle_camera(&self) -> Reply {
        let mut settings = self.settings.load();
        settings.camera_key.visible = !settings.camera_key.visible;
        let key = settings.camera_key.clone();
        self.settings.save(&settings)?;
        self.emit(
            "settings-changed",
            serde_json::to_value(&settings).unwrap_or(Value::Null),
        );
        if let Some(s) = lock(&self.session).as_ref() {
            s.camera_key(key).map_err(|e| e.to_string())?;
        }
        Ok(Value::Null)
    }

    /// Main thread: swaps every window to our non-activating panel and records its ID.
    pub fn configure_windows(&self) -> Result<(), String> {
        let mut ids = Vec::new();
        for (label, role) in WINDOWS {
            let w = self
                .app
                .get_webview_window(label)
                .ok_or_else(|| format!("window {label} missing from tauri.conf.json"))?;
            let id = configure_one(&*self.platform, &w, role)
                .map_err(|e| format!("configure window {label}: {e}"))?;
            #[cfg(target_os = "macos")]
            match label {
                "bar" => apply_material(&w, sc_capture_macos::material::Material::Hud, 16.0),
                "switcher" | "traymenu" => {
                    apply_material(&w, sc_capture_macos::material::Material::Popover, 12.0)
                }
                _ => {}
            }
            tracing::info!(label, id = id.0, ?role, "configured window");
            ids.push((label.to_string(), id));
        }
        *lock(&self.window_ids) = ids;
        Ok(())
    }

    pub fn window_ids(&self) -> Vec<WindowId> {
        let mut v: Vec<WindowId> = lock(&self.window_ids).iter().map(|(_, id)| *id).collect();
        for id in self.platform.overlays().registered() {
            if !v.contains(&id) {
                v.push(id);
            }
        }
        v
    }

    pub fn show_window(&self, label: &str, key: bool) -> Result<(), String> {
        let w = self
            .app
            .get_webview_window(label)
            .ok_or_else(|| format!("no window {label:?}"))?;
        let full = FULL_WINDOWS.contains(&label);
        if key && !self.no_key_windows {
            #[cfg(target_os = "macos")]
            if full {
                let _ = self
                    .app
                    .set_activation_policy(tauri::ActivationPolicy::Regular);
            }
            w.show().map_err(|e| format!("show {label}: {e}"))?;
            if full && let Err(e) = w.set_focus() {
                tracing::warn!(label, "focus: {e}");
            }
        } else {
            show_without_key(&w)?;
        }
        if label == "panel"
            && let Err(e) = self.camera_preview(true)
        {
            tracing::warn!("camera preview: {e}");
        }
        Ok(())
    }

    pub fn hide_window(&self, label: &str) {
        if label == "panel"
            && let Err(e) = self.camera_preview(false)
        {
            tracing::warn!("camera preview: {e}");
        }
        if let Some(w) = self.app.get_webview_window(label)
            && let Err(e) = w.hide()
        {
            tracing::warn!(label, "hide failed: {e}");
        }
        if FULL_WINDOWS.contains(&label) {
            self.settle_activation();
        }
    }

    /// A menu-bar app again once no full window (editor, Library, About, Diagnostics) is open.
    pub fn settle_activation(&self) {
        #[cfg(target_os = "macos")]
        if !self.no_key_windows {
            let open = FULL_WINDOWS.iter().any(|l| {
                self.app
                    .get_webview_window(l)
                    .and_then(|w| w.is_visible().ok())
                    .unwrap_or(false)
            });
            if !open {
                let _ = self
                    .app
                    .set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
        }
    }

    /// Debug driver: a PNG of one of our windows as the screen shows it.
    #[cfg(debug_assertions)]
    pub fn shot_window(&self, label: &str, path: &Path) -> Reply {
        let id = lock(&self.window_ids)
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, id)| *id)
            .ok_or_else(|| format!("no window {label}"))?;
        let img = self
            .platform
            .screen()
            .snapshot(
                &sc_platform::SourceSpec::Window { window: id },
                SizePx { w: 4096, h: 4096 },
            )
            .map_err(|e| e.to_string())?;
        let png = sc_text::encode_png(&img).map_err(|e| e.to_string())?;
        std::fs::write(path, png).map_err(|e| e.to_string())?;
        Ok(json!({ "w": img.size.w, "h": img.size.h }))
    }

    #[cfg(debug_assertions)]
    pub fn window_rects(&self) -> Value {
        let ids = lock(&self.window_ids).clone();
        let list: Vec<Value> = ids
            .iter()
            .map(|(label, id)| {
                let Some(w) = self.app.get_webview_window(label) else {
                    return json!({"label": label, "id": id.0, "error": "missing"});
                };
                let scale = w.scale_factor().unwrap_or(1.0);
                let pos = w.outer_position().ok().map(|p| p.to_logical::<f64>(scale));
                let size = w.outer_size().ok().map(|s| s.to_logical::<f64>(scale));
                json!({
                    "label": label, "id": id.0,
                    "visible": w.is_visible().unwrap_or(false),
                    "rect_pt": match (pos, size) {
                        (Some(p), Some(s)) => json!({"x": p.x, "y": p.y, "w": s.width, "h": s.height}),
                        _ => Value::Null,
                    },
                })
            })
            .collect();
        Value::Array(list)
    }

    fn move_to_display(&self, label: &str, display_id: &str) -> Result<(), String> {
        let displays = self
            .platform
            .screen()
            .displays()
            .map_err(|e| e.to_string())?;
        let d = displays
            .iter()
            .find(|d| d.id.0 == display_id)
            .ok_or_else(|| format!("no display {display_id:?}"))?;
        let w = self
            .app
            .get_webview_window(label)
            .ok_or_else(|| format!("no window {label:?}"))?;
        let f = d.frame_pt;
        // Size first: AppKit resizes around the bottom-left corner, so a resize after the move
        // would push the window's top above the display.
        w.set_size(LogicalSize::new(f.w, f.h))
            .and_then(|_| w.set_position(LogicalPosition::new(f.x, f.y)))
            .map_err(|e| format!("move {label}: {e}"))
    }

    /// The display under the cursor, or the main display.
    pub fn display_under_cursor(&self) -> Result<String, String> {
        let displays = self
            .platform
            .screen()
            .displays()
            .map_err(|e| e.to_string())?;
        let cursor = self.app.cursor_position().ok();
        if let Some(c) = cursor {
            for d in &displays {
                let (x, y) = (c.x / d.scale.max(1.0), c.y / d.scale.max(1.0));
                let f = d.frame_pt;
                if x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h {
                    return Ok(d.id.0.clone());
                }
            }
        }
        displays
            .iter()
            .find(|d| d.is_main)
            .or(displays.first())
            .map(|d| d.id.0.clone())
            .ok_or_else(|| "no displays".to_string())
    }

    pub fn get_permissions(&self) -> Reply {
        let p = self.platform.permissions();
        Ok(json!({
            "screen": dto::permission_text(p.status(PermissionKind::Screen)),
            "camera": dto::permission_text(p.status(PermissionKind::Camera)),
            "mic": dto::permission_text(p.status(PermissionKind::Microphone)),
            "keyboard": dto::permission_text(p.status(PermissionKind::Keyboard)),
        }))
    }

    pub fn request_permission(&self, kind: &str) -> Reply {
        let k = dto::permission_kind(kind)?;
        let (tx, rx) = mpsc::channel();
        self.platform.permissions().request(
            k,
            Box::new(move |s| {
                let _ = tx.send(s);
            }),
        );
        let s = rx
            .recv()
            .map_err(|_| "permission request dropped".to_string())?;
        Ok(json!(dto::permission_text(s)))
    }

    pub fn open_permission_settings(&self, kind: &str) -> Reply {
        let k = dto::permission_kind(kind)?;
        let url = self
            .platform
            .permissions()
            .settings_url(k)
            .ok_or("no settings page for this permission on this OS")?;
        open_url(&url)?;
        Ok(Value::Null)
    }

    pub fn list_displays(&self) -> Reply {
        let d = self
            .platform
            .screen()
            .displays()
            .map_err(|e| e.to_string())?;
        serde_json::to_value(d).map_err(|e| e.to_string())
    }

    pub fn list_sources(&self) -> Reply {
        let st = self.platform.permissions().status(PermissionKind::Screen);
        if st != PermissionStatus::Granted {
            return Err(format!(
                "screen recording permission is {}; sources need it granted",
                dto::permission_text(st)
            ));
        }
        let list = self
            .platform
            .screen()
            .list(&self.window_ids())
            .map_err(|e| e.to_string())?;
        serde_json::to_value(list).map_err(|e| e.to_string())
    }

    pub fn list_devices(&self) -> Reply {
        let cams = self.platform.camera().devices();
        let mics = self.platform.mic().devices();
        if let (Err(c), Err(m)) = (&cams, &mics) {
            let (c, m) = (c.to_string(), m.to_string());
            return Err(if c == m {
                c
            } else {
                format!("camera: {c}; mic: {m}")
            });
        }
        Ok(json!({
            "cameras": cams.unwrap_or_default(),
            "mics": mics.unwrap_or_default(),
        }))
    }

    pub fn show_mic_modes(&self) -> Reply {
        if !self.platform.capabilities().mic_modes {
            return Err("mic modes are not available on this system".into());
        }
        self.platform
            .mic()
            .show_mic_modes()
            .map_err(|e| e.to_string())?;
        Ok(Value::Null)
    }

    pub fn show_video_effects(&self) -> Reply {
        if !self.platform.capabilities().mic_modes {
            return Err("video effects are not available on this system".into());
        }
        self.platform
            .camera()
            .show_video_effects()
            .map_err(|e| e.to_string())?;
        Ok(Value::Null)
    }

    pub fn get_settings(&self) -> Reply {
        serde_json::to_value(self.settings.load()).map_err(|e| e.to_string())
    }

    /// The window positions in `s` are ignored: the app keeps those itself. The change is
    /// announced in save order, before the camera catches up.
    pub fn set_settings(&self, mut s: RecorderSettings) -> Reply {
        let (before, v) = {
            let _write = lock(&self.settings_write);
            let current = self.settings.load();
            s.bar_at = current.bar_at;
            s.preview_at = current.preview_at;
            s.shortcuts = current.shortcuts.clone();
            self.settings.save(&s)?;
            let v = serde_json::to_value(&s).map_err(|e| e.to_string())?;
            self.emit("settings-changed", v.clone());
            #[cfg(target_os = "macos")]
            self.capture_follow_settings(&current, &s);
            (current.camera_key, v)
        };
        if s.camera_key != before {
            self.send_camera_key(&s.camera_key, true);
        }
        if let Err(e) = self.refresh_camera() {
            tracing::warn!("camera after settings: {e}");
        }
        Ok(v)
    }

    pub fn edit_settings_pub(
        &self,
        f: impl FnOnce(&mut RecorderSettings),
    ) -> Result<RecorderSettings, String> {
        let s = self.edit_settings(f)?;
        self.emit(
            "settings-changed",
            serde_json::to_value(&s).unwrap_or(Value::Null),
        );
        Ok(s)
    }

    pub fn shortcut_errors(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        lock(&self.shortcut_errors)
    }

    /// The corner camera was hidden for a switch to the camera that did not happen.
    pub fn show_camera_after_failed_switch(&self) {
        if !self.camera_hidden_for_switch.swap(false, Ordering::SeqCst) {
            return;
        }
        let key = self.settings.load().camera_key;
        if let Some(s) = lock(&self.session).as_ref()
            && let Err(e) = s.camera_key(key)
        {
            tracing::warn!("camera key after a failed switch: {e}");
        }
    }

    pub fn current_settings(&self) -> RecorderSettings {
        self.settings.load()
    }

    pub fn shortcuts_paused(&self) -> bool {
        self.shortcuts_paused.load(Ordering::SeqCst)
    }

    pub fn set_shortcuts_paused(&self, paused: bool) {
        self.shortcuts_paused.store(paused, Ordering::SeqCst);
    }

    /// Loads, changes and saves the settings under the write lock.
    fn edit_settings(
        &self,
        f: impl FnOnce(&mut RecorderSettings),
    ) -> Result<RecorderSettings, String> {
        let _write = lock(&self.settings_write);
        let mut s = self.settings.load();
        f(&mut s);
        self.settings.save(&s)?;
        Ok(s)
    }

    pub fn get_capabilities(&self) -> Reply {
        let caps = self.platform.capabilities();
        let displays = self.platform.screen().displays().unwrap_or_default();
        let probe = lock(&self.probe).clone();
        let per: Vec<dto::DisplayProbeDto> = displays
            .iter()
            .filter_map(|d| {
                let allows = |r| probe.as_ref().and_then(|p| p.allows_60fps(&d.id, r));
                Some(dto::DisplayProbeDto {
                    display_id: d.id.0.clone(),
                    can_60fps_native: allows(Resolution::Native)?,
                    can_60fps_1x: allows(Resolution::OneX)?,
                })
            })
            .collect();
        let mut v = dto::capabilities(&caps, &per);
        let follows = self.platform.desktop().pointer().is_ok();
        v["own_clicks"] = json!(!caps.show_clicks && follows);
        v["follows_clicks"] = json!(follows);
        v["sees_pointer"] = json!(self.platform.desktop().sees_pointer());
        v["sees_shortcuts"] = json!(self.platform.desktop().can_watch_shortcuts());
        Ok(v)
    }

    /// `camera_key`: the placement to show, when the caller has one newer than the saved settings.
    pub fn preview_still(
        &self,
        source: SourceSpecDto,
        canvas: CanvasDto,
        camera_key: Option<sc_core::project::CameraKey>,
    ) -> Reply {
        let spec = source.to_spec(|id| self.picked(id))?;
        let camera_only = matches!(spec, sc_platform::SourceSpec::Camera { .. });
        let device = matches!(spec, sc_platform::SourceSpec::Device { .. });
        let device_frame = device.then(|| self.screens.latest()).flatten();
        let snapshot = if camera_only || device {
            None
        } else if self.platform.permissions().status(PermissionKind::Screen)
            == PermissionStatus::Granted
        {
            match self
                .platform
                .screen()
                .snapshot(&spec, SizePx { w: 1920, h: 1920 })
            {
                Ok(s) => Some(s),
                Err(e) => {
                    tracing::warn!("still snapshot: {e}");
                    None
                }
            }
        } else {
            None
        };
        let settings = self.settings.load();
        let key = camera_key.unwrap_or(settings.camera_key);
        let cam_frame = settings
            .camera
            .as_ref()
            .filter(|_| key.visible || camera_only)
            .and_then(|_| self.camera.latest());
        let screen_frame = snapshot
            .as_ref()
            .map(|s| sc_platform::FrameBuffer(Arc::new(still::rgba_to_nv12(s))));
        let main = if camera_only {
            cam_frame.as_ref().map(|f| &f.buffer)
        } else if device {
            device_frame.as_ref().map(|f| &f.buffer)
        } else {
            screen_frame.as_ref()
        };
        let size = still::still_canvas(canvas.aspect, main.map(|f| f.0.size()));
        let (bg, bg_dir) = still::canvas_background(&canvas);
        let placement = sc_core::camera::camera_at(std::slice::from_ref(&key), 0);
        let cam = cam_frame
            .as_ref()
            .filter(|_| !camera_only)
            .zip(placement.as_ref())
            .map(|(f, p)| (p, &f.buffer));
        let frame = canvas.frame.as_ref().and_then(|f| f.checked());
        let draw =
            |bg: &_| still::compose_png(bg, size, &bg_dir, main, cam, canvas.fit, frame.as_ref());
        let png = draw(&bg).or_else(|e| {
            tracing::warn!("still: {e}; retrying with a plain background");
            draw(&still::plain_background())
        })?;
        let id = sc_core::ids::new_id();
        lock(&self.stills).insert(id.clone(), png);
        Ok(json!(still::still_url(&id)))
    }

    /// Gives a recording a new title. Its folder follows the title, except while the editor has
    /// it open (the editor moves it when it closes) or it is exporting.
    pub fn rename_recording(&self, dir: &Path, title: &str) -> Result<PathBuf, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("A recording needs a name.".into());
        }
        if self.editor_dir().as_deref() == Some(dir) {
            self.editor_retitle(title)?;
            self.renamed(dir, dir, title);
            return Ok(dir.to_path_buf());
        }
        let mut p = ProjectV1::load(dir).map_err(|e| e.to_string())?;
        p.title = title.to_string();
        p.save(dir).map_err(|e| e.to_string())?;
        self.renamed(dir, dir, title);
        Ok(self.move_folder_to_title(dir, title))
    }

    /// [`sc_core::landing::separate_ids`], except for projects that are open or being exported.
    pub(crate) fn separate_ids(&self, root: &Path) {
        let _alone = lock(&self.opening);
        let open = self.editor_dir();
        sc_core::landing::separate_ids(root, |d| open.as_deref() == Some(d) || self.exporting(d));
    }

    pub(crate) fn exporting(&self, dir: &Path) -> bool {
        matches!(&*lock(&self.phase), Phase::Exporting { project_dir, .. } if project_dir == dir)
    }

    /// Moves `dir` to match `title`, or after the export that is reading it ends. Retries for a
    /// second: Windows refuses while a reader that is shutting down still holds a file.
    pub fn move_folder_to_title(&self, dir: &Path, title: &str) -> PathBuf {
        if self.exporting(dir) {
            lock(&self.folder_moves).push((dir.to_path_buf(), title.to_string()));
            return dir.to_path_buf();
        }
        let mut last = None;
        for _ in 0..10 {
            match sc_core::folder::rename_project_dir(dir, title) {
                Ok(to) => {
                    if to != dir {
                        self.renamed(dir, &to, title);
                    }
                    return to;
                }
                Err(e) => last = Some(e),
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Some(e) = last {
            tracing::warn!(dir = %dir.display(), "rename folder: {e}");
        }
        dir.to_path_buf()
    }

    /// The recording in `from` is now titled `title` and lives in `to`.
    pub fn renamed(&self, from: &Path, to: &Path, title: &str) {
        if from != to {
            {
                let mut last = lock(&self.last_project);
                if last.as_deref() == Some(from) {
                    *last = Some(to.to_path_buf());
                }
            }
            if let Phase::Saved { project_dir } = &mut *lock(&self.phase)
                && project_dir == from
            {
                *project_dir = to.to_path_buf();
            }
            #[cfg(target_os = "macos")]
            self.captures_moved(from, to);
        }
        self.emit(
            "project-renamed",
            json!({ "from": from, "to": to, "title": title }),
        );
        self.emit("library-changed", json!({}));
    }

    pub fn still_png(&self, id: &str) -> Option<Arc<Vec<u8>>> {
        lock(&self.stills).get(id)
    }

    pub fn choose_background_image(&self) -> Reply {
        let (tx, rx) = mpsc::channel();
        self.platform.desktop().choose_image(Box::new(move |p| {
            let _ = tx.send(p);
        }));
        let p = rx.recv().map_err(|_| "image chooser dropped".to_string())?;
        #[cfg(target_os = "macos")]
        let p = p.map(|p| {
            let keep = self.settings.load().canvas.background_image;
            crate::sandbox::keep_background_image(&self.data_dir, &p, keep.as_deref())
        });
        Ok(p.map(|p| json!(p.to_string_lossy())).unwrap_or(Value::Null))
    }

    /// Opens a file an export of this session wrote, or a license file, in its default app.
    pub fn open_file(&self, path: &Path) -> Reply {
        let exported = lock(&self.exported).contains(path);
        if !exported && !crate::about::is_license_file(&self.app, path) {
            return Err("Only a finished export or a license file can be opened.".into());
        }
        #[cfg(target_os = "macos")]
        let _ = crate::sandbox::reach_export_folder(&self.data_dir, path);
        open_path(path)?;
        Ok(Value::Null)
    }

    pub fn reveal(&self, path: &str) -> Reply {
        #[cfg(target_os = "macos")]
        let _ = crate::sandbox::reach_export_folder(&self.data_dir, Path::new(path));
        self.platform
            .desktop()
            .reveal(Path::new(path))
            .map_err(|e| e.to_string())?;
        Ok(Value::Null)
    }

    fn picked(&self, id: &str) -> Option<PickedSource> {
        lock(&self.picks).get(id).cloned()
    }

    /// For recording: on Linux the last portal pick is reopened from its restore token when this
    /// run has not opened it yet (after a relaunch), without the share dialog.
    fn picked_for_recording(&self, id: &str) -> Option<PickedSource> {
        if let Some(p) = self.picked(id) {
            return Some(p);
        }
        #[cfg(target_os = "linux")]
        if id == crate::settings::LAST_PICK {
            match sc_capture_linux::restore_last(self.settings.load().pointer_apart) {
                Ok(Some(p)) => {
                    lock(&self.picks).insert(id.to_string(), p.clone());
                    return Some(p);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!("reopen the last shared screen or window: {e}"),
            }
        }
        None
    }

    fn set_purpose(&self, purpose: &str) -> Result<(), String> {
        if purpose != "start" && purpose != "switch" {
            return Err(format!("purpose must be start or switch, got {purpose:?}"));
        }
        *lock(&self.overlay_purpose) = purpose.to_string();
        Ok(())
    }

    pub fn purpose(&self) -> String {
        lock(&self.overlay_purpose).clone()
    }

    pub fn begin_region_select(&self, purpose: &str, display_id: Option<String>) -> Reply {
        self.set_purpose(purpose)?;
        let display = match display_id {
            Some(d) => d,
            None => self.display_under_cursor()?,
        };
        self.move_to_display("region", &display)?;
        self.emit(
            "overlay-context",
            json!({"purpose": purpose, "display_id": display}),
        );
        self.show_window("region", true)?;
        Ok(Value::Null)
    }

    pub fn begin_pick_mode(self: &Arc<Self>, purpose: &str) -> Reply {
        self.set_purpose(purpose)?;
        let display = self.display_under_cursor()?;
        self.move_to_display("pick", &display)?;
        self.emit(
            "overlay-context",
            json!({"purpose": purpose, "display_id": display}),
        );
        self.show_window("pick", true)?;
        let core = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("pick-follow".into())
            .spawn(move || follow_cursor(core, display))
            .map_err(|e| format!("pick follow thread: {e}"))?;
        Ok(Value::Null)
    }

    pub fn open_system_picker(self: &Arc<Self>, purpose: &str) -> Reply {
        self.set_purpose(purpose)?;
        let purpose = purpose.to_string();
        let core = Arc::downgrade(self);
        self.picker_on.store(true, Ordering::SeqCst);
        self.platform.picker().present(
            PickerRequest {
                exclude: self.window_ids(),
                pointer_apart: self.settings.load().pointer_apart,
            },
            Box::new(move |r| {
                if let Some(core) = core.upgrade() {
                    core.on_system_pick(&purpose, r);
                }
            }),
        );
        Ok(Value::Null)
    }

    fn on_system_pick(&self, purpose: &str, r: sc_platform::Result<Option<PickedSource>>) {
        match r {
            Ok(Some(p)) => {
                // On Linux the pick is the one the portal can reopen later: one fixed id.
                #[cfg(target_os = "linux")]
                let id = {
                    lock(&self.picks).insert(crate::settings::LAST_PICK.to_string(), p);
                    crate::settings::LAST_PICK.to_string()
                };
                #[cfg(not(target_os = "linux"))]
                let id = self.store_pick(p);
                let source = SourceSpecDto::Picked {
                    pick_id: id,
                    region_pt: None,
                };
                self.emit(
                    "source-picked",
                    json!({"purpose": purpose, "source": source, "via": "system_picker"}),
                );
                if let Err(e) = self.switch_if_switching(purpose, source) {
                    tracing::warn!("system picker switch: {e}");
                }
            }
            Ok(None) => self.release_picker(),
            Err(e) => {
                tracing::warn!("system picker: {e}");
                self.release_picker();
            }
        }
    }

    /// Switches the system picker off when no recording needs it, so macOS drops the app from
    /// its Sharing menu; macOS keeps a switched-on picker listed even after the app quits.
    fn release_picker(&self) {
        if self.phase().is_recording() || !self.picker_on.swap(false, Ordering::SeqCst) {
            return;
        }
        if let Err(e) = self.platform.picker().set_active(false) {
            tracing::warn!("system picker off: {e}");
        }
    }

    fn store_pick(&self, p: PickedSource) -> String {
        let id = sc_core::ids::new_id();
        lock(&self.picks).insert(id.clone(), p);
        id
    }

    /// A re-pick from the menu-bar picker: switches while recording.
    pub fn on_repick(&self, p: PickedSource) {
        let id = self.store_pick(p);
        let source = SourceSpecDto::Picked {
            pick_id: id,
            region_pt: None,
        };
        if self.phase().is_recording() {
            if let Err(e) = self.switch_source(source) {
                tracing::warn!("re-pick switch: {e}");
            }
        } else {
            self.emit(
                "source-picked",
                json!({"purpose": "start", "source": source, "via": "system_picker"}),
            );
        }
    }

    /// A pick made for `purpose = "switch"` switches the running recording (the overlays do the
    /// same from the UI through `switch_source`).
    fn switch_if_switching(&self, purpose: &str, source: SourceSpecDto) -> Reply {
        if purpose != "switch" {
            return Ok(Value::Null);
        }
        if !self.phase().is_recording() {
            return Err("switch pick while not recording".into());
        }
        self.switch_source(source)
    }

    /// What the region overlay does when the user confirms a region.
    #[cfg(debug_assertions)]
    pub fn region_selected(&self, display_id: &str, region: RectPt) -> Reply {
        let purpose = self.purpose();
        self.hide_window("region");
        self.emit(
            "region-selected",
            json!({"purpose": purpose, "display_id": display_id, "region_pt": region}),
        );
        self.switch_if_switching(
            &purpose,
            SourceSpecDto::Region {
                display_id: display_id.to_string(),
                region_pt: region,
            },
        )
    }

    /// What the pick overlay does when the user clicks a window or display.
    #[cfg(debug_assertions)]
    pub fn source_picked(&self, source: SourceSpecDto) -> Reply {
        let purpose = self.purpose();
        self.hide_window("pick");
        self.emit(
            "source-picked",
            json!({"purpose": purpose, "source": source, "via": "own_chooser"}),
        );
        self.switch_if_switching(&purpose, source)
    }

    pub fn hotkey_switch(self: &Arc<Self>) -> Reply {
        let purpose = if self.phase().is_recording() {
            "switch"
        } else {
            "start"
        };
        self.begin_pick_mode(purpose)
    }

    pub fn start_recording(self: &Arc<Self>, req: RecordRequestDto) -> Reply {
        self.phase().next(Input::Start)?;
        let claim = self.claim_start()?;
        let take = req.settings.phone_camera.clone().filter(|d| !d.is_empty());
        lock(&self.preview).take_phone = Some(take.clone());
        if take != self.settings.load().phone_camera
            && let Err(e) = self.refresh_camera()
        {
            tracing::debug!("camera at Record: {e}");
        }
        #[cfg(target_os = "macos")]
        let remote = self.capture_prepare(&req.settings)?;
        #[cfg(not(target_os = "macos"))]
        let remote = Vec::new();
        let n = if self.no_key_windows {
            0
        } else {
            req.settings.countdown_s
        };
        if n > 0 {
            self.refresh_tray();
            if self.platform.capabilities().exclusion != sc_platform::ExclusionKind::AutoHide {
                self.hide_window("panel");
            }
            self.place_bar();
            if let Err(e) = self.show_window("bar", false) {
                tracing::warn!("{e}");
            }
            for left in (1..=n).rev() {
                self.emit("countdown", json!({ "left": left }));
                std::thread::sleep(std::time::Duration::from_secs(1));
                if self.countdown_cancel.load(Ordering::SeqCst) == claim.id {
                    self.emit("countdown", json!({ "left": 0, "cancelled": true }));
                    self.hide_window("bar");
                    #[cfg(target_os = "macos")]
                    self.capture_event(crate::link::CaptureEvent::Cancel);
                    return Ok(json!({ "cancelled": true }));
                }
            }
            self.emit("countdown", json!({ "left": 0 }));
        }
        self.start_or_release_phones(req, Some(remote))
    }

    fn start_recording_now(self: &Arc<Self>, req: RecordRequestDto) -> Reply {
        self.start_or_release_phones(req, None)
    }

    /// A start that fails lets the armed phones go; a start refused because a recording is already
    /// on must not touch that recording's phones.
    fn start_or_release_phones(
        self: &Arc<Self>,
        req: RecordRequestDto,
        remote: Option<Vec<sc_core::remote_capture::RemoteCapture>>,
    ) -> Reply {
        self.phase().next(Input::Start)?;
        let r = self.start_recording_with(req, remote);
        #[cfg(target_os = "macos")]
        if r.is_err() && !self.phase().is_recording() {
            self.capture_event(crate::link::CaptureEvent::Cancel);
        }
        r
    }

    /// Starts now. `remote` is the phones armed during the countdown (ADR-086); without it the
    /// chosen phones are prepared here.
    fn start_recording_with(
        self: &Arc<Self>,
        mut req: RecordRequestDto,
        remote: Option<Vec<sc_core::remote_capture::RemoteCapture>>,
    ) -> Reply {
        #[cfg(target_os = "macos")]
        let remote = match remote {
            Some(r) => r,
            None => self.capture_prepare(&req.settings)?,
        };
        #[cfg(not(target_os = "macos"))]
        let remote = remote.unwrap_or_default();
        #[cfg(target_os = "macos")]
        self.capture_wait_armed(&remote)?;
        if remote.iter().any(|r| r.camera) {
            req.settings.camera = None;
        }
        if remote.iter().any(|r| r.mic) {
            req.settings.mic = None;
        }
        if let Some(id) = req.settings.mic.clone() {
            let mics = self.platform.mic().devices().unwrap_or_default();
            if let Some(to) = stand_in(&mics, &id) {
                tracing::warn!("mic {id} can't be used; recording with {to:?}");
                req.settings.mic = to;
            }
        }
        if let Some(id) = req.settings.camera.clone() {
            let cams = self.platform.camera().devices().unwrap_or_default();
            if let Some(to) = stand_in(&cams, &id) {
                tracing::warn!("camera {id} can't be used; recording with {to:?}");
                if let crate::dto::SourceSpecDto::Camera { device_id } = &mut req.source
                    && *device_id == id
                {
                    match &to {
                        Some(t) => device_id.clone_from(t),
                        None => return Err("The chosen camera can't be used right now.".into()),
                    }
                }
                req.settings.camera = to;
            }
        }
        lock(&self.preview).switched_to = None;
        *lock(&self.last_request) = Some(req.clone());
        *lock(&self.paused_total) = std::time::Duration::ZERO;
        *lock(&self.paused_since) = None;
        let spec = req.source.to_spec(|id| self.picked_for_recording(id))?;
        std::fs::create_dir_all(&self.projects_dir)
            .map_err(|e| format!("create {}: {e}", self.projects_dir.display()))?;
        let default_canvas = ProjectV1::new_recording(
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            self.platform.clock_kind(),
        )
        .output
        .canvas;
        let request = dto::record_request(
            &req,
            spec,
            RequestEnv {
                projects_dir: self.projects_dir.clone(),
                exclude: self.window_ids(),
                default_canvas,
            },
        )?;
        lock(&self.preview).take_phone = Some(
            remote
                .iter()
                .find(|r| r.camera)
                .map(|r| r.device_id.clone()),
        );
        *lock(&self.recording_devices) = (request.camera.clone(), request.mic.clone());
        let request = dto::with_remote(request, remote);
        self.advance(Input::Start)?;
        self.emit(
            "recording-state",
            dto::recording_state(&SessionState::Preparing, 0),
        );
        if self.platform.capabilities().exclusion == sc_platform::ExclusionKind::AutoHide {
            for (label, _) in WINDOWS {
                self.hide_window(label);
            }
        } else {
            self.place_bar();
            if let Err(e) = self.show_window("bar", false) {
                tracing::warn!("{e}");
            }
        }
        let obs = Arc::new(Observer {
            core: Arc::downgrade(self),
        });
        match Session::start(self.platform.clone(), request, obs) {
            Ok(s) => {
                *lock(&self.rec_started) = Some(Instant::now());
                tracing::info!(project = %s.project_dir().display(), "recording started");
                #[cfg(target_os = "macos")]
                let dir = s.project_dir().to_path_buf();
                *lock(&self.session) = Some(s);
                #[cfg(target_os = "macos")]
                self.capture_started(dir);
                self.refresh_tray();
                Ok(Value::Null)
            }
            Err(e) => {
                let error = format!("start recording: {e}");
                self.on_failed(&error);
                Err(error)
            }
        }
    }

    pub fn stop_recording(&self) -> Reply {
        self.stop_with(StopReason::User)
    }

    /// The recording has really started (its session exists); while it is still starting there
    /// is nothing to stop yet. Never waits for the lock: pause, resume and switch hold it while
    /// the recorder's control thread answers, and that thread refreshes the tray, which asks
    /// this. Whoever holds the lock for long holds a running session.
    pub fn live(&self) -> bool {
        match self.session.try_lock() {
            Ok(s) => s.is_some(),
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().is_some(),
            Err(std::sync::TryLockError::WouldBlock) => true,
        }
    }

    fn stop_with(&self, reason: StopReason) -> Reply {
        let Some(session) = lock(&self.session).take() else {
            return Err(if self.phase().is_recording() {
                "the recording is still starting".into()
            } else {
                "not recording".into()
            });
        };
        let _ = self.advance(Input::StopBegin);
        self.emit(
            "recording-state",
            dto::recording_state(&SessionState::Stopping, 0),
        );
        #[cfg(target_os = "macos")]
        let at = self.platform.host_now().0;
        let stopped = session.stop(reason);
        #[cfg(target_os = "macos")]
        self.capture_event(crate::link::CaptureEvent::Stop(at));
        match stopped {
            Ok(summary) => {
                tracing::info!(
                    project = %summary.project_dir.display(),
                    duration_ns = summary.duration_ns,
                    segments = summary.segments,
                    ?reason,
                    "recording stopped"
                );
                self.on_finalized(summary.project_dir);
                Ok(Value::Null)
            }
            Err(e) => {
                let error = format!("stop recording: {e}");
                self.on_failed(&error);
                Err(error)
            }
        }
    }

    pub fn discard_recording(&self) -> Reply {
        let Some(session) = lock(&self.session).take() else {
            return Err("not recording".into());
        };
        let r = session.discard().map_err(|e| format!("discard: {e}"));
        #[cfg(target_os = "macos")]
        self.capture_event(crate::link::CaptureEvent::Cancel);
        let _ = self.advance(Input::Failed);
        *lock(&self.rec_started) = None;
        self.hide_window("bar");
        self.emit("recording-state", dto::idle_state());
        self.refresh_tray();
        r.map(|_| Value::Null)
    }

    /// What the recording uses: `null` for what it was started without.
    pub fn recording_devices(&self) -> Reply {
        let (camera, mic) = lock(&self.recording_devices).clone();
        Ok(json!({ "camera": camera, "mic": mic }))
    }

    /// Moves the recording to another camera or microphone and returns once it has.
    pub fn switch_device(&self, kind: &str, id: &str) -> Reply {
        let device = match kind {
            "camera" => sc_platform::DeviceKind::Camera,
            "mic" => sc_platform::DeviceKind::Mic,
            _ => return Err(format!("unknown device kind {kind:?}")),
        };
        let done = lock(&self.session)
            .as_ref()
            .ok_or("not recording")?
            .switch_device(device, id)
            .map_err(|e| e.to_string())?;
        done.recv()
            .map_err(|_| "The recording ended.".to_string())?
            .map_err(|e| e.to_string())?;
        let set = |s: &mut RecorderSettings| match device {
            sc_platform::DeviceKind::Camera => s.camera = Some(id.to_string()),
            sc_platform::DeviceKind::Mic => s.mic = Some(id.to_string()),
        };
        {
            let mut now = lock(&self.recording_devices);
            match device {
                sc_platform::DeviceKind::Camera => now.0 = Some(id.to_string()),
                sc_platform::DeviceKind::Mic => now.1 = Some(id.to_string()),
            }
        }
        if let Some(r) = lock(&self.last_request).as_mut() {
            set(&mut r.settings);
        }
        self.edit_settings_pub(set)?;
        if let Err(e) = self.refresh_camera() {
            tracing::warn!("preview after a change of {kind}: {e}");
        }
        self.recording_devices()
    }

    pub fn switch_source(&self, source: SourceSpecDto) -> Reply {
        let via = if matches!(source, SourceSpecDto::Picked { .. }) {
            Via::SystemPicker
        } else {
            Via::OwnChooser
        };
        let spec = source.to_spec(|id| self.picked_for_recording(id))?;
        let to_camera = matches!(spec, sc_platform::SourceSpec::Camera { .. });
        let guard = lock(&self.session);
        let s = guard.as_ref().ok_or("not recording")?;
        s.switch_source(spec, via).map_err(|e| e.to_string())?;
        let key = self.settings.load().camera_key;
        self.camera_hidden_for_switch
            .store(to_camera && key.visible, Ordering::SeqCst);
        if key.visible
            && let Err(e) = s.camera_key(sc_core::project::CameraKey {
                visible: !to_camera,
                ..key
            })
        {
            tracing::warn!("camera key after a switch: {e}");
        }
        let mut p = lock(&self.preview);
        p.switched_to = Some(source.clone());
        if let Some((src, _)) = p.stage.as_mut() {
            *src = source;
        }
        Ok(Value::Null)
    }

    fn on_session_state(&self, s: &SessionState) {
        match s {
            SessionState::Switching => {
                let _ = self.advance(Input::SwitchBegin);
            }
            SessionState::Recording => {
                let _ = self.advance(Input::SwitchEnd);
            }
            SessionState::Stopping => {
                let _ = self.advance(Input::StopBegin);
            }
            SessionState::Finalized { project_dir } => {
                if self.phase().is_recording() {
                    self.on_finalized(project_dir.clone());
                }
                return;
            }
            SessionState::Failed { error } => {
                if let Ok(mut s) = self.session.try_lock() {
                    s.take();
                }
                #[cfg(target_os = "macos")]
                self.capture_event(crate::link::CaptureEvent::Stop(self.platform.host_now().0));
                self.on_failed(error);
                self.release_picker();
                return;
            }
            SessionState::Preparing => {}
        }
        self.emit(
            "recording-state",
            dto::recording_state(s, self.elapsed_ns()),
        );
        self.refresh_tray();
    }

    fn on_finalized(&self, project_dir: PathBuf) {
        if self
            .advance(Input::Finalized {
                project_dir: project_dir.clone(),
            })
            .is_err()
        {
            return;
        }
        self.release_picker();
        *lock(&self.rec_started) = None;
        *lock(&self.last_health) = None;
        *lock(&self.last_project) = Some(project_dir.clone());
        let project_dir_for_editor = project_dir.clone();
        self.fill_in_new(&project_dir);
        let project = sc_core::project::ProjectV1::load(&project_dir).ok();
        let duration = project.as_ref().and_then(|p| p.duration_ns());
        let mut kinds: Vec<&str> = Vec::new();
        for t in project.iter().flat_map(|p| &p.recording.tracks) {
            let k = match t.kind {
                sc_core::project::TrackKind::Screen => "screen",
                sc_core::project::TrackKind::Camera => "camera",
                sc_core::project::TrackKind::Mic => "mic",
                sc_core::project::TrackKind::SystemAudio => "system_audio",
                sc_core::project::TrackKind::DeviceAudio => "device_audio",
            };
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        let mut state = dto::recording_state(&SessionState::Finalized { project_dir }, 0);
        state["duration_ns"] = json!(duration);
        state["tracks"] = json!(kinds);
        self.emit("recording-state", state);
        self.hide_window("bar");
        self.after_recording(project_dir_for_editor);
        self.refresh_tray();
    }

    /// The zooms and shortcuts a new recording starts with.
    fn fill_in_new(&self, project_dir: &Path) {
        let settings = self.settings.load();
        if settings.auto_zoom
            && let Err(e) = sc_core::zoom::zoom_new(project_dir)
        {
            tracing::warn!("zooms for a new recording: {e}");
        }
        let own = crate::shortcuts::merged(&settings.shortcuts);
        let own: Vec<String> = own.into_values().collect();
        if let Err(e) = sc_core::keys::show_new(project_dir, &own) {
            tracing::warn!("shortcuts for a new recording: {e}");
        }
    }

    /// An iPhone's part of the recording in `dir` is not in it yet.
    fn still_collecting(&self, dir: &Path) -> bool {
        #[cfg(target_os = "macos")]
        return !self.captures_waiting(dir).is_empty();
        #[cfg(not(target_os = "macos"))]
        {
            let _ = dir;
            false
        }
    }

    /// What happens when a recording is saved: the editor opens with it, unless the
    /// settings ask for the Saved window.
    fn after_recording(&self, project_dir: PathBuf) {
        let Some(core) = self.app.try_state::<Arc<Core>>().map(|c| c.inner().clone()) else {
            return;
        };
        match self.settings.load().after_recording {
            crate::settings::AfterRecording::Saved => {
                if let Err(e) = self.show_window("saved", false) {
                    tracing::warn!("{e}");
                }
                #[cfg(target_os = "macos")]
                std::thread::spawn(move || {
                    core.capture_wait_merged(&project_dir, crate::capture::MERGE_WITHIN);
                    core.auto_caption(&project_dir);
                });
                return;
            }
            crate::settings::AfterRecording::QuickExport => {
                if let Err(e) = self.show_window("saved", false) {
                    tracing::warn!("{e}");
                }
                std::thread::spawn(move || {
                    #[cfg(target_os = "macos")]
                    {
                        core.capture_wait_merged(&project_dir, crate::capture::MERGE_WITHIN);
                        core.auto_caption(&project_dir);
                    }
                    if let Err(e) = core.export_with_last_settings(&project_dir) {
                        tracing::warn!("export after recording: {e}");
                        core.emit("notice", json!({ "kind": "export_failed", "error": e }));
                    }
                });
                return;
            }
            crate::settings::AfterRecording::Editor => {}
        }
        std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            let waited = !core.captures_waiting(&project_dir).is_empty();
            #[cfg(target_os = "macos")]
            if waited {
                if let Err(e) = core.show_window("saved", false) {
                    tracing::warn!("{e}");
                }
                core.capture_wait_merged(&project_dir, crate::capture::MERGE_WITHIN);
            }
            let opened = core.editor_open(&project_dir);
            #[cfg(target_os = "macos")]
            if waited && opened.is_ok() {
                core.hide_window("saved");
            }
            if let Err(e) = opened {
                tracing::warn!("editor after recording: {e}");
                if let Err(e) = core.show_window("saved", false) {
                    tracing::warn!("{e}");
                }
            }
            #[cfg(target_os = "macos")]
            core.auto_caption(&project_dir);
        });
    }

    fn on_failed(&self, error: &str) {
        tracing::error!("recording failed: {error}");
        let _ = self.advance(Input::Failed);
        *lock(&self.rec_started) = None;
        self.emit(
            "recording-state",
            dto::recording_state(
                &SessionState::Failed {
                    error: error.to_string(),
                },
                0,
            ),
        );
        self.hide_window("bar");
        if let Err(e) = self.show_window("panel", false) {
            tracing::warn!("{e}");
        }
        self.refresh_tray();
    }

    pub fn refresh_tray(&self) {
        if let Some(t) = self.tray.get() {
            t.refresh(
                &self.phase(),
                self.elapsed_ns(),
                self.is_paused(),
                self.starting(),
                self.live(),
            );
        }
    }

    /// The record hotkey and the tray's Start/Stop item: stops a recording, cancels a countdown
    /// (a second press must not start a second one), or starts.
    pub fn start_stop(self: &Arc<Self>) -> Reply {
        if self.phase().is_recording() && !self.live() {
            tracing::info!("stop ignored: the recording is still starting");
            Ok(Value::Null)
        } else if self.phase().is_recording() {
            self.stop_recording()
        } else if self.starting() {
            self.cancel_countdown()
        } else {
            self.tray_start()
        }
    }

    /// Tray "Start Recording": the saved settings' source, or the panel when there is none.
    pub fn tray_start(self: &Arc<Self>) -> Reply {
        let settings = self.settings.load();
        // On Linux the last portal pick reopens without a dialog, so it can start from here too.
        #[cfg(target_os = "linux")]
        let startable = |s: &SourceSpecDto| match s {
            SourceSpecDto::Picked { pick_id, .. } => pick_id == crate::settings::LAST_PICK,
            _ => true,
        };
        #[cfg(not(target_os = "linux"))]
        let startable = |s: &SourceSpecDto| !matches!(s, SourceSpecDto::Picked { .. });
        match settings.source.clone() {
            Some(source) if startable(&source) => self.start_recording(RecordRequestDto {
                source,
                via: Via::OwnChooser,
                title: None,
                settings,
            }),
            _ => {
                self.show_window("panel", true)?;
                Ok(Value::Null)
            }
        }
    }

    pub fn probe_snapshot(&self) -> Option<ProbeV1> {
        lock(&self.probe).clone()
    }

    /// Starts an export of `project_dir` through `start`; returns the job id.
    pub fn run_export(
        self: &Arc<Self>,
        project_dir: &str,
        start: impl FnOnce(Arc<dyn ExportObserver>) -> sc_export::Result<ExportJob>,
    ) -> Reply {
        let job_id = sc_core::ids::new_id();
        let before = self.phase();
        let opening = lock(&self.opening);
        self.advance(Input::ExportStart {
            project_dir: PathBuf::from(project_dir),
            job: job_id.clone(),
        })?;
        drop(opening);
        let obs: Arc<dyn ExportObserver> = Arc::new(ExportObs {
            core: Arc::downgrade(self),
            id: job_id.clone(),
        });
        match start(obs) {
            Ok(job) => {
                lock(&self.exports).insert(job_id.clone(), job);
                *lock(&self.last_export) = Some(job_id.clone());
                Ok(json!(job_id))
            }
            Err(e) => {
                *lock(&self.phase) = before;
                Err(format!("export: {e}"))
            }
        }
    }

    /// The export sheet's last format and its remembered settings, without the sheet.
    pub fn export_with_last_settings(self: &Arc<Self>, project_dir: &Path) -> Reply {
        let store = crate::exports::load(&self.data_dir);
        let format = store
            .last_format
            .unwrap_or(sc_export::settings::Format::Mp4);
        let key = serde_json::to_value(format)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        let settings = store
            .per_format
            .get(&key)
            .cloned()
            .unwrap_or_else(|| sc_export::settings::ExportSettings::for_format(format))
            .normalized();
        #[cfg(target_os = "macos")]
        let stage = crate::sandbox::export_stage(&self.data_dir, &settings, project_dir)?;
        #[cfg(not(target_os = "macos"))]
        let stage = None;
        let platform = self.platform.clone();
        let d = project_dir.to_path_buf();
        let r = self.run_export(&project_dir.to_string_lossy(), move |obs| {
            ExportJob::start_staged(
                platform,
                sc_export::plan::ExportRequest {
                    project_dir: d,
                    settings,
                    out_path: None,
                    canvas: None,
                    range: None,
                },
                stage,
                obs,
            )
        })?;
        if let Some(id) = r.as_str() {
            lock(&self.raw_after_export).insert(id.to_string(), project_dir.to_path_buf());
        }
        Ok(r)
    }

    pub fn quick_export(self: &Arc<Self>, project_dir: &str, size: &str) -> Reply {
        let size = dto::export_size(size)?;
        let job_id = sc_core::ids::new_id();
        let before = self.phase();
        let opening = lock(&self.opening);
        self.advance(Input::ExportStart {
            project_dir: PathBuf::from(project_dir),
            job: job_id.clone(),
        })?;
        drop(opening);
        let obs = Arc::new(ExportObs {
            core: Arc::downgrade(self),
            id: job_id.clone(),
        });
        let req = QuickExportRequest {
            project_dir: PathBuf::from(project_dir),
            out_path: None,
            size,
            fps: None,
        };
        match ExportJob::start(self.platform.clone(), req, obs) {
            Ok(job) => {
                lock(&self.exports).insert(job_id.clone(), job);
                *lock(&self.last_export) = Some(job_id.clone());
                lock(&self.raw_after_export).insert(job_id.clone(), PathBuf::from(project_dir));
                Ok(json!(job_id))
            }
            Err(e) => {
                *lock(&self.phase) = before;
                Err(format!("export: {e}"))
            }
        }
    }

    pub fn cancel_export(&self, id: &str) -> Reply {
        let jobs = lock(&self.exports);
        let job = jobs.get(id).ok_or_else(|| format!("no export {id:?}"))?;
        job.cancel();
        Ok(Value::Null)
    }

    fn on_export_state(&self, id: &str, s: &ExportState) {
        if let ExportState::Done { path } = s {
            lock(&self.exported).insert(path.clone());
        }
        self.emit("export-state", dto::export_state(id, s));
        if matches!(
            s,
            ExportState::Done { .. } | ExportState::Canceled | ExportState::Failed { .. }
        ) {
            if let Some(job) = lock(&self.exports).remove(id) {
                std::thread::spawn(move || {
                    if let Err(e) = job.wait() {
                        tracing::warn!("export ended: {e}");
                    }
                });
            }
            let _ = self.advance(Input::ExportEnd);
            let mut trashed = None;
            let dir = lock(&self.raw_after_export).remove(id);
            if let (ExportState::Done { .. }, Some(dir)) = (s, dir)
                && self.settings.load().delete_raw_after_export
                && self.editor_dir().as_deref() != Some(dir.as_path())
                && !self.still_collecting(&dir)
            {
                match self.platform.desktop().trash(&dir) {
                    Ok(()) => {
                        tracing::info!(dir = %dir.display(), "raw files moved to the Trash after export");
                        self.emit("library-changed", json!({}));
                        trashed = Some(dir);
                    }
                    Err(e) => tracing::warn!("delete raw files after export: {e}"),
                }
            }
            let moves: Vec<(PathBuf, String)> = lock(&self.folder_moves).drain(..).collect();
            for (dir, title) in moves {
                let open = self.editor_dir().as_deref() == Some(dir.as_path());
                if !open && trashed.as_ref() != Some(&dir) {
                    self.move_folder_to_title(&dir, &title);
                }
            }
        }
    }

    pub fn recovery_report(&self) -> Reply {
        Ok(Value::Array(
            lock(&self.recovery).iter().map(dto::recovery).collect(),
        ))
    }

    /// Background thread at launch: recovery scan, stale `.part` sweep, probe, system watcher.
    pub fn launch_tasks(self: &Arc<Self>) {
        let t0 = Instant::now();
        if self.projects_dir.is_dir() {
            match sc_record::recovery::scan(&self.projects_dir, &*self.platform.decoder()) {
                Ok(r) => {
                    for rep in &r {
                        tracing::info!(dir = %rep.dir.display(), outcome = ?rep.outcome, "recovery");
                        if rep.outcome == sc_record::recovery::Outcome::Recovered {
                            self.fill_in_new(&rep.dir);
                        }
                    }
                    *lock(&self.recovery) = r;
                }
                Err(e) => tracing::warn!("recovery scan: {e}"),
            }
            let mut swept = 0;
            let mut dirs = vec![self.projects_dir.clone()];
            if let Ok(rd) = std::fs::read_dir(&self.projects_dir) {
                dirs.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
            }
            for d in dirs {
                match sc_helpers::part::sweep_stale(&d) {
                    Ok(n) => swept += n,
                    Err(e) => tracing::warn!(dir = %d.display(), "part sweep: {e}"),
                }
            }
            tracing::info!(swept, "stale .part sweep");
            let incoming = crate::import::sweep(&self.projects_dir);
            tracing::info!(incoming, "stale .sc-incoming sweep");
        }
        match self.platform.screen().displays() {
            Ok(displays) => {
                match sc_export::probe::load_or_run(&*self.platform, &self.data_dir, &displays) {
                    Ok(p) => *lock(&self.probe) = Some(p),
                    Err(e) => tracing::warn!("probe: {e}"),
                }
            }
            Err(e) => tracing::warn!("probe: displays: {e}"),
        }
        let sink = Arc::new(SystemSink {
            core: Arc::downgrade(self),
        });
        match self.platform.watch_system(sink) {
            Ok(w) => *lock(&self.watcher) = Some(w),
            Err(e) => tracing::warn!("watch_system: {e}"),
        }
        self.launch_done.store(true, Ordering::SeqCst);
        self.emit(
            "launch-tasks-done",
            json!({"recovery": self.recovery_report().unwrap_or(Value::Null),
                   "probe": lock(&self.probe).is_some()}),
        );
        let core = Arc::downgrade(self);
        self.platform.picker().set_observer(Some(Box::new(move |p| {
            if let Some(c) = core.upgrade() {
                c.on_repick(p);
            }
        })));
        tracing::info!(ms = t0.elapsed().as_millis() as u64, "launch tasks done");
    }

    /// Off the main thread, since opening a camera blocks: closes `lost` if it is the open camera,
    /// then opens the preview's camera again if it is missing (unplugged, then plugged back in).
    fn camera_in_background(self: &Arc<Self>, lost: Option<String>) {
        let core = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("camera-devices".into())
            .spawn(move || {
                let Some(core) = core.upgrade() else { return };
                if let Some(id) = lost {
                    tracing::warn!(device = id, "camera unplugged");
                    core.camera.device_lost(&id);
                    core.screens.device_lost(&id);
                }
                if let Err(e) = core.refresh_camera() {
                    tracing::warn!("camera after a device change: {e}");
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("camera device thread: {e}");
        }
    }

    pub fn on_system_event(self: &Arc<Self>, e: SourceEvent) {
        match e {
            SourceEvent::DevicesChanged { kind } => {
                self.emit(
                    "devices-changed",
                    json!({"kind": format!("{kind:?}").to_lowercase()}),
                );
                if kind == sc_platform::DeviceKind::Camera {
                    self.camera_in_background(None);
                }
            }
            SourceEvent::DeviceLost {
                kind: sc_platform::DeviceKind::Camera,
                device_id,
            } => self.camera_in_background(Some(device_id)),
            SourceEvent::OwnWindowsChanged => {
                if lock(&self.session).is_none() {
                    return;
                }
                let core = Arc::downgrade(self);
                let spawned = std::thread::Builder::new()
                    .name("own-windows".into())
                    .spawn(move || refresh_exclusions(core));
                if let Err(e) = spawned {
                    tracing::warn!("refresh exclusions thread: {e}");
                }
            }
            SourceEvent::SystemWillSleep => {
                if self.phase().is_recording() {
                    tracing::info!("system will sleep: stopping the recording");
                    let core = self.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = core.stop_with(StopReason::Sleep) {
                            tracing::warn!("stop for sleep: {e}");
                        }
                    });
                }
            }
            SourceEvent::SystemDidWake => tracing::info!("system did wake"),
            other => tracing::debug!(?other, "system event"),
        }
    }

    /// The one exit path (tray Quit, Cmd-Q/logout, SIGTERM/SIGINT, driver `quit`).
    pub fn shutdown(&self, reason: StopReason, code: i32) {
        if self.exiting.swap(true, Ordering::SeqCst) {
            return;
        }
        tracing::info!(?reason, code, "exiting");
        if lock(&self.session).is_some()
            && let Err(e) = self.stop_with(reason)
        {
            tracing::error!("stop on exit: {e}");
        }
        let jobs: Vec<(String, ExportJob)> = lock(&self.exports).drain().collect();
        for (id, job) in jobs {
            job.cancel();
            if let Err(e) = job.wait() {
                tracing::info!(id, "export cancelled on exit: {e}");
            }
        }
        if self.editor_dir().is_some()
            && let Err(e) = self.editor_close()
        {
            tracing::warn!("editor on exit: {e}");
        }
        if let Some(w) = lock(&self.watcher).take()
            && let Err(e) = w.stop()
        {
            tracing::warn!("stop system watcher: {e}");
        }
        self.release_picker();
        self.exit_done.store(true, Ordering::SeqCst);
        self.app.exit(code);
    }
}

#[cfg(target_os = "macos")]
fn apply_material(
    w: &tauri::WebviewWindow,
    material: sc_capture_macos::material::Material,
    radius: f64,
) {
    let label = w.label().to_string();
    let applied = w.with_webview(move |pw| {
        let Some(wk) = std::ptr::NonNull::new(pw.inner()) else {
            return;
        };
        // SAFETY: Tauri runs this on the main thread with the live WKWebView.
        if let Err(e) = unsafe { sc_capture_macos::material::material_under(wk, material, radius) }
        {
            tracing::warn!(label, "window material: {e}");
        }
    });
    if let Err(e) = applied {
        tracing::warn!("window material: {e}");
    }
}

#[cfg(target_os = "macos")]
fn configure_one(
    platform: &dyn Platform,
    w: &tauri::WebviewWindow,
    role: OverlayRole,
) -> Result<WindowId, String> {
    let raw = w.ns_window().map_err(|e| e.to_string())?;
    unsafe { platform.overlays().configure(raw, role) }.map_err(|e| e.to_string())
}

#[cfg(windows)]
fn configure_one(
    platform: &dyn Platform,
    w: &tauri::WebviewWindow,
    role: OverlayRole,
) -> Result<WindowId, String> {
    let raw = w.hwnd().map_err(|e| e.to_string())?.0;
    unsafe { platform.overlays().configure(raw, role) }.map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
fn configure_one(
    platform: &dyn Platform,
    _w: &tauri::WebviewWindow,
    role: OverlayRole,
) -> Result<WindowId, String> {
    unsafe { platform.overlays().configure(std::ptr::null_mut(), role) }.map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn show_without_key(w: &tauri::WebviewWindow) -> Result<(), String> {
    let raw = w.ns_window().map_err(|e| e.to_string())? as usize;
    w.run_on_main_thread(move || unsafe {
        crate::objc::order_front_regardless(raw as *mut std::ffi::c_void)
    })
    .map_err(|e| e.to_string())
}

#[cfg(not(target_os = "macos"))]
fn show_without_key(w: &tauri::WebviewWindow) -> Result<(), String> {
    w.show().map_err(|e| e.to_string())
}

fn open_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || !path.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    #[cfg(target_os = "macos")]
    return sc_capture_macos::workspace::open_file(path).map_err(|e| e.to_string());
    #[cfg(not(target_os = "macos"))]
    launch(path.as_os_str())
}

pub(crate) fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return sc_capture_macos::workspace::open_url(url).map_err(|e| e.to_string());
    #[cfg(not(target_os = "macos"))]
    launch(OsStr::new(url))
}

#[cfg(not(target_os = "macos"))]
fn launch(target: &OsStr) -> Result<(), String> {
    let program = opener();
    std::process::Command::new(&program)
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{} {}: {e}", program.display(), Path::new(target).display()))
}

/// The system's opener, by full path where it has a fixed home, so that a program of the same
/// name earlier on `PATH` can't stand in for it.
#[cfg(not(target_os = "macos"))]
fn opener() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("explorer.exe")
    } else {
        PathBuf::from("xdg-open")
    }
}

/// A menu of ours began tracking: its window may appear a moment after the notification, so the
/// exclusions are refreshed now and twice more while it opens.
fn refresh_exclusions(core: Weak<Core>) {
    for delay_ms in [0, 120, 400] {
        std::thread::sleep(Duration::from_millis(delay_ms));
        let Some(c) = core.upgrade() else { return };
        let t0 = Instant::now();
        let r = match lock(&c.session).as_ref() {
            Some(s) => s.set_exclusions(c.window_ids()),
            None => return,
        };
        let ms = t0.elapsed().as_millis() as u64;
        match r {
            Ok(()) => tracing::info!(delay_ms, ms, "own windows changed: exclusions refreshed"),
            Err(e) => tracing::warn!(delay_ms, ms, "refresh exclusions: {e}"),
        }
    }
}

fn follow_cursor(core: Weak<Core>, mut display: String) {
    let until = Instant::now() + Duration::from_secs(600);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(150));
        let Some(c) = core.upgrade() else { return };
        let visible = c
            .app
            .get_webview_window("pick")
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        if !visible {
            return;
        }
        if let Ok(d) = c.display_under_cursor()
            && d != display
        {
            if let Err(e) = c.move_to_display("pick", &d) {
                tracing::warn!("pick follow: {e}");
            }
            c.emit(
                "overlay-context",
                json!({"purpose": c.purpose(), "display_id": d}),
            );
            display = d;
        }
    }
}

struct Observer {
    core: Weak<Core>,
}

impl SessionObserver for Observer {
    fn on_state(&self, s: &SessionState) {
        if let Some(c) = self.core.upgrade() {
            c.on_session_state(s);
        }
    }
    fn on_health(&self, h: &HealthSnapshot) {
        if let Some(c) = self.core.upgrade() {
            *lock(&c.last_health) = Some((Instant::now(), h.rec_ns));
            let mut v = dto::health(h);
            if let Some(o) = v.as_object_mut() {
                o.insert("elapsed_ns".into(), json!(c.elapsed_ns()));
                o.insert("paused".into(), json!(c.is_paused()));
            }
            c.emit("health", v);
            c.refresh_tray();
        }
    }
    fn on_level(&self, track: sc_platform::AudioTrackKind, peak: f32) {
        if track != sc_platform::AudioTrackKind::Mic {
            return;
        }
        if let Some(c) = self.core.upgrade() {
            let db = if peak <= 1e-6 {
                -120.0
            } else {
                20.0 * peak.log10()
            };
            c.emit("mic-level", json!({ "peak_db": db }));
        }
    }
    fn on_notice(&self, n: &Notice) {
        if let Some(c) = self.core.upgrade() {
            if matches!(n, Notice::SwitchFailed { .. } | Notice::SourceLost { .. }) {
                c.show_camera_after_failed_switch();
            }
            c.emit("notice", dto::notice(n));
        }
    }
}

struct ExportObs {
    core: Weak<Core>,
    id: String,
}

impl ExportObserver for ExportObs {
    fn on_state(&self, s: &ExportState) {
        if let Some(c) = self.core.upgrade() {
            c.on_export_state(&self.id, s);
        }
    }
    fn on_progress(&self, p: &ExportProgress) {
        if let Some(c) = self.core.upgrade() {
            c.emit("export-progress", dto::export_progress(&self.id, p));
        }
    }
}

struct SystemSink {
    core: Weak<Core>,
}

impl FrameSink for SystemSink {
    fn on_screen(&self, _f: VideoFrame) {}
    fn on_camera(&self, _f: VideoFrame) {}
    fn on_audio(&self, _t: sc_platform::AudioTrackKind, _a: AudioBuffer) {}
    fn on_event(&self, e: SourceEvent) {
        if let Some(c) = self.core.upgrade() {
            c.on_system_event(e);
        }
    }
}

/// Released on every way out of a start: cancelled, failed, or handed over to the recording.
struct StartClaim<'a> {
    core: &'a Core,
    id: u64,
}

impl Drop for StartClaim<'_> {
    fn drop(&mut self) {
        let _ =
            self.core
                .start_claim
                .compare_exchange(self.id, 0, Ordering::SeqCst, Ordering::SeqCst);
        self.core.refresh_tray();
        if self.core.phase().is_recording() {
            return;
        }
        let took = lock(&self.core.preview).take_phone.take();
        if took.is_some()
            && let Err(e) = self.core.refresh_camera()
        {
            tracing::debug!("camera after a start that did not record: {e}");
        }
    }
}

/// `stage-take` (ADR-089): the phone camera of the recording being started or made, `null`
/// outside one.
fn take_json(take: Option<&Option<String>>) -> Value {
    take.map_or(Value::Null, |t| json!({ "phone_camera": t }))
}

fn is_recording(p: &Phase) -> bool {
    matches!(p, Phase::Recording | Phase::Switching | Phase::Stopping)
}

impl Core {
    pub fn exiting(&self) -> bool {
        self.exiting.load(Ordering::SeqCst)
    }

    /// The recorder panel opened (`true`) or closed. The camera and the preview window run while
    /// the panel is open or a recording is on (ADR-041, ADR-043).
    pub fn camera_preview(&self, active: bool) -> Reply {
        lock(&self.preview).panel_open = active;
        self.refresh_camera()
    }

    /// Runs the panel's microphone level while the panel is open, a mic is chosen and allowed,
    /// and nothing records (the recorder then owns the mic).
    fn refresh_mic_meter(&self, s: &crate::settings::RecorderSettings, recording: bool) {
        let want = s.mic.clone().filter(|_| {
            !recording
                && !self.no_key_windows
                && lock(&self.preview).panel_open
                && self
                    .platform
                    .permissions()
                    .status(sc_platform::PermissionKind::Microphone)
                    == sc_platform::PermissionStatus::Granted
        });
        let mut cur = lock(&self.mic_meter);
        if cur.as_ref().map(|(d, _)| d.as_str()) == want.as_deref() {
            return;
        }
        if let Some((_, stream)) = cur.take() {
            let _ = stream.stop();
        }
        if let Some(device) = want {
            let sink = Arc::new(crate::meter::MeterSink {
                app: self.app.clone(),
                last: Mutex::new((Instant::now(), 0.0)),
            });
            match self.platform.mic().start(&device, sink) {
                Ok(stream) => *cur = Some((device, stream)),
                Err(e) => tracing::debug!("mic meter: {e}"),
            }
        }
    }

    /// Opens or releases the camera and shows or hides the preview window to match the settings.
    pub fn refresh_camera(&self) -> Reply {
        let s = self.settings.load();
        let recording = is_recording(&self.phase());
        self.refresh_mic_meter(&s, recording);
        let active = lock(&self.preview).panel_open || recording;
        let device = if active { s.camera.clone() } else { None };
        let busy = device.as_ref().filter(|_| !recording).and_then(|id| {
            let cams = self.platform.camera().devices().unwrap_or_default();
            cams.into_iter()
                .find(|c| &c.id == id)
                .and_then(|c| c.unavailable)
        });
        let device = if busy.is_some() { None } else { device };
        if let Err(e) = self.camera.set_limit(s.camera_quality.limit()) {
            tracing::warn!("camera quality: {e}");
        }
        let camera_error = busy.or_else(|| {
            self.camera
                .set_preview(device.clone())
                .err()
                .map(|e| e.to_string())
        });
        if let Some(e) = &camera_error {
            tracing::warn!("camera preview: {e}");
        }
        let source = lock(&self.preview)
            .switched_to
            .clone()
            .filter(|_| recording)
            .or_else(|| s.source.clone());
        let phone = match &source {
            Some(crate::dto::SourceSpecDto::Device { device_id }) if active => {
                Some(device_id.clone())
            }
            _ => None,
        };
        if let Err(e) = self.screens.set_preview(phone) {
            tracing::warn!("device screen preview: {e}");
        }
        let show = active && s.preview_shown && source.is_some();
        let camera_source = matches!(source, Some(crate::dto::SourceSpecDto::Camera { .. }));
        let take = (recording || self.starting())
            .then(|| lock(&self.preview).take_phone.clone())
            .flatten();
        self.emit("stage-take", take_json(take.as_ref()));
        let phone_camera = crate::preview::bubble_phone(
            s.phone_camera.as_deref(),
            take.as_ref().map(Option::as_deref),
        )
        .filter(|_| show && !camera_source && cfg!(target_os = "macos"));
        let place = {
            let mut p = lock(&self.preview);
            p.phone = phone_camera;
            p.key = Some(s.camera_key.clone());
            p.stage = source.filter(|_| show).map(|src| (src, s.canvas.clone()));
            show && !std::mem::replace(&mut p.placed, true)
        };
        self.phone_preview_follow();
        if show {
            if place {
                self.place_preview(&s);
            }
            self.show_window("stage", false)?;
        } else {
            self.hide_window("stage");
            self.live.clear("stage");
        }
        match camera_error {
            Some(e) if !recording => Err(format!("camera: {e}")),
            _ => Ok(json!({ "shown": show })),
        }
    }

    /// First showing: where it was last moved to, if still on a display; otherwise the bottom-right
    /// corner of the recorded display.
    fn place_preview(&self, s: &RecorderSettings) {
        let Some(w) = self.app.get_webview_window("stage") else {
            return;
        };
        let displays = self.platform.screen().displays().unwrap_or_default();
        let size = w
            .outer_size()
            .ok()
            .map(|p| p.to_logical::<f64>(w.scale_factor().unwrap_or(1.0)))
            .map_or((560.0, 360.0), |l| (l.width, l.height));
        let fits = |p: &sc_geometry::PointF| {
            displays.iter().any(|d| {
                let f = d.frame_pt;
                p.x >= f.x && p.y >= f.y && p.x + size.0 <= f.x + f.w && p.y + size.1 <= f.y + f.h
            })
        };
        let at = s.preview_at.filter(fits).or_else(|| {
            crate::preview::display_for(s, &displays).map(|d| {
                let f = d.frame_pt;
                sc_geometry::PointF {
                    x: f.x + f.w - size.0 - 24.0,
                    y: f.y + f.h - size.1 - 96.0,
                }
            })
        });
        if let Some(at) = at {
            lock(&self.preview).placed_at = Some(at);
            if let Err(e) = w.set_position(LogicalPosition::new(at.x, at.y)) {
                tracing::warn!("place preview: {e}");
            }
        }
    }

    /// Reshapes the Preview window to the frame's `ratio` (width / height), keeping about its area
    /// and its bottom-right corner, within the display it is on.
    pub fn fit_stage_window(&self, ratio: f64) {
        let Some(w) = self.app.get_webview_window("stage") else {
            return;
        };
        let scale = w.scale_factor().unwrap_or(1.0);
        let (Ok(inner), Ok(pos)) = (w.inner_size(), w.outer_position()) else {
            return;
        };
        let inner = inner.to_logical::<f64>(scale);
        let pos = pos.to_logical::<f64>(scale);
        let display = self
            .platform
            .screen()
            .displays()
            .unwrap_or_default()
            .into_iter()
            .find(|d| {
                let f = d.frame_pt;
                pos.x >= f.x && pos.x < f.x + f.w && pos.y >= f.y && pos.y < f.y + f.h
            });
        let max = display.as_ref().map_or((1600.0, 1000.0), |d| {
            (d.frame_pt.w * 0.6, d.frame_pt.h * 0.6)
        });
        let (nw, nh) =
            crate::preview::reshaped((inner.width, inner.height), ratio, (240.0, 160.0), max);
        if (nw - inner.width).abs() < 2.0 && (nh - inner.height).abs() < 2.0 {
            return;
        }
        let mut x = pos.x + inner.width - nw;
        let mut y = pos.y + inner.height - nh;
        if let Some(d) = &display {
            let f = d.frame_pt;
            x = x.clamp(f.x, (f.x + f.w - nw).max(f.x));
            y = y.clamp(f.y, (f.y + f.h - nh).max(f.y));
        }
        lock(&self.preview).placed_at = Some(sc_geometry::PointF { x, y });
        if let Err(e) = w
            .set_size(LogicalSize::new(nw, nh))
            .and_then(|_| w.set_position(LogicalPosition::new(x, y)))
        {
            tracing::warn!("reshape preview: {e}");
        }
    }

    /// The preview window's close button turns the preview off (the panel's "Show preview").
    pub fn preview_closed(&self) {
        if self.settings.load().preview_shown {
            let _write = lock(&self.settings_write);
            let mut s = self.settings.load();
            s.preview_shown = false;
            match self.settings.save(&s) {
                Ok(()) => self.emit("settings-changed", json!(s)),
                Err(e) => tracing::warn!("preview off: {e}"),
            }
        }
        if let Err(e) = self.refresh_camera() {
            tracing::warn!("preview off: {e}");
        }
    }

    /// The preview window was moved: remembered for next time.
    pub fn preview_moved(self: &Arc<Self>, x: f64, y: f64) {
        let at = sc_geometry::PointF { x, y };
        {
            let mut p = lock(&self.preview);
            if p.placed_at
                .is_some_and(|q| (q.x - x).abs() < 1.0 && (q.y - y).abs() < 1.0)
            {
                return;
            }
            if p.moved_to.replace(at).is_some() {
                return;
            }
        }
        let core = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("preview-moved".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                let Some(core) = core.upgrade() else { return };
                let Some(at) = lock(&core.preview).moved_to.take() else {
                    return;
                };
                if let Err(e) = core.edit_settings(|s| s.preview_at = Some(at)) {
                    tracing::warn!("remember preview position: {e}");
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("preview position thread: {e}");
        }
    }

    /// What the stage renderer draws, or `None` while the stage is hidden.
    pub fn stage_inputs(&self) -> Option<crate::stage::StageInputs> {
        let (src, canvas, key, phone) = {
            let b = lock(&self.preview);
            let (src, canvas) = b.stage.clone()?;
            (src, canvas, b.key.clone(), b.phone.clone())
        };
        let (background, background_dir) = still::canvas_background(&canvas);
        Some(crate::stage::StageInputs {
            source: src.to_spec(|id| self.picked(id)).ok(),
            aspect: canvas.aspect,
            fit: canvas.fit,
            frame: canvas.frame.as_ref().and_then(|f| f.checked()),
            background,
            background_dir,
            key: key.filter(|k| k.visible),
            phone,
        })
    }

    /// The phone chosen as the camera, as the Preview window shows it (ADR-088).
    pub fn phone_view(&self, device: &str) -> crate::phone_cam::PhoneView {
        #[cfg(target_os = "macos")]
        if let Some(link) = self.link.get() {
            return link.phone_view(device);
        }
        let _ = device;
        crate::phone_cam::PhoneView {
            name: "iPhone".into(),
            ..Default::default()
        }
    }

    /// Tells the link which phone's camera the Preview window shows, so it asks only that one
    /// for pictures and stops while the window is hidden (ADR-088). Waits for the link to exist.
    pub(crate) fn phone_preview_follow(&self) {
        #[cfg(target_os = "macos")]
        {
            let Some(link) = self.link.get() else {
                return;
            };
            let (want, told) = {
                let mut p = lock(&self.preview);
                let want = p.phone.clone();
                (want.clone(), std::mem::replace(&mut p.phone_told, want))
            };
            if let Some(old) = told.filter(|t| Some(t) != want.as_ref()) {
                link.capture_preview(&old, false);
            }
            if let Some(device) = want {
                link.capture_preview(&device, true);
            }
        }
    }

    /// Kept current by [`Core::stage_window_changed`]; measured once when unknown.
    pub fn stage_page(&self) -> Option<StagePage> {
        if let Some(page) = lock(&self.preview).page {
            return Some(page);
        }
        let page = self.measure_stage_page()?;
        lock(&self.preview).page = Some(page);
        Some(page)
    }

    fn measure_stage_page(&self) -> Option<StagePage> {
        let w = self.app.get_webview_window("stage")?;
        let scale = w.scale_factor().unwrap_or(1.0);
        let l = w.inner_size().ok()?.to_logical::<f64>(scale);
        Some(StagePage {
            w: l.width,
            h: l.height,
            scale,
        })
    }

    /// Main thread: the preview window was resized or moved to a display with another scale.
    pub fn stage_window_changed(&self) {
        let page = self.measure_stage_page();
        #[cfg(target_os = "macos")]
        let page = self.fit_stage_view().or(page);
        lock(&self.preview).page = page;
    }

    /// Main thread: refits the native preview view, if there is one, and returns the page.
    #[cfg(target_os = "macos")]
    fn fit_stage_view(&self) -> Option<StagePage> {
        crate::sink::refit(lock(&self.preview).view?)
    }

    pub fn stage_presented(&self, frame: crate::preview::StageFrame) {
        let mut p = lock(&self.preview);
        p.frames += 1;
        p.last = Some(frame);
    }

    /// A `CAMetalLayer` under the preview window's page (ADR-007), valid while that window lives.
    #[cfg(target_os = "macos")]
    pub fn stage_layer(&self) -> Result<std::ptr::NonNull<std::ffi::c_void>, String> {
        let (layer, view, page) = crate::sink::attach_layer(&self.app, "stage")?;
        {
            let mut p = lock(&self.preview);
            p.view = Some(view);
            p.page = Some(page);
        }
        std::ptr::NonNull::new(layer as *mut std::ffi::c_void).ok_or_else(|| "null layer".into())
    }

    /// A camera placement while it is being dragged in the preview: shown at once (and a keyframe
    /// while recording) but not saved; the preview saves the settings when the drag ends.
    /// `last`: the end of a drag, always sent.
    pub fn camera_key_live(&self, key: sc_core::project::CameraKey, last: bool) -> Reply {
        lock(&self.preview).key = Some(key.clone());
        self.send_camera_key(&key, last);
        Ok(Value::Null)
    }

    /// During a recording, `key` becomes a camera keyframe now. Drags send at most 30 a second
    /// (`force` sends regardless, for the last position and discrete edits).
    fn send_camera_key(&self, key: &sc_core::project::CameraKey, force: bool) {
        if !is_recording(&self.phase()) {
            return;
        }
        {
            let mut b = lock(&self.preview);
            let now = Instant::now();
            if !force
                && b.last_key_sent
                    .is_some_and(|t| now.duration_since(t) < Duration::from_millis(33))
            {
                return;
            }
            b.last_key_sent = Some(now);
        }
        if let Some(s) = lock(&self.session).as_ref()
            && let Err(e) = s.camera_key(key.clone())
        {
            tracing::warn!("camera key: {e}");
        }
    }

    /// The control bar where it was last moved to, if that is still on a display; otherwise at
    /// the bottom centre of the recorded display, clear of the Dock.
    fn place_bar(&self) {
        let Some(w) = self.app.get_webview_window("bar") else {
            return;
        };
        let s = self.settings.load();
        let displays = self.platform.screen().displays().unwrap_or_default();
        let size = w
            .outer_size()
            .ok()
            .map(|p| p.to_logical::<f64>(w.scale_factor().unwrap_or(1.0)))
            .map_or((560.0, 56.0), |l| (l.width, l.height));
        let on_screen = |p: &sc_geometry::PointF| {
            displays.iter().any(|d| {
                let f = d.frame_pt;
                p.x >= f.x && p.y >= f.y && p.x + size.0 <= f.x + f.w && p.y + size.1 <= f.y + f.h
            })
        };
        let at = s.bar_at.filter(on_screen).or_else(|| {
            crate::preview::display_for(&s, &displays).map(|d| {
                let f = d.frame_pt;
                sc_geometry::PointF {
                    x: f.x + (f.w - size.0) / 2.0,
                    y: f.y + f.h - size.1 - 96.0,
                }
            })
        });
        if let Some(at) = at
            && let Err(e) = w.set_position(LogicalPosition::new(at.x, at.y))
        {
            tracing::warn!("place bar: {e}");
        }
    }

    /// Dragging the control bar by its grip: `phase` is `begin`, `move` or `end`; `x`, `y` are
    /// global points. The end position is remembered.
    pub fn bar_drag(&self, phase: &str, x: f64, y: f64) -> Reply {
        let w = self.app.get_webview_window("bar").ok_or("no bar window")?;
        let scale = w.scale_factor().unwrap_or(1.0);
        let pos = w
            .outer_position()
            .map_err(|e| e.to_string())?
            .to_logical::<f64>(scale);
        match phase {
            "begin" => {
                *lock(&self.bar_drag) = Some(((x, y), (pos.x, pos.y)));
            }
            "move" => {
                if let Some(((px, py), (wx, wy))) = *lock(&self.bar_drag) {
                    w.set_position(LogicalPosition::new(wx + x - px, wy + y - py))
                        .map_err(|e| e.to_string())?;
                }
            }
            "end" => {
                if lock(&self.bar_drag).take().is_some() {
                    let at = sc_geometry::PointF { x: pos.x, y: pos.y };
                    self.edit_settings(|s| s.bar_at = Some(at))?;
                }
            }
            other => return Err(format!("bar_drag: unknown phase {other:?}")),
        }
        Ok(Value::Null)
    }

    pub fn preview_state(&self) -> Reply {
        let in_take = self.phase().is_recording() || self.starting();
        let p = lock(&self.preview);
        Ok(json!({
            "shown": p.stage.is_some(),
            "key": p.key,
            "frame": p.frames,
            "native": p.last.is_some_and(|f| f.native),
            "page": p.page.map(|g| json!({"w": g.w, "h": g.h, "scale": g.scale})),
            "drawable": p.last.map(|f| f.drawable),
            "canvas": p.last.map(|f| f.canvas),
            "camera_px": p.last.and_then(|f| f.camera).map(|r| json!([r.x, r.y, r.w, r.h])),
            "camera_open": self.camera.open_device(),
            "take": take_json(p.take_phone.as_ref().filter(|_| in_take)),
        }))
    }
}

/// The device to use instead of `id` when it is gone or busy: the default one, else the first
/// usable one, else none. `None` when `id` can be used.
fn stand_in(devices: &[sc_platform::CaptureDevice], id: &str) -> Option<Option<String>> {
    let usable = |d: &&sc_platform::CaptureDevice| {
        d.unavailable.is_none() && d.kind_hint.as_deref() != Some("screen")
    };
    if devices.iter().filter(usable).any(|d| d.id == id) {
        return None;
    }
    let pick = devices
        .iter()
        .filter(usable)
        .find(|d| d.is_default)
        .or_else(|| devices.iter().find(usable));
    Some(pick.map(|d| d.id.clone()))
}

#[cfg(test)]
mod stand_in_tests {
    use super::stand_in;
    use sc_platform::CaptureDevice;

    fn dev(id: &str, default: bool, unavailable: bool) -> CaptureDevice {
        CaptureDevice {
            id: id.into(),
            name: id.into(),
            model_id: None,
            is_default: default,
            kind_hint: None,
            unavailable: unavailable.then(|| "busy".into()),
        }
    }

    #[test]
    fn a_usable_device_stays() {
        assert_eq!(
            stand_in(&[dev("a", true, false), dev("b", false, false)], "b"),
            None
        );
    }

    #[test]
    fn a_gone_or_busy_device_gives_way_to_the_default_then_any() {
        let list = [
            dev("phone", false, true),
            dev("mac", true, false),
            dev("usb", false, false),
        ];
        assert_eq!(stand_in(&list, "phone"), Some(Some("mac".into())));
        assert_eq!(stand_in(&list, "headset"), Some(Some("mac".into())));
        let list = [dev("phone", true, true), dev("usb", false, false)];
        assert_eq!(stand_in(&list, "phone"), Some(Some("usb".into())));
        assert_eq!(stand_in(&[dev("phone", true, true)], "phone"), Some(None));
    }
}
