//! Text, pictures and videos on the frame that move while they show (ADR-130): keys along the
//! item's own time, each with a place, a size, a turn and an opacity.

use sc_geometry::PointF;
use serde::{Deserialize, Serialize};

use crate::project::{Easing, Extra};

/// Where an item is and how it looks at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub center: PointF,
    /// Times the item's own size.
    pub scale: f64,
    /// Added to the item's own turn.
    pub rotation_deg: f64,
    /// Times the item's own opacity.
    pub opacity: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionKey {
    /// From the item's start.
    pub at_ns: i64,
    pub center_norm: PointF,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default = "one")]
    pub opacity: f64,
    /// How it goes on from here to the next key.
    #[serde(default = "smooth")]
    pub easing: Easing,
    #[serde(flatten)]
    pub extra: Extra,
}

fn one() -> f64 {
    1.0
}

fn smooth() -> Easing {
    Easing::EaseInOut
}

pub const MAX_KEYS: usize = 100;
pub const SCALE: std::ops::RangeInclusive<f64> = 0.05..=10.0;
/// Keys closer than this are one.
pub const LEAST_GAP_NS: i64 = 20_000_000;

/// The pose at `at` after the item's start; `None` for an item that keeps still.
pub fn pose_at(keys: &[MotionKey], at: i64) -> Option<Pose> {
    let next = keys.partition_point(|k| k.at_ns <= at);
    let of = |k: &MotionKey| Pose {
        center: k.center_norm,
        scale: k.scale,
        rotation_deg: k.rotation_deg,
        opacity: k.opacity,
    };
    let (Some(a), Some(b)) = (
        next.checked_sub(1).and_then(|i| keys.get(i)),
        keys.get(next),
    ) else {
        return if next == 0 { keys.first() } else { keys.last() }.map(of);
    };
    let x = (at - a.at_ns) as f64 / (b.at_ns - a.at_ns).max(1) as f64;
    let x = match a.easing {
        Easing::Step => 0.0,
        Easing::Linear => x,
        Easing::EaseInOut => x * x * (3.0 - 2.0 * x),
    };
    let mix = |a: f64, b: f64| a + (b - a) * x;
    let (p, q) = (of(a), of(b));
    Some(Pose {
        center: PointF {
            x: mix(p.center.x, q.center.x),
            y: mix(p.center.y, q.center.y),
        },
        // Growing by the same share each moment looks even; growing by the same amount does not.
        scale: p.scale * (q.scale / p.scale).powf(x),
        rotation_deg: mix(p.rotation_deg, q.rotation_deg),
        opacity: mix(p.opacity, q.opacity),
    })
}

/// In order, with values that can be drawn, one for each moment.
pub fn checked(keys: &[MotionKey]) -> Vec<MotionKey> {
    let (lo, hi) = SCALE.into_inner();
    let mut out: Vec<MotionKey> = keys
        .iter()
        .filter(|k| {
            let c = k.center_norm;
            [c.x, c.y, k.scale, k.rotation_deg, k.opacity]
                .iter()
                .all(|v| v.is_finite())
        })
        .map(|k| MotionKey {
            at_ns: k.at_ns.max(0),
            center_norm: PointF {
                x: k.center_norm.x.clamp(-1.0, 2.0),
                y: k.center_norm.y.clamp(-1.0, 2.0),
            },
            scale: k.scale.clamp(lo, hi),
            opacity: k.opacity.clamp(0.0, 1.0),
            ..k.clone()
        })
        .collect();
    out.sort_by_key(|k| k.at_ns);
    out.dedup_by(|b, a| {
        let same = b.at_ns - a.at_ns < LEAST_GAP_NS;
        if same {
            *a = MotionKey {
                at_ns: a.at_ns,
                ..b.clone()
            };
        }
        same
    });
    out.truncate(MAX_KEYS);
    out
}

