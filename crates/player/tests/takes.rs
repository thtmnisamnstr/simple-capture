//! Camera takes (ADR-080): the camera lane shows each clip's own camera, at the take's own
//! time, and each take's microphone plays only under that take's clips.

#[path = "../../decode/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::{MS, SegSpec, TempDir, every, identify, project, write_audio, write_segments};
use sc_core::edit::{Doc, EditOp, Limits, apply};
use sc_core::join::Part;
use sc_core::project::{
    CameraKey, CameraOverlay, Clip, Edl, Extra, ProjectV1, Speed, Track, TrackHealth, TrackKind,
    Transition,
};
use sc_core::time::HostTime;
use sc_geometry::SizePx;
use sc_platform::synthetic::{FrameCode, SctrkDecoder, SctrkWriterFactory, coded_frame};
use sc_platform::{FrameBuffer, StreamTag, VideoCodec, VideoFrame, VideoWriterSpec, WriterFactory};
use sc_player::audio::TimelineAudio;
use sc_player::video::{Show, TimelineVideo};

const RATE: u32 = 48_000;

fn clip(a_ms: i64, b_ms: i64) -> Clip {
    Clip {
        fx: Default::default(),
        id: sc_core::ids::new_id(),
        src_in_rec_ns: a_ms * MS,
        src_out_rec_ns: b_ms * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Extra::new(),
    }
}

/// A camera track whose frames carry `tag` and their own time, every 10 ms up to `end_ms`.
fn camera(dir: &TempDir, p: &mut ProjectV1, id: &str, tag: u32, end_ms: i64, take: bool) {
    let file = format!("tracks/{id}.sctrk");
    let size = SizePx { w: 320, h: 180 };
    let mut w = SctrkWriterFactory
        .video(
            &dir.path().join(&file),
            &VideoWriterSpec {
                size,
                fps: 100,
                codec: VideoCodec::Hevc,
                keyframe_interval_s: 1.0,
                fragment_interval_s: 1.0,
                bits_per_pixel: 0.1,
            },
        )
        .expect("writer");
    for (i, ms) in (0..end_ms).step_by(10).enumerate() {
        let f = coded_frame(
            size,
            FrameCode {
                source_hash: tag + 1,
                index: i as u32,
                pts_ms: ms as u32,
            },
            false,
        );
        w.append_video(
            &VideoFrame {
                stream: StreamTag(u64::from(tag)),
                pts: HostTime(0),
                size,
                content_rect_pt: None,
                content_scale: None,
                buffer: FrameBuffer(Arc::new(f)),
            },
            ms * MS,
        )
        .expect("frame");
    }
    w.finish(Some(end_ms * MS)).expect("finish");
    p.recording.tracks.push(Track {
        id: id.into(),
        kind: TrackKind::Camera,
        segment_id: None,
        file,
        container: "sctrk".into(),
        codec: "sctrk".into(),
        first_sample_offset_ns: 0,
        duration_ns: Some(end_ms * MS),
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
        take: take.then(|| id.to_string()),
        extra: Extra::new(),
    });
    if !take {
        p.camera_layout.overlays.push(CameraOverlay {
            quarter_turns: 0,
            look: None,
            cutout: None,
            id: "cam0".into(),
            track_id: id.into(),
            keyframes: vec![CameraKey::default_placement()],
            extra: Extra::new(),
        });
    }
}

/// A microphone whose sample `i` is `base + i / 1e6`.
fn mic(dir: &TempDir, p: &mut ProjectV1, id: &str, base: f32, len_ms: i64, take: Option<&str>) {
    let n = (len_ms * 48) as usize;
    let ramp: Vec<f32> = (0..n).map(|i| base + i as f32 / 1e6).collect();
    write_audio(dir.path(), p, id, RATE, 1, 0, &ramp);
    if let Some(t) = p.recording.tracks.last_mut() {
        t.take = take.map(str::to_string);
    }
}

