//! Recording a camera take in the editor (ADR-080): the camera and microphone record through the
//! recorder (a camera-only recording in the project's `.takes/` folder) while the timeline plays
//! from the playhead, muted unless asked; on stop the take goes on the camera lane where the
//! playhead started, as one undo step.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use sc_core::journal::StopReason;
use sc_core::project::{ProjectV1, Via};
use sc_core::takes::{from_camera_recording, import_take, take_op};
use sc_record::{
    HealthSnapshot, Notice, RecordRequest, Session, SessionObserver, SessionState, Tuning,
};
use serde_json::{Value, json};

use crate::commands::opt_arg as opt;
use crate::core::{Core, Reply, lock};

/// A take being recorded for the project open in the editor.
pub struct TakeRec {
    session: Session,
    editor_id: u64,
    dir: PathBuf,
    at_tl: i64,
    /// Host time and timeline time heard at that moment, once the timeline is rolling.
    rolled: Option<(i64, i64)>,
}

/// Leaves this much of the timeline after the playhead at the least.
const MIN_ROOM_NS: i64 = 500_000_000;

pub fn takes_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(".takes")
}

struct TakeObserver {
    core: Weak<Core>,
}

impl SessionObserver for TakeObserver {
    fn on_state(&self, s: &SessionState) {
        if let (SessionState::Failed { error }, Some(c)) = (s, self.core.upgrade()) {
            c.emit("editor-take", json!({ "state": "failed", "error": error }));
        }
    }
    fn on_health(&self, _: &HealthSnapshot) {}
    fn on_notice(&self, n: &Notice) {
        if let (Notice::DeviceLost { name, .. }, Some(c)) = (n, self.core.upgrade()) {
            c.emit(
                "editor-take",
                json!({ "state": "notice", "text": format!("{name} stopped working.") }),
            );
        }
    }
}

/// Where the take's clip starts in the take's own time and where it goes on the timeline: the
/// timeline time heard at host time `host` was `heard_tl`, and the take's time 0 is host time
/// `rec_start`. When the take started after the timeline did, its clip moves later instead.
pub fn take_start(rec_start: i64, rolled: (i64, i64), at_tl: i64) -> (i64, i64) {
    let (host, heard_tl) = rolled;
    let t0 = host - rec_start - (heard_tl - at_tl);
    if t0 >= 0 {
        (t0, at_tl)
    } else {
        (0, at_tl - t0)
    }
}

impl Core {
    pub fn editor_take(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        match action {
            "take_start" => {
                self.take_start(opt::<String>(args, "camera")?, opt::<String>(args, "mic")?)
            }
            "take_roll" => self.take_roll(opt::<bool>(args, "sound")?.unwrap_or(false)),
            "take_stop" => self.take_stop(),
            "take_cancel" => {
                self.take_cancel();
                Ok(Value::Null)
            }
            other => Err(format!("unknown editor action {other:?}")),
        }
    }

    pub fn take_active(&self) -> bool {
        lock(&self.editor.take).is_some()
    }

