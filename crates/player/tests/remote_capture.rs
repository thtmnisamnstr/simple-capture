//! A phone as the camera and microphone of a Mac recording (ADR-086): a synthetic Mac recording
//! with two pauses, a phone capture made from a synthetic camera-only recording's files with a
//! known live clock mapping, merged with a skewed clock fit, then played through the timeline.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::clocksync::{SyncSample, fit};
use sc_core::edit::Doc;
use sc_core::journal::StopReason;
use sc_core::project::{CameraKey, Extra, ProjectV1, TrackKind, Via};
use sc_core::remote_capture::{
    AppliedSync, CAPTURE_FILE, CaptureAudio, CaptureDevice, CaptureHealth, CaptureManifest,
    CaptureTrack, CaptureVideo, RemoteCapture, RemoteCaptureState, merge_capture,
};
use sc_geometry::SizePx;
use sc_platform::synthetic::{
    AudioScript, CAMERA_DEVICE_ID, MIC_DEVICE_ID, Scenario, ScreenScript, SyntheticPlatform,
    VideoScript, display_spec, read_code,
};
use sc_platform::{FrameBuffer, Platform, Resolution, SourceSpec, SystemAudioMode};
use sc_player::video::{TimelineVideo, main_camera_track};
use sc_record::{HealthSnapshot, Notice, RecordRequest, Session, SessionObserver, SessionState};

const MS: i64 = 1_000_000;
const S: i64 = 1_000_000_000;
const PHONE: &str = "3c9e7b2a-1f4d-4a8e-b6c5-0d2e4f6a8b1c";
/// The phone's clock: 7 s ahead of the Mac's and 40 ppm fast, from two minutes before the start.
const OFFSET: i64 = 7 * S;
const SKEW: f64 = 40e-6;
/// The phone's live mapping thought the Mac's clock 25 ms later than it was.
const LIVE_ERROR: i64 = 25 * MS;

struct Quiet;

impl SessionObserver for Quiet {
    fn on_state(&self, _: &SessionState) {}
    fn on_health(&self, _: &HealthSnapshot) {}
    fn on_notice(&self, _: &Notice) {}
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join("sc-remote-capture")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("create temp dir");
    d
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

fn request(dir: &Path, source: SourceSpec, mic: bool) -> RecordRequest {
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
        mic: mic.then(|| MIC_DEVICE_ID.into()),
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

struct Recorded {
    dir: PathBuf,
    start: i64,
    /// The host times `Session::pause` and `Session::resume` returned.
    pauses: Vec<(i64, i64)>,
}

/// Records for `spans_ms`, pausing for `pause_ms` between spans.
fn record(
    p: &Arc<SyntheticPlatform>,
    req: RecordRequest,
    spans_ms: &[i64],
    pause_ms: i64,
) -> Recorded {
    let remote = req.remote.clone();
    let dynp: Arc<dyn Platform> = p.clone();
    let s = Session::start(dynp, req, Arc::new(Quiet)).expect("start");
    let dir = s.project_dir().to_path_buf();
    let start = s.start_host_ns().expect("started");
    assert_eq!(
        ProjectV1::load(&dir)
            .expect("project.json while recording")
            .recording
            .remote_captures,
        remote,
        "the phones are listed from the start"
    );
    let mut pauses = Vec::new();
    for (i, ms) in spans_ms.iter().enumerate() {
        if i > 0 {
            let a = s.pause().expect("pause");
            std::thread::sleep(p.host_duration(pause_ms * MS));
            let b = s.resume().expect("resume");
            pauses.push((a, b));
        }
        std::thread::sleep(p.host_duration(ms * MS));
    }
    s.stop(StopReason::User).expect("stop");
    Recorded { dir, start, pauses }
}

fn true_phone(m: i64, anchor: i64) -> i64 {
    m + OFFSET + (SKEW * (m - anchor) as f64).round() as i64
}

/// Exact pings every 15 s from two minutes before `start` to a minute after.
fn pings(start: i64) -> Vec<SyncSample> {
    let anchor = start - 120 * S;
    (0..13)
        .flat_map(|b| {
            (0..8).map(move |i| {
                let t1 = anchor + b * 15 * S + i * 20 * MS;
                let t2 = true_phone(t1 + 2 * MS, anchor);
                SyncSample {
                    t1,
                    t2,
                    t3: t2 + 100_000,
                    t4: t1 + 4 * MS + 100_000,
                }
            })
        })
        .collect()
}

struct Phone {
    capture: PathBuf,
    /// Each camera frame's file time and frame index.
    frames: Vec<(i64, u32)>,
    mic_origin: i64,
    camera_end: i64,
    mic_end: i64,
}

/// A capture folder holding a camera-only recording's picture and sound, for a Mac recording
/// that started at `start`.
fn phone_capture(p: &Arc<SyntheticPlatform>, root: &Path, start: i64) -> Phone {
    let take = record(
        p,
        request(
            &root.join("phone"),
            SourceSpec::Camera {
                device: CAMERA_DEVICE_ID.into(),
            },
            true,
        ),
        &[2200],
        0,
    )
    .dir;
    let tp = ProjectV1::load(&take).expect("load take");
    let pic = tp
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Screen)
        .expect("picture");
    let mic = tp
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Mic)
        .expect("mic");
    let capture = root.join("capture");
    std::fs::create_dir_all(capture.join("tracks")).expect("mkdir");
    let cam_file = capture.join("tracks/camera.sctrk");
    let mic_file = capture.join("tracks/mic.sctrk");
    std::fs::rename(pic.path_in(&take).expect("in"), &cam_file).expect("move camera");
    std::fs::rename(mic.path_in(&take).expect("in"), &mic_file).expect("move mic");

