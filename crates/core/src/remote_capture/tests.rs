use std::path::{Path, PathBuf};

use serde_json::Value;

use super::*;
use crate::ClockKind;
use crate::project::ProjectV1;

const MS: i64 = 1_000_000;
const S: i64 = 1_000_000_000;
const START: i64 = 1_000 * S;
const PHONE: &str = "3c9e7b2a-1f4d-4a8e-b6c5-0d2e4f6a8b1c";
const GOLDEN: &str = include_str!("../../tests/fixtures/capture_v1.json");

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!(
            "sc-remote-capture-{name}-{}-{}",
            std::process::id(),
            crate::ids::new_id()
        ));
        std::fs::create_dir_all(&d).expect("create temp dir");
        Tmp(d)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn golden() -> CaptureManifest {
    let x = Extra::new;
    CaptureManifest {
        v: 1,
        session: "5f1c2a9e0b7d4c31".into(),
        mac_device_id: "8d0f6c1e-2b7a-4e55-9c3d-6a1b2c3d4e5f".into(),
        start_mac_ns: START,
        stop_mac_ns: Some(1_093_500_000_000),
        pauses_mac: vec![
            [1_020_000_000_000, 1_025_000_000_000],
            [1_050_000_000_000, 1_052_500_000_000],
        ],
        device: CaptureDevice {
            name: "iPhone".into(),
            model: "iPhone16,1".into(),
            id: PHONE.into(),
            extra: x(),
        },
        tracks: vec![
            CaptureTrack {
                kind: TrackKind::Camera,
                file: "tracks/camera.mov".into(),
                codec: "hevc".into(),
                first_sample_rec_ns: 12 * MS,
                duration_ns: 93_488 * MS,
                video: Some(CaptureVideo {
                    width: 1920,
                    height: 1080,
                    fps: 30,
                    extra: x(),
                }),
                audio: None,
                health: CaptureHealth {
                    frames: 2580,
                    dropped: 1,
                    extra: x(),
                },
                extra: x(),
            },
            CaptureTrack {
                kind: TrackKind::Mic,
                file: "tracks/mic.m4a".into(),
                codec: "aac".into(),
                first_sample_rec_ns: 3 * MS,
                duration_ns: 93_497 * MS,
                video: None,
                audio: Some(CaptureAudio {
                    sample_rate: 48_000,
                    channels: 1,
                    extra: x(),
                }),
                health: CaptureHealth {
                    frames: 4031,
                    dropped: 0,
                    extra: x(),
                },
                extra: x(),
            },
        ],
        applied: vec![
            AppliedSync {
                at_phone_ns: 6_999_950_000_000,
                at_mac_ns: 999_950_000_000,
                slope: 0.99996,
                extra: x(),
            },
            AppliedSync {
                at_phone_ns: 7_045_000_000_000,
                at_mac_ns: 1_044_998_200_000,
                slope: 0.999_958_2,
                extra: x(),
            },
        ],
        ended: "stopped".into(),
        extra: x(),
    }
}

#[test]
fn the_golden_capture_reads_and_writes_back_the_same() {
    let m: CaptureManifest = serde_json::from_str(GOLDEN).expect("golden parses");
    assert_eq!(m, golden());
    let golden_v: Value = serde_json::from_str(GOLDEN).expect("json");
    assert_eq!(serde_json::to_value(&m).expect("serializes"), golden_v);
    let mut pretty = serde_json::to_string_pretty(&golden()).expect("serializes");
    pretty.push('\n');
    assert_eq!(
        pretty,
        GOLDEN.replace("\r\n", "\n"),
        "field order and spelling are the contract (a Windows checkout may add CRs)"
    );
}

#[test]
fn unknown_capture_fields_survive_and_optional_ones_may_be_missing() {
    let mut v: Value = serde_json::from_str(GOLDEN).expect("json");
    v["future"] = serde_json::json!(1);
    v["tracks"][0]["future"] = serde_json::json!("x");
    let o = v.as_object_mut().expect("object");
    o.remove("stop_mac_ns");
    o.remove("pauses_mac");
    o.remove("applied");
    let m: CaptureManifest = serde_json::from_value(v).expect("parses");
    assert_eq!(m.stop_mac_ns, None);
    assert!(m.pauses_mac.is_empty() && m.applied.is_empty());
    let out = serde_json::to_value(&m).expect("serializes");
    assert_eq!(out["future"], 1);
    assert_eq!(out["tracks"][0]["future"], "x");
}

