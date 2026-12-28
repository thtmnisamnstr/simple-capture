//! What is laid over the video and between its clips: pictures (ADR-121), transitions and fades
//! (ADR-123), and the parts of joined recordings (ADR-124).

#[path = "../../decode/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{MS, SegSpec, TempDir, every, identify, project, write_segments};
use sc_core::edit::Doc;
use sc_core::image::RgbaImage;
use sc_core::pictures::Picture;
use sc_core::project::{Clip, Extra, ProjectV1, Speed, Transition};
use sc_geometry::{PointF, SizePx};
use sc_platform::synthetic::SctrkDecoder;
use sc_platform::{AudioReader, Decoder, Result, TrackProbe, VideoReader};
use sc_player::video::{Composed, Show, TimelineVideo};
use sc_render::{FrameJob, OutputFormat, cpu::render_cpu};

const CANVAS: SizePx = SizePx { w: 320, h: 180 };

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

/// A recording of 4 s and its clips 0 to 1 s and 3 to 4 s, with `kind` 400 ms long between them.
fn setup(kind: &str) -> (TempDir, ProjectV1, Doc) {
    let dir = TempDir::new("laid-over");
    let mut p = project();
    write_segments(
        dir.path(),
        &mut p,
        &[SegSpec::new(0, 0, 4000, every(20, 0, 4000))],
    );
    p.recording.stop_host_ns = Some(4000 * MS);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![
        clip(0, 1000),
        Clip {
            transition: Some(Transition {
                kind: kind.into(),
                len_ns: 400 * MS,
                extra: Extra::new(),
            }),
            ..clip(3000, 4000)
        },
    ];
    (dir, p, doc)
}

#[derive(Default)]
struct Counting(AtomicUsize);

impl Decoder for Counting {
    fn open_video(&self, path: &Path) -> Result<Box<dyn VideoReader>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        SctrkDecoder.open_video(path)
    }
    fn open_video_at(&self, path: &Path, from_ns: i64) -> Result<Box<dyn VideoReader>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        SctrkDecoder.open_video_at(path, from_ns)
    }
    fn open_audio(&self, path: &Path, rate: u32, channels: u16) -> Result<Box<dyn AudioReader>> {
        SctrkDecoder.open_audio(path, rate, channels)
    }
    fn probe(&self, path: &Path) -> Result<TrackProbe> {
        SctrkDecoder.probe(path)
    }
}

fn open(dir: &TempDir, p: &ProjectV1, doc: &Doc) -> TimelineVideo {
    TimelineVideo::open(p, dir.path(), Arc::new(SctrkDecoder), doc.clone()).expect("open")
}

fn grey() -> RgbaImage {
    RgbaImage {
        size: CANVAS,
        stride: CANVAS.w as usize * 4,
        data: [90, 90, 90, 255].repeat((CANVAS.w * CANVAS.h) as usize),
    }
}

fn rendered(f: &Composed, bg: &RgbaImage) -> Vec<u8> {
    let layers = f.layers();
    render_cpu(&f.job(bg, None, &layers), OutputFormat::Rgba8)
        .expect("render")
        .data
}

fn shown(j: &FrameJob) -> i64 {
    identify(j.screen.as_ref().expect("a screen").frame).1
}

fn px(data: &[u8], x: u32, y: u32) -> [u8; 3] {
    let o = ((y * CANVAS.w + x) * 4) as usize;
    [data[o], data[o + 1], data[o + 2]]
}

