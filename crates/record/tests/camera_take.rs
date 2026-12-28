//! A camera take as the Mac editor records one (ADR-080): a camera-only recording in the
//! project's `.takes/` folder, turned into a take and added to the project.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::edit::Limits;
use sc_core::journal::StopReason;
use sc_core::project::{ProjectV1, TrackKind, Via};
use sc_core::takes::{
    NewTake, TAKES_DIR, TakeNote, from_camera_recording, join_take, kept_take, timeline_doc,
};
use sc_geometry::SizePx;
use sc_platform::synthetic::{
    AudioScript, CAMERA_DEVICE_ID, MIC_DEVICE_ID, Scenario, ScreenScript, SyntheticPlatform,
    VideoScript, display_spec,
};
use sc_platform::{Platform, Resolution, SourceSpec, SystemAudioMode};
use sc_record::recovery::recover_project;
use sc_record::{HealthSnapshot, Notice, RecordRequest, Session, SessionObserver, SessionState};

const MS: i64 = 1_000_000;

struct Quiet;

impl SessionObserver for Quiet {
    fn on_state(&self, _: &SessionState) {}
    fn on_health(&self, _: &HealthSnapshot) {}
    fn on_notice(&self, _: &Notice) {}
}

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("camera_take")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("create temp dir");
    d
}

fn add(project: &Path, take: &NewTake, at: i64) {
    let p = ProjectV1::load(project).expect("load");
    let doc = timeline_doc(&p);
    let len = Limits::for_project(&p, &doc).rec_len_ns;
    join_take(&p, &doc, len, project, take, at).expect("add");
}

fn request(dir: &Path, source: SourceSpec) -> RecordRequest {
    let canvas = ProjectV1::new_recording(
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        sc_core::ClockKind::ClockMonotonic,
    )
    .output
    .canvas;
    RecordRequest {
        projects_dir: dir.to_path_buf(),
        title: "Test".into(),
        source,
        via: Via::OwnChooser,
        fps: 30,
        resolution: Resolution::Native,
        show_cursor: false,
        click_highlight: false,
        log_pointer: false,
        pointer_apart: false,
        log_shortcuts: false,
        camera: None,
        mic: Some(MIC_DEVICE_ID.into()),
        system_audio: SystemAudioMode::Off,
        canvas,
        background_image: None,
        exclude: Vec::new(),
        duration_ns: None,
        camera_key: None,
        keys_without_camera: false,
        remote: Vec::new(),
        tuning: sc_record::Tuning::default(),
    }
}

fn record(p: &Arc<SyntheticPlatform>, req: RecordRequest, ms: i64) -> PathBuf {
    let dynp: Arc<dyn Platform> = p.clone();
    let s = Session::start(dynp, req, Arc::new(Quiet)).expect("start");
    let dir = s.project_dir().to_path_buf();
    std::thread::sleep(p.host_duration(ms * MS));
    s.stop(StopReason::User).expect("stop");
    dir
}

fn platform() -> Arc<SyntheticPlatform> {
    SyntheticPlatform::new(
        Scenario::new()
            .screen(
                "main",
                ScreenScript {
                    size: SizePx { w: 320, h: 180 },
                    ..Default::default()
                },
            )
            .camera(Some(VideoScript {
                size: SizePx { w: 320, h: 240 },
                fps: 30,
            }))
            .mic(Some(AudioScript {
                rate: 48_000,
                channels: 1,
                buffer_frames: 480,
                beeps_ns: vec![],
                gaps: vec![],
                overlaps: vec![],
                clock_ppm: 0.0,
            })),
    )
}