    /// Starts the camera and microphone; returns once they deliver. The timeline rolls with
    /// `take_roll`, after the UI's countdown.
    fn take_start(self: &Arc<Self>, camera: Option<String>, mic: Option<String>) -> Reply {
        if self.phase().is_recording() {
            return Err("Stop the recording before recording the camera.".into());
        }
        let ended = lock(&self.editor.take)
            .as_ref()
            .is_some_and(|t| matches!(t.session.state(), SessionState::Failed { .. }));
        if ended {
            self.take_cancel();
        }
        if self.take_active() {
            return Err("The camera is already recording.".into());
        }
        let _ = self.editor_pause();
        let (editor_id, dir, at_tl, room) = {
            let g = lock(&self.editor.session);
            let s = g.as_ref().ok_or("no project is open in the editor")?;
            (s.id, s.dir.clone(), s.playhead, s.duration() - s.playhead)
        };
        if room < MIN_ROOM_NS {
            return Err("Move the playhead earlier: a take starts at the playhead.".into());
        }
        let settings = self.get_settings()?;
        let chosen = |k: &str| {
            settings[k]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(String::from)
        };
        let cams = self.platform.camera().devices().unwrap_or_default();
        let camera = camera
            .filter(|c| !c.is_empty())
            .or_else(|| chosen("camera"))
            .filter(|c| cams.iter().any(|d| &d.id == c))
            .or_else(|| cams.first().map(|d| d.id.clone()))
            .ok_or("There is no camera to record with.")?;
        let mic = match mic {
            Some(m) if m.is_empty() => None,
            Some(m) => Some(m),
            None => chosen("mic"),
        };
        let tmp = takes_dir(&dir);
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        let canvas = ProjectV1::new_recording(
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            self.platform.clock_kind(),
        )
        .output
        .canvas;
        let req = RecordRequest {
            projects_dir: tmp.clone(),
            title: "Take".into(),
            source: sc_platform::SourceSpec::Camera { device: camera },
            via: Via::OwnChooser,
            fps: 30,
            resolution: sc_platform::Resolution::Native,
            show_cursor: false,
            click_highlight: false,
            camera: None,
            mic,
            system_audio: sc_core::project::SystemAudioMode::Off,
            canvas,
            background_image: None,
            exclude: Vec::new(),
            duration_ns: None,
            camera_key: None,
            keys_without_camera: false,
            remote: Vec::new(),
            tuning: Tuning::default(),
        };
        let obs = Arc::new(TakeObserver {
            core: Arc::downgrade(self),
        });
        let session = Session::start(self.platform.clone(), req, obs).map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp);
            format!("The camera could not start: {e}")
        })?;
        *lock(&self.editor.take) = Some(TakeRec {
            session,
            editor_id,
            dir,
            at_tl,
            rolled: None,
        });
        self.emit(
            "editor-take",
            json!({ "state": "ready", "at_tl_ns": at_tl }),
        );
        Ok(json!({ "at_tl_ns": at_tl }))
    }

    /// Plays the timeline from where the take starts and notes when it is heard.
    fn take_roll(self: &Arc<Self>, sound: bool) -> Reply {
        let at = {
            let g = lock(&self.editor.take);
            let t = g.as_ref().ok_or("the camera is not recording")?;
            if t.rolled.is_some() {
                return Err("the timeline is already playing".into());
            }
            t.at_tl
        };
        if let Some(p) = lock(&self.editor.playback).as_ref() {
            p.set_muted(!sound);
        }
        self.editor_play(Some(at))?;
        let deadline = Instant::now() + Duration::from_secs(1);
        let rolled = loop {
            let tl = lock(&self.editor.playback)
                .as_ref()
                .map_or(at + 1, sc_player::output::Playback::now_tl);
            if tl > at || Instant::now() >= deadline {
                break (self.platform.host_now().0, tl.max(at));
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        if let Some(t) = lock(&self.editor.take).as_mut() {
            t.rolled = Some(rolled);
        }
        self.emit(
            "editor-take",
            json!({ "state": "recording", "at_tl_ns": at }),
        );
        Ok(Value::Null)
    }

    /// The timeline reached its end: a take stops there.
    pub fn editor_reached_end(self: &Arc<Self>) {
        if self.take_active() {
            let core = self.clone();
            let r = std::thread::Builder::new()
                .name("sc-take-stop".into())
                .spawn(move || {
                    if let Err(e) = core.take_stop() {
                        core.emit("editor-take", json!({ "state": "failed", "error": e }));
                    }
                });
            if let Err(e) = r {
                tracing::warn!("take stop thread: {e}");
            }
        }
        let _ = self.editor_pause();
    }

    /// Stops the take and puts it on the camera lane.
    fn take_stop(self: &Arc<Self>) -> Reply {
        let rec = lock(&self.editor.take)
            .take()
            .ok_or("the camera is not recording")?;
        let _ = self.editor_pause();
        if let Some(p) = lock(&self.editor.playback).as_ref() {
            p.set_muted(false);
        }
        let tmp = takes_dir(&rec.dir);
        let result = self.finish_take(rec);
        let _ = std::fs::remove_dir_all(&tmp);
        match result {
            Ok(v) => {
                self.emit("editor-take", json!({ "state": "added" }));
                Ok(v)
            }
            Err(e) => {
                self.emit("editor-take", json!({ "state": "failed", "error": e }));
                Err(e)
            }
        }
    }

    fn finish_take(self: &Arc<Self>, rec: TakeRec) -> Reply {
        let TakeRec {
            session,
            editor_id,
            dir,
            at_tl,
            rolled,
        } = rec;
        let summary = session
            .stop(StopReason::User)
            .map_err(|e| format!("The take could not be saved: {e}"))?;
        let rolled = rolled.ok_or("The take stopped before the timeline played.")?;
        let rec_dir = summary.project_dir;
        let mut take = from_camera_recording(&rec_dir).map_err(|e| e.to_string())?;
        let rec_start = ProjectV1::load(&rec_dir)
            .map_err(|e| e.to_string())?
            .recording
            .start_host_ns;
        let (t0, at) = take_start(rec_start, rolled, at_tl);
        take.t0_rec_ns = t0;
        let (id, project) = {
            let mut g = lock(&self.editor.session);
            let s = g
                .as_mut()
                .filter(|s| s.id == editor_id && s.dir == dir)
                .ok_or("The project was closed before the take was saved.")?;
            let mut p = (*s.project).clone();
            s.history.doc().apply_to(&mut p);
            let imported = import_take(&mut p, &dir, &take).map_err(|e| e.to_string())?;
            let project = Arc::new(p);
            s.project = project.clone();
            s.limits.takes = sc_core::edit::Limits::of(&project, s.limits.rec_len_ns).takes;
            s.history.seal();
            let applied = s
                .history
                .apply(&take_op(&imported, &take, at, None), &s.limits, None);
            s.history.seal();
            if let Some(old) = lock(&self.editor.playback).take() {
                old.pause();
            }
            *lock(&self.editor.playback) = Some(sc_player::output::Playback::start(
                project.clone(),
                &dir,
                self.platform.decoder(),
                s.history.doc().clone(),
            ));
            if let Err(e) = applied {
                s.changed_at = Some(Instant::now());
                return Err(format!(
                    "The take was kept in the project but could not be placed: {e}"
                ));
            }
            s.playhead = at;
            self.doc_changed(s);
            (s.id, project)
        };
        crate::editor_media::spawn(self, id, dir, project);
        self.editor_save_now();
        self.editor_state()
    }

    /// Drops a take being recorded, and its files.
    pub fn take_cancel(&self) {
        let Some(rec) = lock(&self.editor.take).take() else {
            return;
        };
        if let Some(p) = lock(&self.editor.playback).as_ref() {
            p.pause();
            p.set_muted(false);
        }
        if let Err(e) = rec.session.discard() {
            tracing::warn!("discard take: {e}");
        }
        let _ = std::fs::remove_dir_all(takes_dir(&rec.dir));
        self.emit("editor-take", json!({ "state": "cancelled" }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    #[test]
    fn the_take_starts_where_the_timeline_was_heard() {
        let (rec_start, at) = (1_000 * MS, 5_000 * MS);
        assert_eq!(
            take_start(rec_start, (1_400 * MS, 5_050 * MS), at),
            (350 * MS, at),
            "400 ms after the camera started the timeline had played 50 ms"
        );
        assert_eq!(
            take_start(rec_start, (1_000 * MS, 5_030 * MS), at),
            (0, at + 30 * MS),
            "the timeline was ahead of the camera: the clip starts later"
        );
    }

    #[test]
    fn a_leftover_take_folder_is_inside_the_project() {
        assert_eq!(
            takes_dir(Path::new("/p/Rec.sc")),
            Path::new("/p/Rec.sc/.takes")
        );
    }
}