fn entry(mic: bool, camera: bool) -> RemoteCapture {
    RemoteCapture {
        device_id: PHONE.into(),
        device_name: "iPhone".into(),
        model: "iPhone16,1".into(),
        session: "5f1c2a9e0b7d4c31".into(),
        mic,
        camera,
        lens: camera.then(|| "front".to_string()),
        state: RemoteCaptureState::Pending,
        tracks: Vec::new(),
        ended: None,
        sync: None,
        extra: Extra::new(),
    }
}

#[test]
fn a_project_keeps_its_remote_captures_and_omits_none() {
    let mut p = ProjectV1::new_recording(
        "id".into(),
        "t".into(),
        String::new(),
        String::new(),
        ClockKind::MachHost,
    );
    let v = serde_json::to_value(&p).expect("serializes");
    assert!(v["recording"].get("remote_captures").is_none());
    p.recording.remote_captures.push(entry(true, true));
    let v = serde_json::to_value(&p).expect("serializes");
    assert_eq!(v["recording"]["remote_captures"][0]["state"], "pending");
    assert_eq!(v["recording"]["remote_captures"][0]["lens"], "front");
    let back: ProjectV1 = serde_json::from_value(v).expect("parses");
    assert_eq!(back, p);
}

/// A finalized recording that started at `START` and has the Mac's own microphone `mic`,
/// and a capture folder with fake files for the golden manifest.
fn setup(name: &str, e: RemoteCapture) -> (Tmp, PathBuf, PathBuf) {
    let tmp = Tmp::new(name);
    let project = tmp.0.join("p.scproj");
    let capture = tmp.0.join("cap");
    std::fs::create_dir_all(project.join("tracks")).expect("mkdir");
    std::fs::create_dir_all(capture.join("tracks")).expect("mkdir");
    let mut p = ProjectV1::new_recording(
        "id".into(),
        "t".into(),
        String::new(),
        String::new(),
        ClockKind::MachHost,
    );
    p.state = ProjectState::Finalized;
    p.recording.start_host_ns = START;
    p.recording.stop_host_ns = Some(START + 93_500 * MS);
    p.recording.remote_captures.push(e);
    p.recording.tracks.push(Track {
        id: "mic".into(),
        kind: TrackKind::Mic,
        segment_id: None,
        file: "tracks/mic.mov".into(),
        container: "mov_fragmented".into(),
        codec: "aac".into(),
        first_sample_offset_ns: 0,
        duration_ns: None,
        video: None,
        audio: None,
        device: None,
        health: TrackHealth {
            frames: 0,
            dropped: 0,
            writer_not_ready: 0,
            gaps: Vec::new(),
            extra: Extra::new(),
        },
        fragment_interval_s: 1.0,
        take: None,
        extra: Extra::new(),
    });
    std::fs::write(project.join("tracks/mic.mov"), b"mac mic").expect("write");
    p.save(&project).expect("save");
    std::fs::write(capture.join("tracks/camera.mov"), b"phone camera").expect("write");
    std::fs::write(capture.join("tracks/mic.m4a"), b"phone mic").expect("write");
    write_manifest(&capture, &golden());
    (tmp, project, capture)
}

fn write_manifest(capture: &Path, m: &CaptureManifest) {
    std::fs::write(
        capture.join(CAPTURE_FILE),
        serde_json::to_vec_pretty(m).expect("json"),
    )
    .expect("write");
}

/// Phone = Mac + 6000 s exactly, while the phone's live mapping thought the Mac 30 ms later.
fn thirty_ms_late(capture: &Path) -> ClockFit {
    let mut m = golden();
    m.applied = vec![AppliedSync {
        at_phone_ns: START + 6_000 * S,
        at_mac_ns: START + 30 * MS,
        slope: 1.0,
        extra: Extra::new(),
    }];
    write_manifest(capture, &m);
    ClockFit {
        anchor_mac_ns: START,
        offset_ns: 6_000 * S,
        skew: 0.0,
        rtt_ns: 4 * MS,
        residual_ns: 300_000,
        bursts: 7,
    }
}

fn origin(_: &Path, t: &CaptureTrack) -> Result<i64> {
    Ok(if t.kind == TrackKind::Mic { 3 * MS } else { 0 })
}

