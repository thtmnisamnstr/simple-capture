use sc_core::ClockKind;
use sc_core::captions::spoken::said;
use sc_core::captions::{CaptionLook, Word, caption_items};
use sc_core::edit::Limits;
use sc_core::image::RgbaImage;
use sc_core::project::{ProjectV1, SpokenKind, TextItem, TrackKind};
use sc_core::takes::timeline_doc;
use sc_geometry::{Aspect, SizePx};
use sc_text::{TextEngine, TextFrame};

const MS: i64 = 1_000_000;
const HD: SizePx = SizePx { w: 1280, h: 720 };

/// What TikTok, Reels and Shorts all leave clear in the lower half of a 1080 × 1920 video.
const CLEAR_X: std::ops::RangeInclusive<f32> = 120.0..=780.0;
const CLEAR_Y: std::ops::RangeInclusive<f32> = 288.0..=1248.0;

#[test]
fn vertical_captions_stay_clear_of_the_social_apps_buttons() {
    let said = "Welcome back everyone, today we're comparing keyboard shortcuts. \
                Which management workflow worked wonderfully?";
    let words: Vec<Word> = said
        .split_whitespace()
        .enumerate()
        .map(|(i, w)| Word {
            start_ns: i as i64 * 400 * MS,
            end_ns: (i as i64 * 400 + 350) * MS,
            text: w.into(),
        })
        .collect();
    let mut p = ProjectV1::new_recording(
        "id".into(),
        "Title".into(),
        "2026-12-24T10:00:00+00:00".into(),
        "0.2.0".into(),
        ClockKind::MachHost,
    );
    p.recording.screen.segments.push(
        serde_json::from_value(serde_json::json!({
            "id": "s0", "track_id": "screen-0", "start_rec_ns": 0, "end_rec_ns": 20_000 * MS,
            "start_reason": "record_start", "end_reason": "user_switch", "via": "own_chooser",
            "source": { "kind": "display", "display_id": "1", "display_name": null, "scale": 1.0,
                        "frame_pt": null },
            "frame_px": { "w": 1920, "h": 1080 }, "content_px": { "x": 0, "y": 0, "w": 1920, "h": 1080 }
        }))
        .expect("segment"),
    );
    p.output.canvas.aspect = Aspect::R9x16;
    let doc = timeline_doc(&p);
    let lim = Limits::for_project(&p, &doc);
    let items = caption_items(&doc, &lim, &words, TrackKind::Mic, "en-US");
    assert!(items.len() > 5);
    let mut engine = TextEngine::new().expect("fonts");
    for item in &items {
        let canvas = SizePx { w: 1080, h: 1920 };
        let f = engine
            .frame(item, item.end_tl_ns - 1, canvas)
            .expect("draws")
            .expect("visible");
        let pad = 18.0;
        for (x, y) in f.quad {
            assert!(
                CLEAR_X.contains(&(x - pad)) && CLEAR_X.contains(&(x + pad)),
                "{:?} at x {x}",
                item.content
            );
            assert!(CLEAR_Y.contains(&y), "{:?} at y {y}", item.content);
        }
    }
}

fn spoken_item(look: &CaptionLook) -> TextItem {
    let mut item = TextItem::new(0, 2_000 * MS, "make every word count");
    item.style = look.style.clone();
    item
}

/// The canvas at `ms` with `item` on dark grey.
fn drawn(e: &mut TextEngine, item: &TextItem, ms: i64) -> (TextFrame, Vec<[u8; 3]>) {
    let f = e.frame(item, ms * MS, HD).expect("draws").expect("visible");
    let mut out = vec![[30u8; 3]; (HD.w * HD.h) as usize];
    let (iw, ih) = (f.image.size.w as i64, f.image.size.h as i64);
    let (k, tx, ty) = (f.to_canvas[0], f.to_canvas[4], f.to_canvas[5]);
    for y in 0..i64::from(HD.h) {
        for x in 0..i64::from(HD.w) {
            let ix = ((x as f32 + 0.5 - tx) / k).floor() as i64;
            let iy = ((y as f32 + 0.5 - ty) / k).floor() as i64;
            if ix < 0 || iy < 0 || ix >= iw || iy >= ih {
                continue;
            }
            let p = &f.image.data[((iy * iw + ix) * 4) as usize..][..4];
            let o = &mut out[(y * i64::from(HD.w) + x) as usize];
            for c in 0..3 {
                o[c] = (u32::from(p[c]) + u32::from(o[c]) * (255 - u32::from(p[3])) / 255) as u8;
            }
        }
    }
    (f, out)
}

