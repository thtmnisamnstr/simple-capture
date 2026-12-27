//! A clip whose speed changes while it plays (ADR-127). The curve is drawn over the clip's own
//! time, so what is on the timeline around it stays where it is; between two points the speed
//! changes evenly.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::project::Extra;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ramp {
    /// In order, the first at 0 and the last at 1.
    pub points: Vec<RampPoint>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RampPoint {
    /// 0 to 1 of the clip's length on the timeline.
    pub at: f64,
    /// Times the recorded speed.
    pub speed: f64,
}

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    points: &'static [(f64, f64)],
}

pub const PRESETS: [Preset; 7] = [
    Preset {
        id: "speed_up",
        name: "Speed Up",
        points: &[(0.0, 0.5), (1.0, 3.0)],
    },
    Preset {
        id: "slow_down",
        name: "Slow Down",
        points: &[(0.0, 3.0), (1.0, 0.5)],
    },
    Preset {
        id: "hero",
        name: "Hero",
        points: &[
            (0.0, 4.0),
            (0.25, 4.0),
            (0.4, 0.5),
            (0.65, 0.5),
            (0.8, 4.0),
            (1.0, 4.0),
        ],
    },
    Preset {
        id: "bullet",
        name: "Bullet",
        points: &[
            (0.0, 5.0),
            (0.3, 5.0),
            (0.38, 0.3),
            (0.62, 0.3),
            (0.7, 5.0),
            (1.0, 5.0),
        ],
    },
    Preset {
        id: "montage",
        name: "Montage",
        points: &[
            (0.0, 1.0),
            (0.2, 4.0),
            (0.4, 0.6),
            (0.6, 4.0),
            (0.8, 0.6),
            (1.0, 1.0),
        ],
    },
    Preset {
        id: "flash_in",
        name: "Flash In",
        points: &[(0.0, 5.0), (0.35, 5.0), (0.55, 1.0), (1.0, 1.0)],
    },
    Preset {
        id: "flash_out",
        name: "Flash Out",
        points: &[(0.0, 1.0), (0.45, 1.0), (0.65, 5.0), (1.0, 5.0)],
    },
];

/// The ready-made curves as both interfaces list them.
pub fn presets() -> Value {
    PRESETS
        .iter()
        .map(|p| {
            let points: Vec<Value> = p
                .points
                .iter()
                .map(|(at, speed)| json!({ "at": at, "speed": speed }))
                .collect();
            json!({ "id": p.id, "name": p.name, "points": points })
        })
        .collect()
}

impl Ramp {
    pub const SPEED: std::ops::RangeInclusive<f64> = 0.1..=10.0;
    pub const MAX_POINTS: usize = 12;
    /// How close two points may be.
    pub const LEAST_GAP: f64 = 0.01;

    /// With points that can be played; `None` when there is nothing to change.
    pub fn checked(&self) -> Option<Ramp> {
        let (lo, hi) = Self::SPEED.into_inner();
        let mut p: Vec<RampPoint> = self
            .points
            .iter()
            .filter(|p| p.at.is_finite() && p.speed.is_finite())
            .map(|p| RampPoint {
                at: p.at.clamp(0.0, 1.0),
                speed: p.speed.clamp(lo, hi),
            })
            .collect();
        p.sort_by(|a, b| a.at.total_cmp(&b.at));
        p.dedup_by(|b, a| b.at - a.at < Self::LEAST_GAP);
        p.truncate(Self::MAX_POINTS);
        p.first_mut()?.at = 0.0;
        p.last_mut()?.at = 1.0;
        let first = p.first()?.speed;
        let r = Ramp {
            points: p,
            extra: self.extra.clone(),
        };
        (r.points.len() > 1 && r.points.iter().any(|p| (p.speed - first).abs() > 1e-6)).then_some(r)
    }

    /// The average speed, which sets how long the clip lasts.
    pub fn mean(&self) -> f64 {
        self.points.windows(2).map(area).sum()
    }

    /// The share of the clip's source played at `u` (0 to 1) of its time.
    pub fn done_at(&self, u: f64) -> f64 {
        if u >= 1.0 {
            return 1.0;
        }
        let u = u.max(0.0);
        let mut sum = 0.0;
        for w in self.points.windows(2) {
            if u < w[1].at {
                let x = u - w[0].at;
                let slope = (w[1].speed - w[0].speed) / (w[1].at - w[0].at);
                return (sum + x * (w[0].speed + slope * x / 2.0)) / self.mean();
            }
            sum += area(w);
        }
        1.0
    }