#[test]
fn the_phone_becomes_the_camera_and_a_second_microphone() {
    let (_tmp, project, capture) = setup("both", entry(true, true));
    let fit = thirty_ms_late(&capture);
    let r = merge_capture(&project, &capture, Some(&fit), &origin).expect("merge");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    let ids: Vec<&str> = r.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["camera", "mic-2"]);
    for t in &r.tracks {
        assert_eq!(t.correction_ns, -30 * MS);
        assert!(t.residual_ns <= 1);
    }

    let p = ProjectV1::load(&project).expect("load");
    assert!(p.missing_files(&project).is_empty());
    assert!(!capture.join("tracks/camera.mov").exists());
    let cam = p
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "camera")
        .expect("camera");
    assert_eq!(cam.kind, TrackKind::Camera);
    assert_eq!(cam.file, "tracks/camera.mov");
    assert_eq!(cam.first_sample_offset_ns, -30 * MS);
    assert_eq!(cam.duration_ns, Some(93_488 * MS));
    assert_eq!(cam.take, None);
    let dev = cam.device.as_ref().expect("device");
    assert_eq!(dev.unique_id, format!("sc-link:{PHONE}"));
    assert_eq!(dev.model_id.as_deref(), Some("iPhone16,1"));
    assert_eq!(cam.video.as_ref().map(|v| v.size_px.w), Some(1920));
    let mic = p
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "mic-2")
        .expect("mic");
    assert_eq!(mic.file, "tracks/mic-2.m4a");
    assert_eq!(mic.first_sample_offset_ns, 3 * MS - 30 * MS);
    assert_eq!(mic.audio.as_ref().map(|a| a.sample_rate), Some(48_000));
    assert!(!p.audio_mix["mic-2"].muted);

    assert_eq!(p.camera_layout.overlays[0].id, "cam0");
    assert_eq!(p.camera_layout.overlays[0].track_id, "camera");
    let e = &p.recording.remote_captures[0];
    assert_eq!(e.state, RemoteCaptureState::Merged);
    assert_eq!(e.tracks, ["camera", "mic-2"]);
    assert_eq!(e.ended.as_deref(), Some("stopped"));
    let sync = e.sync.as_ref().expect("sync");
    assert_eq!(sync.correction_ns, -30 * MS);
    assert_eq!(sync.offset_ns, 6_000 * S);
    assert_eq!(sync.bursts, 7);

    let again = merge_capture(&project, &capture, Some(&fit), &origin);
    assert!(matches!(again, Err(Error::Invalid(_))), "already merged");
}

#[test]
fn a_merge_after_a_crash_leaves_no_second_copy() {
    let (_tmp, project, capture) = setup("crash", entry(true, true));
    let fit = thirty_ms_late(&capture);
    for (from, to) in [
        ("tracks/camera.mov", "camera.mov"),
        ("tracks/mic.m4a", "mic-2.m4a"),
    ] {
        let to = project.join("tracks").join(to);
        std::fs::hard_link(capture.join(from), to).expect("link");
    }
    let r = merge_capture(&project, &capture, Some(&fit), &origin).expect("merge");
    let ids: Vec<&str> = r.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["camera", "mic-2"]);
    let p = ProjectV1::load(&project).expect("load");
    assert!(p.missing_files(&project).is_empty());
    assert!(!project.join("tracks/mic-3.m4a").exists());
}

#[test]
fn a_camera_only_phone_keeps_its_sound_as_a_muted_backup() {
    let (_tmp, project, capture) = setup("camera_only", entry(false, true));
    let r = merge_capture(&project, &capture, None, &origin).expect("merge");
    assert!(r.tracks.iter().all(|t| t.correction_ns == 0));
    let p = ProjectV1::load(&project).expect("load");
    assert!(p.audio_mix["mic-2"].muted);
    assert_eq!(
        p.recording
            .tracks
            .iter()
            .find(|t| t.id == "camera")
            .map(|t| t.first_sample_offset_ns),
        Some(0)
    );
    assert_eq!(p.recording.remote_captures[0].sync, None);
}

#[test]
fn a_mic_only_phone_adds_no_picture() {
    let (_tmp, project, capture) = setup("mic_only", entry(true, false));
    let r = merge_capture(&project, &capture, None, &origin).expect("merge");
    assert_eq!(r.tracks.len(), 1);
    assert_eq!(r.warnings.len(), 1);
    let p = ProjectV1::load(&project).expect("load");
    assert!(
        p.recording
            .tracks
            .iter()
            .all(|t| t.kind != TrackKind::Camera)
    );
    assert!(p.camera_layout.overlays.is_empty());
    assert!(
        capture.join("tracks/camera.mov").exists(),
        "left where it was"
    );
}

