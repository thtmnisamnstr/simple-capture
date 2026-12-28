//! The editor window's session (SPEC Editor, ARCHITECTURE §7): one open project, its undo
//! history, the clipboard, the playhead and playback, and autosave. The UI sends `editor`
//! commands; the session answers with the document and emits `editor-doc` and
//! `editor-playhead` events.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use sc_core::edit::{
    Clipboard, Doc, EditOp, History, Limits, copy_clips, copy_range, markers_on_timeline,
};
use sc_core::project::MAX_BACKGROUND_BYTES;
use sc_core::project::{ProjectState, ProjectV1, Track, TrackKind};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::Manager;

use crate::core::{Core, Reply};
use crate::preview::StagePage;

pub const AUTOSAVE_AFTER: Duration = Duration::from_millis(400);

use crate::core::lock;

/// Where the preview sits in the page, in points.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct PreviewRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub struct Session {
    pub id: u64,
    pub dir: PathBuf,
    pub project: Arc<ProjectV1>,
    pub history: History,
    pub limits: Limits,
    pub clipboard: Clipboard,
    pub playhead: i64,
    pub playing: bool,
    pub saved_rev: u64,
    pub changed_at: Option<Instant>,
    pub rect: Option<PreviewRect>,
    pub fps: u32,
    pub opened_at: Instant,
    pub first_frame_ms: Option<u64>,
    pub retitled: bool,
    /// `project` has something the file on disk does not: a take or a title.
    pub unsaved: bool,
    pub loudness: Option<Arc<Loudness>>,
    /// Stops what is being added now.
    pub adding: Gone,
}

/// Set once it is dropped, with its session or for another, so the work it was given to stops.
#[derive(Default)]
pub struct Gone(pub Arc<AtomicBool>);

impl Drop for Gone {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Per-10 ms loudness of the tracks that are heard, kept while the editor has the project open.
pub struct Loudness {
    tracks: Vec<String>,
    db: Vec<f32>,
}

impl Session {
    pub fn duration(&self) -> i64 {
        self.history.doc().duration()
    }
}

#[derive(Default)]
pub struct EditorHost {
    pub session: Mutex<Option<Session>>,
    pub wake: Condvar,
    pub playback: Mutex<Option<sc_player::output::Playback>>,
    pub page: Mutex<Option<StagePage>>,
    #[cfg(target_os = "macos")]
    pub view: Mutex<Option<usize>>,
    pub frames: AtomicU64,
    pub take: Mutex<Option<crate::editor_take::TakeRec>>,
    pub offer: Mutex<Option<crate::handoff::Offer>>,
    next_id: AtomicU64,
    scan: Mutex<()>,
    /// Held while project.json is written from the session.
    pub saving: Mutex<()>,
    /// Held while something is added, so two additions never take the same file names.
    pub adding: Mutex<()>,
    pub speech: crate::editor_speech::SpeechHost,
}

impl EditorHost {
    pub fn poke(&self) {
        self.wake.notify_all();
    }
}

#[derive(Deserialize)]
struct Range {
    a_tl_ns: Option<i64>,
    b_tl_ns: Option<i64>,
    ids: Option<Vec<String>>,
}

use crate::commands::{arg, opt_arg as opt};

/// Leaves out sound tracks that never got a sample: their writer deletes the file, but recordings
/// made before 0.2.0 still list them, and they would count as missing files.
fn drop_empty_sound(p: &mut ProjectV1, dir: &Path) {
    let empty: Vec<String> = p
        .recording
        .tracks
        .iter()
        .filter(|t| !matches!(t.kind, TrackKind::Screen | TrackKind::Camera))
        .filter(|t| t.duration_ns.is_none() && t.path_in(dir).is_ok_and(|f| !f.exists()))
        .map(|t| t.id.clone())
        .collect();
    p.recording.tracks.retain(|t| !empty.contains(&t.id));
    p.audio_mix.retain(|id, _| !empty.contains(id));
}

/// The editor refuses a project whose track files are not all there.
fn missing_files_error(p: &ProjectV1, dir: &Path) -> Result<(), String> {
    let missing = p.missing_files(dir);
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "This recording is missing files: {}",
            missing.join(", ")
        ))
    }
}