/// The keys of an item that now starts `by` later in its own time (cut at its start).
pub fn from(keys: &[MotionKey], by: i64) -> Vec<MotionKey> {
    if by <= 0 || keys.is_empty() {
        let back = |k: &MotionKey| MotionKey {
            at_ns: k.at_ns - by,
            ..k.clone()
        };
        return keys.iter().map(back).collect();
    }
    let mut out = Vec::new();
    if let (Some(p), Some(i)) = (
        pose_at(keys, by),
        keys.iter().rposition(|k| k.at_ns <= by).or(Some(0)),
    ) && keys.iter().all(|k| k.at_ns != by)
        && keys[i].at_ns < by
    {
        out.push(MotionKey {
            at_ns: 0,
            center_norm: p.center,
            scale: p.scale,
            rotation_deg: p.rotation_deg,
            opacity: p.opacity,
            ..keys[i].clone()
        });
    }
    out.extend(keys.iter().filter(|k| k.at_ns >= by).map(|k| MotionKey {
        at_ns: k.at_ns - by,
        ..k.clone()
    }));
    out
}

/// The keys of an item that started at `start`, once each moment is at `moved` of it.
pub(crate) fn moved(keys: &mut Vec<MotionKey>, start: i64, moved: &dyn Fn(i64) -> i64) {
    if keys.is_empty() {
        return;
    }
    let from = moved(start);
    for k in keys.iter_mut() {
        k.at_ns = moved(start + k.at_ns) - from;
    }
    *keys = checked(keys);
}

/// The size to draw pixels at that are shown `scale` times as big: a few sizes, so growing
/// doesn't draw them anew for every frame.
pub fn drawn_scale(scale: f64) -> f64 {
    2f64.powf(scale.log2().ceil())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(at_ns: i64, x: f64, scale: f64) -> MotionKey {
        MotionKey {
            at_ns,
            center_norm: PointF { x, y: 0.5 },
            scale,
            rotation_deg: 0.0,
            opacity: 1.0,
            easing: Easing::Linear,
            extra: Extra::new(),
        }
    }

    const S: i64 = 1_000_000_000;

    #[test]
    fn an_item_goes_from_key_to_key_and_stays_at_the_ends() {
        let keys = [key(S, 0.2, 1.0), key(3 * S, 0.6, 4.0)];
        assert_eq!(pose_at(&[], 0), None);
        let x = |at| pose_at(&keys, at).expect("a pose").center.x;
        assert_eq!((x(0), x(S), x(9 * S)), (0.2, 0.2, 0.6));
        assert!((x(2 * S) - 0.4).abs() < 1e-12);
        let half = pose_at(&keys, 2 * S).expect("a pose");
        assert!((half.scale - 2.0).abs() < 1e-12);
        let mut step = keys.clone();
        step[0].easing = Easing::Step;
        assert_eq!(pose_at(&step, 3 * S - 1).expect("a pose").center.x, 0.2);
    }

    #[test]
    fn cutting_the_start_off_keeps_what_shows() {
        let keys = [key(S, 0.2, 1.0), key(3 * S, 0.6, 4.0)];
        for by in [S / 2, S, 2 * S, 4 * S] {
            let cut = from(&keys, by);
            for at in [0, S / 2, S, 2 * S] {
                let (a, b) = (pose_at(&keys, by + at), pose_at(&cut, at));
                let (a, b) = (a.expect("a pose"), b.expect("a pose"));
                assert!((a.center.x - b.center.x).abs() < 1e-9, "{by} {at}");
                assert!((a.scale - b.scale).abs() < 1e-9, "{by} {at}");
            }
        }
        assert_eq!(from(&keys, -S)[0].at_ns, 2 * S);
    }

    #[test]
    fn odd_keys_become_ones_that_can_be_drawn() {
        let mut bad = key(0, f64::NAN, 1.0);
        let keys = checked(&[
            key(5, 9.0, 99.0),
            key(2 * S, 0.1, 1.0),
            key(0, 0.3, 1.0),
            bad.clone(),
        ]);
        assert_eq!(keys.len(), 2);
        assert_eq!(
            (keys[0].at_ns, keys[0].center_norm.x, keys[0].scale),
            (0, 2.0, 10.0)
        );
        bad.center_norm.x = 0.0;
        assert_eq!(checked(&[bad]).len(), 1);
    }
}