#[test]
fn an_existing_cam0_for_the_phone_camera_is_kept() {
    let (_tmp, project, capture) = setup("keys", entry(true, true));
    let mut p = ProjectV1::load(&project).expect("load");
    let mut key = CameraKey::default_placement();
    key.mirror = true;
    p.camera_layout.overlays.push(CameraOverlay {
        quarter_turns: 0,
        look: None,
        cutout: None,
        id: "cam0".into(),
        track_id: "camera".into(),
        keyframes: vec![key.clone()],
        extra: Extra::new(),
    });
    p.save(&project).expect("save");
    merge_capture(&project, &capture, None, &origin).expect("merge");
    let p = ProjectV1::load(&project).expect("load");
    assert_eq!(p.camera_layout.overlays.len(), 1);
    assert_eq!(p.camera_layout.overlays[0].keyframes, vec![key]);
}

#[test]
fn a_capture_of_another_recording_is_refused() {
    let (_tmp, project, capture) = setup("mismatch", entry(true, true));
    let mut m = golden();
    m.start_mac_ns += 1;
    write_manifest(&capture, &m);
    let before = std::fs::read(project.join("project.json")).expect("read");
    let r = merge_capture(&project, &capture, None, &origin);
    assert!(matches!(r, Err(Error::Invalid(_))), "{r:?}");
    assert_eq!(
        std::fs::read(project.join("project.json")).expect("read"),
        before
    );
    assert!(capture.join("tracks/camera.mov").exists());

    let mut m = golden();
    m.session = "other".into();
    write_manifest(&capture, &m);
    assert!(matches!(
        merge_capture(&project, &capture, None, &origin),
        Err(Error::Invalid(_))
    ));
    let mut m = golden();
    m.device.id = "someone-else".into();
    write_manifest(&capture, &m);
    assert!(matches!(
        merge_capture(&project, &capture, None, &origin),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn a_failed_move_puts_everything_back() {
    let (_tmp, project, capture) = setup("rollback", entry(true, true));
    std::fs::remove_file(capture.join("tracks/mic.m4a")).expect("remove");
    let before = std::fs::read(project.join("project.json")).expect("read");
    let r = merge_capture(&project, &capture, None, &origin);
    assert!(r.is_err());
    assert!(capture.join("tracks/camera.mov").exists(), "moved back");
    assert!(!project.join("tracks/camera.mov").exists());
    assert_eq!(
        std::fs::read(project.join("project.json")).expect("read"),
        before
    );
}

#[test]
fn a_capture_that_escapes_its_folder_is_refused() {
    let (_tmp, project, capture) = setup("escape", entry(true, true));
    let mut m = golden();
    m.tracks[1].file = "../p.scproj/tracks/mic.mov".into();
    write_manifest(&capture, &m);
    assert!(matches!(
        merge_capture(&project, &capture, None, &origin),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn drift_across_a_long_track_is_reported() {
    let (_tmp, project, capture) = setup("drift", entry(true, true));
    let mut m = golden();
    for t in &mut m.tracks {
        t.first_sample_rec_ns = 0;
        t.duration_ns = 600 * S;
    }
    m.applied = vec![AppliedSync {
        at_phone_ns: START + 6_000 * S,
        at_mac_ns: START,
        slope: 1.0,
        extra: Extra::new(),
    }];
    write_manifest(&capture, &m);
    let fit = ClockFit {
        anchor_mac_ns: START,
        offset_ns: 6_000 * S,
        skew: 100e-6,
        rtt_ns: 4 * MS,
        residual_ns: 0,
        bursts: 41,
    };
    let r = merge_capture(&project, &capture, Some(&fit), &origin).expect("merge");
    let cam = &r.tracks[0];
    assert!((cam.correction_ns + 30 * MS).abs() < MS, "{cam:?}");
    assert!((cam.residual_ns - 30 * MS).abs() < MS, "{cam:?}");
    assert_eq!(r.warnings.len(), 2, "{:?}", r.warnings);
}

#[test]
fn the_live_mapping_inverts_piece_by_piece() {
    let m = golden();
    let a = &m.applied[0];
    assert_eq!(m.live_phone_of_mac(a.at_mac_ns), Some(a.at_phone_ns));
    assert_eq!(
        m.live_phone_of_mac(a.at_mac_ns - S),
        Some(a.at_phone_ns - 1_000_040_002)
    );
    let b = &m.applied[1];
    assert_eq!(
        m.live_phone_of_mac(b.at_mac_ns + S),
        Some(b.at_phone_ns + 1_000_041_802)
    );
    let none = CaptureManifest {
        applied: Vec::new(),
        ..golden()
    };
    assert_eq!(none.live_phone_of_mac(START), None);
}
