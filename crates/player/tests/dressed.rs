//! What is done to a picture before it is placed: crop and turns, colours, cut-outs (ADR-126,
//! ADR-128), and clips that play backwards or change speed (ADR-127).

#[path = "../../decode/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{MS, SegSpec, TempDir, every, identify, project, write_segments};
use sc_core::cutout::{Behind, Cutout};
use sc_core::edit::{Doc, EditOp, Limits, apply};
use sc_core::effects::Crop;
use sc_core::films::Film;
use sc_core::image::RgbaImage;
use sc_core::look::Look;
use sc_core::motion::MotionKey;
use sc_core::pictures::Picture;
use sc_core::project::{Clip, Easing, Extra, Fit, ProjectV1, RectNorm, Rgba, Speed};
use sc_core::ramp::{Ramp, RampPoint};
use sc_core::time::HostTime;
use sc_geometry::{PointF, SizePx};
use sc_platform::synthetic::{SctrkDecoder, SctrkWriterFactory};
use sc_platform::{
    AudioReader, CpuNv12Frame, Decoder, FrameBuffer, Mask, PeopleFinder, Result, StreamTag,
    TrackProbe, VideoCodec, VideoFrame, VideoReader, VideoWriterSpec, WriterFactory,
};
use sc_player::video::TimelineVideo;
use sc_render::{OutputFormat, cpu::render_cpu};

const PICTURE: SizePx = SizePx { w: 320, h: 180 };
const RED: [u8; 3] = [200, 30, 30];
const GREEN: [u8; 3] = [30, 180, 30];
const BLUE: [u8; 3] = [30, 30, 200];
const GREY: [u8; 3] = [128, 128, 128];

fn yuv([r, g, b]: [u8; 3]) -> (u8, u8, u8) {
    let [r, g, b] = [r, g, b].map(|v| f64::from(v) / 255.0);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let c = |v: f64, k: f64| (128.0 + 224.0 * (v - y) / k).round() as u8;
    ((16.0 + 219.0 * y).round() as u8, c(b, 1.8556), c(r, 1.5748))
}

/// Red at the top left, green at the top right, blue at the bottom left, grey at the bottom right.
fn quarters() -> CpuNv12Frame {
    let mut f = CpuNv12Frame::black(PICTURE, false);
    let (w, h) = (PICTURE.w as usize, PICTURE.h as usize);
    let at = |x: usize, y: usize| match (x < w / 2, y < h / 2) {
        (true, true) => yuv(RED),
        (false, true) => yuv(GREEN),
        (true, false) => yuv(BLUE),
        (false, false) => yuv(GREY),
    };
    let stride = f.y.len() / h;
    for y in 0..h {
        for x in 0..w {
            f.y[y * stride + x] = at(x, y).0;
        }
    }
    let stride = f.uv.len() / (h / 2);
    for y in 0..h / 2 {
        for x in 0..w / 2 {
            let (_, u, v) = at(2 * x, 2 * y);
            f.uv[y * stride + 2 * x] = u;
            f.uv[y * stride + 2 * x + 1] = v;
        }
    }
    f
}

fn coded(name: &str) -> (TempDir, ProjectV1, Doc) {
    let dir = TempDir::new(name);
    let mut p = project();
    let frames = every(20, 0, 4000);
    write_segments(dir.path(), &mut p, &[SegSpec::new(0, 0, 4000, frames)]);
    p.recording.stop_host_ns = Some(4000 * MS);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![Clip {
        id: "a".into(),
        src_in_rec_ns: 0,
        src_out_rec_ns: 4000 * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        fx: Default::default(),
        extra: Extra::new(),
    }];
    (dir, p, doc)
}

fn painted(name: &str) -> (TempDir, ProjectV1, Doc) {
    let (dir, p, doc) = coded(name);
    paint(&dir.path().join(&p.recording.tracks[0].file), |_| {
        quarters()
    });
    (dir, p, doc)
}