fn track_json(p: &ProjectV1) -> Value {
    let kind = |k: TrackKind| match k {
        TrackKind::Screen => "screen",
        TrackKind::Camera => "camera",
        TrackKind::Mic => "mic",
        TrackKind::SystemAudio => "system_audio",
        TrackKind::DeviceAudio => "device_audio",
        TrackKind::Music => "music",
    };
    let laid_over = |t: &Track| {
        let kind = if t.kind == TrackKind::Music {
            "music"
        } else {
            "voice_over"
        };
        json!({
            "id": t.id, "kind": kind, "duration_ns": t.duration_ns,
            "name": sc_core::sounds::name_of(t),
            "effect": t.extra.get(sc_core::takes::EFFECT_KEY),
            "speech": sc_core::speech::Speech::read(t),
        })
    };
    Value::Array(
        p.recording
            .tracks
            .iter()
            .map(|t| json!({ "id": t.id, "kind": kind(t.kind), "take": t.take }))
            .chain(p.sound_tracks.iter().map(laid_over))
            .collect(),
    )
}

fn editor_fonts() -> Value {
    let bundled: Vec<Value> = sc_text::fonts::BUNDLED
        .iter()
        .map(|f| {
            let lo = f.faces.iter().map(|x| x.weights.0).min().unwrap_or(400);
            let hi = f.faces.iter().map(|x| x.weights.1).max().unwrap_or(400);
            let mut weights: Vec<u32> = f
                .faces
                .iter()
                .flat_map(|x| [x.weights.0, x.weights.1])
                .collect();
            weights.sort_unstable();
            weights.dedup();
            json!({
                "name": f.name,
                "kind": f.kind,
                "default_weight": f.default_weight,
                "weights": [lo, hi],
                "static_weights": weights,
                "italic": f.faces.iter().any(|x| x.italic),
                "faces": f.faces.iter().map(|x| json!({
                    "file": x.file, "italic": x.italic, "weights": [x.weights.0, x.weights.1],
                })).collect::<Vec<_>>(),
                "variable": f.faces.iter().any(|x| x.weights.0 < x.weights.1),
            })
        })
        .collect();
    json!({ "bundled": bundled, "system": sc_text::fonts::system_families() })
}

impl Core {
    pub fn pick_color(&self) -> Reply {
        let (tx, rx) = std::sync::mpsc::channel();
        self.platform.desktop().pick_color(Box::new(move |c| {
            let _ = tx.send(c);
        }));
        let c = rx
            .recv()
            .map_err(|_| "the eyedropper went away".to_string())?;
        Ok(c.map(|c| json!(c)).unwrap_or(Value::Null))
    }

    pub fn editor(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        if self.take_active()
            && (action.starts_with("add_")
                || matches!(
                    action,
                    "edit"
                        | "sound_fix"
                        | "undo"
                        | "redo"
                        | "cut"
                        | "paste"
                        | "seek"
                        | "play"
                        | "silences"
                        | "restore_version"
                ))
        {
            return Err("Stop recording first.".into());
        }
        match action {
            "pause" if self.take_active() => self.editor_take("take_stop", args),
            a if a.starts_with("add_") => self.editor_add(a, args),
            a if a.starts_with("speech_") => self.editor_speech(a, args),
            a if a.starts_with("take_") => self.editor_take(a, args),
            "open" => self.editor_open(Path::new(&arg::<String>(args, "project_dir")?)),
            "state" => self.editor_state(),
            "edit" => self.editor_edit(
                &arg::<EditOp>(args, "op")?,
                opt::<String>(args, "coalesce")?.as_deref(),
            ),
            "zoom_to_clicks" => self.editor_zoom_to_clicks(),
            "sound_fix" => {
                self.editor_sound_fix(arg(args, "even_loudness")?, arg(args, "less_noise")?)
            }
            "undo" => self.editor_history(|h| h.undo()),
            "redo" => self.editor_history(|h| h.redo()),
            "seal" => self.editor_history(|h| {
                h.seal();
                false
            }),
            "copy" => self.editor_copy(&arg::<Range>(args, "range")?, false),
            "cut" => self.editor_copy(&arg::<Range>(args, "range")?, true),
            "paste" => self.editor_paste(arg(args, "at_tl_ns")?),
            "play" => self.editor_play(opt(args, "from_tl_ns")?),
            "pause" => self.editor_pause(),
            "seek" => self.editor_seek(arg(args, "tl_ns")?),
            "rect" => self.editor_rect(opt(args, "rect")?),
            "export" => {
                self.editor_export(&opt::<String>(args, "size")?.unwrap_or("reference".into()))
            }
            "close" => self.editor_close(),
            "silences" => self.editor_silences(
                opt(args, "threshold_db")?,
                opt(args, "min_ms")?.unwrap_or(sc_core::silence::DEFAULT_MIN_MS),
                opt(args, "pad_ms")?.unwrap_or(sc_core::silence::DEFAULT_PAD_MS),
            ),
            "rename" => {
                let dir = self
                    .editor_dir()
                    .ok_or("no project is open in the editor")?;
                let title = arg::<String>(args, "title")?;
                self.rename_recording(&dir, &title).map(|d| json!(d))
            }
            "background_image" => self.editor_background_image(&arg::<String>(args, "path")?),
            "fonts" => Ok(editor_fonts()),
            "stickers" => Ok(sc_text::stickers::list()),
            a if a.starts_with("captions_") => self.editor_captions(a, args),
            "sensitive_find" => self.sensitive_find(),
            "sensitive_stop" => self.sensitive_stop(),
            "take_offer" => {
                self.handoff_take_offer();
                Ok(json!(null))
            }
            "drop_offer" => {
                *lock(&self.editor.offer) = None;
                Ok(json!(null))
            }
            "versions" => {
                self.editor_save_now();
                let dir = self
                    .editor_dir()
                    .ok_or("no project is open in the editor")?;
                Ok(json!(sc_core::versions::list(&dir)))
            }
            "restore_version" => self.editor_restore(&arg::<String>(args, "name")?),
            "pick_color" => self.pick_color(),
            a if a.starts_with("export_")
                || matches!(a, "choose_folder" | "copy_file" | "open_file") =>
            {
                self.export_action(a, args)
            }
            other => Err(format!("unknown editor action {other:?}")),
        }
    }

