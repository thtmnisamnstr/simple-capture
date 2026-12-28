//! Apple's text recognition on a drawn picture of small interface text.
#![cfg(target_os = "macos")]

use std::sync::Arc;

use sc_core::project::{Rgba, TextFill, TextStyle};
use sc_core::sensitive::{Kind, find};
use sc_geometry::SizePx;
use sc_platform::FrameBuffer;
use sc_text::fonts::FontLibrary;
use sc_text::item::prepare;
use sc_tracks::nv12::{PackedOrder, packed_to_nv12};

const FRAME: SizePx = SizePx { w: 1920, h: 1080 };
const LINES: [(&str, usize, usize); 3] = [
    ("Signed in as ana.berg@example.org today", 200, 150),
    ("Card number 4111 1111 1111 1111", 900, 500),
    ("Total of 12 files changed", 300, 800),
];

fn page() -> FrameBuffer {
    let mut fonts = FontLibrary::new().expect("fonts");
    let style = TextStyle {
        font_family: "Inter".into(),
        weight: 500,
        fill: TextFill::Solid(Rgba([0.1, 0.1, 0.1, 1.0])),
        size_1080: 24.0,
        ..TextStyle::default()
    };
    let w = FRAME.w as usize;
    let mut px = vec![245u8; w * FRAME.h as usize * 4];
    for (text, x0, y0) in LINES {
        let img = prepare(&mut fonts, text, &style, FRAME, 1.0)
            .expect("draw")
            .text;
        for y in 0..img.size.h as usize {
            for x in 0..img.size.w as usize {
                let s = &img.data[y * img.stride + x * 4..][..4];
                let d = &mut px[((y0 + y) * w + x0 + x) * 4..][..3];
                for (d, s) in d.iter_mut().zip(s) {
                    *d = (u32::from(*d) * (255 - u32::from(img.data[y * img.stride + x * 4 + 3]))
                        / 255) as u8
                        + s;
                }
            }
        }
    }
    FrameBuffer(Arc::new(packed_to_nv12(
        &px,
        w * 4,
        FRAME,
        PackedOrder::Rgba,
    )))
}

#[test]
fn vision_reads_small_text_and_says_where_each_word_is() {
    let lines = sc_av_apple::text::text_reader()
        .read(&page())
        .expect("read the page");
    let found: Vec<_> = lines.iter().flat_map(|l| find(l)).collect();
    let texts: Vec<_> = found.iter().map(|f| (f.kind, &*f.text)).collect();
    assert_eq!(
        texts,
        [
            (Kind::Email, "ana.berg@example.org"),
            (Kind::Card, "4111111111111111")
        ],
        "{lines:?}"
    );
    let (email, card) = (found[0].rect, found[1].rect);
    let (w, h) = (f64::from(FRAME.w), f64::from(FRAME.h));
    assert!(
        email.x * w > 300.0 && (email.x + email.w) * w < 700.0,
        "{email:?}"
    );
    assert!((140.0..200.0).contains(&(email.y * h)), "{email:?}");
    assert!(
        card.x * w > 1_000.0 && (490.0..550.0).contains(&(card.y * h)),
        "{card:?}"
    );
}
