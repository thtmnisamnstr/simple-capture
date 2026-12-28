use sc_geometry::{RectPt, RectPx, app_bounds_pt, pt_to_px, snap_region_even_px};

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn rpt(x: f64, y: f64, w: f64, h: f64) -> RectPt {
    RectPt { x, y, w, h }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

#[test]
fn pt_to_px_snaps_both_edges() {
    assert_eq!(
        pt_to_px(rpt(10.25, 20.0, 100.5, 50.0), 2.0),
        RectPx {
            x: 21,
            y: 40,
            w: 201,
            h: 100
        }
    );
    assert_eq!(
        pt_to_px(rpt(-1512.0, 0.0, 1512.0, 982.0), 2.0),
        RectPx {
            x: -3024,
            y: 0,
            w: 3024,
            h: 1964
        }
    );
    assert_eq!(
        pt_to_px(rpt(1.0, 2.0, 3.0, 4.0), 0.0),
        pt_to_px(rpt(1.0, 2.0, 3.0, 4.0), 1.0)
    );
}

#[test]
fn snap_region_examples() {
    assert_eq!(
        snap_region_even_px(rpt(10.0, 10.0, 100.5, 51.0), 1.0),
        rpt(10.0, 10.0, 100.0, 50.0)
    );
    assert_eq!(
        snap_region_even_px(rpt(10.3, 10.0, 100.6, 50.0), 2.0),
        rpt(10.5, 10.0, 100.0, 50.0)
    );
    assert_eq!(
        snap_region_even_px(rpt(0.0, 0.0, 0.2, 0.2), 1.0),
        rpt(0.0, 0.0, 2.0, 2.0)
    );
}

#[test]
fn snap_region_properties() {
    let mut rng = XorShift(0x1234_5678_9ABC_DEF1);
    let scales = [1.0, 1.5, 2.0, 3.0, 1.25];
    for _ in 0..50_000 {
        let s = scales[(rng.next() % scales.len() as u64) as usize];
        let r = rpt(
            rng.unit() * 4000.0 - 1000.0,
            rng.unit() * 3000.0,
            rng.unit() * 3000.0 + 2.0,
            rng.unit() * 2000.0 + 2.0,
        );
        let snapped = snap_region_even_px(r, s);
        let px = pt_to_px(snapped, s);
        let ctx = format!("{r:?} @{s} -> {snapped:?} {px:?}");
        assert!(
            px.w.is_multiple_of(2) && px.h.is_multiple_of(2),
            "even: {ctx}"
        );
        assert!(close(snapped.x * s, (snapped.x * s).round()), "{ctx}");
        let orig = pt_to_px(r, s);
        assert!(px.x == orig.x && px.y == orig.y, "origin: {ctx}");
        assert!(
            px.w <= orig.w.max(2) && px.h <= orig.h.max(2),
            "no growth: {ctx}"
        );
        assert!(orig.w - px.w.min(orig.w) <= 1, "{ctx}");
    }
}

#[test]
fn app_bounds_table() {
    let d = rpt(0.0, 0.0, 1512.0, 982.0);
    let right = rpt(1512.0, -100.0, 1920.0, 1080.0);
    let cases: &[(&str, Vec<RectPt>, RectPt, Option<RectPt>)] = &[
        ("no windows", vec![], d, None),
        (
            "one window",
            vec![rpt(100.0, 50.0, 800.0, 600.0)],
            d,
            Some(rpt(100.0, 50.0, 800.0, 600.0)),
        ),
        (
            "union of two",
            vec![
                rpt(100.0, 50.0, 400.0, 300.0),
                rpt(600.0, 200.0, 300.0, 500.0),
            ],
            d,
            Some(rpt(100.0, 50.0, 800.0, 650.0)),
        ),
        (
            "clipped to the display",
            vec![rpt(-50.0, 900.0, 300.0, 200.0)],
            d,
            Some(rpt(0.0, 900.0, 250.0, 82.0)),
        ),
        (
            "window on another display is ignored",
            vec![
                rpt(100.0, 50.0, 200.0, 100.0),
                rpt(1600.0, 0.0, 800.0, 600.0),
            ],
            d,
            Some(rpt(100.0, 50.0, 200.0, 100.0)),
        ),
        (
            "display-local on a secondary display",
            vec![rpt(1612.0, 0.0, 400.0, 300.0)],
            right,
            Some(rpt(100.0, 100.0, 400.0, 300.0)),
        ),
        (
            "sliver under 2 pt",
            vec![rpt(1511.0, 10.0, 100.0, 100.0)],
            d,
            None,
        ),
        ("empty window", vec![rpt(10.0, 10.0, 0.0, 0.0)], d, None),
        (
            "non-finite window skipped",
            vec![rpt(f64::NAN, 0.0, 10.0, 10.0), rpt(10.0, 10.0, 20.0, 20.0)],
            d,
            Some(rpt(10.0, 10.0, 20.0, 20.0)),
        ),
        (
            "covers the whole display",
            vec![rpt(-10.0, -10.0, 2000.0, 2000.0)],
            d,
            Some(d),
        ),
    ];
    for (name, windows, display, want) in cases {
        assert_eq!(app_bounds_pt(windows, *display), *want, "{name}");
    }
}