    pub(crate) fn with_session<T>(
        &self,
        f: impl FnOnce(&mut Session) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut s = lock(&self.editor.session);
        let s = s.as_mut().ok_or("no project is open in the editor")?;
        f(s)
    }

    pub fn editor_open(self: &Arc<Self>, dir: &Path) -> Reply {
        self.take_keep();
        self.editor_save_now();
        let opening = lock(&self.opening);
        let mut project =
            ProjectV1::load(dir).map_err(|e| format!("open {}: {e}", dir.display()))?;
        if project.state == ProjectState::Recording {
            return Err("this recording is still in progress".into());
        }
        drop_empty_sound(&mut project, dir);
        missing_files_error(&project, dir)?;
        if sc_core::takes::kept_take(dir).is_none() {
            let _ = std::fs::remove_dir_all(crate::editor_take::takes_dir(dir));
        }
        crate::editor_add::sweep(dir);
        let doc = sc_player::timeline_doc(&project);
        let limits = Limits::for_project(&project, &doc);
        let fps = project.recording.screen.fps_requested.clamp(1, 120);
        let project = Arc::new(project);
        if let Some(p) = lock(&self.editor.playback).take() {
            p.pause();
        }
        *lock(&self.editor.playback) = Some(sc_player::output::Playback::start(
            project.clone(),
            dir,
            self.platform.decoder(),
            doc.clone(),
        ));
        let id = self.editor.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let before = lock(&self.editor.session).take();
        let retitled = match before {
            Some(old) if old.dir == dir => old.retitled,
            Some(old) => {
                self.settle_folder(old);
                false
            }
            None => false,
        };
        *lock(&self.editor.session) = Some(Session {
            id,
            dir: dir.to_path_buf(),
            project: project.clone(),
            history: History::new(doc),
            limits,
            clipboard: Clipboard::default(),
            playhead: 0,
            playing: false,
            saved_rev: 0,
            changed_at: None,
            rect: None,
            fps,
            opened_at: Instant::now(),
            first_frame_ms: None,
            retitled,
            unsaved: false,
            loudness: None,
            adding: Gone::default(),
        });
        drop(opening);
        #[cfg(target_os = "macos")]
        self.captures_let_go();
        self.editor.poke();
        self.emit("editor-open", json!({ "project_dir": dir }));
        self.handoff_advertise(dir, &project);
        crate::editor_media::spawn(self, id, dir.to_path_buf(), project);
        self.show_editor_window();
        self.editor_state()
    }

    /// Opens `dir` again after `change`, which alters it on disk. The editor lets go of it
    /// meanwhile, so that no save can put the project back as it was.
    #[cfg(target_os = "macos")]
    pub fn editor_reopen(self: &Arc<Self>, dir: &Path, change: impl FnOnce()) -> Reply {
        self.take_keep();
        let _ = self.editor_pause();
        let held = if self.editing(dir) {
            self.take_session()
        } else {
            None
        };
        change();
        let opened = self.editor_open(dir);
        let Some(held) = held.filter(|s| s.retitled) else {
            return opened;
        };
        match opened {
            Ok(_) => {
                self.with_session(|s| {
                    s.retitled |= s.dir == held.dir;
                    Ok(())
                })?;
            }
            Err(_) => self.settle_folder(held),
        }
        opened
    }

    /// Takes the open project out of the editor, with its last edits on disk.
    fn take_session(&self) -> Option<Session> {
        self.editor_save_now();
        let _one_at_a_time = lock(&self.editor.saving);
        let s = lock(&self.editor.session).take()?;
        if s.unsaved || s.history.revision() != s.saved_rev {
            let mut p = (*s.project).clone();
            s.history.doc().apply_to(&mut p);
            if let Err(e) = p.save(&s.dir) {
                tracing::warn!(dir = %s.dir.display(), "save on closing: {e}");
            }
        }
        Some(s)
    }

