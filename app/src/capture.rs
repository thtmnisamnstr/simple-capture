//! A phone as the recording's camera or microphone (ADR-086), on the Mac's side: before Record
//! each chosen phone must be ready, the countdown arms it, the recorder's start, pauses and stop
//! reach it with their host times, and after the stop its files are copied and merged
//! (`link.rs`). At launch, Library projects of the last 7 days that still wait for a phone are
//! picked up again.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sc_core::clocksync::ClockFit;
use sc_core::project::{ProjectState, ProjectV1};
use sc_core::remote_capture::{CaptureTrack, RemoteCapture, RemoteCaptureState, merge_capture};
use serde_json::{Value, json};

use crate::core::Core;
use crate::link::{CaptureEvent, CaptureSpec, PendingCapture};
use crate::settings::RecorderSettings;

/// How long Record waits for a chosen phone to be reachable and ready.
const READY_WITHIN: Duration = Duration::from_secs(3);
/// How long the start waits for each armed phone's answer after the countdown.
const ARMED_WITHIN: Duration = Duration::from_secs(5);
/// How long the Saved window waits for the phones' recordings before the editor opens anyway.
pub(crate) const MERGE_WITHIN: Duration = Duration::from_secs(20);
/// Library projects younger than this are scanned at launch for captures still to collect.
const PENDING_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The phones `s` chooses, each with whether it is the microphone and the camera.
pub(crate) fn phones(s: &RecorderSettings) -> Vec<(String, bool, bool)> {
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    for (id, mic, camera) in [
        (s.phone_mic.as_ref(), true, false),
        (s.phone_camera.as_ref(), false, true),
    ] {
        let Some(id) = id.filter(|i| !i.is_empty()) else {
            continue;
        };
        match out.iter_mut().find(|p| &p.0 == id) {
            Some(p) => {
                p.1 |= mic;
                p.2 |= camera;
            }
            None => out.push((id.clone(), mic, camera)),
        }
    }
    out
}

fn entry(spec: &CaptureSpec) -> RemoteCapture {
    RemoteCapture {
        device_id: spec.device.clone(),
        device_name: spec.name.clone(),
        model: spec.model.clone(),
        session: spec.session.clone(),
        mic: spec.mic,
        camera: spec.camera.is_some(),
        lens: spec.camera.clone(),
        state: RemoteCaptureState::Pending,
        tracks: Vec::new(),
        ended: None,
        sync: None,
        extra: Default::default(),
    }
}

/// The capture entries of the Library projects in `root` changed within `age` that still wait
/// for a phone.
pub(crate) fn pending_in(root: &Path, age: Duration) -> Vec<PendingCapture> {
    let now = std::time::SystemTime::now();
    let mut out = Vec::new();
    for dir in sc_core::folder::projects(root) {
        let young = std::fs::metadata(&dir)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|d| d < age);
        if !young {
            continue;
        }
        let Ok(p) = ProjectV1::load(&dir) else {
            continue;
        };
        if !matches!(p.state, ProjectState::Finalized | ProjectState::Recovered) {
            continue;
        }
        for r in &p.recording.remote_captures {
            if r.state != RemoteCaptureState::Pending
                || !crate::link::is_capture_session(&r.session)
            {
                continue;
            }
            out.push(PendingCapture {
                spec: CaptureSpec {
                    device: r.device_id.clone(),
                    name: r.device_name.clone(),
                    model: r.model.clone(),
                    session: r.session.clone(),
                    mic: r.mic,
                    camera: r
                        .camera
                        .then(|| r.lens.clone().unwrap_or_else(|| "front".into())),
                },
                project_dir: dir.clone(),
                stop_ns: p.recording.stop_host_ns,
            });
        }
    }
    out
}

impl Core {
    /// The link, if it was ever started; capture hooks never start it on their own.
    fn started_link(&self) -> Option<&Arc<crate::link::Link>> {
        self.link.get()
    }

    /// Record pressed with a phone chosen: refuses unless every chosen phone is reachable and
    /// waiting in "Record for this Mac" with the role asked of it (emitting `capture-refused`
    /// for the "Record without" choice), then arms each, so its first clock burst runs during
    /// the countdown. Returns the entries the recording lists.
    pub(crate) fn capture_prepare(
        self: &Arc<Self>,
        s: &RecorderSettings,
    ) -> Result<Vec<RemoteCapture>, String> {
        let chosen = phones(s);
        if chosen.is_empty() {
            return Ok(Vec::new());
        }
        let link = self.link();
        let mut specs = Vec::new();
        for (device, mic, camera) in chosen {
            let (name, model) = link
                .device_info(&device)
                .unwrap_or_else(|| ("your iPhone".into(), String::new()));
            let state = match link.capture_ready(&device, &name, mic, camera, READY_WITHIN) {
                Ok(v) => v,
                Err(message) => {
                    self.emit(
                        "capture-refused",
                        json!({ "device": device, "name": name, "message": message }),
                    );
                    return Err(message);
                }
            };
            specs.push(CaptureSpec {
                device,
                name,
                model,
                session: crate::link::capture_session_id(),
                mic,
                camera: camera.then(|| state["camera"].as_str().unwrap_or("front").to_owned()),
            });
        }
        for spec in &specs {
            link.capture_arm(spec.clone())?;
        }
        Ok(specs.iter().map(entry).collect())
    }

