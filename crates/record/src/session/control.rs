//! The control thread: start gate, switch controller (make-before-break, ADR-034 failure order),
//! source and system events, `project.json` rewrites, stop and finalize.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sc_core::folder::{ProjectLock, create_project_dir, rfc3339};
use sc_core::journal::{
    DeviceChange, DeviceKindJ, JournalEvent, JournalWriter, StopReason, SwitchNext,
};
use sc_core::project::{
    AudioInfo, AudioMixEntry, CameraKey, ColorInfo, DeviceInfo, Easing, EndReason, Extra, Marker,
    PauseRecord, ProjectState, ProjectV1, ScreenSegment, StartReason, Track, TrackHealth,
    TrackKind, Via, VideoInfo, copy_background_asset,
};
use sc_core::sessionlog::{Level, SessionLog};
use sc_geometry::{Aspect, Ratio, SizePx};
use sc_platform::{
    AppRef, AudioWriterSpec, CameraLimit, DeviceKind, DeviceStream, FrameSink, PermissionKind,
    PermissionStatus, Platform, Resolution, ScreenStream, ScreenStreamConfig, SourceDescriptor,
    SourceEvent, SourceSpec, StreamTag, SystemAudioMode, SystemAudioStream, VideoCodec,
    VideoWriterSpec, WindowId,
};

use super::health;
use super::router::{self, Closed, Opened, Prepared, RouterCmd, RouterDone, RouterIn};
use super::shared::{Ctl, NOT_STARTED, Recorder, Registry, Shared};
use super::sink::{Feed, Gate, SessionSink, TrackIn};
use super::tracks::{self, Format, TrackCtx, TrackResult};
use super::{Notice, RecordRequest, SessionObserver, SessionState, StopSummary};
use crate::testhooks::{HoldPoint, hold};
use crate::{Error, Result};

const KEYFRAME_INTERVAL_S: f64 = 1.0;
const SCK_QUEUE_DEPTH: u32 = 6;
/// After the cut the old stream runs until its first frame at or past the cut (so every earlier
/// frame still in flight lands in the old segment), at most two frame intervals plus this.
const OLD_DRAIN_SLACK_NS: i64 = 10_000_000;

pub(crate) struct Started {
    pub sh: Arc<Shared>,
    pub thread: JoinHandle<()>,
}

struct Live {
    tag: StreamTag,
    stream: Box<dyn ScreenStream>,
}

#[derive(Clone)]
struct Cur {
    spec: SourceSpec,
    via: Via,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    First,
    Retry,
    Restore,
}

struct Switch {
    spec: SourceSpec,
    via: Via,
    desc: SourceDescriptor,
    size: SizePx,
    tag: StreamTag,
    deadline: Instant,
    stage: Stage,
    stream: Option<Box<dyn ScreenStream>>,
    error: String,
    /// A new section for the same source after it changed size, not the user's switch.
    resize: bool,
}

/// A microphone or camera that has begun to send, still behind its closed gate.
pub(crate) struct NextDevice {
    kind: DeviceKind,
    id: String,
    name: String,
    stream: Unused,
    gate: Arc<Gate>,
}

/// Stops the device unless the recording took it, also when the recording ended meanwhile.
struct Unused(Option<Box<dyn DeviceStream>>);

impl Drop for Unused {
    fn drop(&mut self) {
        if let Some(s) = self.0.take() {
            let _ = s.stop();
        }
    }
}

struct Cont {
    kind: TrackKind,
    /// Its kind, id and name; the stream is gone when it was unplugged.
    device: Option<(DeviceKind, String, String)>,
    gate: Option<Arc<Gate>>,
    stream: Option<Box<dyn DeviceStream>>,
    tx: SyncSender<TrackIn>,
    join: JoinHandle<TrackResult>,
}

struct Control {
    sh: Arc<Shared>,
    req: RecordRequest,
    rx: Receiver<Ctl>,
    project: ProjectV1,
    lock: Option<ProjectLock>,
    sink: Arc<SessionSink>,
    router_tx: SyncSender<RouterIn>,
    router: Option<JoinHandle<()>>,
    ext: &'static str,
    next_tag: u64,
    next_seg: u32,
    screen: Option<Live>,
    cur: Option<Cur>,
    active: Option<(StreamTag, String)>,
    /// A source that was lost before its first section opened, and why.
    lost_early: Option<(StreamTag, String)>,
    /// Frame size of the active section, to tell a real resize from a no-op.
    active_px: Option<SizePx>,
    /// When a resized source gets its new section, once its size has held still.
    resized_at: Option<Instant>,
    switch: Option<Switch>,
    queued: Option<(SourceSpec, Via)>,
    cont: Vec<Cont>,
    sys_stream: Option<Box<dyn SystemAudioStream>>,
    watch: Option<Box<dyn DeviceStream>>,
    health: Option<(Sender<()>, JoinHandle<()>)>,
    /// The pointer is drawn from the log, not recorded in the picture.
    apart: bool,
    pointer: Option<super::pointer::PointerLog>,
    shortcuts: Option<Box<dyn std::any::Any + Send>>,
    results: Vec<TrackResult>,
    finished: Option<std::result::Result<StopSummary, String>>,
    camera_keys: Vec<CameraKey>,
    pauses: Vec<(i64, Option<i64>)>,
    markers: Vec<Marker>,
    pending_keys: Vec<CameraKey>,
    pending_since: Option<Instant>,
}

fn device_track(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Camera => "camera",
        DeviceKind::Mic => "mic",
    }
}

fn start_device(
    p: &dyn Platform,
    kind: DeviceKind,
    id: &str,
    gate: &Arc<Gate>,
) -> Result<(String, Box<dyn DeviceStream>)> {
    let (devices, stream) = match kind {
        DeviceKind::Camera => (
            p.camera().devices(),
            p.camera()
                .start_beside(id, CameraLimit::default(), gate.clone())?,
        ),
        DeviceKind::Mic => (p.mic().devices(), p.mic().start(id, gate.clone())?),
    };
    let name = devices
        .ok()
        .and_then(|d| d.into_iter().find(|d| d.id == id))
        .map_or_else(|| id.to_string(), |d| d.name);
    Ok((name, stream))
}

/// Camera keys reach the journal in batches: every append fsyncs, and a drag sends up to 30 keys
/// a second. A crash loses at most this much camera motion.
const KEY_FLUSH: Duration = Duration::from_millis(200);
/// Where a section's picture was on screen when it started, in global points, so a click there
/// can be found in the picture.
fn screen_rect(p: &dyn Platform, src: &SourceDescriptor) -> Option<sc_geometry::RectPt> {
    if let Some(r) = p.screen().picture_rect(src) {
        return Some(r);
    }
    let display = |id: &str| {
        p.screen()
            .displays()
            .ok()?
            .into_iter()
            .find(|d| d.id.0 == id)
            .map(|d| d.frame_pt)
    };
    let offset = |base: sc_geometry::RectPt, r: sc_geometry::RectPt| sc_geometry::RectPt {
        x: base.x + r.x,
        y: base.y + r.y,
        w: r.w,
        h: r.h,
    };
    match src {
        SourceDescriptor::Display {
            display_id,
            frame_pt,
            ..
        } => frame_pt.or_else(|| display(display_id)),
        SourceDescriptor::Region {
            display_id,
            region_pt,
            ..
        } => display(display_id).map(|d| offset(d, *region_pt)),
        SourceDescriptor::Application {
            display_id,
            crop_pt,
            ..
        } => {
            let d = display(display_id)?;
            Some(crop_pt.map_or(d, |c| offset(d, c)))
        }
        SourceDescriptor::Window { window_id, .. } => p
            .screen()
            .list(&[])
            .ok()?
            .windows
            .into_iter()
            .find(|w| w.id.0 == *window_id)
            .map(|w| w.frame_pt),
        SourceDescriptor::Camera { .. } => None,
    }
}

/// Marks a recording whose pointer is drawn from the log, looking at first as it was asked to.
fn keep_apart(project: &mut ProjectV1, req: &RecordRequest) {
    let key = sc_core::pointer::APART_KEY.to_string();
    project.recording.screen.extra.insert(key, true.into());
    project.pointer.shown = req.show_cursor;
    if req.click_highlight {
        project.pointer.click = sc_core::project::PointerStyle::RING.into();
    }
}

/// How long a source's new size must hold before it gets its own section.
const RESIZE_SETTLE: Duration = Duration::from_millis(600);