    /// The open project's poster, which is its cover once it has one.
    pub fn editor_cover(&self) -> Result<Vec<u8>, String> {
        let dir = self
            .editor_dir()
            .ok_or("no project is open in the editor")?;
        self.editor_save_now();
        let file = crate::library::poster(&dir, self.platform.decoder(), ())?;
        std::fs::read(&file).map_err(|e| format!("read {}: {e}", file.display()))
    }

    fn show_editor_window(&self) {
        if let Err(e) = self.show_window("editor", true) {
            tracing::warn!("editor window: {e}");
        }
    }

    pub fn editor_state(&self) -> Reply {
        let recording = self.take_active();
        let (dir, project) = self.with_session(|s| Ok((s.dir.clone(), s.project.clone())))?;
        let kept = sc_core::takes::kept_take(&dir).filter(|_| !recording);
        let has_clicks = sc_core::pointer::has_log(&project, &dir);
        let knows_clicks = sc_core::pointer::knows_clicks(&dir);
        let finds_people = self.platform.decoder().people().is_some();
        let state = self.with_session(|s| {
            if s.dir != dir {
                return Ok(None);
            }
            Ok(Some(json!({
                "project_dir": s.dir,
                "title": s.project.title,
                "rec_len_ns": s.limits.rec_len_ns,
                "fps": s.fps,
                "tracks": track_json(&s.project),
                "segments": s.project.recording.screen.segments.iter().map(|g| json!({
                    "id": g.id, "start_rec_ns": g.start_rec_ns, "end_rec_ns": g.end_rec_ns,
                })).collect::<Vec<_>>(),
                "doc": s.history.doc(),
                "markers": timeline_markers(s.history.doc()),
                "chapters": chapters(s.history.doc()),
                "kept_take": kept.map(|k| json!({
                    "at_tl_ns": k.note.at_tl_ns, "duration_ns": k.duration_ns,
                    "voice": k.voice.is_some(),
                })),
                "finds_text": self.platform.text_reader().is_some(),
                "finds_people": finds_people,
                "has_clicks": has_clicks,
                "knows_clicks": knows_clicks,
                "pointer_apart": sc_core::pointer::is_apart(&s.project),
                "joined": s.project.recording.joined.iter().map(|p| json!({
                    "start_rec_ns": p.start_rec_ns, "title": p.title,
                })).collect::<Vec<_>>(),
                "newer": sc_core::uses::newer_notice(&s.project),
                "offer": lock(&self.editor.offer).as_ref().filter(|o| o.dir == s.dir).map(|o| o.text()),
                "revision": s.history.revision(),
                "can_undo": s.history.can_undo(),
                "can_redo": s.history.can_redo(),
                "playhead_tl_ns": s.playhead,
                "playing": s.playing,
                "clipboard_ns": s.clipboard.len(),
                "frames_presented": self.editor.frames.load(Ordering::Relaxed),
                "first_frame_ms": s.first_frame_ms,
            })))
        })?;
        match state {
            Some(state) => Ok(state),
            // Another project was opened while this one's files were read.
            None => self.editor_state(),
        }
    }

    pub(crate) fn doc_changed(&self, s: &mut Session) -> Value {
        s.changed_at = Some(Instant::now());
        let dur = s.duration();
        if s.playhead > dur {
            s.playhead = dur;
        }
        if let Some(p) = lock(&self.editor.playback).as_ref() {
            p.set_doc(s.history.doc().clone());
        }
        let v = json!({
            "doc": s.history.doc(),
            "markers": timeline_markers(s.history.doc()),
                "chapters": chapters(s.history.doc()),
            "revision": s.history.revision(),
            "can_undo": s.history.can_undo(),
            "can_redo": s.history.can_redo(),
            "playhead_tl_ns": s.playhead,
        });
        self.emit("editor-doc", v.clone());
        self.editor.poke();
        v
    }

    fn editor_zoom_to_clicks(&self) -> Reply {
        let (items, had) = self.with_session(|s| {
            Ok((
                sc_core::zoom::from_clicks(&s.project, &s.dir),
                s.history.doc().zooms.iter().any(|z| z.auto),
            ))
        })?;
        if items.is_empty() && !had {
            return Err("No clicks were recorded to zoom to.".into());
        }
        self.editor_edit(&EditOp::SetAutoZooms { items }, None)
    }