    /// After the countdown: every armed phone answered, or the start is refused.
    pub(crate) fn capture_wait_armed(&self, remote: &[RemoteCapture]) -> Result<(), String> {
        if remote.is_empty() {
            return Ok(());
        }
        let Some(link) = self.started_link() else {
            return Ok(());
        };
        let r = link.capture_wait_armed(ARMED_WITHIN);
        if r.is_err() {
            link.capture_event(CaptureEvent::Cancel);
        }
        r
    }

    /// The recording started: once its start time is set, the phones hear it.
    pub(crate) fn capture_started(self: &Arc<Self>, project_dir: PathBuf) {
        let Some(link) = self.started_link().cloned() else {
            return;
        };
        let core = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("capture-start".into())
            .spawn(move || {
                for _ in 0..1000 {
                    let Some(c) = core.upgrade() else {
                        return;
                    };
                    let start = crate::core::lock(&c.session)
                        .as_ref()
                        .map(|s| s.start_host_ns());
                    match start {
                        Some(Some(at)) => return link.capture_started(&project_dir, at),
                        Some(None) => {}
                        None => return link.capture_event(CaptureEvent::Cancel),
                    }
                    drop(c);
                    std::thread::sleep(Duration::from_millis(10));
                }
                tracing::warn!("capture: the recording did not start in time");
            });
        if let Err(e) = spawned {
            tracing::warn!("capture start: {e}");
        }
    }

    /// The recorder paused, resumed, stopped or was discarded.
    pub(crate) fn capture_event(&self, ev: CaptureEvent) {
        if let Some(link) = self.started_link() {
            link.capture_event(ev);
        }
    }

    /// The phones of `project_dir` still to copy and merge.
    pub(crate) fn captures_waiting(&self, project_dir: &Path) -> Vec<Value> {
        self.started_link()
            .map(|l| l.captures_waiting(project_dir))
            .unwrap_or_default()
    }

    pub(crate) fn captures_let_go(&self) {
        if let Some(link) = self.started_link() {
            link.captures_let_go();
        }
    }

    pub(crate) fn captures_moved(&self, from: &Path, to: &Path) {
        if let Some(link) = self.started_link() {
            link.project_moved(from, to);
        }
    }