/// The content is now `w` × `h` frame pixels: more than 2% off the section's frame either way.
fn changed(frame: SizePx, w: f64, h: f64) -> bool {
    let off = |a: u32, b: f64| (f64::from(a) - b).abs() > f64::from(a) * 0.02;
    w.is_finite() && h.is_finite() && w >= 2.0 && h >= 2.0 && (off(frame.w, w) || off(frame.h, h))
}
/// Drags send keys about every 33 ms; a key after a longer pause is a jump, not motion.
const KEY_MOTION_GAP_NS: i64 = 100_000_000;

/// A key that follows the previous one within a drag keeps its easing (the motion is replayed);
/// one after a pause holds the old placement until it, then jumps.
fn key_easing(sent: Easing, gap_ns: i64) -> Easing {
    if sent == Easing::Linear && gap_ns > KEY_MOTION_GAP_NS {
        Easing::Step
    } else {
        sent
    }
}

fn check_permission(p: &dyn Platform, k: PermissionKind) -> Result<()> {
    match p.permissions().status(k) {
        PermissionStatus::Granted => Ok(()),
        _ => Err(Error::Platform(sc_platform::Error::PermissionDenied(k))),
    }
}

fn empty_health() -> TrackHealth {
    TrackHealth {
        frames: 0,
        dropped: 0,
        writer_not_ready: 0,
        gaps: Vec::new(),
        extra: Extra::new(),
    }
}

fn video_info(size: SizePx, fps: u32) -> VideoInfo {
    let bt709 = || "bt709".to_string();
    VideoInfo {
        size_px: size,
        nominal_fps: fps,
        vfr: true,
        keyframe_interval_s: KEYFRAME_INTERVAL_S,
        color: ColorInfo {
            primaries: bt709(),
            transfer: bt709(),
            matrix: bt709(),
            range: "limited".into(),
            extra: Extra::new(),
        },
        extra: Extra::new(),
    }
}

fn resolution_text(r: Resolution) -> String {
    match r {
        Resolution::Native => "native".into(),
        Resolution::OneX => "1x".into(),
    }
}

fn device_kind_j(k: DeviceKind) -> DeviceKindJ {
    match k {
        DeviceKind::Camera => DeviceKindJ::Camera,
        DeviceKind::Mic => DeviceKindJ::Mic,
    }
}

struct DirGuard(Option<PathBuf>);

