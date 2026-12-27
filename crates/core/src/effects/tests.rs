use super::*;
use crate::edit::{Doc, EditOp, Limits, apply, starts};
use crate::project::{Extra, TextItem};
use crate::ramp::RampPoint;

const S: i64 = 1_000_000_000;

fn clip(a: i64, b: i64) -> Clip {
    Clip {
        id: format!("{a}-{b}"),
        src_in_rec_ns: a,
        src_out_rec_ns: b,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        fx: Effects::default(),
        extra: Extra::new(),
    }
}

fn ramped(a: i64, b: i64, points: &[(f64, f64)]) -> Clip {
    let points = points.iter().map(|&(at, speed)| RampPoint { at, speed });
    let r = Ramp {
        points: points.collect(),
        extra: Extra::new(),
    };
    let mut c = clip(a, b);
    c.speed = Speed::near(r.mean());
    c.fx.ramp = Some(r);
    c
}

fn doc(clips: Vec<Clip>) -> (Doc, Limits) {
    let mut p = ProjectV1::new_recording(
        "id".into(),
        "t".into(),
        "2026-12-26T10:00:00+00:00".into(),
        "0.2.0".into(),
        crate::ClockKind::MachHost,
    );
    p.edl.clips = clips;
    let mut lim = Limits::of(&p, 60 * S);
    lim.only = Some(SizePx { w: 1920, h: 1080 });
    (Doc::of(&p), lim)
}

#[test]
fn a_reversed_clip_starts_at_its_last_moment() {
    let mut c = clip(2 * S, 10 * S);
    c.fx.reversed = true;
    c.speed = Speed { num: 2, den: 1 };
    assert_eq!(c.tl_len(), 4 * S);
    assert_eq!(c.rec_at(0), 10 * S - 1);
    assert_eq!(c.rec_at(S), 8 * S - 1);
    assert_eq!(c.tl_at(8 * S), S);
    assert_eq!(c.span_at(3 * S, 5 * S), Some((5 * S / 2, 7 * S / 2)));
    let (l, r) = c.cut(S);
    assert_eq!((l.src_in_rec_ns, l.src_out_rec_ns), (8 * S, 10 * S));
    assert_eq!((r.src_in_rec_ns, r.src_out_rec_ns), (2 * S, 8 * S));
}

#[test]
fn the_edges_of_a_reversed_clip_are_the_other_way_round() {
    let mut c = clip(2 * S, 10 * S);
    c.fx.reversed = true;
    let reach = (0, 12 * S);
    let t = c.trimmed(Edge::Start, 9 * S, reach, i64::MAX);
    assert_eq!((t.src_in_rec_ns, t.src_out_rec_ns), (2 * S, 9 * S));
    let t = c.trimmed(Edge::End, 0, reach, 9 * S);
    assert_eq!((t.src_in_rec_ns, t.src_out_rec_ns), (S, 10 * S));
    let t = c.trimmed(Edge::Start, 99 * S, reach, i64::MAX);
    assert_eq!(t.src_out_rec_ns, 12 * S);
}

#[test]
fn a_cut_leaves_what_a_changing_speed_plays_as_it_was() {
    let points = [(0.0, 4.0), (0.25, 4.0), (0.4, 0.5), (0.65, 0.5), (1.0, 3.0)];
    for reversed in [false, true] {
        let mut c = ramped(7 * S, 31 * S, &points);
        c.fx.reversed = reversed;
        let len = c.tl_len();
        for at in [len / 10, len / 4, len / 2, len - S] {
            let (l, r) = c.cut(at);
            assert_eq!(l.src_len() + r.src_len(), c.src_len());
            assert!((l.tl_len() - at).abs() <= 2, "{at}: {}", l.tl_len());
            assert!((l.tl_len() + r.tl_len() - len).abs() <= 2);
            for k in 0..=100 {
                let t = (len - 1) * k / 100;
                let now = if t < l.tl_len() {
                    l.rec_at(t)
                } else {
                    r.rec_at(t - l.tl_len())
                };
                let off = (now - c.rec_at(t)).abs();
                assert!(off < 40_000, "{reversed} cut {at} at {t}: {off} ns off");
            }
        }
    }
}

#[test]
fn recording_time_and_timeline_undo_each_other() {
    let mut c = ramped(S, 25 * S, &[(0.0, 0.5), (0.3, 6.0), (1.0, 1.0)]);
    for reversed in [false, true] {
        c.fx.reversed = reversed;
        for k in 0..=50 {
            let t = c.tl_len() * k / 50;
            assert!((c.tl_at(c.edge_at(t)) - t).abs() < 10, "{k}");
        }
    }
}

#[test]
fn a_part_of_a_clip_plays_when_the_clip_does() {
    let c = ramped(0, 24 * S, &[(0.0, 1.0), (1.0, 3.0)]);
    let (from, p) = c.part(6 * S, 15 * S).expect("a part");
    assert!((p.src_in_rec_ns - 6 * S).abs() < 1000);
    assert!((p.src_out_rec_ns - 15 * S).abs() < 1000);
    assert!((c.rec_at(from + p.tl_len() / 2) - p.rec_at(p.tl_len() / 2)).abs() < 10_000);
    assert!(c.part(30 * S, 40 * S).is_none());
}

#[test]
fn a_speed_is_a_fraction_of_small_numbers_that_keeps_the_length() {
    assert_eq!(Speed::over(4 * S, 2 * S), Speed { num: 2, den: 1 });
    assert_eq!(Speed::near(1.75), Speed { num: 7, den: 4 });
    for (src, tl) in [
        (1_234_567_891, 987_654_321),
        (3_600 * S + 7, 5_000 * S + 1),
        (S, 10 * S),
    ] {
        let s = Speed::over(src, tl);
        assert!(s.num <= 1_000_000 && s.den <= 1_000_000);
        assert!(
            (tl_of(src, s) - tl).abs() <= 20,
            "{src}/{tl}: {}",
            tl_of(src, s)
        );
    }
}