    fn editor_edit(&self, op: &EditOp, coalesce: Option<&str>) -> Reply {
        self.with_session(|s| {
            sc_core::pictures::check_file(op, &s.dir).map_err(|e| e.to_string())?;
            let changed = s
                .history
                .apply(op, &s.limits, coalesce)
                .map_err(|e| e.to_string())?;
            Ok(if changed {
                self.doc_changed(s)
            } else {
                json!({ "revision": s.history.revision() })
            })
        })
    }

    /// Measures the voices first, which takes a few seconds the first time.
    fn editor_sound_fix(&self, even_loudness: bool, less_noise: bool) -> Reply {
        let op = EditOp::SetSoundFix {
            even_loudness,
            less_noise,
        };
        let (dir, project, doc) = self.with_session(|s| {
            let mut doc = s.history.doc().clone();
            doc.sound_fix.even_loudness = even_loudness;
            doc.sound_fix.less_noise = less_noise;
            Ok((s.dir.clone(), s.project.clone(), doc))
        })?;
        sc_player::voice::prepare(&project, &dir, &self.platform.decoder(), &doc)
            .map_err(|e| e.to_string())?;
        if self.editor_dir().as_deref() != Some(&*dir) {
            return Err("The project was closed first.".into());
        }
        self.editor_edit(&op, None)
    }

    fn editor_history(&self, f: impl FnOnce(&mut History) -> bool) -> Reply {
        self.with_session(|s| {
            Ok(if f(&mut s.history) {
                self.doc_changed(s)
            } else {
                json!({ "revision": s.history.revision() })
            })
        })
    }

    fn editor_restore(&self, name: &str) -> Reply {
        self.editor_save_now();
        self.with_session(|s| {
            let doc = sc_core::versions::doc(&s.dir, &s.project, name)?;
            sc_core::versions::keep_saved(&s.dir)?;
            Ok(if s.history.commit(doc, None) {
                self.doc_changed(s)
            } else {
                json!({ "revision": s.history.revision() })
            })
        })
    }

    fn editor_copy(&self, r: &Range, cut: bool) -> Reply {
        self.with_session(|s| {
            let doc = s.history.doc().clone();
            let (cb, del) = match (&r.ids, r.a_tl_ns, r.b_tl_ns) {
                (Some(ids), _, _) if !ids.is_empty() => (
                    copy_clips(&doc, ids).map_err(|e| e.to_string())?,
                    EditOp::DeleteClips { ids: ids.clone() },
                ),
                (_, Some(a), Some(b)) if b != a => (
                    copy_range(&doc, a.min(b), a.max(b)),
                    EditOp::DeleteRange {
                        a_tl_ns: a.min(b),
                        b_tl_ns: a.max(b),
                    },
                ),
                _ => return Err("nothing is selected".into()),
            };
            let len = cb.len();
            s.clipboard = cb;
            if cut {
                s.history.seal();
                s.history
                    .apply(&del, &s.limits, None)
                    .map_err(|e| e.to_string())?;
                let mut v = self.doc_changed(s);
                v["clipboard_ns"] = json!(len);
                return Ok(v);
            }
            Ok(json!({ "clipboard_ns": len }))
        })
    }

    fn editor_paste(&self, at: i64) -> Reply {
        self.with_session(|s| {
            if s.clipboard.is_empty() {
                return Err("the clipboard is empty".into());
            }
            let op = EditOp::Paste {
                at_tl_ns: at,
                clipboard: s.clipboard.clone(),
            };
            s.history.seal();
            s.history
                .apply(&op, &s.limits, None)
                .map_err(|e| e.to_string())?;
            Ok(self.doc_changed(s))
        })
    }

    pub(crate) fn editor_play(&self, from: Option<i64>) -> Reply {
        let start = self.with_session(|s| {
            let dur = s.duration();
            let mut at = from.unwrap_or(s.playhead).clamp(0, dur);
            if at >= dur - 1_000_000 {
                at = 0;
            }
            s.playhead = at;
            s.playing = true;
            Ok(at)
        })?;
        if let Some(p) = lock(&self.editor.playback).as_ref() {
            p.play(start);
        }
        self.editor.poke();
        self.emit_playhead(start, true);
        Ok(json!({ "playhead_tl_ns": start, "playing": true }))
    }

    pub fn editor_pause(&self) -> Reply {
        let now = lock(&self.editor.playback)
            .as_ref()
            .filter(|p| p.playing())
            .map(|p| p.now_tl());
        if let Some(p) = lock(&self.editor.playback).as_ref() {
            p.pause();
        }
        let at = self.with_session(|s| {
            if s.playing
                && let Some(t) = now
            {
                s.playhead = t.clamp(0, s.duration());
            }
            s.playing = false;
            Ok(s.playhead)
        })?;
        self.editor.poke();
        self.emit_playhead(at, false);
        Ok(json!({ "playhead_tl_ns": at, "playing": false }))
    }

