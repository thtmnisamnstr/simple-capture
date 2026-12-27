//! Looking for people in a picture without any (ADR-128). No pictures of people are in the
//! repository, so finding one is checked by hand (docs/MANUAL_TEST.md).
#![cfg(target_os = "macos")]

use std::sync::Arc;

use sc_av_apple::MacDecoder;
use sc_geometry::SizePx;
use sc_platform::{CpuNv12Frame, Decoder, FrameBuffer};

#[test]
fn an_empty_wall_has_nobody_in_front_of_it() {
    let people = MacDecoder::new().people().expect("Vision finds people");
    let wall = CpuNv12Frame::filled(SizePx { w: 1280, h: 720 }, 120, 110, 140, false);
    let mask = match people.mask(&FrameBuffer(Arc::new(wall))) {
        Ok(m) => m,
        // A virtual machine without the hardware for it, such as a CI runner.
        Err(e) if std::env::var_os("CI").is_some() => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    assert_eq!(mask.data.len(), mask.stride * mask.size.h as usize);
    let most = mask.data.iter().max().copied();
    assert!(most.is_some_and(|m| m < 40), "{most:?}");
}