#[test]
fn a_straightened_picture_never_shows_an_empty_corner() {
    let size = SizePx { w: 1600, h: 900 };
    for turns in [0, 1] {
        for angle in [-45.0, -12.0, 0.5, 3.0, 30.0] {
            for (x, y, w, h) in [
                (0.0, 0.0, 1.0, 1.0),
                (0.1, 0.2, 0.5, 0.5),
                (0.9, 0.9, 0.1, 0.1),
            ] {
                let c = Crop {
                    rect_norm: RectNorm { x, y, w, h },
                    quarter_turns: turns,
                    angle_deg: angle,
                    ..Crop::default()
                };
                let r = c.fitted(size);
                let t = c.turned(size);
                let (tw, th) = (f64::from(t.w), f64::from(t.h));
                assert!((r.w / r.h - w / h).abs() < 1e-9);
                assert!(r.w <= w + 1e-12 && r.w > 0.01, "{angle} {w}: {}", r.w);
                let (sin, cos) = angle.to_radians().sin_cos();
                for (cx, cy) in [
                    (r.x, r.y),
                    (r.x + r.w, r.y),
                    (r.x, r.y + r.h),
                    (r.x + r.w, r.y + r.h),
                ] {
                    let (dx, dy) = ((cx - 0.5) * tw, (cy - 0.5) * th);
                    let (bx, by) = (cos * dx + sin * dy, -sin * dx + cos * dy);
                    assert!(bx.abs() <= tw / 2.0 + 1e-6 && by.abs() <= th / 2.0 + 1e-6);
                }
            }
        }
    }
}

#[test]
fn odd_crops_become_ones_that_can_be_drawn() {
    let whole = Crop::default();
    assert_eq!(whole.checked(), None);
    let c = Crop {
        rect_norm: RectNorm {
            x: 0.9,
            y: -3.0,
            w: 0.5,
            h: 0.0,
        },
        quarter_turns: 6,
        angle_deg: f64::NAN,
        ..whole
    };
    let c = c.checked().expect("a crop");
    let r = c.rect_norm;
    assert_eq!((r.x, r.y, r.w, r.h), (0.5, 0.0, 0.5, Crop::LEAST));
    assert_eq!((c.quarter_turns, c.angle_deg), (2, 0.0));
}

#[test]
fn the_frame_takes_the_crop_that_every_clip_has() {
    let (d, lim) = doc(vec![clip(0, 10 * S), clip(10 * S, 20 * S)]);
    let half = Crop {
        rect_norm: RectNorm {
            x: 0.25,
            y: 0.0,
            w: 0.5,
            h: 1.0,
        },
        ..Crop::default()
    };
    let set = |ids: &[&str]| EditOp::SetCrop {
        ids: ids.iter().map(|s| (*s).to_string()).collect(),
        crop: Some(half.clone()),
    };
    let ratio = |d: &Doc| {
        let r = lim.shape(d).expect("a shape");
        (r.num, r.den)
    };
    assert_eq!(ratio(&d), (16, 9));
    let one = apply(&d, &set(&["0-10000000000"]), &lim).expect("crops");
    assert_eq!(ratio(&one), (16, 9));
    let all = apply(&one, &set(&["10000000000-20000000000"]), &lim).expect("crops");
    assert_eq!(ratio(&all), (8, 9));
}

#[test]
fn changing_the_speed_moves_what_is_over_the_clip_with_its_moment() {
    let (mut d, lim) = doc(vec![clip(0, 12 * S), clip(12 * S, 20 * S)]);
    d.text.push(TextItem::new(6 * S, 9 * S, "Six seconds in"));
    let op = |ramp| EditOp::SetRamp {
        ids: vec!["0-12000000000".into()],
        ramp,
    };
    let c = ramped(0, 12 * S, &[(0.0, 1.0), (1.0, 3.0)]);
    let fast = apply(&d, &op(c.fx.ramp.clone()), &lim).expect("ramps");
    assert_eq!(starts(&fast.edl), [0, 6 * S, 14 * S]);
    let at = fast.text[0].start_tl_ns;
    assert!((fast.edl.clips[0].rec_at(at) - 6 * S).abs() < 100, "{at}");
    let back = apply(&fast, &op(None), &lim).expect("evens out");
    assert_eq!(back.edl.clips[0].tl_len(), 6 * S);
    assert_eq!(back.edl.clips[0].fx.ramp, None);
    let plain = EditOp::SetSpeed {
        ids: vec!["0-12000000000".into()],
        speed: Speed::ONE,
    };
    let slow = apply(&fast, &plain, &lim).expect("sets a speed");
    assert_eq!(slow.edl, d.edl);
    assert!((slow.text[0].start_tl_ns - 6 * S).abs() < 100);
}

#[test]
fn a_clip_without_effects_is_written_as_before() {
    let v = serde_json::to_value(clip(0, S)).expect("json");
    let mut keys: Vec<&String> = v.as_object().expect("an object").keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        ["id", "muted", "speed", "src_in_rec_ns", "src_out_rec_ns"]
    );
    let mut c = ramped(0, 3 * S, &[(0.0, 1.0), (1.0, 2.0)]);
    c.fx.reversed = true;
    c.fx.crop = Some(Crop {
        flip: true,
        ..Crop::default()
    });
    c.extra.insert("later".into(), 5.into());
    let v = serde_json::to_value(&c).expect("json");
    assert_eq!(v["later"], 5);
    assert_eq!(serde_json::from_value::<Clip>(v).expect("reads"), c);
}