    let decoder = p.decoder();
    let mut r = decoder.open_video(&cam_file).expect("open camera");
    let mut frames = Vec::new();
    while let Some(f) = r.next_frame().expect("frame") {
        frames.push((f.file_ns, identify(&f.frame)));
    }
    let mic_origin = decoder
        .open_audio(&mic_file, 48_000, 1)
        .expect("open mic")
        .first_sample_file_ns();
    let camera_end = frames.last().expect("frames").0;
    let mic_end = mic.duration_ns.expect("mic length");

    let anchor = start - 120 * S;
    let m = CaptureManifest {
        v: 1,
        session: "s1".into(),
        mac_device_id: "mac".into(),
        start_mac_ns: start,
        stop_mac_ns: None,
        pauses_mac: Vec::new(),
        device: CaptureDevice {
            name: "iPhone".into(),
            model: "iPhone16,1".into(),
            id: PHONE.into(),
            extra: Extra::new(),
        },
        tracks: vec![
            CaptureTrack {
                kind: TrackKind::Camera,
                file: "tracks/camera.sctrk".into(),
                codec: "sctrk".into(),
                first_sample_rec_ns: 0,
                duration_ns: camera_end,
                video: Some(CaptureVideo {
                    width: 320,
                    height: 240,
                    fps: 30,
                    extra: Extra::new(),
                }),
                audio: None,
                health: CaptureHealth {
                    frames: frames.len() as u64,
                    dropped: 0,
                    extra: Extra::new(),
                },
                extra: Extra::new(),
            },
            CaptureTrack {
                kind: TrackKind::Mic,
                file: "tracks/mic.sctrk".into(),
                codec: "sctrk".into(),
                first_sample_rec_ns: mic_origin,
                duration_ns: mic_end,
                video: None,
                audio: Some(CaptureAudio {
                    sample_rate: 48_000,
                    channels: 1,
                    extra: Extra::new(),
                }),
                health: CaptureHealth {
                    frames: 0,
                    dropped: 0,
                    extra: Extra::new(),
                },
                extra: Extra::new(),
            },
        ],
        applied: vec![AppliedSync {
            at_phone_ns: true_phone(start, anchor) + LIVE_ERROR,
            at_mac_ns: start,
            slope: 1.0,
            extra: Extra::new(),
        }],
        ended: "stopped".into(),
        extra: Extra::new(),
    };
    std::fs::write(
        capture.join(CAPTURE_FILE),
        serde_json::to_vec_pretty(&m).expect("json"),
    )
    .expect("write manifest");
    Phone {
        capture,
        frames,
        mic_origin,
        camera_end,
        mic_end,
    }
}

fn identify(f: &FrameBuffer) -> u32 {
    let mut code = None;
    f.0.with_nv12(&mut |v| code = read_code(&v)).expect("nv12");
    code.expect("frame code").index
}

/// What the live mapping got wrong at recording time `rec`: `F⁻¹(h) − L(h)` worked out by hand.
/// `L(h) = start + h − phone(start) − LIVE_ERROR`, so for the true Mac time `m` of `h`,
/// `L(h) = m − LIVE_ERROR + SKEW·(m − start)`.
fn expected_correction(rec: i64) -> i64 {
    LIVE_ERROR - (SKEW * rec as f64).round() as i64
}