/// Writes 4 s of `picture` at each time.
fn paint(file: &Path, picture: impl Fn(i64) -> CpuNv12Frame) {
    let spec = VideoWriterSpec {
        size: PICTURE,
        fps: 10,
        codec: VideoCodec::Hevc,
        keyframe_interval_s: 1.0,
        fragment_interval_s: 1.0,
        bits_per_pixel: 0.1,
    };
    let mut w = SctrkWriterFactory.video(file, &spec).expect("writer");
    for ms in (0..4000).step_by(100) {
        let frame = VideoFrame {
            stream: StreamTag(0),
            pts: HostTime(0),
            size: PICTURE,
            content_rect_pt: None,
            content_scale: None,
            buffer: FrameBuffer(Arc::new(picture(ms))),
        };
        w.append_video(&frame, ms * MS).expect("append");
    }
    w.finish(Some(4000 * MS)).expect("finish");
}

/// Finds a person in the left half of every picture.
#[derive(Default)]
struct OnTheLeft(Arc<AtomicUsize>);

impl PeopleFinder for OnTheLeft {
    fn mask(&self, _: &FrameBuffer, _: bool) -> Result<Mask> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(Mask {
            size: SizePx { w: 32, h: 18 },
            stride: 32,
            data: [[255u8; 16], [0; 16]].concat().repeat(18),
        })
    }
}

#[derive(Default)]
struct Finding(Arc<AtomicUsize>);

impl Decoder for Finding {
    fn open_video(&self, path: &Path) -> Result<Box<dyn VideoReader>> {
        SctrkDecoder.open_video(path)
    }
    fn open_video_at(&self, path: &Path, from_ns: i64) -> Result<Box<dyn VideoReader>> {
        SctrkDecoder.open_video_at(path, from_ns)
    }
    fn open_audio(&self, path: &Path, rate: u32, channels: u16) -> Result<Box<dyn AudioReader>> {
        SctrkDecoder.open_audio(path, rate, channels)
    }
    fn probe(&self, path: &Path) -> Result<TrackProbe> {
        SctrkDecoder.probe(path)
    }
    fn people(&self) -> Option<Arc<dyn PeopleFinder>> {
        Some(Arc::new(OnTheLeft(self.0.clone())))
    }
}

const WALL: [u8; 3] = [90, 60, 20];

struct Shown {
    data: Vec<u8>,
    canvas: SizePx,
}

impl Shown {
    /// At fractions of the canvas.
    fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let px = |v: f64, side: u32| ((v * f64::from(side)) as u32).min(side - 1);
        let o = (px(y, self.canvas.h) * self.canvas.w + px(x, self.canvas.w)) as usize * 4;
        [self.data[o], self.data[o + 1], self.data[o + 2]]
    }

    #[track_caller]
    fn is(&self, x: f64, y: f64, want: [u8; 3]) {
        let got = self.at(x, y);
        let near = got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 5);
        assert!(near, "{got:?} at {x} {y}, not {want:?}");
    }
}

fn shown(v: &mut TimelineVideo, ms: i64, canvas: SizePx) -> Shown {
    let bg = RgbaImage {
        size: canvas,
        stride: canvas.w as usize * 4,
        data: [WALL[0], WALL[1], WALL[2], 255].repeat((canvas.w * canvas.h) as usize),
    };
    let c = v.compose(ms * MS, canvas).expect("compose");
    let layers = c.layers();
    let data = render_cpu(&c.job(&bg, None, &layers), OutputFormat::Rgba8)
        .expect("render")
        .data;
    Shown { data, canvas }
}

fn open(dir: &TempDir, p: &ProjectV1, doc: &Doc, d: impl Decoder + 'static) -> TimelineVideo {
    TimelineVideo::open(p, dir.path(), Arc::new(d), doc.clone()).expect("open")
}