#[test]
fn a_dissolve_waits_on_the_first_frame_and_stays_on_the_last() {
    let (dir, p, doc) = setup(Transition::DISSOLVE);
    let mut v = open(&dir, &p, &doc);
    let bg = grey();
    let mut at = |ms: i64| {
        let c = v.compose(ms * MS, CANVAS).expect("compose");
        let layers = c.layers();
        let j = c.job(&bg, None, &layers);
        let mix = j.mix.as_ref().map(|m| (shown(&m.from), m.amount));
        (shown(&j), mix)
    };
    assert_eq!(at(780), (780, None), "before it");
    let near = |got: (i64, Option<(i64, f32)>), to: i64, from: i64, amount: f32| {
        let (f, a) = got.1.expect("a mix");
        assert_eq!((got.0, f), (to, from));
        assert!((a - amount).abs() < 1e-6, "{a}");
    };
    near(at(900), 3000, 900, 0.25);
    near(at(980), 3000, 980, 0.45);
    near(at(1000), 3000, 980, 0.5);
    near(at(1100), 3100, 980, 0.75);
    assert_eq!(at(1220), (3220, None), "after it");
    near(at(1100), 3100, 980, 0.75);
    near(at(900), 3000, 900, 0.25);
}

#[test]
fn playing_through_a_dissolve_opens_no_file_at_the_cut() {
    let (dir, p, doc) = setup(Transition::DISSOLVE);
    let decoder = Arc::new(Counting::default());
    let mut v = TimelineVideo::open(&p, dir.path(), decoder.clone(), doc).expect("open");
    let mut opened = Vec::new();
    for ms in (700..1400).step_by(20) {
        v.compose(ms * MS, CANVAS).expect("compose");
        opened.push((ms, decoder.0.load(Ordering::Relaxed)));
    }
    let at = |ms: i64| opened.iter().find(|o| o.0 == ms).expect("composed").1;
    assert_eq!((at(780), at(800), at(980)), (1, 2, 2));
    assert_eq!(at(1380), 2, "{opened:?}");
}

#[test]
fn a_later_versions_transition_is_a_cut() {
    let (dir, p, doc) = setup("spin");
    let mut v = open(&dir, &p, &doc);
    let c = v.compose(950 * MS, CANVAS).expect("compose");
    let (bg, layers) = (grey(), c.layers());
    assert!(c.job(&bg, None, &layers).mix.is_none());
}

#[test]
fn black_covers_the_picture_at_the_cut_and_nothing_else() {
    let (dir, p, mut doc) = setup(Transition::BLACK);
    write_picture(&dir, "assets/logo.png", [0, 200, 0, 255]);
    let mut logo = picture("logo", "assets/logo.png");
    logo.center_norm = PointF { x: 0.25, y: 0.5 };
    logo.end_tl_ns = 2000 * MS;
    doc.pictures = vec![logo];
    let mut v = open(&dir, &p, &doc);
    let mut at = |ms: i64| rendered(&v.compose(ms * MS, CANVAS).expect("compose"), &grey());
    let cut = at(1000);
    assert_eq!(px(&cut, 300, 90), [0, 0, 0]);
    assert_eq!(px(&cut, 0, 0), [0, 0, 0]);
    assert_eq!(px(&cut, 319, 179), [0, 0, 0]);
    assert_eq!(px(&cut, 80, 90), [0, 200, 0], "a picture stays on top");
    let (before, half) = (px(&at(780), 300, 90), px(&at(900), 300, 90));
    for (b, h) in before.iter().zip(half) {
        assert!((i32::from(*b) / 2 - i32::from(h)).abs() <= 24, "{b} {h}");
    }
}

fn write_picture(dir: &TempDir, file: &str, rgba: [u8; 4]) {
    let size = SizePx { w: 80, h: 40 };
    let img = RgbaImage {
        size,
        stride: size.w as usize * 4,
        data: rgba.repeat((size.w * size.h) as usize),
    };
    std::fs::create_dir_all(dir.path().join("assets")).expect("assets");
    let png = sc_text::encode_png(&img).expect("png");
    std::fs::write(dir.path().join(file), png).expect("write");
}

fn picture(id: &str, file: &str) -> Picture {
    Picture {
        id: id.into(),
        size_norm: 80.0 / 180.0,
        fade_ns: 0,
        end_tl_ns: 500 * MS,
        ..Picture::new(file.into(), SizePx { w: 80, h: 40 }, 0, 2000 * MS)
    }
}