impl Drop for DirGuard {
    fn drop(&mut self) {
        if let Some(d) = self.0.take() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

pub(crate) fn start(
    platform: Arc<dyn Platform>,
    req: RecordRequest,
    obs: Arc<dyn SessionObserver>,
) -> Result<Started> {
    let p = &*platform;
    check_permission(p, PermissionKind::Screen)?;
    if req.camera.is_some() {
        check_permission(p, PermissionKind::Camera)?;
    }
    if req.mic.is_some() {
        check_permission(p, PermissionKind::Microphone)?;
    }
    std::fs::create_dir_all(&req.projects_dir).map_err(|e| {
        Error::State(format!(
            "create projects folder {}: {e}",
            req.projects_dir.display()
        ))
    })?;
    let free = p.free_disk_bytes(&req.projects_dir)?;
    let need = req.tuning.disk_stop_bytes.saturating_mul(2);
    if free < need {
        return Err(Error::State(format!(
            "not enough free disk space in {}: {free} bytes free, {need} needed to start",
            req.projects_dir.display()
        )));
    }
    let local = p.local_now();
    let dir = create_project_dir(&req.projects_dir, &local, &req.title)?;
    let mut guard = DirGuard(Some(dir.clone()));
    let lock = ProjectLock::acquire(&dir)?;
    let mut project = ProjectV1::new_recording(
        sc_core::ids::new_id(),
        req.title.clone(),
        rfc3339(&local),
        env!("CARGO_PKG_VERSION").to_string(),
        p.clock_kind(),
    );
    {
        let r = &mut project.recording;
        r.start_host_ns = p.host_now().0;
        r.screen.fps_requested = req.fps;
        r.screen.resolution = req.resolution;
        r.screen.cursor = req.show_cursor;
        r.screen.click_highlight = req.click_highlight;
        r.system_audio = req.system_audio;
        r.permission_host = p.permission_host();
        r.remote_captures = req.remote.clone();
    }
    let asked = req.pointer_apart && req.show_cursor && p.desktop().sees_pointer();
    let apart = p.screen().pointer_apart(&req.source, asked);
    if apart {
        keep_apart(&mut project, &req);
    }
    project.output.canvas = req.canvas.clone();
    if let Some(img) = &req.background_image {
        project.output.canvas.background = copy_background_asset(img, &dir)?;
    }
    project.save(&dir)?;
    let tracks_dir = dir.join("tracks");
    std::fs::create_dir_all(&tracks_dir)
        .map_err(|e| Error::State(format!("create {}: {e}", tracks_dir.display())))?;
    let journal = JournalWriter::create(&dir)?;
    let log = SessionLog::open(&dir)?;

    let (ctl_tx, rx) = mpsc::channel();
    let (router_tx, router_rx) = mpsc::sync_channel(req.tuning.screen_queue.max(1));
    let writers = p.writers();
    let ext = writers.extension();
    let sh = Arc::new(Shared {
        platform: platform.clone(),
        obs,
        dir: dir.clone(),
        rec: Recorder::new(journal, log, platform.clone()),
        registry: Registry::default(),
        state: Mutex::new(SessionState::Preparing),
        start_host: NOT_STARTED.into(),
        stop_host: i64::MAX.into(),
        tuning: req.tuning.clone(),
        ctl: ctl_tx,
        screen_stats: Mutex::new(None),
        missed_frames: 0.into(),
        paused: std::sync::atomic::AtomicBool::new(false),
        resumes: std::sync::atomic::AtomicU64::new(0),
    });
    sh.set_state(SessionState::Preparing);
    let vspec = VideoWriterSpec {
        size: SizePx { w: 2, h: 2 },
        fps: req.fps.max(1),
        codec: VideoCodec::Hevc,
        keyframe_interval_s: KEYFRAME_INTERVAL_S,
        fragment_interval_s: req.tuning.fragment_interval_s,
        bits_per_pixel: VideoWriterSpec::BITS_PER_PIXEL,
    };
    let router = router::spawn(sh.clone(), writers, vspec, router_rx)
        .map_err(|e| Error::State(format!("spawn the screen writer thread: {e}")))?;
    let sink = SessionSink::new(sh.clone(), router_tx.clone());
    sh.rec
        .log(Level::Info, &format!("recording to {}", dir.display()));
    sh.rec.log(Level::Info, &config_line(&req));
    let mut c = Control {
        sh: sh.clone(),
        req,
        rx,
        project,
        lock: Some(lock),
        sink,
        router_tx,
        router: Some(router),
        ext,
        next_tag: 0,
        next_seg: 0,
        screen: None,
        cur: None,
        active: None,
        lost_early: None,
        active_px: None,
        resized_at: None,
        switch: None,
        queued: None,
        cont: Vec::new(),
        sys_stream: None,
        watch: None,
        health: None,
        apart,
        pointer: None,
        shortcuts: None,
        results: Vec::new(),
        finished: None,
        camera_keys: Vec::new(),
        pauses: Vec::new(),
        markers: Vec::new(),
        pending_keys: Vec::new(),
        pending_since: None,
    };
    if let Err(e) = c.begin() {
        sh.rec.log(Level::Error, &format!("start failed: {e}"));
        c.shutdown(sh.now());
        c.lock.take();
        return Err(e);
    }
    let thread = std::thread::Builder::new()
        .name("sc-record-control".into())
        .spawn(move || c.run())
        .map_err(|e| Error::State(format!("spawn the control thread: {e}")))?;
    guard.0 = None;
    Ok(Started { sh, thread })
}

impl Control {
    fn platform(&self) -> &dyn Platform {
        &*self.sh.platform
    }

    fn sink(&self) -> Arc<dyn FrameSink> {
        self.sink.clone()
    }

    fn cfg(&self) -> ScreenStreamConfig {
        ScreenStreamConfig {
            fps: self.req.fps,
            resolution: self.req.resolution,
            show_cursor: self.req.show_cursor && !self.apart,
            show_clicks: self.req.click_highlight && !self.apart,
            queue_depth: SCK_QUEUE_DEPTH,
            exclude: self.req.exclude.clone(),
        }
    }

    fn tag(&mut self) -> StreamTag {
        self.next_tag += 1;
        StreamTag(self.next_tag)
    }

    fn seg_names(&mut self) -> (String, String, String) {
        let n = self.next_seg;
        self.next_seg += 1;
        (
            format!("s{n}"),
            format!("screen-{n}"),
            format!("tracks/screen-{n:03}.{}", self.ext),
        )
    }

    fn router(&self, c: RouterCmd) -> bool {
        self.router_tx.send(RouterIn::Cmd(c)).is_ok()
    }

    fn router_rpc<T>(&self, make: impl FnOnce(Sender<T>) -> RouterCmd) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        if !self.router(make(tx)) {
            return None;
        }
        rx.recv().ok()
    }

    fn journal(&self, ev: JournalEvent) {
        self.sh.rec.journal(&ev);
    }

    fn log(&self, level: Level, msg: &str) {
        self.sh.rec.log(level, msg);
    }

    fn save(&self) {
        if let Err(e) = self.project.save(&self.sh.dir) {
            self.log(Level::Error, &format!("write project.json: {e}"));
        }
    }

    fn stop_screen(&self, s: Box<dyn ScreenStream>, what: &str) {
        if let Err(e) = s.stop() {
            self.log(Level::Warn, &format!("stop {what} screen stream: {e}"));
        }
    }

    fn begin(&mut self) -> Result<()> {
        let platform = self.sh.platform.clone();
        let sink = self.sink();
        match platform.watch_system(sink.clone()) {
            Ok(w) => self.watch = Some(w),
            Err(e) => self.log(Level::Warn, &format!("no system watcher: {e}")),
        }
        let cfg = self.cfg();
        let spec = self.req.source.clone();
        let (desc, size) = super::sources::describe(&*platform, &spec, &cfg)?;
        let tag = self.tag();
        let (seg, track_id, file) = self.seg_names();
        self.router(RouterCmd::Prepare(Box::new(Prepared {
            tag,
            seg,
            track_id,
            file,
            writer: None,
            size,
            via: self.req.via,
            reason: StartReason::RecordStart,
            source: desc,
            closes_old_with: EndReason::RecordStop,
        })));
        let stream = super::sources::start(&*platform, tag, &spec, &cfg, sink.clone())?;
        self.screen = Some(Live { tag, stream });
        self.cur = Some(Cur {
            spec,
            via: self.req.via,
        });
        let mut devices = Vec::new();
        if let Some(id) = self.req.camera.clone() {
            let name = platform
                .camera()
                .devices()
                .ok()
                .and_then(|d| d.into_iter().find(|d| d.id == id))
                .map_or_else(|| id.clone(), |d| d.name);
            let gate = Gate::new(self.sink.clone(), true);
            let s = platform
                .camera()
                .start(&id, CameraLimit::default(), gate.clone())?;
            devices.push((TrackKind::Camera, DeviceKind::Camera, id, name, s, gate));
        }
        if let Some(id) = self.req.mic.clone() {
            let name = platform
                .mic()
                .devices()
                .ok()
                .and_then(|d| d.into_iter().find(|d| d.id == id))
                .map_or_else(|| id.clone(), |d| d.name);
            let gate = Gate::new(self.sink.clone(), true);
            let s = platform.mic().start(&id, gate.clone())?;
            devices.push((TrackKind::Mic, DeviceKind::Mic, id, name, s, gate));
        }
        if self.req.system_audio != SystemAudioMode::Off {
            self.sys_stream = Some(platform.system_audio().start(
                self.req.system_audio,
                &self.req.exclude,
                sink.clone(),
            )?);
        }

        let want_cam = self.req.camera.is_some();
        let want_mic = self.req.mic.is_some();
        let want_sys = self.sys_stream.is_some();
        let device = matches!(self.req.source, SourceSpec::Device { .. });
        let timeout_ms = if device {
            self.req.tuning.start_timeout_ms.max(10_000)
        } else {
            self.req.tuning.start_timeout_ms
        };
        let firsts = self
            .sink
            .wait_firsts(
                platform.host_duration(i64::from(timeout_ms) * 1_000_000),
                |f| {
                    f.screen
                        && (!want_cam || f.camera.is_some())
                        && (!want_mic || f.mic.is_some())
                        && (!want_sys || f.sys.is_some())
                },
            )
            .map_err(|f| {
                let mut missing = Vec::new();
                if !f.screen {
                    missing.push("screen");
                }
                if want_cam && f.camera.is_none() {
                    missing.push("camera");
                }
                if want_mic && f.mic.is_none() {
                    missing.push("mic");
                }
                if want_sys && f.sys.is_none() {
                    missing.push("system audio");
                }
                if device && !f.screen {
                    return Error::Platform(sc_platform::Error::Timeout(
                        "the iPhone or iPad sent no picture. Unlock it and keep it unlocked; if it \
                         still sends nothing (QuickTime too), restart the Mac, as macOS's iPhone \
                         screen helper can get stuck"
                            .into(),
                    ));
                }
                Error::Platform(sc_platform::Error::Timeout(format!(
                    "no first sample from {} within {timeout_ms} ms",
                    missing.join(", ")
                )))
            })?;

        let writers = platform.writers();
        for (kind, dkind, id, name, stream, gate) in devices {
            let track_id = match kind {
                TrackKind::Camera => "camera",
                _ => "mic",
            };
            let file = format!("tracks/{track_id}.{}", self.ext);
            let path = self.sh.dir.join(&file);
            let format = stream.format();
            let (writer, track, format_in) = match kind {
                TrackKind::Camera => {
                    let size = firsts.camera.unwrap_or(SizePx { w: 2, h: 2 });
                    let spec = VideoWriterSpec {
                        size,
                        fps: 30,
                        codec: VideoCodec::Hevc,
                        keyframe_interval_s: KEYFRAME_INTERVAL_S,
                        fragment_interval_s: self.req.tuning.fragment_interval_s,
                        bits_per_pixel: VideoWriterSpec::BITS_PER_PIXEL,
                    };
                    (
                        writers.video(&path, &spec)?,
                        self.track(track_id, kind, &file, Some(video_info(size, 30)), None),
                        Format::Video(size),
                    )
                }
                _ => {
                    let (rate, given) = firsts.mic.unwrap_or((48_000, 1));
                    let ch = super::convert::mic_channels(given);
                    (
                        writers.audio(&path, &audio_spec(rate, ch, &self.req))?,
                        self.track(track_id, kind, &file, None, Some((rate, ch))),
                        Format::Audio(rate, ch),
                    )
                }
            };
            let mut track = track;
            track.device = Some(DeviceInfo {
                name: name.clone(),
                unique_id: id.clone(),
                model_id: None,
                format: Some(format),
                extra: Extra::new(),
            });
            self.project.recording.tracks.push(track);
            if kind == TrackKind::Camera
                && let Some(mut k) = self.req.camera_key.clone()
            {
                k.t_rec_ns = 0;
                self.camera_keys.push(k.clone());
                self.sh
                    .rec
                    .journal(&JournalEvent::CameraKeys { keys: vec![k] });
            }
            let c = self.spawn_track(track_id, kind, writer, format_in)?;
            self.cont.push(Cont {
                device: Some((dkind, id, name)),
                stream: Some(stream),
                gate: Some(gate),
                ..c
            });
        }
        if self.req.keys_without_camera
            && self.camera_keys.is_empty()
            && let Some(mut k) = self.req.camera_key.clone()
        {
            k.t_rec_ns = 0;
            self.camera_keys.push(k.clone());
            self.sh
                .rec
                .journal(&JournalEvent::CameraKeys { keys: vec![k] });
        }
        if want_sys {
            let file = format!("tracks/system_audio.{}", self.ext);
            let (rate, ch) = firsts.sys.unwrap_or((48_000, 2));
            let writer =
                writers.audio(&self.sh.dir.join(&file), &audio_spec(rate, ch, &self.req))?;
            let t = self.track(
                "system_audio",
                TrackKind::SystemAudio,
                &file,
                None,
                Some((rate, ch)),
            );
            self.project.recording.tracks.push(t);
            let c = self.spawn_track(
                "system_audio",
                TrackKind::SystemAudio,
                writer,
                Format::Audio(rate, ch),
            )?;
            self.cont.push(c);
        }
        if device {
            let file = format!("tracks/device_audio.{}", self.ext);
            let (rate, ch) = firsts.dev.unwrap_or((48_000, 2));
            let writer =
                writers.audio(&self.sh.dir.join(&file), &audio_spec(rate, ch, &self.req))?;
            let t = self.track(
                "device_audio",
                TrackKind::DeviceAudio,
                &file,
                None,
                Some((rate, ch)),
            );
            self.project.recording.tracks.push(t);
            let c = self.spawn_track(
                "device_audio",
                TrackKind::DeviceAudio,
                writer,
                Format::Audio(rate, ch),
            )?;
            self.cont.push(c);
        }
        for t in &self.project.recording.tracks {
            if t.kind.is_audio() {
                self.project.audio_mix.insert(
                    t.id.clone(),
                    AudioMixEntry {
                        gain_db: 0.0,
                        muted: false,
                        effect: None,
                        extra: Extra::new(),
                    },
                );
            }
        }

        let start_host = platform.host_now().0;
        self.router(RouterCmd::StartAt { start_host });
        self.sh.start_host.store(start_host, Ordering::Release);
        if let Some(d) = self.req.duration_ns {
            self.sh
                .stop_host
                .store(start_host.saturating_add(d.max(1)), Ordering::Release);
        }
        self.project.recording.start_host_ns = start_host;
        self.journal(JournalEvent::Start {
            start_host_ns: start_host,
            clock: platform.clock_kind(),
            fps_requested: self.req.fps,
            resolution: resolution_text(self.req.resolution),
            system_audio: self.req.system_audio,
        });
        hold(HoldPoint::AfterStart);
        self.router(RouterCmd::Begin { start_host });
        self.save();
        let (htx, hrx) = mpsc::channel();
        let h = health::spawn(self.sh.clone(), hrx)
            .map_err(|e| Error::State(format!("spawn the health thread: {e}")))?;
        self.health = Some((htx, h));
        let own_clicks =
            self.req.click_highlight && !self.apart && !platform.capabilities().show_clicks;
        if own_clicks || self.apart || self.req.log_pointer {
            self.pointer = super::pointer::PointerLog::spawn(self.sh.clone(), self.apart);
            if let Some(log) = &self.pointer {
                if let Some(s) = self.project.recording.screen.segments.last() {
                    log.follow(&s.source);
                }
                if own_clicks {
                    self.project
                        .recording
                        .screen
                        .extra
                        .insert("own_clicks".into(), serde_json::Value::Bool(true));
                }
                for seg in &mut self.project.recording.screen.segments {
                    if let Some(r) = screen_rect(&*self.sh.platform, &seg.source) {
                        seg.extra
                            .insert(sc_core::pointer::SECTION_KEY.into(), serde_json::json!(r));
                    }
                }
                self.save();
            }
        }
        if self.req.log_shortcuts {
            self.shortcuts = super::pointer::log_shortcuts(self.sh.clone());
        }
        self.sh.set_state(SessionState::Recording);
        Ok(())
    }

    fn track(
        &self,
        id: &str,
        kind: TrackKind,
        file: &str,
        video: Option<sc_core::project::VideoInfo>,
        audio: Option<(u32, u16)>,
    ) -> Track {
        let (container, codec) = sc_core::project::container_codec(self.ext, video.is_some());
        Track {
            id: id.to_string(),
            kind,
            segment_id: None,
            file: file.to_string(),
            container,
            codec,
            first_sample_offset_ns: 0,
            duration_ns: None,
            video,
            audio: audio.map(|(sample_rate, channels)| AudioInfo {
                sample_rate,
                channels,
                extra: Extra::new(),
            }),
            device: None,
            health: empty_health(),
            fragment_interval_s: self.req.tuning.fragment_interval_s,
            take: None,
            extra: Extra::new(),
        }
    }

    fn spawn_track(
        &self,
        id: &str,
        kind: TrackKind,
        writer: Box<dyn sc_platform::TrackWriter>,
        format: Format,
    ) -> Result<Cont> {
        let feed = match kind {
            TrackKind::Camera => &self.sink.camera,
            TrackKind::Mic => &self.sink.mic,
            TrackKind::DeviceAudio => &self.sink.dev,
            _ => &self.sink.sys,
        };
        let video = kind == TrackKind::Camera;
        let stats = self.sh.registry.add(id, video);
        let cap = if video {
            self.req.tuning.camera_queue
        } else {
            self.req.tuning.audio_queue
        };
        let (tx, rx) = mpsc::sync_channel(cap.max(1));
        let join = tracks::spawn(
            TrackCtx {
                sh: self.sh.clone(),
                track_id: id.to_string(),
                kind,
                writer,
                format,
                stats: stats.clone(),
            },
            rx,
        )
        .map_err(|e| Error::State(format!("spawn the {id} writer thread: {e}")))?;
        let _ = feed.set(Feed {
            tx: tx.clone(),
            stats,
        });
        Ok(Cont {
            kind,
            device: None,
            gate: None,
            stream: None,
            tx,
            join,
        })
    }

    fn run(mut self) {
        loop {
            let mut wait = self
                .switch
                .as_ref()
                .map_or(Duration::from_millis(250), |s| {
                    s.deadline.saturating_duration_since(Instant::now())
                });
            if let Some(at) = self.resized_at {
                wait = wait.min(at.saturating_duration_since(Instant::now()));
            }
            match self.rx.recv_timeout(wait) {
                Ok(m) => {
                    if self.handle(m) {
                        return;
                    }
                    self.check_resize();
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.flush_keys();
                    self.check_deadline();
                    self.check_resize();
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = self.finalize(StopReason::Quit);
                    return;
                }
            }
        }
    }

    fn live(&self) -> bool {
        self.finished.is_none()
    }

    fn handle(&mut self, m: Ctl) -> bool {
        match m {
            Ctl::Switch(spec, via) => {
                if self.live() {
                    self.request_switch(spec, via);
                }
            }
            Ctl::SetExclusions(list, reply) => {
                self.req.exclude = list;
                let _ = reply.send(self.update_exclusions());
            }
            Ctl::Stop(reason, reply) => {
                let _ = reply.send(self.finalize(reason));
                return true;
            }
            Ctl::Discard(reply) => {
                if self.live() {
                    let _ = self.finalize(StopReason::Quit);
                }
                let r = std::fs::remove_dir_all(&self.sh.dir)
                    .map_err(|e| Error::State(format!("remove {}: {e}", self.sh.dir.display())));
                let _ = reply.send(r);
                return true;
            }
            Ctl::Event(e) => {
                if self.live() {
                    self.on_event(e);
                }
            }
            Ctl::Cut(o) => {
                if self.live() {
                    self.on_cut(o);
                }
            }
            Ctl::Device(kind, id, reply) => {
                if let Err(e) = self.open_device(kind, id, &reply) {
                    let _ = reply.send(Err(e));
                }
            }
            Ctl::DeviceReady(next, reply) => {
                if self.live() {
                    let _ = reply.send(Ok(self.use_device(next)));
                }
            }
            Ctl::OpenFailed { tag, error } => {
                if !self.live() {
                    return false;
                }
                if self.switch.as_ref().is_some_and(|s| s.tag == tag) {
                    if let Some(sw) = self.switch.as_mut()
                        && let Some(s) = sw.stream.take()
                    {
                        let _ = s.stop();
                    }
                    self.start_failed(error);
                } else if self.active.is_none() {
                    let _ = self.finalize(StopReason::Error);
                }
            }
            Ctl::Pause(reply) => {
                let r = if !self.live() {
                    Err(Error::State("the recording has ended".into()))
                } else if let Some((at, None)) = self.pauses.last() {
                    Ok(*at)
                } else {
                    let now = self.sh.now();
                    self.sh
                        .paused
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    self.journal(JournalEvent::Pause { host_ns: now });
                    self.pauses.push((now, None));
                    self.sh.obs.on_notice(&Notice::Paused { paused: true });
                    Ok(now)
                };
                let _ = reply.send(r);
            }
            Ctl::Resume(reply) => {
                let live = self.live();
                let now = self.sh.now();
                let r = match self.pauses.last_mut() {
                    Some(p) if p.1.is_none() && live => {
                        p.1 = Some(now);
                        self.journal(JournalEvent::Resume { host_ns: now });
                        self.sh
                            .resumes
                            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                        self.sh
                            .paused
                            .store(false, std::sync::atomic::Ordering::SeqCst);
                        self.sink.resume_held(now);
                        self.sh.obs.on_notice(&Notice::Paused { paused: false });
                        Ok(now)
                    }
                    Some((_, Some(end))) => Ok(*end),
                    _ => Ok(now),
                };
                let _ = reply.send(r);
            }
            Ctl::CameraKey(k, sent) => {
                if self.live() {
                    self.on_camera_key(k, sent);
                }
            }
            Ctl::Mark {
                label,
                source,
                sent,
                reply,
            } => {
                let r = if self.live() {
                    Ok(self.on_mark(label, source, sent))
                } else {
                    Err(Error::State("the recording has ended".into()))
                };
                let _ = reply.send(r);
            }
            Ctl::DiskStop(free) => {
                if self.live() {
                    self.log(
                        Level::Error,
                        &format!("stopping: {free} bytes of disk left"),
                    );
                    let _ = self.finalize(StopReason::Disk);
                }
            }
        }
        false
    }

    /// Places a marker at the recording time it was sent at, or at the start of the pause it
    /// was sent in, and journals it.
    fn on_mark(&mut self, label: Option<String>, source: Option<String>, sent_host: i64) -> Marker {
        let at = match self.pauses.last() {
            Some((a, None)) => (*a).min(sent_host),
            _ => sent_host,
        };
        let m = Marker {
            id: format!("m{}", self.markers.len() + 1),
            t_rec_ns: (at - self.sh.start_host()).max(0),
            label: label.filter(|l| !l.trim().is_empty()),
            source_device_id: source,
            extra: Extra::new(),
        };
        self.journal(JournalEvent::Mark {
            host_ns: sent_host,
            id: m.id.clone(),
            t_rec_ns: m.t_rec_ns,
            label: m.label.clone(),
            source: m.source_device_id.clone(),
        });
        self.markers.push(m.clone());
        m
    }

    fn on_camera_key(&mut self, mut k: CameraKey, sent_host: i64) {
        if self.camera_keys.is_empty() {
            return;
        }
        let last = self.camera_keys.last().map_or(0, |l| l.t_rec_ns);
        k.t_rec_ns = (sent_host - self.sh.start_host()).max(last);
        k.easing = key_easing(k.easing, k.t_rec_ns - last);
        self.camera_keys.push(k.clone());
        self.pending_keys.push(k);
        if self
            .pending_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            >= KEY_FLUSH
        {
            self.flush_keys();
        }
    }

    fn flush_keys(&mut self) {
        self.pending_since = None;
        if self.pending_keys.is_empty() {
            return;
        }
        let keys = std::mem::take(&mut self.pending_keys);
        self.sh.rec.journal(&JournalEvent::CameraKeys { keys });
    }

    fn update_exclusions(&self) -> Result<()> {
        let mut r = Ok(());
        let streams = self
            .screen
            .iter()
            .map(|l| &l.stream)
            .chain(self.switch.iter().filter_map(|s| s.stream.as_ref()));
        for s in streams {
            if let Err(e) = s.update_exclusions(&self.req.exclude) {
                self.log(Level::Warn, &format!("update exclusions: {e}"));
                r = Err(Error::Platform(e));
            }
        }
        r
    }

    fn app_for(&self, spec: &SourceSpec) -> Option<AppRef> {
        let lookup = |w: WindowId| self.platform().screen().window_app(w).ok().flatten();
        match spec {
            SourceSpec::Application { app, .. } => Some(app.clone()),
            SourceSpec::Window { window } => lookup(*window),
            SourceSpec::Picked(p) => match &p.descriptor {
                SourceDescriptor::Application {
                    app_pid: Some(pid),
                    app_bundle_id,
                    ..
                } => Some(AppRef {
                    pid: *pid,
                    bundle_id: app_bundle_id.clone(),
                }),
                SourceDescriptor::Window { window_id, .. } => lookup(WindowId(*window_id)),
                _ => None,
            },
            _ => None,
        }
    }

    fn follow_app(&self) {
        if self.req.system_audio != SystemAudioMode::App {
            return;
        }
        let Some(sys) = &self.sys_stream else { return };
        let app = self.cur.as_ref().and_then(|c| self.app_for(&c.spec));
        if let Err(e) = sys.follow_app(app.as_ref()) {
            self.log(Level::Warn, &format!("system audio follow_app: {e}"));
        }
    }

    fn apply_closed(&mut self, c: &Closed) {
        if let Some(s) = self
            .project
            .recording
            .screen
            .segments
            .iter_mut()
            .find(|s| s.id == c.seg)
        {
            s.end_rec_ns = Some(c.end_rec_ns);
            s.end_reason = Some(c.reason);
        }
    }

    fn on_cut(&mut self, o: Opened) {
        let settling = self.switch.as_ref().is_some_and(|s| s.tag == o.tag);
        let old_running = o
            .old_tag
            .is_some_and(|t| self.screen.as_ref().is_some_and(|l| l.tag == t));
        if settling
            && old_running
            && let Some(rx) = &o.old_passed
        {
            let frame_ns = 1_000_000_000 / i64::from(self.req.fps.max(1));
            let drain = self
                .platform()
                .host_duration(2 * frame_ns + OLD_DRAIN_SLACK_NS);
            let _ = rx.recv_timeout(drain);
        }
        let mut restored_from = None;
        if settling && let Some(mut sw) = self.switch.take() {
            if let Some(old) = self.screen.take() {
                self.stop_screen(old.stream, "old");
            }
            if let Some(stream) = sw.stream.take() {
                self.screen = Some(Live { tag: o.tag, stream });
            }
            if sw.stage == Stage::Restore {
                restored_from = Some(sw.error.clone());
            }
            if !self.apart && self.sh.platform.screen().pointer_apart(&sw.spec, false) {
                self.apart = true;
                keep_apart(&mut self.project, &self.req);
                match &self.pointer {
                    Some(log) => log.note_looks(),
                    None => {
                        self.pointer = super::pointer::PointerLog::spawn(self.sh.clone(), true);
                    }
                }
            }
            self.cur = Some(Cur {
                spec: sw.spec,
                via: sw.via,
            });
        }
        if let Some(old_tag) = o.old_tag
            && let Some(Some(closed)) = self.router_rpc(|reply| RouterCmd::OldStopped {
                tag: old_tag,
                reply,
            })
        {
            self.apply_closed(&closed);
        }
        self.active = Some((o.tag, o.segment.id.clone()));
        self.add_section(o.segment, &o.file);
        self.save();
        self.follow_app();
        if settling {
            self.settle_with(restored_from.map(|error| Notice::SwitchFailed {
                error,
                restored: true,
            }));
        }
        if let Some((_, reason)) = self.lost_early.take_if(|(tag, _)| *tag == o.tag) {
            self.lose_active(&reason);
        }
    }

    fn add_section(&mut self, mut seg: ScreenSegment, file: &str) {
        let first = self.project.recording.screen.segments.is_empty();
        if first && self.project.output.canvas.aspect == Aspect::Original {
            self.project.output.canvas.ratio = Ratio::of(SizePx {
                w: seg.content_px.w,
                h: seg.content_px.h,
            });
        }
        let mut t = self.track(
            &seg.track_id,
            TrackKind::Screen,
            file,
            Some(video_info(seg.frame_px, self.req.fps)),
            None,
        );
        t.segment_id = Some(seg.id.clone());
        t.first_sample_offset_ns = seg.start_rec_ns;
        self.project.recording.tracks.push(t);
        self.active_px = Some(seg.frame_px);
        if let Some(log) = &self.pointer {
            log.follow(&seg.source);
        }
        if self.pointer.is_some()
            && let Some(r) = screen_rect(&*self.sh.platform, &seg.source)
        {
            seg.extra
                .insert(sc_core::pointer::SECTION_KEY.into(), serde_json::json!(r));
        }
        self.project.recording.screen.segments.push(seg);
    }

    /// Back to recording, then `notice`, then any queued switch: an observer that hears how a
    /// switch ended already sees the session recording again.
    fn settle_with(&mut self, notice: Option<Notice>) {
        self.sh.set_state(SessionState::Recording);
        if let Some(n) = notice {
            self.sh.notice(n);
        }
        if let Some((spec, via)) = self.queued.take() {
            self.request_switch(spec, via);
        }
    }

    /// Starts the current source again as a new section once a resize has settled.
    fn check_resize(&mut self) {
        let due = self.resized_at.is_some_and(|at| Instant::now() >= at);
        if !due || self.switch.is_some() || !self.live() {
            return;
        }
        self.resized_at = None;
        if let Some(c) = self.cur.as_ref() {
            let (spec, via) = (c.spec.clone(), c.via);
            self.log(Level::Info, "source resized: starting a new section");
            self.request_switch_as(spec, via, true);
        }
    }

    fn request_switch(&mut self, spec: SourceSpec, via: Via) {
        self.request_switch_as(spec, via, false);
    }

    fn request_switch_as(&mut self, spec: SourceSpec, via: Via, resize: bool) {
        if self.switch.is_some() {
            if !resize {
                self.queued = Some((spec, via));
            }
            return;
        }
        if !resize {
            self.resized_at = None;
        }
        let host = self.sh.now();
        let (desc, size) = match super::sources::describe(self.platform(), &spec, &self.cfg()) {
            Ok(x) => x,
            Err(e) => {
                let error = format!("describe the new source: {e}");
                self.journal(JournalEvent::SwitchFailed {
                    host_ns: host,
                    error: error.clone(),
                    next: SwitchNext::KeepOld,
                });
                self.sh.notice(Notice::SwitchFailed {
                    error,
                    restored: self.screen.is_some(),
                });
                return;
            }
        };
        self.journal(JournalEvent::SwitchBegin {
            host_ns: host,
            to: desc.clone(),
            via,
        });
        hold(HoldPoint::AfterSwitchBegin);
        if !resize {
            self.sh.set_state(SessionState::Switching);
        }
        let mut sw = Switch {
            spec,
            via,
            desc,
            size,
            tag: StreamTag(0),
            deadline: Instant::now(),
            stage: Stage::First,
            stream: None,
            error: String::new(),
            resize,
        };
        if let Err(e) = self.prepare(&mut sw) {
            let error = e.to_string();
            self.journal(JournalEvent::SwitchFailed {
                host_ns: self.sh.now(),
                error: error.clone(),
                next: SwitchNext::KeepOld,
            });
            let restored = self.screen.is_some();
            self.settle_with(Some(Notice::SwitchFailed { error, restored }));
            return;
        }
        self.switch = Some(sw);
        self.try_start();
    }

    fn prepare(&mut self, sw: &mut Switch) -> Result<()> {
        let (seg, track_id, file) = self.seg_names();
        self.journal(JournalEvent::SegmentPrepare {
            seg: seg.clone(),
            file: file.clone(),
            host_ns: self.sh.now(),
        });
        hold(HoldPoint::AfterSegmentPrepare);
        let spec = VideoWriterSpec {
            size: sw.size,
            fps: self.req.fps.max(1),
            codec: VideoCodec::Hevc,
            keyframe_interval_s: KEYFRAME_INTERVAL_S,
            fragment_interval_s: self.req.tuning.fragment_interval_s,
            bits_per_pixel: VideoWriterSpec::BITS_PER_PIXEL,
        };
        let writer = self
            .platform()
            .writers()
            .video(&self.sh.dir.join(&file), &spec)?;
        self.log(Level::Info, &format!("{seg}: writer created ({file})"));
        sw.tag = self.tag();
        self.router(RouterCmd::Prepare(Box::new(Prepared {
            tag: sw.tag,
            seg,
            track_id,
            file,
            writer: Some(writer),
            size: sw.size,
            via: sw.via,
            reason: if sw.resize {
                StartReason::SourceResized
            } else {
                StartReason::UserSwitch
            },
            source: sw.desc.clone(),
            closes_old_with: if sw.resize {
                EndReason::SourceResized
            } else {
                EndReason::UserSwitch
            },
        })));
        Ok(())
    }

    fn try_start(&mut self) {
        let cfg = self.cfg();
        let sink = self.sink();
        let timeout = self
            .platform()
            .host_duration(i64::from(self.req.tuning.switch_first_frame_timeout_ms) * 1_000_000);
        let Some(sw) = self.switch.as_mut() else {
            return;
        };
        match super::sources::start(&*self.sh.platform, sw.tag, &sw.spec, &cfg, sink) {
            Ok(s) => {
                sw.stream = Some(s);
                sw.deadline = Instant::now() + timeout;
            }
            Err(e) => self.start_failed(e.to_string()),
        }
    }

    fn cancel_pending(&self, tag: StreamTag) -> bool {
        self.router_rpc(|reply| RouterCmd::Cancel { tag, reply })
            .unwrap_or(true)
    }

    fn start_failed(&mut self, error: String) {
        let Some(mut sw) = self.switch.take() else {
            return;
        };
        sw.error = error.clone();
        let camera = matches!(
            sw.spec,
            SourceSpec::Camera { .. } | SourceSpec::Device { .. }
        );
        match sw.stage {
            Stage::First if self.screen.is_some() && !camera => {
                self.journal(JournalEvent::SwitchFailed {
                    host_ns: self.sh.now(),
                    error,
                    next: SwitchNext::RetryStopThenStart,
                });
                if let Some(old) = self.screen.take() {
                    self.stop_screen(old.stream, "old");
                }
                sw.stage = Stage::Retry;
                self.switch = Some(sw);
                self.try_start();
            }
            Stage::First | Stage::Retry => self.restore(sw, error),
            Stage::Restore => self.lose(sw, error),
        }
    }

    fn check_deadline(&mut self) {
        let due = self
            .switch
            .as_ref()
            .is_some_and(|s| s.stream.is_some() && Instant::now() >= s.deadline);
        if !due {
            return;
        }
        let Some(mut sw) = self.switch.take() else {
            return;
        };
        if !self.cancel_pending(sw.tag) {
            sw.deadline = Instant::now() + Duration::from_secs(3600);
            self.switch = Some(sw);
            return;
        }
        let error = format!(
            "no frame from the new source within {} ms",
            self.req.tuning.switch_first_frame_timeout_ms
        );
        self.abandon(sw, error);
    }

    fn abandon(&mut self, mut sw: Switch, error: String) {
        if let Some(s) = sw.stream.take() {
            self.stop_screen(s, "new");
        }
        match sw.stage {
            Stage::First if self.screen.is_some() => {
                self.journal(JournalEvent::SwitchFailed {
                    host_ns: self.sh.now(),
                    error: error.clone(),
                    next: SwitchNext::KeepOld,
                });
                self.settle_with(Some(Notice::SwitchFailed {
                    error,
                    restored: true,
                }));
            }
            Stage::First | Stage::Retry => self.restore(sw, error),
            Stage::Restore => self.lose(sw, error),
        }
    }

    fn restore(&mut self, mut sw: Switch, error: String) {
        self.journal(JournalEvent::SwitchFailed {
            host_ns: self.sh.now(),
            error: error.clone(),
            next: SwitchNext::RestoreOld,
        });
        self.cancel_pending(sw.tag);
        if let Some(s) = sw.stream.take() {
            self.stop_screen(s, "new");
        }
        let Some(cur) = self.cur.clone() else {
            return self.lose(sw, error);
        };
        let (desc, size) = match super::sources::describe(self.platform(), &cur.spec, &self.cfg()) {
            Ok(x) => x,
            Err(e) => return self.lose(sw, format!("{error}; describe the old source: {e}")),
        };
        let mut nsw = Switch {
            spec: cur.spec,
            via: cur.via,
            desc,
            size,
            tag: StreamTag(0),
            deadline: Instant::now(),
            stage: Stage::Restore,
            stream: None,
            error,
            resize: false,
        };
        if let Err(e) = self.prepare(&mut nsw) {
            let error = format!("{}; {e}", nsw.error);
            return self.lose(nsw, error);
        }
        self.switch = Some(nsw);
        self.try_start();
    }

    fn lose(&mut self, mut sw: Switch, error: String) {
        self.journal(JournalEvent::SwitchFailed {
            host_ns: self.sh.now(),
            error: error.clone(),
            next: SwitchNext::SourceLost,
        });
        self.cancel_pending(sw.tag);
        if let Some(s) = sw.stream.take() {
            self.stop_screen(s, "new");
        }
        if let Some(old) = self.screen.take() {
            self.stop_screen(old.stream, "old");
        }
        self.lose_active(&error);
        self.settle_with(Some(Notice::SwitchFailed {
            error,
            restored: false,
        }));
    }

    fn lose_active(&mut self, reason: &str) {
        self.cur = None;
        let Some((tag, seg)) = self.active.take() else {
            return;
        };
        let at_host = self.sh.now();
        self.journal(JournalEvent::SourceLost {
            host_ns: at_host,
            seg: seg.clone(),
            reason: reason.to_string(),
        });
        if let Some(Some(closed)) = self.router_rpc(|reply| RouterCmd::Lose {
            tag,
            at_host,
            reply,
        }) {
            self.apply_closed(&closed);
        }
        self.save();
        self.sh.notice(Notice::SourceLost { segment: seg });
    }

    fn on_event(&mut self, e: SourceEvent) {
        match e {
            SourceEvent::SourceLost { stream, ref reason } => {
                let reason = reason.clone();
                self.stream_lost(stream, reason, e)
            }
            SourceEvent::StreamStopped {
                stream,
                error: Some(ref reason),
            } => {
                let reason = reason.clone();
                self.stream_lost(stream, reason, e)
            }
            SourceEvent::StreamStopped { .. } => {}
            SourceEvent::SourceResized {
                stream,
                content_rect_pt,
                content_scale,
            } => {
                if let Some((tag, seg)) = &self.active
                    && *tag == stream
                {
                    self.journal(JournalEvent::SourceResized {
                        host_ns: self.sh.now(),
                        seg: seg.clone(),
                        content_rect_pt,
                        content_scale,
                    });
                    let resizable = self.cur.as_ref().is_some_and(|c| {
                        !matches!(
                            c.spec,
                            SourceSpec::Camera { .. } | SourceSpec::Device { .. }
                        )
                    });
                    if resizable
                        && let (Some(r), Some(k), Some(px)) =
                            (content_rect_pt, content_scale, self.active_px)
                        && changed(px, r.w * k, r.h * k)
                    {
                        self.resized_at = Some(Instant::now() + RESIZE_SETTLE);
                    }
                }
            }
            SourceEvent::DeviceLost { kind, device_id } => self.device_lost(kind, &device_id),
            SourceEvent::DevicesChanged { kind } => {
                self.log(Level::Info, &format!("devices changed: {kind:?}"));
            }
            SourceEvent::SystemAudioLost { error } => {
                self.log(Level::Warn, &format!("system audio lost: {error}"));
                self.sh.notice(Notice::SystemAudioLost { error });
            }
            SourceEvent::OwnWindowsChanged => {
                let _ = self.update_exclusions();
            }
            SourceEvent::SystemWillSleep => {
                let _ = self.finalize(StopReason::Sleep);
            }
            SourceEvent::SystemDidWake => self.log(Level::Info, "system did wake"),
        }
    }

    fn stream_lost(&mut self, stream: StreamTag, reason: String, ev: SourceEvent) {
        if self.switch.as_ref().is_some_and(|s| s.tag == stream) {
            if !self.cancel_pending(stream) {
                self.sh.send(Ctl::Event(ev));
                return;
            }
            if let Some(sw) = self.switch.take() {
                self.abandon(sw, format!("new source lost: {reason}"));
            }
            return;
        }
        if self.screen.as_ref().is_some_and(|l| l.tag == stream) {
            if let Some(l) = self.screen.take() {
                self.stop_screen(l.stream, "lost");
            }
            if self.active.as_ref().is_some_and(|(t, _)| *t == stream) {
                self.lose_active(&reason);
            } else {
                self.lost_early = Some((stream, reason));
            }
        }
    }

    fn device_lost(&mut self, kind: DeviceKind, device_id: &str) {
        let main_camera = kind == DeviceKind::Camera
            && self.cur.as_ref().is_some_and(
                |c| matches!(&c.spec, SourceSpec::Camera { device } | SourceSpec::Device { device } if device == device_id),
            );
        if main_camera && let Some(tag) = self.screen.as_ref().map(|l| l.tag) {
            let reason = "the camera was disconnected".to_string();
            let ev = SourceEvent::SourceLost {
                stream: tag,
                reason: reason.clone(),
            };
            self.stream_lost(tag, reason, ev);
        }
        let Some(i) = self.cont.iter().position(|c| {
            c.device
                .as_ref()
                .is_some_and(|(k, id, _)| *k == kind && id == device_id)
        }) else {
            return;
        };
        let c = &mut self.cont[i];
        let Some(stream) = c.stream.take() else {
            return;
        };
        let (_, id, name) = c
            .device
            .clone()
            .unwrap_or((kind, device_id.into(), device_id.into()));
        self.journal(JournalEvent::Device {
            host_ns: self.sh.now(),
            track_id: Some(device_track(kind).into()),
            kind: device_kind_j(kind),
            change: DeviceChange::Lost,
            name: name.clone(),
            unique_id: id,
        });
        let _ = stream.stop();
        self.sh.notice(Notice::DeviceLost { kind, name });
    }

    /// Opens `id` beside the device that records now, on a thread of its own: a camera can take
    /// seconds to send its first picture.
    fn open_device(
        &mut self,
        kind: DeviceKind,
        id: String,
        reply: &Sender<Result<String>>,
    ) -> Result<()> {
        if !self.live() {
            return Err(Error::State("the recording has ended".into()));
        }
        let what = match kind {
            DeviceKind::Camera => "camera",
            DeviceKind::Mic => "microphone",
        };
        let now = self
            .cont
            .iter()
            .filter(|c| c.gate.is_some())
            .find_map(|c| {
                c.device
                    .as_ref()
                    .filter(|d| d.0 == kind)
                    .map(|d| (d, &c.stream))
            })
            .ok_or_else(|| Error::State(format!("this recording has no {what} to change")))?;
        if now.1.is_some() && now.0.1 == id {
            let _ = reply.send(Ok(now.0.2.clone()));
            return Ok(());
        }
        let gate = Gate::new(self.sink.clone(), false);
        let (sh, reply) = (self.sh.clone(), reply.clone());
        let timeout = sh
            .platform
            .host_duration(i64::from(self.req.tuning.start_timeout_ms) * 1_000_000);
        std::thread::Builder::new()
            .name(format!("sc-record-next-{what}"))
            .spawn(move || {
                let r = start_device(&*sh.platform, kind, &id, &gate).and_then(|(name, stream)| {
                    let stream = Unused(Some(stream));
                    if gate.wait_first(timeout) {
                        return Ok((name, stream));
                    }
                    Err(Error::Platform(sc_platform::Error::Timeout(format!(
                        "{name} sent nothing"
                    ))))
                });
                match r {
                    Ok((name, stream)) => sh.send(Ctl::DeviceReady(
                        NextDevice {
                            kind,
                            id,
                            name,
                            stream,
                            gate,
                        },
                        reply,
                    )),
                    Err(e) => {
                        sh.rec.log(Level::Warn, &format!("change the {what}: {e}"));
                        let _ = reply.send(Err(e));
                    }
                }
            })
            .map_err(|e| Error::State(format!("open the {what}: {e}")))?;
        Ok(())
    }

    fn use_device(&mut self, mut next: NextDevice) -> String {
        let name = next.name.clone();
        let Some(c) = self
            .cont
            .iter_mut()
            .find(|c| c.device.as_ref().is_some_and(|d| d.0 == next.kind))
        else {
            return name;
        };
        if let Some(g) = c.gate.replace(next.gate.clone()) {
            g.set(false);
        }
        let _ = c.tx.send(TrackIn::Switched);
        next.gate.set(true);
        let old = std::mem::replace(&mut c.stream, next.stream.0.take());
        c.device = Some((next.kind, next.id.clone(), name.clone()));
        if let Some(s) = old
            && let Err(e) = s.stop()
        {
            self.log(Level::Warn, &format!("stop the old device: {e}"));
        }
        self.journal(JournalEvent::Device {
            host_ns: self.sh.now(),
            track_id: Some(device_track(next.kind).into()),
            kind: device_kind_j(next.kind),
            change: DeviceChange::Connected,
            name: name.clone(),
            unique_id: next.id,
        });
        name
    }

    fn finish_cont(&mut self, c: Cont, end_host: Option<i64>) {
        let _ = c.tx.send(TrackIn::Finish { end_host });
        match c.join.join() {
            Ok(r) => self.results.push(r),
            Err(_) => self.log(
                Level::Error,
                &format!("{:?} writer thread panicked", c.kind),
            ),
        }
    }

    /// Stops every source and writer; returns the router's closing report.
    fn shutdown(&mut self, stop_host: i64) -> Option<RouterDone> {
        if let Some(mut sw) = self.switch.take()
            && let Some(s) = sw.stream.take()
        {
            self.stop_screen(s, "new");
        }
        if let Some(l) = self.screen.take() {
            self.stop_screen(l.stream, "current");
        }
        if let Some(s) = self.sys_stream.take()
            && let Err(e) = s.stop()
        {
            self.log(Level::Warn, &format!("stop system audio: {e}"));
        }
        let lost: Vec<bool> = self
            .cont
            .iter()
            .map(|c| c.device.is_some() && c.stream.is_none())
            .collect();
        for c in &mut self.cont {
            if let Some(s) = c.stream.take()
                && let Err(e) = s.stop()
            {
                self.sh
                    .rec
                    .log(Level::Warn, &format!("stop {:?}: {e}", c.kind));
            }
        }
        if let Some(w) = self.watch.take() {
            let _ = w.stop();
        }
        let mut done = self.router_rpc(|reply| RouterCmd::Stop { stop_host, reply });
        for (seg, file) in done.iter_mut().flat_map(|d| std::mem::take(&mut d.opened)) {
            let known = &self.project.recording.screen.segments;
            if known.iter().all(|s| s.id != seg.id) {
                self.log(
                    Level::Info,
                    &format!("{}: opened as the recording stopped", seg.id),
                );
                self.add_section(seg, &file);
            }
        }
        if let Some(j) = self.router.take() {
            let _ = j.join();
        }
        for (c, lost) in std::mem::take(&mut self.cont).into_iter().zip(lost) {
            self.finish_cont(c, (!lost).then_some(stop_host));
        }
        if let Some(p) = self.pointer.take() {
            p.stop();
        }
        self.shortcuts = None;
        if let Some((tx, j)) = self.health.take() {
            drop(tx);
            let _ = j.join();
        }
        done
    }

    fn finalize(&mut self, reason: StopReason) -> Result<StopSummary> {
        if let Some(f) = &self.finished {
            return f.clone().map_err(Error::State);
        }
        self.sh.set_state(SessionState::Stopping);
        let now = self.sh.now();
        let stop_host = self
            .sh
            .stop_host
            .fetch_min(now, std::sync::atomic::Ordering::AcqRel)
            .min(now);
        // Observers treat Finalized/Failed as the last word, so the reason goes out first.
        match reason {
            StopReason::Sleep => self.sh.notice(Notice::StoppedForSleep),
            StopReason::Disk => self.sh.notice(Notice::StoppedForDisk),
            _ => {}
        }
        let start = self.sh.start_host();
        let done = self.shutdown(stop_host);
        if let Some(d) = &done {
            for c in &d.closed {
                self.apply_closed(c);
            }
            for (id, r) in &d.finished {
                if let Err(e) = r {
                    self.log(Level::Error, &format!("{id}: {e}"));
                }
            }
            if d.recreated > 0 {
                self.log(
                    Level::Info,
                    &format!(
                        "{} segment writer(s) recreated at the first frame's size",
                        d.recreated
                    ),
                );
            }
        }
        // A frame stamped just after `now()` can reach the router before the stop time is
        // published; the last segment then ends a fraction of a frame later. Move the stop
        // to that end so the segments still tile [0, duration).
        let stop_host = done
            .as_ref()
            .and_then(|d| d.closed.iter().map(|c| c.end_rec_ns).max())
            .map_or(stop_host, |end| stop_host.max(start + end));
        self.journal(JournalEvent::Stop {
            stop_host_ns: stop_host,
            reason,
        });
        let duration = (stop_host - start).max(0);
        self.fill_tracks(start, duration);
        let health = health::snapshot(&self.sh, stop_host, &|_, frames| {
            if duration > 0 {
                frames as f64 * 1e9 / duration as f64
            } else {
                0.0
            }
        });
        self.flush_keys();
        let keys = std::mem::take(&mut self.camera_keys);
        let p = &mut self.project;
        if !keys.is_empty() {
            super::set_camera_layout(p, keys);
        }
        p.state = ProjectState::Finalized;
        p.recording.stop_host_ns = Some(stop_host);
        let pauses: Vec<(i64, i64)> = self
            .pauses
            .iter()
            .map(|(a, b)| (*a, b.unwrap_or(stop_host).min(stop_host)))
            .filter(|(a, b)| b > a)
            .collect();
        p.recording.pauses = pauses
            .iter()
            .map(|(a, b)| PauseRecord {
                start_host_ns: *a,
                end_host_ns: *b,
                extra: Extra::new(),
            })
            .collect();
        let pauses_rec: Vec<(i64, i64)> =
            pauses.iter().map(|(a, b)| (a - start, b - start)).collect();
        p.edl = sc_core::edit::edl_between_pauses(duration, &pauses_rec);
        p.recording.markers = std::mem::take(&mut self.markers);
        for m in &mut p.recording.markers {
            m.t_rec_ns = m.t_rec_ns.min(duration);
        }
        p.recording.markers.sort_by_key(|m| m.t_rec_ns);
        let saved = self.project.save(&self.sh.dir);
        self.lock.take();
        let result = match saved {
            Ok(()) => {
                let s = StopSummary {
                    project_dir: self.sh.dir.clone(),
                    duration_ns: duration,
                    segments: self.project.recording.screen.segments.len(),
                    health,
                };
                self.log(
                    Level::Info,
                    &format!(
                        "finalized: {} ns, {} segment(s), reason {reason:?}",
                        duration, s.segments
                    ),
                );
                self.sh.set_state(SessionState::Finalized {
                    project_dir: self.sh.dir.clone(),
                });
                Ok(s)
            }
            Err(e) => {
                let error = format!("write the final project.json: {e}");
                self.log(Level::Error, &error);
                self.sh.set_state(SessionState::Failed {
                    error: error.clone(),
                });
                Err(error)
            }
        };
        self.finished = Some(result.clone());
        result.map_err(Error::State)
    }

    fn fill_tracks(&mut self, start: i64, duration: i64) {
        let segs: Vec<ScreenSegment> = self.project.recording.screen.segments.clone();
        for t in &mut self.project.recording.tracks {
            if t.kind == TrackKind::Screen {
                if let Some(s) = segs.iter().find(|s| Some(&s.id) == t.segment_id.as_ref()) {
                    t.duration_ns = Some(s.end_rec_ns.unwrap_or(duration) - s.start_rec_ns);
                }
                if let Some(st) = self.sh.registry.get(&t.id) {
                    let snap = st.snap(&t.id, 0.0);
                    t.health.frames = snap.frames;
                    t.health.dropped = snap.dropped;
                    t.health.writer_not_ready = snap.writer_not_ready;
                }
                continue;
            }
            let Some(r) = self.results.iter().find(|r| r.track_id == t.id) else {
                continue;
            };
            if let Some(first) = r.first_host {
                t.first_sample_offset_ns = first - start;
            }
            if let Some(Ok(f)) = &r.finished {
                t.duration_ns = f.duration_ns;
            }
            let snap = r.stats.snap(&t.id, 0.0);
            t.health.frames = snap.frames;
            t.health.dropped = snap.dropped;
            t.health.writer_not_ready = snap.writer_not_ready;
            t.health.gaps = r.gaps.clone();
        }
        let silent: Vec<String> = self
            .project
            .recording
            .tracks
            .iter()
            .filter(|t| !matches!(t.kind, TrackKind::Screen | TrackKind::Camera))
            .filter(|t| {
                self.results
                    .iter()
                    .any(|r| r.track_id == t.id && r.first_host.is_none())
            })
            .map(|t| t.id.clone())
            .collect();
        for id in silent {
            self.log(
                Level::Info,
                &format!("{id} got no sound; its track is left out"),
            );
            if let Some(t) = self.project.recording.tracks.iter().find(|t| t.id == id) {
                let _ = std::fs::remove_file(self.sh.dir.join(&t.file));
            }
            self.project.recording.tracks.retain(|t| t.id != id);
            self.project.audio_mix.remove(&id);
        }
    }
}

fn audio_spec(rate: u32, channels: u16, req: &RecordRequest) -> AudioWriterSpec {
    AudioWriterSpec {
        sample_rate: rate,
        channels,
        bitrate: AudioWriterSpec::aac_bitrate(rate, channels),
        fragment_interval_s: req.tuning.fragment_interval_s,
    }
}

/// The settings a recording was asked for, once at start (the config log the M1 e2e checks).
pub(crate) fn config_line(req: &RecordRequest) -> String {
    let v = serde_json::json!({
        "source": format!("{:?}", req.source),
        "fps": req.fps,
        "resolution": req.resolution,
        "cursor": req.show_cursor,
        "click_highlight": req.click_highlight,
        "camera": req.camera,
        "mic": req.mic,
        "system_audio": req.system_audio,
        "aspect": req.canvas.aspect,
        "excluded_windows": req.exclude.len(),
    });
    format!("config {v}")
}