#[test]
fn a_clip_shows_its_crop_the_way_up_it_was_turned() {
    let (dir, p, mut doc) = painted("crop");
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    let mut with = |crop: Crop, w, h| {
        doc.edl.clips[0].fx.crop = Some(crop);
        v.set_doc(doc.clone());
        shown(&mut v, 500, SizePx { w, h })
    };
    let turn = |quarter_turns, flip| Crop {
        quarter_turns,
        flip,
        ..Crop::default()
    };
    let s = with(turn(1, false), 180, 320);
    s.is(0.25, 0.25, BLUE);
    s.is(0.75, 0.25, RED);
    s.is(0.25, 0.75, GREY);
    s.is(0.75, 0.75, GREEN);
    s.is(0.02, 0.02, BLUE);
    let s = with(turn(0, true), 320, 180);
    s.is(0.25, 0.25, GREEN);
    s.is(0.75, 0.75, BLUE);
    let right = Crop {
        rect_norm: RectNorm {
            x: 0.5,
            y: 0.0,
            w: 0.5,
            h: 1.0,
        },
        ..Crop::default()
    };
    let s = with(right, 160, 180);
    for x in [0.02, 0.98] {
        s.is(x, 0.25, GREEN);
        s.is(x, 0.75, GREY);
    }
    let tilted = Crop {
        angle_deg: 20.0,
        ..Crop::default()
    };
    let s = with(tilted, 320, 180);
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let got = s.at(x, y);
        assert!(
            got.iter().zip(WALL).any(|(a, b)| a.abs_diff(b) > 20),
            "an empty corner: {got:?}"
        );
    }
    s.is(0.55, 0.1, RED);
    s.is(0.45, 0.9, GREY);
}

#[test]
fn a_cropped_recording_is_the_shape_of_its_crop() {
    let (_dir, p, mut doc) = painted("crop-shape");
    doc.edl.clips[0].fx.crop = Some(Crop {
        quarter_turns: 1,
        ..Crop::default()
    });
    let shapes = p.shapes(&doc.edl);
    assert_eq!(shapes, [SizePx { w: 180, h: 320 }]);
}

#[test]
fn a_look_changes_the_clip_and_not_the_background() {
    let (dir, p, mut doc) = painted("look");
    doc.output.canvas.fit = Fit::Contain;
    let mut look = Look::default();
    look.adjust.saturation = -1.0;
    doc.edl.clips[0].fx.look = Some(look);
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    let s = shown(&mut v, 500, SizePx { w: 320, h: 320 });
    s.is(0.5, 0.05, WALL);
    for (x, y) in [(0.25, 0.35), (0.75, 0.35), (0.25, 0.65), (0.75, 0.65)] {
        let [r, g, b] = s.at(x, y);
        assert!(r.abs_diff(g) <= 2 && g.abs_diff(b) <= 2, "{r} {g} {b}");
    }
}

#[test]
fn a_person_stays_and_what_is_behind_them_goes() {
    let (dir, p, mut doc) = painted("person");
    let finder = Finding::default();
    let calls = finder.0.clone();
    let mut v = open(&dir, &p, &doc, finder);
    let mut with = |behind: Behind, ms| {
        doc.edl.clips[0].fx.cutout = Some(Cutout::new(Cutout::PERSON, behind));
        v.set_doc(doc.clone());
        shown(&mut v, ms, PICTURE)
    };
    let s = with(Behind::Nothing, 500);
    s.is(0.2, 0.25, RED);
    s.is(0.2, 0.75, BLUE);
    s.is(0.8, 0.25, WALL);
    let color = Rgba([1.0, 1.0, 1.0, 1.0]);
    let s = with(Behind::Color { color }, 510);
    s.is(0.2, 0.25, RED);
    s.is(0.8, 0.25, [255; 3]);
    let s = with(Behind::Blur { amount: 0.5 }, 520);
    s.is(0.2, 0.25, RED);
    s.is(0.95, 0.02, GREEN);
    let mid = s.at(0.8, 0.5);
    assert!(mid[1] > 140 && mid[1] < 170, "blurred: {mid:?}");
    assert_eq!(calls.load(Ordering::Relaxed), 1, "once for one frame");
}

#[test]
fn without_a_way_to_find_people_the_picture_is_whole() {
    let (dir, p, mut doc) = painted("no-finder");
    doc.edl.clips[0].fx.cutout = Some(Cutout::new(Cutout::PERSON, Behind::Nothing));
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    shown(&mut v, 500, PICTURE).is(0.8, 0.25, GREEN);
}

