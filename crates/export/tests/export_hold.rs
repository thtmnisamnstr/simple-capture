//! A held frame is the same picture for as long as it lasts (ADR-105).

mod common;

use std::sync::Arc;

use common::*;
use sc_core::edit::{Doc, EditOp, Limits, apply};
use sc_core::project::{Clip, ProjectV1, Speed};
use sc_export::recipe::FrameRenderer;
use sc_geometry::SizePx;
use sc_platform::synthetic::SctrkDecoder;
use sc_render::{Backend, OutputFormat};

#[test]
fn a_held_frame_stays_the_same_picture_and_the_recording_goes_on_after_it() {
    let tmp = TempDir::new("export_hold");
    let mut proj = new_project(tmp.path(), "hold", 4_000);
    proj.segment(Seg::new(0, 4_000, 640, 360));
    proj.project.edl.clips = vec![Clip {
        fx: Default::default(),
        id: "c1".into(),
        src_in_rec_ns: 0,
        src_out_rec_ns: 4_000 * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Default::default(),
    }];
    let hold = EditOp::Hold {
        at_tl_ns: 1_510 * MS,
        len_ns: 2_000 * MS,
    };
    let lim = Limits {
        rec_len_ns: 4_000 * MS,
        ..Default::default()
    };
    let held = apply(&Doc::of(&proj.project), &hold, &lim).expect("hold");
    let dir = proj.save();
    let mut project = proj.project.clone();
    let render = |project: &ProjectV1, at_ms: &[i64]| -> Vec<Vec<u8>> {
        let mut r = FrameRenderer::new(
            project,
            &dir,
            Arc::new(SctrkDecoder),
            SizePx { w: 640, h: 360 },
            Backend::CpuOnly,
            OutputFormat::Rgba8,
        )
        .expect("renderer");
        at_ms
            .iter()
            .map(|t| r.render(t * MS).expect("frame").0.data)
            .collect()
    };
    let plain = render(&project, &[1_510, 2_600]);
    held.apply_to(&mut project);
    let shown = render(&project, &[1_520, 2_500, 3_500, 4_600]);
    assert_ne!(plain[0], plain[1], "the recording moves");
    for f in &shown[..3] {
        assert!(*f == plain[0], "still the held picture");
    }
    assert!(shown[3] == plain[1], "two seconds later than without it");
}