    /// Waits up to `wait` for the phones of `project_dir` to land; true when none is left.
    pub(crate) fn capture_wait_merged(&self, project_dir: &Path, wait: Duration) -> bool {
        let deadline = std::time::Instant::now() + wait;
        loop {
            let left = self.captures_waiting(project_dir);
            if left.is_empty() {
                return true;
            }
            if left.iter().any(stuck) || std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// At launch: the Library's recent projects still waiting for a phone.
    pub(crate) fn capture_scan(self: &Arc<Self>) {
        let pending = pending_in(&self.projects_dir(), PENDING_FOR);
        if pending.is_empty() {
            return;
        }
        tracing::info!(
            count = pending.len(),
            "captures still to collect from phones"
        );
        self.link().capture_pending(pending);
    }

    /// `LinkConfig::merge`: `merge_capture` with this platform's audio reader as the origin.
    pub(crate) fn capture_merge(
        &self,
        project_dir: &Path,
        capture_dir: &Path,
        fit: Option<&ClockFit>,
    ) -> Result<Value, String> {
        let decoder = self.platform.decoder();
        let origin = |path: &Path, t: &CaptureTrack| -> sc_core::Result<i64> {
            Ok(match &t.audio {
                Some(a) => decoder
                    .open_audio(path, a.sample_rate, a.channels)
                    .map_err(|e| sc_core::Error::Other(e.to_string()))?
                    .first_sample_file_ns(),
                None => 0,
            })
        };
        let r = merge_capture(project_dir, capture_dir, fit, &origin).map_err(|e| e.to_string())?;
        for w in &r.warnings {
            tracing::warn!(dir = %project_dir.display(), "capture merge: {w}");
        }
        Ok(json!({
            "tracks": r.tracks.iter().map(|t| json!({ "id": t.id,
                "correction_ns": t.correction_ns, "residual_ns": t.residual_ns }))
                .collect::<Vec<_>>(),
            "warnings": r.warnings,
        }))
    }

    /// The phones chosen in the settings changed: keep a capture link open to each chosen one
    /// (so the Panel knows whether it is ready) and close the others, once the link runs.
    pub(crate) fn capture_follow_settings(
        &self,
        before: &RecorderSettings,
        now: &RecorderSettings,
    ) {
        let Some(link) = self.started_link() else {
            return;
        };
        let chosen: Vec<String> = phones(now).into_iter().map(|p| p.0).collect();
        for (gone, _, _) in phones(before) {
            if !chosen.contains(&gone) {
                link.capture_close(&gone);
            }
        }
        for device in &chosen {
            if let Err(e) = link.capture_open(device) {
                tracing::warn!("capture link: {e}");
            }
        }
    }
}

/// Waiting longer won't land this capture: it needs the editor to let go of the project, or a
/// phone that is away. One copied whole needs no phone any more.
fn stuck(c: &Value) -> bool {
    c["stage"] == "pulled" || (c["stage"] != "merging" && c["connected"] == false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_copied_whole_lands_without_its_phone() {
        let c = |stage: &str, connected: bool| json!({ "stage": stage, "connected": connected });
        assert!(!stuck(&c("merging", false)));
        assert!(!stuck(&c("pulling", true)));
        assert!(stuck(&c("pulling", false)));
        assert!(stuck(&c("pulled", true)));
    }

    #[test]
    fn a_phone_chosen_twice_is_one_phone_with_both_roles() {
        let mut s = RecorderSettings {
            phone_mic: Some("a".into()),
            phone_camera: Some("a".into()),
            ..RecorderSettings::default()
        };
        assert_eq!(phones(&s), vec![("a".to_string(), true, true)]);
        s.phone_camera = Some("b".into());
        assert_eq!(
            phones(&s),
            vec![
                ("a".to_string(), true, false),
                ("b".to_string(), false, true)
            ]
        );
        s.phone_mic = Some(String::new());
        s.phone_camera = None;
        assert!(phones(&s).is_empty());
    }

    #[test]
    fn a_recording_without_the_camera_phone_lists_no_phone_camera() {
        let request = |s: &RecorderSettings| {
            let remote = phones(s)
                .into_iter()
                .map(|(device, mic, camera)| {
                    entry(&CaptureSpec {
                        device,
                        name: "Ada’s iPhone".into(),
                        model: String::new(),
                        session: "5f1c2a9e0b7d4c31".into(),
                        mic,
                        camera: camera.then(|| "front".to_owned()),
                    })
                })
                .collect();
            let dto = crate::dto::RecordRequestDto {
                source: crate::dto::SourceSpecDto::Display {
                    display_id: "1".into(),
                },
                via: sc_core::project::Via::OwnChooser,
                title: None,
                settings: s.clone(),
            };
            let spec = dto.source.to_spec(|_| None).expect("spec");
            let req = crate::dto::record_request(
                &dto,
                spec,
                crate::dto::RequestEnv {
                    projects_dir: PathBuf::from("/p"),
                    exclude: Vec::new(),
                    default_canvas: ProjectV1::new_recording(
                        String::new(),
                        String::new(),
                        String::new(),
                        String::new(),
                        sc_core::time::ClockKind::MachHost,
                    )
                    .output
                    .canvas,
                },
            )
            .expect("request");
            crate::dto::with_remote(req, remote)
        };
        let chosen = RecorderSettings {
            phone_camera: Some("a".into()),
            phone_mic: Some("b".into()),
            ..RecorderSettings::default()
        };
        let with = request(&chosen);
        assert!(with.keys_without_camera);
        assert!(with.remote.iter().any(|r| r.camera && r.device_id == "a"));

        let without = RecorderSettings {
            phone_camera: None,
            camera: None,
            ..chosen.clone()
        };
        let req = request(&without);
        assert!(
            !req.keys_without_camera,
            "no keys for a camera nobody records"
        );
        assert!(
            req.remote.iter().all(|r| !r.camera),
            "no pending phone camera: {:?}",
            req.remote
        );
        assert_eq!(
            req.remote.len(),
            1,
            "the other phone still records the sound"
        );
        assert!(req.remote[0].mic && req.remote[0].device_id == "b");
        assert_eq!(req.camera, None);
    }

    #[test]
    fn the_launch_scan_finds_pending_captures_of_recent_projects() {
        let root = std::env::temp_dir().join(format!("sc-capture-scan-{}", sc_core::ids::new_id()));
        let dir = root.join("2026-12-04 10.00.00 Walkthrough.sc");
        std::fs::create_dir_all(&dir).expect("dir");
        let mut p = ProjectV1::new_recording(
            "p1".into(),
            "Walkthrough".into(),
            "2026-12-04T10:00:00Z".into(),
            "0.1.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        p.state = ProjectState::Finalized;
        p.recording.stop_host_ns = Some(9_000);
        let spec = CaptureSpec {
            device: "0123abcd00000000000000000000beef".into(),
            name: "Ada’s iPhone".into(),
            model: "iPhone18,1".into(),
            session: "5f1c2a9e0b7d4c31".into(),
            mic: false,
            camera: Some("back".into()),
        };
        let mut merged = entry(&spec);
        merged.session = "0000000000000001".into();
        merged.state = RemoteCaptureState::Merged;
        let mut outside = entry(&spec);
        outside.session = "/../../../../x".into();
        p.recording.remote_captures = vec![entry(&spec), merged, outside];
        p.save(&dir).expect("save");
        let found = pending_in(&root, PENDING_FOR);
        assert_eq!(
            found,
            vec![PendingCapture {
                spec,
                project_dir: dir.clone(),
                stop_ns: Some(9_000)
            }]
        );
        assert!(pending_in(&root, Duration::ZERO).is_empty(), "too old");
        let _ = std::fs::remove_dir_all(&root);
    }
}