fn add_take(doc: &Doc, p: &ProjectV1, take: &str, at_ms: i64, a_ms: i64, b_ms: i64) -> Doc {
    apply(
        doc,
        &EditOp::AddCameraTake {
            fx: Default::default(),
            track_id: take.into(),
            at_tl_ns: at_ms * MS,
            src_in_rec_ns: a_ms * MS,
            src_out_rec_ns: b_ms * MS,
            key: None,
            speed: None,
            muted: false,
        },
        &Limits::for_project(p, doc),
    )
    .expect("add take")
}

/// A 1 s recording with its own camera (tag 10) and microphone (base 0), and two takes:
/// `camera-2` (tag 20, microphone base 0.2) and `camera-3` (tag 30, microphone base 0.4).
fn setup() -> (TempDir, ProjectV1, Doc) {
    let dir = TempDir::new("takes");
    let mut p = project();
    write_segments(
        dir.path(),
        &mut p,
        &[SegSpec::new(0, 0, 1000, every(10, 0, 1000))],
    );
    p.recording.stop_host_ns = Some(1000 * MS);
    camera(&dir, &mut p, "camera", 10, 1000, false);
    mic(&dir, &mut p, "mic", 0.0, 1000, None);
    camera(&dir, &mut p, "camera-2", 20, 600, true);
    mic(&dir, &mut p, "mic-2", 0.2, 600, Some("camera-2"));
    camera(&dir, &mut p, "camera-3", 30, 600, true);
    mic(&dir, &mut p, "mic-3", 0.4, 600, Some("camera-3"));
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 1000)];
    (dir, p, doc)
}

fn camera_at(v: &mut TimelineVideo, ms: i64) -> Option<(u32, i64)> {
    let c = v
        .compose(ms * MS, SizePx { w: 320, h: 180 })
        .expect("compose");
    c.scene.camera.map(|(f, _)| identify(&f))
}

#[test]
fn each_camera_clip_shows_its_own_camera_at_its_own_time() {
    let (dir, p, doc) = setup();
    let doc = add_take(&doc, &p, "camera-2", 200, 100, 400);
    let doc = add_take(&doc, &p, "camera-3", 600, 0, 200);
    let mut v =
        TimelineVideo::open(&p, dir.path(), Arc::new(SctrkDecoder), doc.clone()).expect("open");
    assert_eq!(
        camera_at(&mut v, 100),
        Some((10, 100)),
        "the recording's camera"
    );
    assert_eq!(camera_at(&mut v, 250), Some((20, 150)), "take 2, 50 ms in");
    assert_eq!(
        camera_at(&mut v, 550),
        Some((10, 550)),
        "back to the recording"
    );
    assert_eq!(camera_at(&mut v, 700), Some((30, 100)), "take 3");
    assert_eq!(camera_at(&mut v, 900), Some((10, 900)));
    let c = v
        .compose(250 * MS, SizePx { w: 320, h: 180 })
        .expect("compose");
    assert_eq!(c.camera_overlay.as_deref(), Some("camera-2"));
    assert_eq!(c.camera_rec_ns, Some(150 * MS));

    let take3 = doc
        .camera_clips()
        .clips
        .iter()
        .find(|c| c.source.as_deref() == Some("camera-3"))
        .expect("take 3 clip")
        .id
        .clone();
    let doc = apply(
        &doc,
        &EditOp::DeleteClips { ids: vec![take3] },
        &Limits::for_project(&p, &doc),
    )
    .expect("delete");
    v.set_doc(doc);
    assert_eq!(camera_at(&mut v, 700), None, "a deleted take leaves a gap");
}