#[test]
fn pictures_are_placed_stacked_faded_and_gone_when_over() {
    let (dir, p, mut doc) = setup(Transition::DISSOLVE);
    write_picture(&dir, "assets/a.png", [200, 0, 0, 255]);
    write_picture(&dir, "assets/b.png", [0, 0, 200, 255]);
    let mut under = picture("under", "assets/a.png");
    under.layer = -1;
    let mut over = picture("over", "assets/b.png");
    over.center_norm = PointF { x: 0.55, y: 0.5 };
    let lost = picture("lost", "assets/lost.png");
    doc.pictures = vec![over.clone(), lost, under.clone()];
    let mut v = open(&dir, &p, &doc);
    let c = v.compose(200 * MS, CANVAS).expect("compose");
    let ids: Vec<&str> = c.pictures.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["under", "over"], "the missing one is left out");
    assert_eq!(c.pictures[0].quad[0], (120.0, 70.0));
    assert_eq!(c.pictures[0].quad[2], (200.0, 110.0));
    let data = rendered(&c, &grey());
    assert_eq!(px(&data, 125, 90), [200, 0, 0]);
    assert_eq!(px(&data, 160, 90), [0, 0, 200]);
    assert_eq!(px(&data, 120, 70), [200, 0, 0], "to its very corner");
    assert_ne!(px(&data, 119, 90), [200, 0, 0]);
    let gone = v.compose(600 * MS, CANVAS).expect("compose");
    assert!(gone.pictures.is_empty());

    under.rotation_deg = 90.0;
    under.corner_radius = 1.0;
    under.fade_ns = 100 * MS;
    doc.pictures = vec![under];
    v.set_doc(doc);
    let c = v.compose(200 * MS, CANVAS).expect("compose");
    let (x, y) = c.pictures[0].quad[0];
    assert!(
        (x - 180.0).abs() < 0.01 && (y - 50.0).abs() < 0.01,
        "{x} {y}"
    );
    let data = rendered(&c, &grey());
    assert_eq!(px(&data, 160, 60), [200, 0, 0]);
    assert_ne!(px(&data, 178, 52), [200, 0, 0], "a round corner");
    let c = v.compose(50 * MS, CANVAS).expect("compose");
    assert!((c.pictures[0].opacity - 0.5).abs() < 0.01);
}

#[test]
fn the_video_fades_in_from_black_and_out_to_it() {
    let (dir, p, mut doc) = setup(Transition::DISSOLVE);
    doc.fades.in_ns = 200 * MS;
    doc.fades.out_ns = 400 * MS;
    let mut v = open(&dir, &p, &doc);
    let mut dark = |ms: i64| v.compose(ms * MS, CANVAS).expect("compose").dark;
    assert_eq!((dark(0), dark(2000)), (1.0, 1.0));
    assert!((dark(100) - 0.5).abs() < 1e-6 && (dark(1900) - 0.75).abs() < 1e-6);
    assert_eq!((dark(200), dark(1500)), (0.0, 0.0));
    let first = rendered(&v.compose(0, CANVAS).expect("compose"), &grey());
    assert!(first.chunks(4).all(|p| p == [0, 0, 0, 255]));
}

#[test]
fn the_screen_alone_has_nothing_laid_over_it() {
    let (dir, p, mut doc) = setup(Transition::DISSOLVE);
    write_picture(&dir, "assets/a.png", [200, 0, 0, 255]);
    doc.pictures = vec![picture("a", "assets/a.png")];
    doc.fades.in_ns = 1000 * MS;
    let mut v = open(&dir, &p, &doc);
    v.set_show(Show::Screen);
    let c = v.compose(900 * MS, CANVAS).expect("compose");
    let (bg, layers) = (grey(), c.layers());
    let j = c.job(&bg, None, &layers);
    assert!(j.mix.is_none() && j.camera.is_none() && j.text.is_empty());
    assert_eq!(shown(&j), 900);
    assert!(v.compose(0, CANVAS).expect("compose").pictures.is_empty());
}
