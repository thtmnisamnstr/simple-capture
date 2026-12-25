//! The Mac's host clock against a phone's (ADR-086): timed pings in bursts, the least-delayed
//! ping of each burst, and a weighted straight-line fit `P = M + a + s·(M − M̄)` of phone time `P`
//! against Mac time `M`, refitted once without outliers.

use serde::{Deserialize, Serialize};

/// One timed ping, in each device's host clock (ns): the Mac sent it at `t1`, the phone received
/// it at `t2` and answered at `t3`, and the Mac received the answer at `t4`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSample {
    pub t1: i64,
    pub t2: i64,
    pub t3: i64,
    pub t4: i64,
}

impl SyncSample {
    pub fn delay_ns(&self) -> i64 {
        (self.t4 - self.t1) - (self.t3 - self.t2)
    }

    /// Phone time minus Mac time, off by at most half the delay.
    pub fn offset_ns(&self) -> f64 {
        ((self.t2 - self.t1) as f64 + (self.t3 - self.t4) as f64) / 2.0
    }

    pub fn mid_ns(&self) -> i64 {
        self.t1 + (self.t4 - self.t1) / 2
    }
}

pub const MAX_DELAY_NS: i64 = 200_000_000;
/// A ping sent more than this after the previous one's answer starts a new burst.
pub const BURST_GAP_NS: i64 = 1_000_000_000;
/// Skew needs this many bursts spanning [`SKEW_MIN_SPAN_NS`]; with fewer it is 0.
pub const SKEW_MIN_BURSTS: usize = 3;
pub const SKEW_MIN_SPAN_NS: i64 = 60_000_000_000;
/// A larger skew is an anomaly (a sleeping clock, a bad burst) and is refused (taken as 0).
pub const MAX_SKEW: f64 = 200e-6;
const WEIGHT_FLOOR_NS: f64 = 500_000.0;
const MIN_OUTLIER_NS: f64 = 2_000_000.0;

/// Phone time `P` for Mac time `M`: `P = M + offset + skew·(M − anchor)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockFit {
    /// `M̄`: the weighted mean Mac time of the bursts used.
    pub anchor_mac_ns: i64,
    /// `a`: phone minus Mac at the anchor.
    pub offset_ns: i64,
    /// `s`: how much faster the phone's clock runs (40e-6 is 40 ppm).
    pub skew: f64,
    /// Median delay of the bursts used.
    pub rtt_ns: i64,
    /// Largest distance of a used burst from the line.
    pub residual_ns: i64,
    pub bursts: u32,
}

impl ClockFit {
    pub fn skew_ppm(&self) -> f64 {
        self.skew * 1e6
    }

    #[cfg(test)]
    fn phone_of_mac(&self, mac_ns: i64) -> i64 {
        mac_ns + self.offset_ns + (self.skew * (mac_ns - self.anchor_mac_ns) as f64).round() as i64
    }

    /// `M = M̄ + (P − M̄ − a) / (1 + s)`.
    pub fn mac_of_phone(&self, phone_ns: i64) -> i64 {
        let d = phone_ns - self.anchor_mac_ns - self.offset_ns;
        self.anchor_mac_ns + (d as f64 / (1.0 + self.skew)).round() as i64
    }
}

#[derive(Debug, Clone, Copy)]
struct Point {
    /// Mac time relative to the first burst.
    m: f64,
    theta: f64,
    delay: i64,
}

impl Point {
    fn weight(&self) -> f64 {
        let e = self.delay as f64 / 2.0 + WEIGHT_FLOOR_NS;
        1.0 / (e * e)
    }
}

