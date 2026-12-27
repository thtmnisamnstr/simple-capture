//! Recording session (plan §4.5, ARCHITECTURE §4–§6, §12).
//!
//! Threads: control (commands, events, switch controller, `project.json`), screen writer/router,
//! finisher, one writer per continuous track, health (1 Hz). Capture callbacks only `try_send`
//! into bounded queues.

pub(crate) mod append;
mod control;
pub(crate) mod convert;
pub mod gapfill;
mod health;
mod pointer;
mod router;
mod shared;
mod sink;
mod sources;
mod tracks;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use sc_core::journal::StopReason;
use sc_core::project::{Canvas, SystemAudioMode, Via};
use sc_platform::{AudioTrackKind, DeviceKind, Platform, Resolution, SourceSpec, WindowId};

use crate::{Error, Result};
use shared::{Ctl, Shared, lock};

#[derive(Debug, Clone)]
pub struct RecordRequest {
    pub projects_dir: PathBuf,
    pub title: String,
    pub source: SourceSpec,
    pub via: Via,
    pub fps: u32,
    pub resolution: Resolution,
    pub show_cursor: bool,
    pub click_highlight: bool,
    /// Keep where the pointer went and its clicks (`cursor.jsonl`), for zooms made from them.
    pub log_pointer: bool,
    /// Keep the pointer out of the picture, drawn from the log instead, so how it looks can be
    /// changed later (ADR-116). Where the system can't, it stays in the picture.
    pub pointer_apart: bool,
    /// Keep the keyboard shortcuts pressed (`keys.jsonl`), never typing.
    pub log_shortcuts: bool,
    pub camera: Option<String>,
    pub mic: Option<String>,
    pub system_audio: SystemAudioMode,
    /// For aspect Original, `ratio` is overwritten when s0 opens.
    pub canvas: Canvas,
    pub background_image: Option<PathBuf>,
    pub exclude: Vec<WindowId>,
    /// Length of the recording on its own clock. Screen frames from then on are not recorded,
    /// and a `stop` that comes later still ends the recording there. The caller still stops it.
    pub duration_ns: Option<i64>,
    /// The camera placement at the start; later changes come through `Session::camera_key`.
    pub camera_key: Option<sc_core::project::CameraKey>,
    /// Record camera placements (from `camera_key` on) although the recording has no camera,
    /// for a phone's camera merged later (ADR-086).
    pub keys_without_camera: bool,
    /// Phones recording for this recording, written to `recording.remote_captures` at its start.
    pub remote: Vec<sc_core::remote_capture::RemoteCapture>,
    pub tuning: Tuning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tuning {
    pub screen_queue: usize,
    pub camera_queue: usize,
    pub audio_queue: usize,
    pub gap_threshold_ns: i64,
    pub start_timeout_ms: u32,
    pub switch_first_frame_timeout_ms: u32,
    pub frames_dropping_pct: f64,
    pub disk_warn_bytes: u64,
    pub disk_stop_bytes: u64,
    pub fragment_interval_s: f64,
}

impl Default for Tuning {
    /// Reasons are in the wp-record-session report (DECISIONS.md).
    fn default() -> Self {
        Tuning {
            screen_queue: 3,
            camera_queue: 8,
            audio_queue: 256,
            gap_threshold_ns: 2_000_000,
            start_timeout_ms: 5_000,
            switch_first_frame_timeout_ms: 1_500,
            frames_dropping_pct: 2.0,
            disk_warn_bytes: 2_000_000_000,
            disk_stop_bytes: 500_000_000,
            fragment_interval_s: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SessionState {
    Preparing,
    Recording,
    Switching,
    Stopping,
    Finalized { project_dir: PathBuf },
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    SwitchFailed {
        error: String,
        restored: bool,
    },
    SourceLost {
        segment: String,
    },
    DeviceLost {
        kind: DeviceKind,
        name: String,
    },
    /// What the computer plays is not recorded now; it goes on when that works again.
    SystemAudioLost {
        error: String,
    },
    DiskLow {
        bytes_left: u64,
    },
    AudioGap {
        track: AudioTrackKind,
        dur_ns: i64,
    },
    /// Over the last 10 s; the UI suggests 30 fps or 1×.
    FramesDropping {
        track: String,
        pct: f64,
    },
    StoppedForSleep,
    StoppedForDisk,
    Paused {
        paused: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackHealthSnap {
    pub track_id: String,
    pub frames: u64,
    pub dropped: u64,
    pub writer_not_ready: u64,
    pub gaps: u32,
    pub overlaps: u32,
    pub fps: f64,
    /// Audio: count-based end − host-time end.
    pub drift_ns: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct HealthSnapshot {
    pub rec_ns: i64,
    pub tracks: Vec<TrackHealthSnap>,
    pub free_disk_bytes: u64,
}

pub trait SessionObserver: Send + Sync {
    fn on_state(&self, s: &SessionState);
    fn on_health(&self, h: &HealthSnapshot);
    fn on_notice(&self, n: &Notice);
    /// The loudest sample (0–1) of an audio track since the last call, about 15 times a second
    /// while recording (silence while paused).
    fn on_level(&self, track: AudioTrackKind, peak: f32) {
        let _ = (track, peak);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StopSummary {
    pub project_dir: PathBuf,
    pub duration_ns: i64,
    pub segments: usize,
    pub health: HealthSnapshot,
}

pub struct Session {
    project_dir: PathBuf,
    sh: Arc<Shared>,
    ctl: Sender<Ctl>,
    thread: Option<JoinHandle<()>>,
    marks: std::sync::atomic::AtomicUsize,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("project_dir", &self.project_dir)
            .finish_non_exhaustive()
    }
}

const ENDED: &str = "the recording has ended";

impl Session {
    /// Returns once every requested source delivered a sample and s0 is about to open; fails
    /// before any project folder exists when a permission is missing.
    pub fn start(
        platform: Arc<dyn Platform>,
        req: RecordRequest,
        obs: Arc<dyn SessionObserver>,
    ) -> Result<Session> {
        let started = control::start(platform, req, obs)?;
        Ok(Session {
            project_dir: started.sh.dir.clone(),
            ctl: started.sh.ctl.clone(),
            sh: started.sh,
            thread: Some(started.thread),
            marks: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    fn check_live(&self) -> Result<()> {
        match self.state() {
            SessionState::Preparing | SessionState::Recording | SessionState::Switching => Ok(()),
            s => Err(Error::State(format!("{ENDED} ({s:?})"))),
        }
    }

    /// A new camera placement from now on (stamped with the current recording time). Ignored
    /// when the recording has no camera.
    pub fn camera_key(&self, key: sc_core::project::CameraKey) -> Result<()> {
        self.check_live()?;
        self.ctl
            .send(Ctl::CameraKey(key, self.sh.now()))
            .map_err(|_| Error::State(ENDED.into()))
    }

    /// Async; the result arrives through state and notices.
    pub fn switch_source(&self, spec: SourceSpec, via: Via) -> Result<()> {
        self.check_live()?;
        self.ctl
            .send(Ctl::Switch(spec, via))
            .map_err(|_| Error::State(ENDED.into()))
    }

    /// The microphone or camera from now on. The new one takes over once it sends something, and
    /// its name arrives then; until then, and when it fails, the old one keeps recording.
    pub fn switch_device(
        &self,
        kind: DeviceKind,
        id: &str,
    ) -> Result<mpsc::Receiver<Result<String>>> {
        self.check_live()?;
        let (tx, rx) = mpsc::channel();
        self.ctl
            .send(Ctl::Device(kind, id.to_string(), tx))
            .map_err(|_| Error::State(ENDED.into()))?;
        Ok(rx)
    }

    /// Stops taking frames and sound until [`Session::resume`]; the paused time is cut out of
    /// the finished recording's timeline. Returns the host time the pause started; pausing
    /// twice is a no-op that returns the same time.
    pub fn pause(&self) -> Result<i64> {
        self.check_live()?;
        let (tx, rx) = mpsc::channel();
        self.ctl
            .send(Ctl::Pause(tx))
            .map_err(|_| Error::State(ENDED.into()))?;
        rx.recv().map_err(|_| Error::State(ENDED.into()))?
    }

    /// Returns the host time the pause ended; resuming when not paused is a no-op that returns
    /// the end of the last pause (the current host time when there was none).
    pub fn resume(&self) -> Result<i64> {
        self.check_live()?;
        let (tx, rx) = mpsc::channel();
        self.ctl
            .send(Ctl::Resume(tx))
            .map_err(|_| Error::State(ENDED.into()))?;
        rx.recv().map_err(|_| Error::State(ENDED.into()))?
    }

    /// Flags this moment of the recording (the start of the pause while paused) with an
    /// optional label and the paired device that asked for it. Returns the marker as placed.
    pub fn mark(
        &self,
        label: Option<String>,
        source: Option<String>,
    ) -> Result<sc_core::project::Marker> {
        self.check_live()?;
        let (tx, rx) = mpsc::channel();
        self.ctl
            .send(Ctl::Mark {
                label,
                source,
                sent: self.sh.now(),
                reply: tx,
            })
            .map_err(|_| Error::State(ENDED.into()))?;
        let m = rx.recv().map_err(|_| Error::State(ENDED.into()))??;
        self.marks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(m)
    }

    /// How many markers this recording has so far.
    pub fn markers(&self) -> usize {
        self.marks.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Host time of recording time 0; `None` before the recording started.
    pub fn start_host_ns(&self) -> Option<i64> {
        Some(self.sh.start_host()).filter(|s| *s != shared::NOT_STARTED)
    }

    pub fn paused(&self) -> bool {
        self.sh.paused.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn set_exclusions(&self, exclude: Vec<WindowId>) -> Result<()> {
        self.check_live()?;
        let (tx, rx) = mpsc::channel();
        self.ctl
            .send(Ctl::SetExclusions(exclude, tx))
            .map_err(|_| Error::State(ENDED.into()))?;
        rx.recv().map_err(|_| Error::State(ENDED.into()))?
    }

    pub fn project_dir(&self) -> &Path {
        &self.project_dir
    }

    pub fn state(&self) -> SessionState {
        lock(&self.sh.state).clone()
    }

    /// After the session stopped itself (sleep, disk), returns that recording's summary.
    pub fn stop(mut self, reason: StopReason) -> Result<StopSummary> {
        self.stop_inner(reason)
    }

    pub fn discard(mut self) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let sent = self.ctl.send(Ctl::Discard(tx)).is_ok();
        let r = if sent {
            rx.recv().map_err(|_| Error::State(ENDED.into()))?
        } else {
            Err(Error::State(ENDED.into()))
        };
        self.join();
        r
    }

    fn stop_inner(&mut self, reason: StopReason) -> Result<StopSummary> {
        let (tx, rx) = mpsc::channel();
        let r = match self.ctl.send(Ctl::Stop(reason, tx)) {
            Ok(()) => rx.recv().map_err(|_| Error::State(ENDED.into()))?,
            Err(_) => Err(Error::State(ENDED.into())),
        };
        self.join();
        r
    }

    fn join(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.thread.is_some() {
            let _ = self.stop_inner(StopReason::Quit);
        }
    }
}

/// The camera overlay of `p`'s camera track, with `keys` sorted by time. Without a camera
/// track, the overlay of the phone camera merged later (track `camera`) when a remote capture
/// is the camera; otherwise no overlay.
pub(crate) fn set_camera_layout(
    p: &mut sc_core::project::ProjectV1,
    mut keys: Vec<sc_core::project::CameraKey>,
) {
    let track_id = match p
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == sc_core::project::TrackKind::Camera)
    {
        Some(t) => t.id.clone(),
        None if p.recording.remote_captures.iter().any(|r| r.camera) => {
            sc_core::remote_capture::CAMERA_TRACK.to_string()
        }
        None => return,
    };
    keys.sort_by_key(|k| k.t_rec_ns);
    p.camera_layout.overlays = vec![sc_core::project::CameraOverlay {
        quarter_turns: 0,
        look: None,
        cutout: None,
        id: "cam0".into(),
        track_id,
        keyframes: keys,
        extra: Default::default(),
    }];
}