    /// The other way round: when the share `s` of the source has played.
    pub fn time_of(&self, s: f64) -> f64 {
        if s >= 1.0 {
            return 1.0;
        }
        let mut left = s.max(0.0) * self.mean();
        for w in self.points.windows(2) {
            let here = area(w);
            if left < here {
                let slope = (w[1].speed - w[0].speed) / (w[1].at - w[0].at);
                let v = w[0].speed;
                return w[0].at + 2.0 * left / (v + (v * v + 2.0 * slope * left).max(0.0).sqrt());
            }
            left -= here;
        }
        1.0
    }

    /// Times the recorded speed, at `u` (0 to 1) of the clip's time.
    pub fn speed_at(&self, u: f64) -> f64 {
        for w in self.points.windows(2) {
            if u < w[1].at {
                let k = ((u - w[0].at) / (w[1].at - w[0].at)).max(0.0);
                return w[0].speed + (w[1].speed - w[0].speed) * k;
            }
        }
        self.points.last().map_or(1.0, |p| p.speed)
    }

    /// The curves of the two pieces of a clip cut at `u`; `None` for one of a single speed.
    pub(crate) fn cut(&self, u: f64) -> (Option<Ramp>, Option<Ramp>) {
        let u = u.clamp(0.0, 1.0);
        let here = RampPoint {
            at: u,
            speed: self.speed_at(u),
        };
        let piece = |from: f64, to: f64, points: Vec<RampPoint>| {
            let len = (to - from).max(1e-9);
            Ramp {
                points: points
                    .into_iter()
                    .map(|p| RampPoint {
                        at: ((p.at - from) / len).clamp(0.0, 1.0),
                        ..p
                    })
                    .collect(),
                extra: self.extra.clone(),
            }
            .checked()
        };
        let before = self.points.iter().filter(|p| p.at < u).copied();
        let after = self.points.iter().filter(|p| p.at > u).copied();
        (
            piece(0.0, u, before.chain([here]).collect()),
            piece(u, 1.0, std::iter::once(here).chain(after).collect()),
        )
    }
}

fn area(w: &[RampPoint]) -> f64 {
    (w[0].speed + w[1].speed) / 2.0 * (w[1].at - w[0].at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(points: &[(f64, f64)]) -> Ramp {
        Ramp {
            points: points
                .iter()
                .map(|&(at, speed)| RampPoint { at, speed })
                .collect(),
            extra: Extra::new(),
        }
    }

    #[test]
    fn time_and_source_undo_each_other_along_every_curve() {
        for p in &PRESETS {
            let r = ramp(p.points).checked().expect("a curve");
            assert_eq!(r.points.len(), p.points.len(), "{}", p.id);
            let mut last = 0.0;
            for i in 0..=1000 {
                let u = f64::from(i) / 1000.0;
                let s = r.done_at(u);
                assert!(s >= last, "{} goes back at {u}", p.id);
                assert!((r.time_of(s) - u).abs() < 1e-9, "{} at {u}", p.id);
                last = s;
            }
            assert_eq!((r.done_at(0.0), r.done_at(1.0)), (0.0, 1.0));
        }
    }

    #[test]
    fn from_slow_to_fast_plays_less_of_the_source_first() {
        let r = ramp(&[(0.0, 1.0), (1.0, 3.0)]);
        assert_eq!(r.mean(), 2.0);
        assert_eq!(r.done_at(0.5), 0.375);
        assert_eq!(r.speed_at(0.5), 2.0);
    }

    #[test]
    fn a_curve_of_one_speed_is_none() {
        assert_eq!(ramp(&[(0.0, 2.0), (0.5, 2.0), (1.0, 2.0)]).checked(), None);
        assert_eq!(ramp(&[(0.3, 2.0)]).checked(), None);
        assert_eq!(ramp(&[]).checked(), None);
        let odd = ramp(&[(0.9, 50.0), (0.2, 0.0), (0.201, 3.0), (f64::NAN, 1.0)]);
        let r = odd.checked().expect("a curve");
        assert_eq!((r.points[0].at, r.points[0].speed), (0.0, 0.1));
        assert_eq!((r.points[1].at, r.points[1].speed), (1.0, 10.0));
    }

    #[test]
    fn the_pieces_of_a_cut_go_on_where_it_was() {
        let r = ramp(PRESETS[2].points);
        for u in [0.1, 0.25, 0.5, 0.9] {
            let (a, b) = r.cut(u);
            let mean = |p: &Option<Ramp>, at: f64| p.as_ref().map_or(r.speed_at(at), Ramp::mean);
            let whole = mean(&a, 0.0) * u + mean(&b, 1.0) * (1.0 - u);
            assert!(
                (whole - r.mean()).abs() < 1e-9,
                "{u}: {whole} of {}",
                r.mean()
            );
        }
    }
}
