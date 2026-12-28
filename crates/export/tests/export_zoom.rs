//! Zooms and the frame around the screen picture show in exports, and a blur box stays on what
//! it hides while the picture is zoomed.

mod common;

use std::sync::Arc;

use common::*;
use sc_core::project::{
    Annotation, AnnotationKind, Background, FrameStyle, RectNorm, RedactStyle, Redaction, Rgba,
    Zoom,
};
use sc_export::recipe::FrameRenderer;
use sc_geometry::{PointF, SizePx};
use sc_platform::synthetic::SctrkDecoder;
use sc_render::{Backend, OutputFormat, RenderedFrame};

fn px(f: &RenderedFrame, x: u32, y: u32) -> [u8; 3] {
    let o = ((y * f.size.w + x) * 4) as usize;
    [f.data[o], f.data[o + 1], f.data[o + 2]]
}

#[test]
fn a_zoomed_and_framed_screen_keeps_its_blur_box_and_its_edges() {
    let tmp = TempDir::new("export_zoom");
    let mut proj = new_project(tmp.path(), "zoom", 6_000);
    proj.segment(Seg::new(0, 6_000, 1280, 720));
    proj.project.redactions.push(Redaction {
        id: "r1".into(),
        start_rec_ns: 0,
        end_rec_ns: 6_000 * MS,
        rect_norm: RectNorm {
            x: 0.2,
            y: 0.2,
            w: 0.1,
            h: 0.1,
        },
        style: RedactStyle::Black,
        extra: Default::default(),
    });
    proj.project.zooms.push(Zoom {
        id: "z1".into(),
        start_rec_ns: 1_000 * MS,
        end_rec_ns: 5_000 * MS,
        scale: 4.0,
        focus_norm: PointF { x: 0.25, y: 0.25 },
        auto: false,
        extra: Default::default(),
    });
    proj.project.output.canvas.background = Background::Solid {
        color: Rgba([1.0, 0.0, 0.0, 1.0]),
    };
    proj.project.output.canvas.frame = Some(FrameStyle {
        padding_1080: 108.0,
        radius_1080: 60.0,
        shadow: 0.0,
        extra: Default::default(),
    });
    let dir = proj.save();
    let canvas = SizePx { w: 1280, h: 720 };
    let mut r = FrameRenderer::new(
        &proj.project,
        &dir,
        Arc::new(SctrkDecoder),
        canvas,
        Backend::CpuOnly,
        OutputFormat::Rgba8,
    )
    .expect("renderer");
    let (before, at) = r.render(500 * MS).expect("before");
    let at = at.expect("a screen");
    assert_eq!((at.y, at.h), (72, 576), "set in by the padding");
    let (during, whole) = r.render(3_000 * MS).expect("during");
    let whole = whole.expect("a screen");
    assert_eq!((whole.w, whole.h), (at.w * 4, at.h * 4));

    let red = [255, 0, 0];
    for f in [&before, &during] {
        assert_eq!(px(f, 640, 40), red, "the padding shows the background");
        assert_eq!(px(f, at.x as u32 + 2, 74), red, "a rounded corner");
    }
    assert_ne!(px(&before, 640, 360), [0, 0, 0]);
    for (x, y) in [(640, 360), (640 - 190, 360), (640, 360 + 105)] {
        assert_eq!(
            px(&during, x, y),
            [0, 0, 0],
            "the box fills the zoom: {x},{y}"
        );
    }
    assert_ne!(px(&during, 640 - 230, 360), [0, 0, 0], "beside the box");
    let after = r.render(5_500 * MS).expect("after").1;
    assert_eq!(after, Some(at), "back out again");
}

#[test]
fn an_annotation_shows_for_its_time_and_grows_with_the_zoom() {
    let tmp = TempDir::new("export_annotation");
    let mut proj = new_project(tmp.path(), "annotation", 6_000);
    proj.segment(Seg::new(0, 6_000, 1280, 720));
    let blue = [0.0, 0.0, 1.0, 1.0];
    proj.project.annotations.push(Annotation {
        id: "a1".into(),
        start_rec_ns: 1_000 * MS,
        end_rec_ns: 5_000 * MS,
        kind: AnnotationKind::Box,
        from_norm: PointF { x: 0.4, y: 0.4 },
        to_norm: PointF { x: 0.6, y: 0.6 },
        color: Rgba(blue),
        width_1080: 12.0,
        extra: Default::default(),
    });
    proj.project.zooms.push(Zoom {
        id: "z1".into(),
        start_rec_ns: 2_000 * MS,
        end_rec_ns: 5_500 * MS,
        scale: 2.0,
        focus_norm: PointF { x: 0.5, y: 0.5 },
        auto: false,
        extra: Default::default(),
    });
    let dir = proj.save();
    let canvas = SizePx { w: 1280, h: 720 };
    let mut r = FrameRenderer::new(
        &proj.project,
        &dir,
        Arc::new(SctrkDecoder),
        canvas,
        Backend::CpuOnly,
        OutputFormat::Rgba8,
    )
    .expect("renderer");
    let mut at = |ms: i64| r.render(ms * MS).expect("frame").0;
    let is_blue = |f: &RenderedFrame, x, y| px(f, x, y) == [0, 0, 255];
    assert!(!is_blue(&at(500), 512, 360), "before it starts");
    let plain = at(1_500);
    assert!(is_blue(&plain, 512, 360) && is_blue(&plain, 640, 288));
    assert!(!is_blue(&plain, 512 + 5, 360), "8 px wide at 720p");
    let zoomed = at(3_500);
    assert!(!is_blue(&zoomed, 512, 360), "moved with the picture");
    assert!(is_blue(&zoomed, 384, 360) && is_blue(&zoomed, 384 + 6, 360));
    assert!(!is_blue(&at(5_200), 384, 360), "after it ends");
}