/// The value at each 10 ms mark between `from_ms` and `to_ms`, away from the cut fades.
fn heard(a: &mut TimelineAudio, total_ms: i64) -> Vec<f32> {
    let frames = (total_ms * 48) as usize;
    let mut out = vec![f32::NAN; frames * 2];
    a.read(&mut out).expect("read");
    out.as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

#[test]
fn a_take_mic_plays_only_under_its_own_clips() {
    let (dir, p, doc) = setup();
    let doc = add_take(&doc, &p, "camera-2", 200, 100, 400);
    let doc = add_take(&doc, &p, "camera-3", 600, 0, 200);
    let mut a = TimelineAudio::new(
        Arc::new(p.clone()),
        dir.path(),
        Arc::new(SctrkDecoder),
        doc,
        RATE,
    );
    let out = heard(&mut a, 1000);
    let at = |ms: i64| out[(ms * 48) as usize];
    let near = |got: f32, want: f32| (got - want).abs() < 1e-4;
    assert!(
        near(at(100), 100.0 * 48.0 / 1e6),
        "the recording's mic: {}",
        at(100)
    );
    assert!(
        near(at(250), 0.2 + 150.0 * 48.0 / 1e6),
        "take 2's mic alone at its own time: {}",
        at(250)
    );
    assert!(near(at(550), 550.0 * 48.0 / 1e6), "back: {}", at(550));
    assert!(
        near(at(700), 0.4 + 100.0 * 48.0 / 1e6),
        "take 3: {}",
        at(700)
    );
    assert!(near(at(900), 900.0 * 48.0 / 1e6), "{}", at(900));
}

#[test]
fn take_mics_stay_silent_while_the_camera_is_linked() {
    let (dir, p, doc) = setup();
    let mut a = TimelineAudio::new(
        Arc::new(p.clone()),
        dir.path(),
        Arc::new(SctrkDecoder),
        doc,
        RATE,
    );
    let out = heard(&mut a, 500);
    let v = out[(300 * 48) as usize];
    assert!(
        (v - 300.0 * 48.0 / 1e6).abs() < 1e-4,
        "only the recording's mic: {v}"
    );
}

#[test]
fn a_project_whose_only_sound_is_a_take_still_has_sound() {
    let dir = TempDir::new("takes-only");
    let mut p = project();
    mic(&dir, &mut p, "mic-2", 0.2, 100, Some("camera-2"));
    assert!(sc_player::audio::audio_track_ids(&p).is_empty());
    p.edl.clips = vec![clip(0, 100)];
    assert!(!sc_player::audio::has_audio(&p), "the take is not used");
    p.camera_edl = Some(Edl {
        clips: vec![Clip {
            source: Some("camera-2".into()),
            ..clip(0, 100)
        }],
        extra: Extra::new(),
    });
    assert!(sc_player::audio::has_audio(&p));
    let doc = Doc::of(&p);
    let mut a = TimelineAudio::new(Arc::new(p), dir.path(), Arc::new(SctrkDecoder), doc, RATE);
    let out = heard(&mut a, 100);
    assert!((out[48 * 50] - (0.2 + 50.0 * 48.0 / 1e6)).abs() < 1e-4);
}

#[test]
fn the_screen_goes_above_the_camera_in_a_tall_frame_only() {
    let (dir, p, mut doc) = setup();
    doc.output.canvas.screen_above = Some(0.5);
    let mut v =
        TimelineVideo::open(&p, dir.path(), Arc::new(SctrkDecoder), doc.clone()).expect("open");
    let tall = SizePx { w: 540, h: 960 };
    let f = v.compose(500 * MS, tall).expect("compose");
    let panel = f.camera_panel.expect("the camera has the lower half");
    assert_eq!((panel.x, panel.y, panel.w, panel.h), (0, 480, 540, 480));
    let screen = f.placed.expect("the screen").dst;
    assert_eq!(screen.w, 540);
    assert!(
        screen.y > 0 && screen.y + screen.h as i32 <= 480,
        "{screen:?}"
    );
    assert_eq!(f.camera_dst(tall), None, "no bubble to drag");
    let bg = v.background(tall).expect("background");
    let layers = f.layers();
    let camera = f.job(&bg, None, &layers).camera.expect("a camera");
    assert_eq!(camera.dst, panel);
    assert_eq!((camera.src.w, camera.src.h), (203, 180), "not stretched");
    assert_eq!((camera.radius_px, camera.shadow), (0, 0));

    let wide = v.compose(500 * MS, SizePx { w: 960, h: 540 });
    assert_eq!(wide.expect("compose").camera_panel, None);

    doc.camera_layout.overlays[0].keyframes[0].visible = false;
    v.set_doc(doc);
    let f = v.compose(500 * MS, tall).expect("compose");
    assert_eq!(f.camera_panel, None);
    let screen = f.placed.expect("the screen").dst;
    let middle = screen.y + screen.h as i32 / 2;
    assert!((middle - 480).abs() <= 1, "a hidden camera leaves it all");
}

/// The two halves of the recording as if joined: the second from 500 ms on, with its own camera.
fn joined() -> (TempDir, ProjectV1, Doc) {
    let (dir, mut p, _) = setup();
    camera(&dir, &mut p, "camera-b", 40, 500, false);
    let b = p.recording.tracks.last_mut().expect("a track");
    b.first_sample_offset_ns = 500 * MS;
    p.recording.joined = vec![Part {
        start_rec_ns: 500 * MS,
        id: "other".into(),
        title: "Other".into(),
        created_at: "2026-12-25T00:00:00Z".into(),
        camera: Some("camera-b".into()),
        extra: Extra::new(),
    }];
    let mut doc = Doc::of(&p);
    let slow = Transition {
        kind: Transition::DISSOLVE.into(),
        len_ns: 200 * MS,
        extra: Extra::new(),
    };
    doc.edl.clips = vec![
        clip(0, 400),
        Clip {
            transition: Some(slow),
            ..clip(600, 1000)
        },
    ];
    (dir, p, doc)
}

#[test]
fn each_joined_part_shows_its_own_camera_and_they_dissolve_with_it() {
    let (dir, p, doc) = joined();
    let mut v =
        TimelineVideo::open(&p, dir.path(), Arc::new(SctrkDecoder), doc.clone()).expect("open");
    assert_eq!(camera_at(&mut v, 200), Some((10, 200)));
    assert_eq!(camera_at(&mut v, 600), Some((40, 300)));
    let size = SizePx { w: 320, h: 180 };
    let bg = v.background(size).expect("background");
    let both = |v: &mut TimelineVideo, ms: i64| {
        let f = v.compose(ms * MS, size).expect("compose");
        let layers = f.layers();
        let j = f.job(&bg, None, &layers);
        let m = j.mix.as_ref().expect("a mix");
        let who = |c: &Option<sc_render::CameraLayer>| c.as_ref().map(|c| identify(c.frame));
        (who(&m.from.camera), who(&j.camera), who(&m.camera))
    };
    assert_eq!(
        both(&mut v, 350),
        (Some((10, 350)), Some((40, 100)), None),
        "each camera goes with its clip"
    );
    assert_eq!(both(&mut v, 450), (Some((10, 390)), Some((40, 150)), None));

    let mut doc = doc;
    doc.camera_edl = Some(Edl {
        clips: vec![clip(0, 800)],
        extra: Extra::new(),
    });
    v.set_doc(doc);
    assert_eq!(
        both(&mut v, 350),
        (None, None, Some((10, 350))),
        "a camera with clips of its own plays on over both"
    );
    assert_eq!(both(&mut v, 450), (None, None, Some((10, 450))));
}

#[test]
fn the_camera_alone_is_its_whole_picture_and_black_where_there_is_none() {
    let (dir, p, doc) = setup();
    let doc = add_take(&doc, &p, "camera-2", 200, 100, 400);
    let mut v =
        TimelineVideo::open(&p, dir.path(), Arc::new(SctrkDecoder), doc.clone()).expect("open");
    v.set_show(Show::Camera);
    let size = SizePx { w: 160, h: 90 };
    let f = v.compose(250 * MS, size).expect("compose");
    assert!(f.camera.is_none());
    assert_eq!(identify(&f.screen.as_ref().expect("it").frame), (20, 150));
    let d = f.placed.expect("placed").dst;
    assert_eq!((d.x, d.y, d.w, d.h), (0, 0, 160, 90));
    let bg = v.background(size).expect("background");
    assert_eq!(bg.data[..4], [0, 0, 0, 255]);

    let mut doc = doc;
    if let Some(cam) = &mut doc.camera_edl {
        cam.clips[1].hidden = true;
    }
    v.set_doc(doc);
    let f = v.compose(250 * MS, size).expect("compose");
    assert!(f.screen.is_none());
}
