use super::*;

const MS: i64 = 1_000_000;
const S: i64 = 1_000 * MS;

fn zoom(id: &str, a: i64, b: i64, x: f64, y: f64) -> Zoom {
    Zoom {
        id: id.into(),
        start_rec_ns: a,
        end_rec_ns: b,
        scale: 2.0,
        focus_norm: PointF { x, y },
        auto: false,
        extra: Extra::new(),
    }
}

fn press(segment: usize, t: i64, x: f64, y: f64) -> PicturePress {
    PicturePress {
        segment,
        t_rec_ns: t,
        at: PointF { x, y },
    }
}

#[test]
fn the_view_moves_in_holds_and_moves_out() {
    let z = [zoom("a", S, 5 * S, 0.5, 0.1)];
    let at = |t| view_at(&z, t, |p| p).expect("zooms");
    assert_eq!(view_at(&[], S, |p| p), None);
    assert_eq!(at(0), WHOLE);
    assert_eq!(at(S), WHOLE);
    assert_eq!(at(3 * S), [0.25, 0.0, 0.5, 0.5], "kept inside the picture");
    assert_eq!(at(5 * S), WHOLE);
    let widths: Vec<f64> = (0..70).map(|i| at(S + i * 10 * MS)[2]).collect();
    assert!(widths.windows(2).all(|w| w[1] <= w[0]), "only inwards");
    let step = widths.windows(2).map(|w| w[0] - w[1]).fold(0.0, f64::max);
    assert!(step < 0.02, "no jump: {step}");
    assert!((at(5 * S - RAMP_NS / 2)[2] - 0.75).abs() < 1e-9);
}

#[test]
fn touching_zooms_move_straight_across() {
    let z = [
        zoom("a", 0, 3 * S, 0.25, 0.5),
        zoom("b", 3 * S, 6 * S, 0.75, 0.5),
    ];
    for t in 0..20 {
        let v = view_at(&z, 2 * S + t * 100 * MS, |p| p).expect("zooms");
        assert!((v[2] - 0.5).abs() < 1e-9, "stays in: {v:?}");
    }
    assert_eq!(view_at(&z, 3 * S, |p| p).expect("zooms")[0], 0.0);
    assert_eq!(view_at(&z, 4 * S, |p| p).expect("zooms")[0], 0.5);
}

#[test]
fn an_edit_keeps_zooms_apart_and_in_order() {
    let mut z = vec![zoom("a", 2 * S, 4 * S, 0.5, 0.5)];
    upsert(&mut z, &zoom("b", 3 * S, 6 * S, 0.5, 0.5), 10 * S).expect("room after a");
    assert_eq!((z[1].start_rec_ns, z[1].end_rec_ns), (4 * S, 6 * S));
    upsert(&mut z, &zoom("c", 0, 2 * S - 50 * MS, 0.5, 0.5), 10 * S).expect("room before a");
    assert_eq!(
        (z[0].id.as_str(), z[0].end_rec_ns),
        ("c", 2 * S),
        "touches a"
    );
    let mut wild = zoom("b", 5 * S, 60 * S, 7.0, -1.0);
    wild.scale = 90.0;
    upsert(&mut z, &wild, 10 * S).expect("clamped");
    let b = &z[2];
    assert_eq!((b.end_rec_ns, b.scale), (10 * S, MAX_SCALE));
    assert_eq!((b.focus_norm.x, b.focus_norm.y), (1.0, 0.0));
    let before = z.clone();
    assert!(upsert(&mut z, &zoom("d", 2 * S, 3 * S, 0.5, 0.5), 10 * S).is_err());
    let mut bad = zoom("e", 0, S, f64::NAN, 0.5);
    assert!(upsert(&mut z, &bad, 10 * S).is_err());
    bad.scale = f64::INFINITY;
    assert!(upsert(&mut z, &bad, 10 * S).is_err());
    assert_eq!(z, before);
}

#[test]
fn clicks_make_zooms() {
    let z = from_presses(
        &[
            press(0, 5 * S, 0.2, 0.2),
            press(0, 6 * S, 0.3, 0.25),
            press(0, 7 * S, 0.9, 0.9),
            press(0, 20 * S, 0.5, 0.5),
            press(1, 31 * S, 0.5, 0.5),
            press(1, 59_500 * MS, 0.5, 0.0),
        ],
        &[(0, 30 * S), (30 * S, 60 * S)],
    );
    let spans: Vec<(i64, i64)> = z
        .iter()
        .map(|z| (z.start_rec_ns / MS, z.end_rec_ns / MS))
        .collect();
    assert_eq!(
        spans,
        [
            (4200, 6200),
            (6200, 8600),
            (19_200, 21_600),
            (30_200, 32_600)
        ],
        "near clicks share one, a far one is joined, and the click that stops is left out"
    );
    assert!((z[0].focus_norm.x - 0.25).abs() < 1e-9);
    assert!(z.iter().all(|z| z.auto));
}

#[test]
fn a_burst_of_clicks_all_over_makes_zooms_that_never_overlap() {
    let clicks: Vec<PicturePress> = (0..200)
        .map(|i| {
            let at = |k: i64| (i * k % 97) as f64 / 97.0;
            press(0, 2 * S + i * 173 * MS, at(31), at(57))
        })
        .collect();
    let z = from_presses(&clicks, &[(0, 60 * S)]);
    assert!(!z.is_empty());
    for w in z.windows(2) {
        assert!(w[0].end_rec_ns <= w[1].start_rec_ns, "{w:?}");
    }
    assert!(
        z.iter()
            .all(|z| z.end_rec_ns - z.start_rec_ns >= MIN_ZOOM_NS)
    );
}

#[test]
fn made_zooms_give_way_to_the_users() {
    let made = |id: &str, a, b| Zoom {
        auto: true,
        ..zoom(id, a, b, 0.5, 0.5)
    };
    let mut z = vec![made("old", 0, S), zoom("mine", 4 * S, 6 * S, 0.5, 0.5)];
    replace_auto(&mut z, &[made("x", 5 * S, 7 * S), made("y", S, 3 * S)]);
    let ids: Vec<&str> = z.iter().map(|z| z.id.as_str()).collect();
    assert_eq!(ids, ["y", "mine"]);
}
