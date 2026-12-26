//! A voice-over recorded in a project's `.takes/` and added to it (ADR-106).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::project::ProjectV1;
use sc_core::sounds::VoiceFile;
use sc_core::takes::{TakeNote, join_voice, kept_take, timeline_doc, voice_dir};
use sc_platform::Platform;
use sc_platform::synthetic::{AudioScript, MIC_DEVICE_ID, Scenario, SyntheticPlatform};
use sc_record::voice::VoiceRecorder;

const MS: i64 = 1_000_000;

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("voice_over")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("create temp dir");
    d
}

fn platform(gaps: Vec<(i64, i64)>) -> Arc<SyntheticPlatform> {
    SyntheticPlatform::new(Scenario::new().mic(Some(AudioScript {
        rate: 48_000,
        channels: 1,
        buffer_frames: 480,
        beeps_ns: vec![],
        gaps,
        overlaps: vec![],
        clock_ppm: 0.0,
    })))
}

#[test]
fn a_voice_over_is_as_long_as_it_was_recorded_and_joins_the_project() {
    let dir = tmp("record");
    let p = platform(vec![(200 * MS, 100 * MS)]);
    let rec =
        VoiceRecorder::start(p.clone(), &voice_dir(&dir), MIC_DEVICE_ID, || {}).expect("start");
    let from = p.host_now().0;
    TakeNote {
        at_tl_ns: 0,
        rolled: Some((from, 0)),
    }
    .save(&dir)
    .expect("note");
    assert!(
        kept_take(&dir).is_some_and(|k| k.voice.is_some() && k.duration_ns.is_none()),
        "one cut off now would be offered"
    );
    std::thread::sleep(p.host_duration(800 * MS));
    let to = p.host_now().0;
    let v = rec.stop().expect("stop");
    let len = v.duration_ns.expect("length");
    let expected = to - v.first_host_ns;
    assert!((len - expected).abs() < 60 * MS, "{len} for {expected}");
    assert_eq!(VoiceFile::load(&voice_dir(&dir)), Some(v.clone()));

    let mut project = ProjectV1::new_recording(
        "p".into(),
        "t".into(),
        "now".into(),
        "0".into(),
        p.clock_kind(),
    );
    let file = v.path_in(&voice_dir(&dir)).expect("inside");
    let probe = p.decoder().probe(&file).expect("probe");
    assert!((probe.duration_ns.expect("length") - len).abs() < 20 * MS);
    project.recording.stop_host_ns = Some(project.recording.start_host_ns + 5000 * MS);
    let doc = timeline_doc(&project);
    let joined = join_voice(&project, &doc, 5000 * MS, &dir, &v, &file, 0, 0).expect("join");
    let project = ProjectV1::load(&dir).expect("saved");
    assert_eq!(project.sounds, joined.project.sounds);
    assert_eq!(project.sounds[0].track_id, project.sound_tracks[0].id);
    assert!(!file.exists(), "it moved");
    assert!(project.missing_files(&dir).is_empty());
}

#[test]
fn a_discarded_voice_over_leaves_nothing() {
    let dir = tmp("discard");
    let p = platform(vec![]);
    let rec = VoiceRecorder::start(p, &voice_dir(&dir), MIC_DEVICE_ID, || {}).expect("start");
    rec.discard();
    assert!(!voice_dir(&dir).exists());
}

#[test]
fn a_microphone_that_is_not_there_is_an_error() {
    let dir = tmp("none");
    let p = platform(vec![]);
    assert!(VoiceRecorder::start(p, &voice_dir(&dir), "nope", || {}).is_err());
}