#[test]
fn a_coloured_wall_goes_on_every_system() {
    let (dir, p, mut doc) = painted("wall");
    let c = GREEN.map(|v| f32::from(v) / 255.0);
    let mut cut = Cutout::new(Cutout::COLOR, Behind::Nothing);
    cut.color = Rgba([c[0], c[1], c[2], 1.0].map(Into::into));
    doc.edl.clips[0].fx.cutout = Some(cut);
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    let s = shown(&mut v, 500, PICTURE);
    s.is(0.8, 0.25, WALL);
    s.is(0.2, 0.25, RED);
    s.is(0.2, 0.75, BLUE);
    s.is(0.8, 0.75, GREY);
}

#[test]
fn a_reversed_clip_shows_its_frames_last_to_first() {
    let (dir, p, mut doc) = coded("reversed");
    doc.edl.clips[0].fx.reversed = true;
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    let mut at = |ms: i64| {
        let c = v.compose(ms * MS, PICTURE).expect("compose");
        identify(&c.screen.as_ref().expect("a screen").frame).1
    };
    assert_eq!((at(0), at(19), at(21), at(1000)), (3980, 3980, 3960, 2980));
    assert_eq!((at(3999), at(500)), (0, 3480));
}

#[test]
fn a_ramp_shows_the_frame_its_sound_is_at() {
    let (dir, p, mut doc) = coded("ramp");
    let point = |at, speed| RampPoint { at, speed };
    let op = EditOp::SetRamp {
        ids: vec!["a".into()],
        ramp: Some(Ramp {
            points: vec![point(0.0, 0.5), point(1.0, 1.5)],
            extra: Extra::new(),
        }),
    };
    let lim = Limits {
        rec_len_ns: 4000 * MS,
        ..Default::default()
    };
    doc = apply(&doc, &op, &lim).expect("ramps");
    let clip = doc.edl.clips[0].clone();
    assert_eq!(clip.tl_len(), 4000 * MS);
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    for (ms, want) in [(0, 0), (1000, 625), (2000, 1500), (3000, 2625)] {
        let c = v.compose(ms * MS, PICTURE).expect("compose");
        let got = identify(&c.screen.as_ref().expect("a screen").frame).1;
        assert_eq!(got, want / 20 * 20, "at {ms} ms");
        assert!((c.rec_ns - want * MS).abs() < 10, "{}", c.rec_ns);
    }
}

/// A video in the middle, half as big as the canvas, from 1 s to 3 s: green for its first second,
/// then the quarters.
fn with_film(name: &str) -> (TempDir, ProjectV1, Doc) {
    let (dir, mut p, mut doc) = painted(name);
    let mut track = p.recording.tracks[0].clone();
    track.id = "film-1".into();
    track.file = "tracks/film-1.sctrk".into();
    paint(&dir.path().join(&track.file), |ms| {
        let (y, u, v) = yuv(GREEN);
        if ms < 1000 {
            CpuNv12Frame::filled(PICTURE, y, u, v, false)
        } else {
            quarters()
        }
    });
    p.film_tracks.push(track);
    let film = Film {
        track_id: "film-1".into(),
        sound_id: None,
        src_in_ns: 500 * MS,
        speed: Speed::ONE,
        extra: Extra::new(),
    };
    doc.pictures = vec![Picture {
        id: "f".into(),
        end_tl_ns: 3000 * MS,
        size_norm: 160.0 / 180.0,
        fade_ns: 0,
        film: Some(film),
        ..Picture::new("assets/gone.png".into(), PICTURE, 1000 * MS, 4000 * MS)
    }];
    (dir, p, doc)
}

#[test]
fn a_film_plays_over_the_video_from_where_it_was_cut() {
    let (dir, p, mut doc) = with_film("film");
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    let at = |v: &mut TimelineVideo, ms| shown(v, ms, PICTURE);
    at(&mut v, 900).is(0.4, 0.4, RED);
    let s = at(&mut v, 1200);
    s.is(0.27, 0.27, GREEN);
    s.is(0.73, 0.73, GREEN);
    s.is(0.23, 0.4, RED);
    let s = at(&mut v, 1600);
    s.is(0.4, 0.4, RED);
    s.is(0.6, 0.6, GREY);
    s.is(0.27, 0.73, BLUE);
    at(&mut v, 3100).is(0.6, 0.4, GREEN);

    let film = &mut doc.pictures[0];
    film.film.as_mut().expect("a film").speed = Speed { num: 1, den: 2 };
    film.crop = Some(Crop {
        quarter_turns: 2,
        rect_norm: RectNorm {
            x: 0.0,
            y: 0.0,
            w: 0.5,
            h: 1.0,
        },
        ..Crop::default()
    });
    film.opacity = 0.5;
    v.set_doc(doc.clone());
    at(&mut v, 1900).is(0.45, 0.3, [(RED[0] + GREEN[0]) / 2, 105, 30]);
    let s = at(&mut v, 2100);
    let half = |a: [u8; 3], b: [u8; 3]| [0, 1, 2].map(|i| a[i] / 2 + b[i] / 2);
    s.is(0.45, 0.3, half(GREY, RED));
    s.is(0.55, 0.3, half(GREY, GREEN));
    s.is(0.45, 0.7, half(GREEN, BLUE));
    s.is(0.26, 0.3, RED);
}