    fn editor_seek(&self, tl: i64) -> Reply {
        let playing = self.with_session(|s| {
            s.playhead = tl.clamp(0, s.duration());
            Ok(s.playing)
        })?;
        if playing && let Some(p) = lock(&self.editor.playback).as_ref() {
            p.play(tl);
        }
        self.editor.poke();
        Ok(Value::Null)
    }

    fn editor_rect(&self, rect: Option<PreviewRect>) -> Reply {
        self.with_session(|s| {
            s.rect = rect;
            Ok(())
        })?;
        self.editor.poke();
        Ok(Value::Null)
    }

    pub fn emit_playhead(&self, tl: i64, playing: bool) {
        self.emit(
            "editor-playhead",
            json!({ "tl_ns": tl, "playing": playing }),
        );
    }

    pub(crate) fn editing(&self, project_dir: &Path) -> bool {
        lock(&self.editor.session)
            .as_ref()
            .is_some_and(|s| s.dir == project_dir)
    }

    pub fn editor_save_now(&self) {
        self.editor_save(false);
    }

    /// Writes to disk outside the session lock, which playback takes every frame; saves run
    /// one at a time so an older revision never lands after a newer one.
    fn editor_save(&self, force: bool) {
        let _one_at_a_time = lock(&self.editor.saving);
        let (dir, rev, base, p) = {
            let guard = lock(&self.editor.session);
            let Some(s) = guard.as_ref() else { return };
            let rev = s.history.revision();
            if !force && rev == s.saved_rev && !s.unsaved {
                return;
            }
            let mut p = (*s.project).clone();
            s.history.doc().apply_to(&mut p);
            (s.dir.clone(), rev, s.project.clone(), p)
        };
        if let Err(e) = p.save(&dir) {
            tracing::warn!(dir = %dir.display(), "autosave: {e}");
            return;
        }
        self.handoff_saved(&dir);
        let mut guard = lock(&self.editor.session);
        if let Some(s) = guard.as_mut().filter(|s| s.dir == dir) {
            s.saved_rev = rev;
            // A take or title that arrived during the write is in `s.project`, not in `p`.
            s.unsaved = !Arc::ptr_eq(&s.project, &base);
            if s.unsaved {
                s.changed_at = Some(Instant::now());
                return;
            }
            s.project = Arc::new(p);
            if s.history.revision() == rev {
                s.changed_at = None;
            }
        }
    }

    pub fn editor_autosave_tick(&self) {
        let due = lock(&self.editor.session)
            .as_ref()
            .and_then(|s| s.changed_at)
            .is_some_and(|t| t.elapsed() >= AUTOSAVE_AFTER);
        if due {
            self.editor_save_now();
        }
    }

    fn editor_background_image(&self, path: &str) -> Reply {
        let dir = self.with_session(|s| Ok(s.dir.clone()))?;
        let src = Path::new(path);
        let meta = std::fs::metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
        if !meta.is_file() {
            return Err(format!("{} is not an image file.", src.display()));
        }
        if meta.len() > MAX_BACKGROUND_BYTES {
            return Err(format!(
                "{} is too large for a background (the limit is {} MB).",
                src.display(),
                MAX_BACKGROUND_BYTES / (1024 * 1024)
            ));
        }
        let bg = sc_core::project::copy_background_asset(src, &dir).map_err(|e| e.to_string())?;
        serde_json::to_value(bg).map_err(|e| e.to_string())
    }

    fn editor_export(self: &Arc<Self>, size: &str) -> Reply {
        let _ = self.editor_pause();
        self.editor_save_now();
        let dir = self.with_session(|s| Ok(s.dir.clone()))?;
        self.quick_export(&dir.to_string_lossy(), size)
    }

    pub fn editor_close(&self) -> Reply {
        self.editor_close_then(true)
    }

    /// `settle`: move a renamed project's folder to its title; skipped when the folder is about
    /// to go to the Trash.
    pub fn editor_close_then(&self, settle: bool) -> Reply {
        self.take_keep();
        let _ = self.editor_pause();
        if let Some(p) = lock(&self.editor.playback).take() {
            p.pause();
        }
        let opening = lock(&self.opening);
        let closed = self.take_session();
        self.handoff_stop();
        self.editor.poke();
        if let Some(s) = closed.filter(|_| settle) {
            self.settle_folder(s);
        }
        drop(opening);
        #[cfg(target_os = "macos")]
        if settle {
            self.captures_let_go();
        }
        self.hide_window("editor");
        Ok(Value::Null)
    }