/// A Mac recording with the phone as its camera, and as its microphone when `phone_mic`
/// (otherwise the Mac's microphone).
fn mac_request(root: &Path, phone_mic: bool) -> RecordRequest {
    let mut req = request(root, display_spec("main", None), !phone_mic);
    req.keys_without_camera = true;
    req.camera_key = Some(CameraKey::default_placement());
    req.remote = vec![RemoteCapture {
        device_id: PHONE.into(),
        device_name: "iPhone".into(),
        model: "iPhone16,1".into(),
        session: "s1".into(),
        mic: phone_mic,
        camera: true,
        lens: Some("front".into()),
        state: RemoteCaptureState::Pending,
        tracks: Vec::new(),
        ended: None,
        sync: None,
        extra: Extra::new(),
    }];
    req
}

fn merge(p: &Arc<SyntheticPlatform>, project: &Path, phone: &Phone, start: i64) {
    let decoder = p.decoder();
    let f = fit(&pings(start)).expect("fit");
    assert!((f.skew_ppm() - 40.0).abs() < 0.5, "{f:?}");
    let origin = |path: &Path, t: &CaptureTrack| -> sc_core::Result<i64> {
        Ok(match &t.audio {
            Some(a) => decoder
                .open_audio(path, a.sample_rate, a.channels)
                .map_err(|e| sc_core::Error::Other(e.to_string()))?
                .first_sample_file_ns(),
            None => 0,
        })
    };
    let r = merge_capture(project, &phone.capture, Some(&f), &origin).expect("merge");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn the_phone_is_the_camera_and_the_microphone_of_a_paused_recording() {
    let root = tmp("both");
    let p = platform();
    let mac = record(&p, mac_request(&root, true), &[500, 500, 500], 250);
    let project = mac.dir;
    let before = ProjectV1::load(&project).expect("load");
    let start = before.recording.start_host_ns;
    assert_eq!(mac.start, start);
    let saved: Vec<(i64, i64)> = before
        .recording
        .pauses
        .iter()
        .map(|x| (x.start_host_ns, x.end_host_ns))
        .collect();
    assert_eq!(mac.pauses, saved, "pause and resume return the saved times");
    assert_eq!(before.camera_layout.overlays.len(), 1);
    assert_eq!(before.camera_layout.overlays[0].track_id, "camera");
    let mut v =
        TimelineVideo::open(&before, &project, p.decoder(), Doc::of(&before)).expect("open");
    assert!(
        v.compose(100 * MS, SizePx { w: 320, h: 180 })
            .expect("compose")
            .camera
            .is_none(),
        "no camera until the phone's recording is merged"
    );
    let phone = phone_capture(&p, &root, start);
    merge(&p, &project, &phone, start);

    let after = ProjectV1::load(&project).expect("load");
    assert!(after.missing_files(&project).is_empty());
    let doc = Doc::of(&after);
    assert_eq!(main_camera_track(&after, &doc).as_deref(), Some("camera"));
    let cam = after
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "camera")
        .expect("camera");
    assert_eq!(cam.kind, TrackKind::Camera);
    assert_eq!(
        cam.device.as_ref().map(|d| d.unique_id.as_str()),
        Some(format!("sc-link:{PHONE}").as_str())
    );
    let cam_fix = expected_correction(phone.camera_end / 2);
    assert!(
        (cam.first_sample_offset_ns - cam_fix).abs() <= MS,
        "{}",
        cam.first_sample_offset_ns
    );

    let mic = after
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Mic)
        .expect("the phone's microphone");
    assert_eq!(mic.id, "mic-2");
    let want = phone.mic_origin + expected_correction(phone.mic_origin + phone.mic_end / 2);
    assert!(
        (mic.first_sample_offset_ns - want).abs() <= MS,
        "mic at {} ns, expected {want} ns",
        mic.first_sample_offset_ns
    );
    assert!(
        !after.audio_mix["mic-2"].muted,
        "the phone is the microphone"
    );

    let mut v = TimelineVideo::open(&after, &project, p.decoder(), doc).expect("open");
    let mut cut = 0;
    for pause in &after.recording.pauses {
        let a = pause.start_host_ns - start;
        let b = pause.end_host_ns - start;
        cut += b - a;
        let rec = b + 120 * MS;
        let c = v
            .compose(rec - cut, SizePx { w: 320, h: 180 })
            .expect("compose");
        assert_eq!(c.rec_ns, rec, "the timeline skips the pause");
        let shown = identify(&c.camera.as_ref().expect("the phone's camera is shown").0);
        let file_t = rec - cam.first_sample_offset_ns;
        let want = phone
            .frames
            .iter()
            .rev()
            .find(|(t, _)| *t <= file_t)
            .expect("a frame by then")
            .1;
        assert_eq!(shown, want, "the phone frame at recording time {rec} ns");
    }
}