/// `(M̄, a, s)` by weighted least squares.
fn line(points: &[Point]) -> (f64, f64, f64) {
    let sw: f64 = points.iter().map(Point::weight).sum();
    let mbar = points.iter().map(|p| p.weight() * p.m).sum::<f64>() / sw;
    let a = points.iter().map(|p| p.weight() * p.theta).sum::<f64>() / sw;
    let span = points.iter().map(|p| p.m).fold(f64::MIN, f64::max)
        - points.iter().map(|p| p.m).fold(f64::MAX, f64::min);
    let mut s = 0.0;
    if points.len() >= SKEW_MIN_BURSTS && span >= SKEW_MIN_SPAN_NS as f64 {
        let num: f64 = points
            .iter()
            .map(|p| p.weight() * (p.m - mbar) * (p.theta - a))
            .sum();
        let den: f64 = points
            .iter()
            .map(|p| p.weight() * (p.m - mbar) * (p.m - mbar))
            .sum();
        if den > 0.0 {
            s = num / den;
        }
        if !s.is_finite() || s.abs() > MAX_SKEW {
            s = 0.0;
        }
    }
    (mbar, a, s)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// The least-delayed usable ping of each burst, in time order.
fn bursts(samples: &[SyncSample]) -> Vec<SyncSample> {
    let mut sorted: Vec<SyncSample> = samples.to_vec();
    sorted.sort_by_key(|s| s.t1);
    let mut out: Vec<SyncSample> = Vec::new();
    let mut prev_end: Option<i64> = None;
    let mut best: Option<SyncSample> = None;
    for s in sorted {
        if prev_end.is_some_and(|e| s.t1 - e > BURST_GAP_NS) {
            out.extend(best.take());
        }
        prev_end = Some(s.t4.max(s.t1));
        let d = s.delay_ns();
        if !(0..=MAX_DELAY_NS).contains(&d) {
            continue;
        }
        if best.is_none_or(|b| d < b.delay_ns()) {
            best = Some(s);
        }
    }
    out.extend(best);
    out
}

/// The clock fit of `samples`, grouped into bursts by [`BURST_GAP_NS`]; `None` when no ping
/// has a usable delay.
pub fn fit(samples: &[SyncSample]) -> Option<ClockFit> {
    let best = bursts(samples);
    let m0 = best.first()?.mid_ns();
    let points: Vec<Point> = best
        .iter()
        .map(|s| Point {
            m: (s.mid_ns() - m0) as f64,
            theta: s.offset_ns(),
            delay: s.delay_ns(),
        })
        .collect();
    let residuals = |pts: &[Point], (mbar, a, s): (f64, f64, f64)| -> Vec<f64> {
        pts.iter()
            .map(|p| p.theta - (a + s * (p.m - mbar)))
            .collect()
    };
    let r = residuals(&points, line(&points));
    let sigma = 1.4826 * median(r.iter().map(|x| x.abs()).collect());
    let limit = (3.0 * sigma).max(MIN_OUTLIER_NS);
    let mut kept: Vec<Point> = points
        .iter()
        .zip(&r)
        .filter(|(_, r)| r.abs() <= limit)
        .map(|(p, _)| *p)
        .collect();
    if kept.len() < 2.min(points.len()) {
        let mut by: Vec<(f64, Point)> = r.iter().map(|x| x.abs()).zip(points).collect();
        by.sort_by(|x, y| x.0.total_cmp(&y.0));
        kept = by.into_iter().take(2).map(|(_, p)| p).collect();
        kept.sort_by(|x, y| x.m.total_cmp(&y.m));
    }
    let (mbar, a, s) = line(&kept);
    let residual = residuals(&kept, (mbar, a, s))
        .into_iter()
        .fold(0.0_f64, |m, x| m.max(x.abs()));
    let rtt = median(kept.iter().map(|p| p.delay as f64).collect());
    let anchor_rel = mbar.round();
    Some(ClockFit {
        anchor_mac_ns: m0 + anchor_rel as i64,
        offset_ns: (a + s * (anchor_rel - mbar)).round() as i64,
        skew: s,
        rtt_ns: rtt.round() as i64,
        residual_ns: residual.round() as i64,
        bursts: u32::try_from(kept.len()).unwrap_or(u32::MAX),
    })
}

#[cfg(test)]
mod tests;