    /// The pauses the current threshold finds, as timeline ranges, without changing anything.
    fn editor_silences(&self, threshold_db: Option<f32>, min_ms: i64, pad_ms: i64) -> Reply {
        let (id, dir, project, doc, cached) = self.with_session(|s| {
            Ok((
                s.id,
                s.dir.clone(),
                s.project.clone(),
                s.history.doc().clone(),
                s.loudness.clone(),
            ))
        })?;
        let tracks: Vec<String> = sc_player::audio::audio_track_ids(&project)
            .into_iter()
            .filter(|t| !doc.audio_mix.get(t).is_some_and(|m| m.muted))
            .collect();
        if tracks.is_empty() {
            return Err("This recording has no sound to find pauses in.".into());
        }
        let _one_scan = lock(&self.editor.scan);
        let cached = lock(&self.editor.session)
            .as_ref()
            .filter(|s| s.id == id)
            .and_then(|s| s.loudness.clone())
            .or(cached);
        let loud = match cached.filter(|l| l.tracks == tracks) {
            Some(l) => l,
            None => {
                let db = crate::editor_media::loudness_db(self, &dir, &project, &tracks)?;
                let l = Arc::new(Loudness { tracks, db });
                if let Some(s) = lock(&self.editor.session).as_mut().filter(|s| s.id == id) {
                    s.loudness = Some(l.clone());
                }
                l
            }
        };
        let suggested = sc_core::silence::suggested_threshold(&loud.db);
        let rule = sc_core::silence::QuietRule {
            threshold_db: threshold_db.unwrap_or(suggested).clamp(-80.0, -5.0),
            min_ns: min_ms.clamp(100, 10_000) * 1_000_000,
            pad_ns: pad_ms.clamp(0, 1_000) * 1_000_000,
        };
        let window = 1_000_000_000 / i64::from(crate::editor_media::PEAKS_PER_S);
        let spans = sc_core::silence::quiet_spans(&loud.db, window, rule);
        let ranges = sc_core::silence::on_doc(&doc, &spans);
        let removed: i64 = ranges.iter().map(|(a, b)| b - a).sum();
        Ok(json!({
            "ranges": ranges,
            "removed_ns": removed,
            "duration_ns": doc.duration(),
            "threshold_db": rule.threshold_db,
            "suggested_db": suggested,
        }))
    }

    pub fn editor_retitle(&self, title: &str) -> Result<(), String> {
        self.with_session(|s| {
            let mut p = (*s.project).clone();
            p.title = title.to_string();
            s.project = Arc::new(p);
            s.unsaved = true;
            s.retitled = true;
            Ok(())
        })?;
        self.editor_save(true);
        Ok(())
    }

    /// A project leaving the editor after a rename: its folder now follows the title.
    fn settle_folder(&self, s: Session) {
        if s.retitled {
            self.move_folder_to_title(&s.dir, &s.project.title);
        }
    }

    pub fn edit_last(self: &Arc<Self>) -> Reply {
        let dir = self
            .last_project()
            .or_else(|| crate::library::latest_editable(&self.projects_dir()))
            .ok_or("there are no recordings yet")?;
        self.editor_open(&dir)
    }

