use sc_core::ClockKind;
use sc_core::captions::{Word, caption_items};
use sc_core::edit::Limits;
use sc_core::project::{ProjectV1, TrackKind};
use sc_core::takes::timeline_doc;
use sc_geometry::{Aspect, SizePx};
use sc_text::TextEngine;

const MS: i64 = 1_000_000;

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