/// The first and last column with about this colour, and how much of it there is.
fn columns(px: &[[u8; 3]], color: [f64; 4]) -> Option<(usize, usize, usize)> {
    let want = [0, 1, 2].map(|i| (color[i] * 255.0) as i32);
    let is = |p: &[u8; 3]| (0..3).all(|c| (i32::from(p[c]) - want[c]).abs() < 24);
    let on = px.iter().enumerate().filter(|(_, p)| is(p));
    let xs: Vec<usize> = on.map(|(i, _)| i % HD.w as usize).collect();
    Some((*xs.iter().min()?, *xs.iter().max()?, xs.len()))
}

#[test]
fn the_word_being_said_stands_out_and_moves_on() {
    let mut e = TextEngine::new().expect("fonts");
    for id in ["highlight", "block", "pop", "note"] {
        let look = CaptionLook::by_id(id).expect(id);
        let item = spoken_item(&look);
        let color = look.style.spoken.as_ref().expect("spoken").color.0;
        let words = said(&item);
        let mut last = 0;
        for w in &words {
            let (_, px) = drawn(&mut e, &item, w.from_ns / MS + 200);
            let (a, b, n) = columns(&px, color).expect(id);
            assert!(n > 60, "{id}: {n}");
            assert!(a > last, "{id}: {a} after {last}");
            assert!(b - a < 500, "{id}: {a} to {b}");
            last = b - 30;
        }
    }
}

#[test]
fn karaoke_fills_from_the_first_word_on() {
    let mut e = TextEngine::new().expect("fonts");
    let look = CaptionLook::by_id("karaoke").expect("karaoke");
    let item = spoken_item(&look);
    let full = |e: &mut TextEngine, ms| columns(&drawn(e, &item, ms).1, [1.0; 4]).expect("white");
    let (first, last) = (full(&mut e, 100), full(&mut e, 1_900));
    assert_eq!(first.0, last.0);
    assert!(last.1 > first.1 + 300 && last.2 > 2 * first.2);
}

#[test]
fn a_word_grows_and_one_word_shows_alone() {
    let mut e = TextEngine::new().expect("fonts");
    let pop = CaptionLook::by_id("pop").expect("pop");
    let color = pop.style.spoken.as_ref().expect("spoken").color.0;
    let item = spoken_item(&pop);
    let wide = |e: &mut TextEngine, ms| {
        let (a, b, _) = columns(&drawn(e, &item, ms).1, color).expect("green");
        (b - a) as f32
    };
    let k = wide(&mut e, 200) / wide(&mut e, 0);
    assert!((1.12..1.2).contains(&k), "{k}");

    let one = CaptionLook::by_id("one-word").expect("one word");
    let item = spoken_item(&one);
    let quads: Vec<_> = said(&item)
        .iter()
        .map(|w| drawn(&mut e, &item, w.from_ns / MS + 200).0.quad)
        .collect();
    for q in &quads {
        assert!(((q[0].0 + q[1].0) / 2.0 - 640.0).abs() < 1.0);
    }
    let wide = |q: &[(f32, f32); 4]| q[1].0 - q[0].0;
    assert!(wide(&quads[1]) > wide(&quads[2]), "EVERY over WORD");
}

#[test]
fn a_kind_of_a_later_version_leaves_the_text_as_it_is() {
    let mut e = TextEngine::new().expect("fonts");
    let mut look = CaptionLook::by_id("highlight").expect("highlight");
    let mut item = spoken_item(&look);
    let kind = SpokenKind::Other("sparkle".into());
    item.style.spoken.as_mut().expect("spoken").kind = kind;
    look.style.spoken = None;
    let plain = spoken_item(&look);
    assert!(drawn(&mut e, &item, 500).1 == drawn(&mut e, &plain, 500).1);
}

/// Writes every look to `SC_LOOKS_OUT`, to look at them.
#[test]
fn every_look_draws() {
    let mut e = TextEngine::new().expect("fonts");
    for (name, look) in CaptionLook::all() {
        let (_, px) = drawn(&mut e, &spoken_item(&look), 700);
        let bright = px.iter().filter(|p| p.iter().any(|c| *c > 120)).count();
        assert!(bright > 500, "{name}: {bright}");
        if let Some(dir) = std::env::var_os("SC_LOOKS_OUT") {
            let data = px.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            let img = RgbaImage {
                size: HD,
                stride: HD.w as usize * 4,
                data,
            };
            let png = sc_text::encode_png(&img).expect("png");
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png)
                .expect("written");
        }
    }
}