    #[cfg(debug_assertions)]
    pub fn editor_segment_ids(&self) -> Vec<String> {
        lock(&self.editor.session)
            .as_ref()
            .map(|s| {
                s.project
                    .recording
                    .screen
                    .segments
                    .iter()
                    .map(|g| g.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(debug_assertions)]
    pub fn editor_clip_ids(&self, camera: bool) -> Vec<String> {
        lock(&self.editor.session)
            .as_ref()
            .map(|s| {
                let d = s.history.doc();
                let edl = if camera { d.camera_clips() } else { &d.edl };
                edl.clips.iter().map(|c| c.id.clone()).collect()
            })
            .unwrap_or_default()
    }

    pub fn editor_dir(&self) -> Option<PathBuf> {
        lock(&self.editor.session).as_ref().map(|s| s.dir.clone())
    }

    pub fn editor_page(&self) -> Option<StagePage> {
        if let Some(p) = *lock(&self.editor.page) {
            return Some(p);
        }
        let w = self.app.get_webview_window("editor")?;
        let scale = w.scale_factor().unwrap_or(1.0);
        let l = w.inner_size().ok()?.to_logical::<f64>(scale);
        let p = StagePage {
            w: l.width,
            h: l.height,
            scale,
        };
        *lock(&self.editor.page) = Some(p);
        Some(p)
    }

    pub fn editor_window_changed(&self) {
        *lock(&self.editor.page) = None;
        #[cfg(target_os = "macos")]
        if let Some(view) = *lock(&self.editor.view) {
            *lock(&self.editor.page) = crate::sink::refit(view);
        }
        self.editor.poke();
    }

    #[cfg(target_os = "macos")]
    pub fn editor_layer(&self) -> Result<std::ptr::NonNull<std::ffi::c_void>, String> {
        let (layer, view, page) = crate::sink::attach_layer(&self.app, "editor")?;
        *lock(&self.editor.view) = Some(view);
        *lock(&self.editor.page) = Some(page);
        std::ptr::NonNull::new(layer as *mut std::ffi::c_void).ok_or_else(|| "null layer".into())
    }
}

/// The markers where they show on `doc`'s timeline: `[{id, tl_ns, label?}]`.
fn timeline_markers(doc: &Doc) -> Value {
    json!(markers_on_timeline(&doc.edl, &doc.markers))
}

fn chapters(doc: &Doc) -> Value {
    let shown = markers_on_timeline(&doc.edl, &doc.markers);
    json!(sc_core::markers::chapters(&shown, doc.duration()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_silences_default_is_where_the_panel_starts() {
        let panel = include_str!("../../ui/src/components/editor/SilencePanel.svelte");
        let start = format!("let minMs = $state({});", sc_core::silence::DEFAULT_MIN_MS);
        assert!(panel.contains(&start), "the panel starts at {start}");
        assert!(
            !panel.contains("pad_ms"),
            "the panel sends no padding, so it gets DEFAULT_PAD_MS"
        );
    }

    #[test]
    fn editor_markers_follow_the_edited_timeline() {
        let mut p = ProjectV1::new_recording(
            "id".into(),
            "T".into(),
            "2026-12-04T10:00:00+00:00".into(),
            "0.1.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        p.edl =
            sc_core::edit::edl_between_pauses(10_000_000_000, &[(2_000_000_000, 5_000_000_000)]);
        p.recording.markers = serde_json::from_value(json!([
            {"id": "m1", "t_rec_ns": 1_000_000_000_i64},
            {"id": "m2", "t_rec_ns": 3_000_000_000_i64, "label": "paused"},
            {"id": "m3", "t_rec_ns": 6_000_000_000_i64, "label": "Intro done"},
        ]))
        .expect("markers");
        assert_eq!(
            timeline_markers(&Doc::of(&p)),
            json!([
                {"id": "m1", "tl_ns": 1_000_000_000_i64},
                {"id": "m3", "tl_ns": 3_000_000_000_i64, "label": "Intro done"},
            ])
        );
        assert_eq!(
            chapters(&Doc::of(&p)),
            json!({"text": "0:00 Intro\n0:03 Intro done", "youtube": false})
        );
    }

    #[test]
    fn a_project_with_missing_track_files_does_not_open() {
        let dir =
            std::env::temp_dir().join(format!("sc-editor-missing-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(dir.join("tracks")).expect("dir");
        let mut p = ProjectV1::new_recording(
            "id".into(),
            "T".into(),
            "2026-12-02T10:00:00+00:00".into(),
            "0.1.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        for (id, kind) in [("screen-000", TrackKind::Screen), ("mic", TrackKind::Mic)] {
            p.recording.tracks.push(
                serde_json::from_value(json!({
                    "id": id, "kind": kind, "file": format!("tracks/{id}.mov"),
                    "container": "mov_fragmented", "codec": "hevc", "first_sample_offset_ns": 0,
                    "duration_ns": null, "fragment_interval_s": 1.0,
                    "health": { "frames": 0, "dropped": 0, "writer_not_ready": 0, "gaps": [] }
                }))
                .expect("track"),
            );
        }
        std::fs::write(dir.join("tracks/screen-000.mov"), b"x").expect("screen");
        let err = missing_files_error(&p, &dir).expect_err("mic is missing");
        assert_eq!(err, "This recording is missing files: tracks/mic.mov");

        let mut recorded = p.clone();
        recorded.recording.tracks[1].duration_ns = Some(5);
        drop_empty_sound(&mut recorded, &dir);
        assert!(missing_files_error(&recorded, &dir).is_err());
        let mut empty = p.clone();
        drop_empty_sound(&mut empty, &dir);
        assert!(missing_files_error(&empty, &dir).is_ok());
        assert_eq!(empty.recording.tracks.len(), 1);

        std::fs::write(dir.join("tracks/mic.mov"), b"x").expect("mic");
        p.pictures = vec![
            serde_json::from_value(serde_json::json!({
                "id": "p1", "file": "assets/picture-gone.png", "px": { "w": 10, "h": 10 },
                "start_tl_ns": 0, "end_tl_ns": 5, "center_norm": { "x": 0.5, "y": 0.5 }, "size_norm": 0.5
            }))
            .expect("picture"),
        ];
        assert!(
            missing_files_error(&p, &dir).is_ok(),
            "a picture that is gone doesn't keep the recording closed"
        );
        drop_empty_sound(&mut p, &dir);
        assert_eq!(p.recording.tracks.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
