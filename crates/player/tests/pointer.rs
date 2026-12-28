//! A pointer recorded apart from the picture (ADR-116): drawn over the screen and under the
//! camera, as the project says.

#[path = "../../decode/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::{MS, SegSpec, TempDir, every, identify, project, write_segments};
use sc_core::edit::Doc;
use sc_core::image::RgbaImage;
use sc_core::pointer::{APART_KEY, FILE_NAME, LOOKS_DIR, SECTION_KEY};
use sc_core::project::{Clip, Extra, ProjectV1, Speed};
use sc_geometry::{RectPt, SizePx};
use sc_platform::synthetic::SctrkDecoder;
use sc_player::video::{Composed, Layers, TimelineVideo};
use sc_render::OutputFormat;
use sc_render::cpu::render_cpu;

const CANVAS: SizePx = SizePx { w: 640, h: 360 };

/// 1 s of a 320x180 picture that was at 100,50 on screen, 640x360 points big. A red 20x20
/// pointer with its hot spot at 5,10 goes to the middle, clicks, then rests.
fn setup() -> (TempDir, ProjectV1, Doc) {
    let dir = TempDir::new("pointer");
    let mut p = project();
    write_segments(
        dir.path(),
        &mut p,
        &[SegSpec::new(0, 0, 1000, every(10, 0, 1000))],
    );
    let on = RectPt {
        x: 100.0,
        y: 50.0,
        w: 640.0,
        h: 360.0,
    };
    let screen = &mut p.recording.screen;
    screen.extra.insert(APART_KEY.into(), true.into());
    screen.segments[0]
        .extra
        .insert(SECTION_KEY.into(), serde_json::json!(on));
    let log = [
        r#"{"t":0,"x":100,"y":50,"b":0,"c":{"n":0,"w":20,"h":20,"x":5,"y":10}}"#.to_string(),
        format!(r#"{{"t":{},"x":420,"y":230,"b":1}}"#, 300 * MS),
        format!(r#"{{"t":{},"x":420,"y":230,"b":0}}"#, 350 * MS),
        format!(r#"{{"t":{},"c":null}}"#, 900 * MS),
    ];
    std::fs::write(dir.path().join(FILE_NAME), log.join("\n")).expect("log");
    std::fs::create_dir_all(dir.path().join(LOOKS_DIR)).expect("folder");
    let red = RgbaImage {
        size: SizePx { w: 80, h: 80 },
        stride: 320,
        data: [255, 0, 0, 255].repeat(80 * 80),
    };
    let png = sc_text::encode_png(&red).expect("png");
    std::fs::write(dir.path().join(LOOKS_DIR).join("0.png"), png).expect("look");
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![Clip {
        fx: Default::default(),
        id: "c".into(),
        src_in_rec_ns: 0,
        src_out_rec_ns: 1000 * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Extra::new(),
    }];
    (dir, p, doc)
}

fn at(dir: &TempDir, p: &ProjectV1, doc: &Doc, ms: i64) -> Composed {
    TimelineVideo::open(p, dir.path(), Arc::new(SctrkDecoder), doc.clone())
        .expect("open")
        .compose(ms * MS, CANVAS)
        .expect("compose")
}

/// Left, top, right and bottom of what the pointer changes in the picture.
fn drawn(f: &Composed) -> Option<[usize; 4]> {
    let bg = RgbaImage {
        size: CANVAS,
        stride: CANVAS.w as usize * 4,
        data: [0, 0, 0, 255].repeat((CANVAS.w * CANVAS.h) as usize),
    };
    let render = |f: &Composed, pointer: bool| {
        let layers = Layers::default();
        let mut job = f.job(&bg, None, &layers);
        if !pointer {
            job.pointer = None;
        }
        render_cpu(&job, OutputFormat::Rgba8).expect("render").data
    };
    let (with, without) = (render(f, true), render(f, false));
    let mut out: Option<[usize; 4]> = None;
    for (i, (a, b)) in with.chunks(4).zip(without.chunks(4)).enumerate() {
        if a != b {
            let (x, y) = (i % CANVAS.w as usize, i / CANVAS.w as usize);
            let o = out.get_or_insert([x, y, x, y]);
            *o = [o[0].min(x), o[1].min(y), o[2].max(x), o[3].max(y)];
        }
    }
    out
}

fn near(got: Option<[usize; 4]>, want: [usize; 4]) {
    let g = got.expect("a pointer");
    let close = g.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1);
    assert!(close, "{g:?} is not {want:?}");
}

#[test]
fn it_is_drawn_with_its_hot_spot_where_the_pointer_was() {
    let (dir, p, mut doc) = setup();
    near(drawn(&at(&dir, &p, &doc, 600)), [315, 170, 334, 189]);
    doc.pointer.size = 2.0;
    near(drawn(&at(&dir, &p, &doc, 600)), [310, 160, 349, 199]);
    near(drawn(&at(&dir, &p, &doc, 100)), [0, 0, 29, 19]);
    doc.pointer.shown = false;
    assert_eq!(drawn(&at(&dir, &p, &doc, 600)), None);
}

#[test]
fn a_compositor_that_outlives_the_project_never_mixes_up_two_pointers() {
    let (dir, p, doc) = setup();
    let key = |dir: &TempDir| at(dir, &p, &doc, 600).scene.pointer.expect("a pointer").key;
    let red = key(&dir);
    assert_eq!(key(&dir), red);
    let blue = RgbaImage {
        size: SizePx { w: 80, h: 80 },
        stride: 320,
        data: [0, 0, 255, 255].repeat(80 * 80),
    };
    let png = sc_text::encode_png(&blue).expect("png");
    std::fs::write(dir.path().join(LOOKS_DIR).join("0.png"), png).expect("look");
    assert_ne!(key(&dir), red);
}

#[test]
fn a_hidden_pointer_a_hidden_clip_and_a_recording_with_its_own_draw_none() {
    let (dir, mut p, mut doc) = setup();
    assert!(at(&dir, &p, &doc, 950).pointer.is_none());
    doc.edl.clips[0].hidden = true;
    assert!(at(&dir, &p, &doc, 600).pointer.is_none());
    doc.edl.clips[0].hidden = false;
    p.recording.screen.extra.remove(APART_KEY);
    assert!(at(&dir, &p, &doc, 600).pointer.is_none());
}

#[test]
fn a_zoom_enlarges_it_with_the_picture() {
    let (dir, p, mut doc) = setup();
    doc.zooms = vec![sc_core::project::Zoom {
        id: "z".into(),
        start_rec_ns: 0,
        end_rec_ns: 1000 * MS,
        scale: 2.0,
        focus_norm: sc_geometry::PointF { x: 0.5, y: 0.5 },
        auto: false,
        extra: Extra::new(),
    }];
    near(drawn(&at(&dir, &p, &doc, 500)), [310, 160, 349, 199]);
}

#[test]
fn clicks_show_as_the_project_says() {
    let (dir, p, mut doc) = setup();
    assert!(at(&dir, &p, &doc, 320).clicks.is_empty());
    doc.pointer.click = "ring".into();
    let rings = at(&dir, &p, &doc, 320).scene.clicks;
    assert_eq!((rings[0].x, rings[0].y), (320.0, 180.0));
    doc.pointer.click = "press".into();
    let f = at(&dir, &p, &doc, 320);
    assert!(f.clicks.is_empty());
    near(drawn(&f), [316, 172, 331, 187]);
    doc.pointer.click = "from a later version".into();
    assert!(at(&dir, &p, &doc, 320).clicks.is_empty());
}

#[test]
fn a_missing_picture_of_the_pointer_leaves_the_rest() {
    let (dir, p, doc) = setup();
    std::fs::remove_file(dir.path().join("pointers/0.png")).expect("remove");
    let f = at(&dir, &p, &doc, 600);
    assert!(f.pointer.is_none());
    assert_eq!(identify(&f.scene.screen.expect("the screen").frame).1, 600);
}
