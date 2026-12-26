//! Point/pixel conversion and regions.

use crate::{RectPt, RectPx};

fn sane_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

fn finite(r: RectPt) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()
}

/// Converts a point rect to pixels at `scale` px per pt, rounding both edges (no seams).
/// A non-positive or non-finite scale counts as 1.
pub fn pt_to_px(r: RectPt, scale: f64) -> RectPx {
    let s = sane_scale(scale);
    let x0 = (r.x * s).round();
    let y0 = (r.y * s).round();
    let x1 = ((r.x + r.w) * s).round();
    let y1 = ((r.y + r.h) * s).round();
    RectPx {
        x: x0 as i32,
        y: y0 as i32,
        w: (x1 - x0).max(0.0) as u32,
        h: (y1 - y0).max(0.0) as u32,
    }
}

/// Snaps a region so its origin sits on whole pixels and its pixel size is even (at least 2),
/// never growing past its own pixel-rounded edges. A non-positive or non-finite scale counts as 1.
pub fn snap_region_even_px(r: RectPt, scale: f64) -> RectPt {
    let s = sane_scale(scale);
    let snap = |o: f64, len: f64| {
        let p0 = (o * s).round();
        let p1 = ((o + len) * s).round();
        let even = (((p1 - p0) / 2.0).floor() * 2.0).max(2.0);
        (p0 / s, even / s)
    };
    let (x, w) = snap(r.x, r.w);
    let (y, h) = snap(r.y, r.h);
    RectPt { x, y, w, h }
}

/// The union of an application's window rects (global points), each clipped to the display, as
/// display-local points (ADR-039). `None` when nothing is left or a side is under 2 pt.
pub fn app_bounds_pt(windows: &[RectPt], display_frame_pt: RectPt) -> Option<RectPt> {
    let d = display_frame_pt;
    if !finite(d) {
        return None;
    }
    let mut acc: Option<(f64, f64, f64, f64)> = None;
    for w in windows.iter().filter(|w| finite(**w)) {
        let x0 = w.x.max(d.x);
        let y0 = w.y.max(d.y);
        let x1 = (w.x + w.w).min(d.x + d.w);
        let y1 = (w.y + w.h).min(d.y + d.h);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        acc = Some(match acc {
            None => (x0, y0, x1, y1),
            Some((a, b, c, e)) => (a.min(x0), b.min(y0), c.max(x1), e.max(y1)),
        });
    }
    let (x0, y0, x1, y1) = acc?;
    let (w, h) = (x1 - x0, y1 - y0);
    (w >= 2.0 && h >= 2.0).then_some(RectPt {
        x: x0 - d.x,
        y: y0 - d.y,
        w,
        h,
    })
}