#[test]
fn a_recorded_take_joins_a_project_without_a_camera() {
    let root = tmp("no_camera");
    let p = platform();
    let project = record(&p, request(&root, display_spec("main", None)), 1500);
    let before = ProjectV1::load(&project).expect("load");
    assert!(
        !before
            .recording
            .tracks
            .iter()
            .any(|t| t.kind == TrackKind::Camera)
    );

    let takes = project.join(".takes");
    let take_dir = record(
        &p,
        request(
            &takes,
            SourceSpec::Camera {
                device: CAMERA_DEVICE_ID.into(),
            },
        ),
        800,
    );
    let mut take = from_camera_recording(&take_dir).expect("take");
    take.t0_rec_ns = 100 * MS;
    add(&project, &take, 300 * MS);

    let after = ProjectV1::load(&project).expect("load");
    assert!(after.missing_files(&project).is_empty());
    let cam = after
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "camera-2")
        .expect("take camera");
    assert_eq!(cam.kind, TrackKind::Camera);
    assert_eq!(cam.take.as_deref(), Some("camera-2"));
    let probe = p
        .decoder()
        .probe(&cam.path_in(&project).expect("inside"))
        .expect("the moved camera file reads");
    assert_eq!(probe.size, Some(SizePx { w: 320, h: 240 }));
    let lane = after.camera_edl.as_ref().expect("the camera lane");
    let clip = lane
        .clips
        .iter()
        .find(|c| c.source.as_deref() == Some("camera-2"))
        .expect("the take's clip");
    assert!(!clip.hidden);
    assert_eq!(clip.src_in_rec_ns, 100 * MS);
    let first = &lane.clips[0];
    assert!(
        !first.hidden && first.source.is_none(),
        "what the recording's own microphone heard before the take still plays"
    );
    assert_eq!(after.camera_layout.overlays.len(), 1);
    assert_eq!(after.camera_layout.overlays[0].track_id, "camera-2");
    assert_eq!(after.edl, before.edl, "the screen's clips are as they were");
}

/// The app was killed while a take was recorded: what was written until then is offered when the
/// project is opened, and can still be added.
#[test]
fn a_take_cut_off_by_a_crash_can_be_added_later() {
    let root = tmp("crash");
    let p = platform();
    let project = record(&p, request(&root, display_spec("main", None)), 1500);
    let takes = project.join(TAKES_DIR);
    let running = root.join("running");
    std::fs::create_dir_all(&running).expect("dir");
    let camera = SourceSpec::Camera {
        device: CAMERA_DEVICE_ID.into(),
    };
    let dynp: Arc<dyn Platform> = p.clone();
    let mut req = request(&running, camera);
    req.tuning.fragment_interval_s = 0.2;
    let s = Session::start(dynp, req, Arc::new(Quiet)).expect("start");
    std::thread::sleep(p.host_duration(1200 * MS));
    let live = s.project_dir().to_path_buf();
    let left = takes.join(live.file_name().expect("name"));
    std::fs::create_dir_all(left.join("tracks")).expect("dir");
    for rel in ["project.json", "journal.jsonl"] {
        std::fs::copy(live.join(rel), left.join(rel)).expect("copy");
    }
    for f in std::fs::read_dir(live.join("tracks")).expect("tracks") {
        let f = f.expect("entry");
        std::fs::copy(f.path(), left.join("tracks").join(f.file_name())).expect("copy");
    }
    s.stop(StopReason::User).expect("stop");
    let start = ProjectV1::load(&left)
        .expect("load")
        .recording
        .start_host_ns;
    TakeNote {
        at_tl_ns: 300 * MS,
        rolled: Some((start + 100 * MS, 300 * MS)),
    }
    .save(&project)
    .expect("note");

    let kept = kept_take(&project).expect("kept");
    assert_eq!(kept.duration_ns, None);
    recover_project(&kept.rec_dir, &*p.decoder()).expect("recover");
    assert!(
        kept_take(&project)
            .and_then(|k| k.duration_ns)
            .is_some_and(|d| d > 200 * MS)
    );
    let mut take = from_camera_recording(&kept.rec_dir).expect("take");
    take.t0_rec_ns = 100 * MS;
    add(&project, &take, kept.note.at_tl_ns);
    let after = ProjectV1::load(&project).expect("load");
    assert!(after.missing_files(&project).is_empty());
    assert!(after.recording.tracks.iter().any(|t| t.id == "camera-2"));
}