#[test]
fn a_film_moves_from_key_to_key_and_grows() {
    let (dir, p, mut doc) = with_film("film-moves");
    let key = |ms: i64, x: f64, scale: f64| MotionKey {
        at_ns: ms * MS,
        center_norm: PointF { x, y: 0.5 },
        scale,
        rotation_deg: 0.0,
        opacity: 1.0,
        easing: Easing::Linear,
        extra: Extra::new(),
    };
    doc.pictures[0].motion = vec![key(0, 0.25, 0.5), key(400, 0.75, 0.5), key(401, 0.5, 2.0)];
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    let mut quad = |ms: i64| {
        let c = v.compose(ms * MS, PICTURE).expect("compose");
        let [a, _, b, _] = c.pictures[0].quad;
        [a.0, a.1, b.0, b.1].map(f32::round)
    };
    assert_eq!(quad(1000), [40.0, 68.0, 120.0, 113.0]);
    assert_eq!(quad(1200), [120.0, 68.0, 200.0, 113.0]);
    assert_eq!(quad(2000), [0.0, 0.0, 320.0, 180.0]);
}

#[test]
fn a_film_whose_file_is_gone_shows_its_picture() {
    let (dir, p, doc) = with_film("film-gone");
    std::fs::remove_file(dir.path().join("tracks/film-1.sctrk")).expect("removed");
    std::fs::create_dir_all(dir.path().join("assets")).expect("assets");
    let img = RgbaImage {
        size: SizePx { w: 32, h: 18 },
        stride: 32 * 4,
        data: [BLUE[0], BLUE[1], BLUE[2], 255].repeat(32 * 18),
    };
    let png = sc_text::encode_png(&img).expect("png");
    std::fs::write(dir.path().join("assets/gone.png"), png).expect("written");
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    shown(&mut v, 1200, PICTURE).is(0.4, 0.4, BLUE);
}

#[test]
fn a_still_picture_is_cropped_and_turned_like_a_clip() {
    let (dir, p, mut doc) = painted("still-crop");
    std::fs::create_dir_all(dir.path().join("assets")).expect("assets");
    let px = |i: usize| match (i % 40 < 20, i / 40 < 10) {
        (true, true) => RED,
        (false, true) => GREEN,
        (true, false) => BLUE,
        (false, false) => GREY,
    };
    let data = (0..800).flat_map(|i| {
        let [r, g, b] = px(i);
        [r, g, b, 255]
    });
    let img = RgbaImage {
        size: SizePx { w: 40, h: 20 },
        stride: 160,
        data: data.collect(),
    };
    let png = sc_text::encode_png(&img).expect("png");
    std::fs::write(dir.path().join("assets/q.png"), png).expect("written");
    let mut item = Picture::new("assets/q.png".into(), img.size, 0, 4000 * MS);
    item.fade_ns = 0;
    item.size_norm = 1.0;
    item.crop = Some(Crop {
        quarter_turns: 1,
        flip: true,
        rect_norm: RectNorm {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 0.5,
        },
        ..Crop::default()
    });
    doc.pictures = vec![item];
    let mut v = open(&dir, &p, &doc, SctrkDecoder);
    let s = shown(&mut v, 500, PICTURE);
    s.is(0.35, 0.3, RED);
    s.is(0.35, 0.8, RED);
    s.is(0.65, 0.3, BLUE);
    s.is(0.65, 0.8, BLUE);
}