#[test]
fn a_phone_camera_with_the_mac_microphone_keeps_its_sound_muted() {
    let root = tmp("camera_only");
    let p = platform();
    let mac = record(&p, mac_request(&root, false), &[500, 500], 250);
    let (project, start) = (mac.dir, mac.start);
    let phone = phone_capture(&p, &root, start);
    merge(&p, &project, &phone, start);
    let after = ProjectV1::load(&project).expect("load");
    assert!(!after.audio_mix["mic"].muted, "the Mac's microphone plays");
    assert!(
        after.audio_mix["mic-2"].muted,
        "the phone's is a muted backup"
    );
    assert_eq!(
        main_camera_track(&after, &Doc::of(&after)).as_deref(),
        Some("camera")
    );
}

#[test]
fn a_stand_in_shows_the_phone_camera_until_the_merge_and_follows_its_keys() {
    let root = tmp("stand_in");
    let p = platform();
    let mac = record(&p, mac_request(&root, false), &[500], 250);
    let (project, start) = (mac.dir, mac.start);
    let before = ProjectV1::load(&project).expect("load");
    let doc = Doc::of(&before);
    assert_eq!(main_camera_track(&before, &doc).as_deref(), Some("camera"));
    let canvas = SizePx { w: 320, h: 180 };
    let still = FrameBuffer(Arc::new(sc_platform::CpuNv12Frame::black(
        SizePx { w: 64, h: 64 },
        false,
    )));
    let mut v = TimelineVideo::open(&before, &project, p.decoder(), doc.clone()).expect("open");
    v.set_camera_stand_in(Some(still.clone()));
    let c = v.compose(100 * MS, canvas).expect("compose");
    let (shown, placement) = c.camera.as_ref().expect("the stand-in is shown");
    assert_eq!(shown.0.size(), SizePx { w: 64, h: 64 });
    assert!(c.camera_stand_in, "the editor labels it as the phone's");
    let keys = &before.camera_layout.overlays[0].keyframes;
    assert!(!keys.is_empty(), "keys recorded without a camera");
    assert_eq!(
        Some(placement),
        sc_core::camera::camera_at(keys, c.rec_ns).as_ref()
    );
    assert_eq!(c.camera_overlay.as_deref(), Some("cam0"));
    let at = c.camera_dst(canvas).expect("a bubble to drag");

    let mut moved = keys[0].clone();
    moved.center_norm = sc_geometry::PointF { x: 0.25, y: 0.3 };
    let lim = sc_core::edit::Limits {
        rec_len_ns: i64::MAX / 4,
        ..Default::default()
    };
    let op = sc_core::edit::EditOp::SetCameraKey {
        overlay_id: "cam0".into(),
        key: moved,
    };
    let dragged = sc_core::edit::apply(&doc, &op, &lim).expect("set_camera_key");
    v.set_doc(dragged);
    let c2 = v.compose(100 * MS, canvas).expect("compose");
    let to = c2.camera_dst(canvas).expect("still shown");
    assert!(to.x < at.x, "dragged left: {at:?} → {to:?}");

    v.set_camera_stand_in(None);
    assert!(
        v.compose(100 * MS, canvas)
            .expect("compose")
            .camera
            .is_none(),
        "no stand-in, no camera, as before"
    );

    let phone = phone_capture(&p, &root, start);
    merge(&p, &project, &phone, start);
    let after = ProjectV1::load(&project).expect("load");
    let mut v = TimelineVideo::open(&after, &project, p.decoder(), Doc::of(&after)).expect("open");
    v.set_camera_stand_in(Some(still));
    let c = v.compose(100 * MS, canvas).expect("compose");
    let (shown, _) = c.camera.as_ref().expect("the phone's camera");
    assert!(!c.camera_stand_in);
    assert_ne!(
        shown.0.size(),
        SizePx { w: 64, h: 64 },
        "the merged camera, not the stand-in"
    );
}

/// "Record without <iPhone>" (ADR-089): the phone left out as the camera, another phone still the
/// microphone. Nothing waits for a phone camera and no overlay points at its track.
#[test]
fn a_recording_without_the_phone_camera_points_no_overlay_at_it() {
    let root = tmp("without");
    let p = platform();
    let mut req = mac_request(&root, true);
    req.remote[0].camera = false;
    req.remote[0].lens = None;
    req.keys_without_camera = false;
    let mac = record(&p, req, &[300], 0);
    let project = ProjectV1::load(&mac.dir).expect("load");
    assert!(project.recording.remote_captures.iter().all(|r| !r.camera));
    assert!(
        project.camera_layout.overlays.is_empty(),
        "{:?}",
        project.camera_layout.overlays
    );
    assert_eq!(main_camera_track(&project, &Doc::of(&project)), None);
}
