//! What a clip does besides playing its stretch of the recording: crop and turn (ADR-126), a look
//! (ADR-126), a cut-out background (ADR-128), backwards and a changing speed (ADR-127).

use sc_geometry::SizePx;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::cutout::Cutout;
use crate::edit::{Edge, MIN_CLIP_NS, src_of, tl_of};
use crate::look::Look;
use crate::project::{Clip, Edl, Extra, ProjectV1, RectNorm, Speed};
use crate::ramp::Ramp;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Effects {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    /// How its speed changes around `Clip::speed`, which stays its average.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp: Option<Ramp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout: Option<Cutout>,
}

impl Effects {
    /// Those of a still picture of the clip.
    pub fn still(&self) -> Effects {
        Effects {
            reversed: false,
            ramp: None,
            ..self.clone()
        }
    }
}

/// What both interfaces offer in their lists.
pub fn offered() -> serde_json::Value {
    let named = |id: serde_json::Value, name: &str| json!({ "id": id, "name": name });
    let voices = crate::voice_effect::VoiceEffect::ALL;
    let voices = voices.iter().map(|e| named(json!(e), e.name()));
    let sounds = crate::sfx::ALL
        .iter()
        .map(|(id, name)| named(json!(id), name));
    json!({
        "filters": crate::look::filters(),
        "ramps": crate::ramp::presets(),
        "voices": voices.collect::<Vec<_>>(),
        "sounds": sounds.collect::<Vec<_>>(),
    })
}

/// Which part of the recorded picture shows, and which way up. The picture is turned by quarters,
/// mirrored, straightened by `angle_deg` about its middle, and then cut to `rect_norm`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crop {
    pub rect_norm: RectNorm,
    /// Clockwise.
    pub quarter_turns: u8,
    pub flip: bool,
    /// Clockwise.
    pub angle_deg: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

const WHOLE: RectNorm = RectNorm {
    x: 0.0,
    y: 0.0,
    w: 1.0,
    h: 1.0,
};

impl Default for Crop {
    fn default() -> Self {
        Crop {
            rect_norm: WHOLE,
            quarter_turns: 0,
            flip: false,
            angle_deg: 0.0,
            extra: Extra::new(),
        }
    }
}

impl Crop {
    /// The least of a side that may be left.
    pub const LEAST: f64 = 0.05;
    pub const MAX_ANGLE: f64 = 45.0;

    /// With values that can be drawn; `None` when it shows the picture as it is.
    pub fn checked(&self) -> Option<Crop> {
        let r = self.rect_norm;
        let rect_norm = if [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) {
            let (w, h) = (r.w.clamp(Self::LEAST, 1.0), r.h.clamp(Self::LEAST, 1.0));
            RectNorm {
                x: r.x.clamp(0.0, 1.0 - w),
                y: r.y.clamp(0.0, 1.0 - h),
                w,
                h,
            }
        } else {
            WHOLE
        };
        let angle = if self.angle_deg.is_finite() {
            self.angle_deg.clamp(-Self::MAX_ANGLE, Self::MAX_ANGLE)
        } else {
            0.0
        };
        let c = Crop {
            rect_norm,
            quarter_turns: self.quarter_turns % 4,
            angle_deg: angle,
            ..self.clone()
        };
        (c != Crop::default()).then_some(c)
    }

    /// A picture of `size` once turned by quarters.
    pub fn turned(&self, size: SizePx) -> SizePx {
        if self.quarter_turns.is_multiple_of(2) {
            size
        } else {
            SizePx {
                w: size.h,
                h: size.w,
            }
        }
    }

    /// `rect_norm` as far as a straightened picture of `size` fills it: the same shape about the
    /// same middle, no larger than leaves no empty corner.
    pub fn fitted(&self, size: SizePx) -> RectNorm {
        let r = self.rect_norm;
        if self.angle_deg == 0.0 {
            return r;
        }
        let turned = self.turned(size);
        let (w, h) = (f64::from(turned.w.max(1)), f64::from(turned.h.max(1)));
        let (sin, cos) = self.angle_deg.to_radians().sin_cos();
        let mid = ((r.x + r.w / 2.0 - 0.5) * w, (r.y + r.h / 2.0 - 0.5) * h);
        let half = (r.w * w / 2.0, r.h * h / 2.0);
        let back = |x: f64, y: f64| (cos * x + sin * y, -sin * x + cos * y);
        let c = back(mid.0, mid.1);
        let reach = [(half.0, half.1), (half.0, -half.1)].map(|(x, y)| back(x, y));
        let most = |c: f64, side: f64, d: [f64; 2]| {
            let far = d[0].abs().max(d[1].abs());
            ((side / 2.0 - c.abs()) / far.max(1e-9)).max(0.0)
        };
        let k = most(c.0, w, reach.map(|r| r.0))
            .min(most(c.1, h, reach.map(|r| r.1)))
            .min(1.0);
        let least = Self::LEAST / r.w.min(r.h);
        if k < least {
            let middle = Crop {
                rect_norm: RectNorm {
                    x: 0.5 - r.w / 2.0,
                    y: 0.5 - r.h / 2.0,
                    ..r
                },
                ..self.clone()
            };
            if middle.rect_norm != r {
                return middle.fitted(size);
            }
        }
        RectNorm {
            x: r.x + r.w * (1.0 - k) / 2.0,
            y: r.y + r.h * (1.0 - k) / 2.0,
            w: r.w * k,
            h: r.h * k,
        }
    }

    /// How large the part of a picture of `size` that shows is.
    pub fn size_on(&self, size: SizePx) -> SizePx {
        let r = self.fitted(size);
        let t = self.turned(size);
        let side = |n: u32, k: f64| ((f64::from(n) * k).round() as u32).clamp(1, n.max(1));
        SizePx {
            w: side(t.w, r.w),
            h: side(t.h, r.h),
        }
    }
}

impl Clip {
    pub fn src_len(&self) -> i64 {
        self.src_out_rec_ns - self.src_in_rec_ns
    }

    /// Length on the edited timeline: the source length divided by the speed.
    pub fn tl_len(&self) -> i64 {
        tl_of(self.src_len(), self.speed)
    }

    /// How much of its source has played `offset_tl` into the clip.
    pub fn played(&self, offset_tl: i64) -> i64 {
        let len = self.src_len();
        let played = match &self.fx.ramp {
            None => src_of(offset_tl, self.speed),
            Some(r) => {
                let u = offset_tl as f64 / self.tl_len().max(1) as f64;
                (len as f64 * r.done_at(u)) as i64
            }
        };
        played.min(len)
    }

    /// How far into the clip `played` of its source has played.
    pub(crate) fn after(&self, played: i64) -> i64 {
        match &self.fx.ramp {
            None => tl_of(played, self.speed),
            Some(r) => {
                let s = played as f64 / self.src_len().max(1) as f64;
                (self.tl_len() as f64 * r.time_of(s)) as i64
            }
        }
    }

    /// The source on the other side of a cut `offset_tl` into the clip begins here.
    pub fn edge_at(&self, offset_tl: i64) -> i64 {
        if self.fx.reversed {
            (self.src_out_rec_ns - self.played(offset_tl)).max(self.src_in_rec_ns)
        } else {
            self.src_in_rec_ns + self.played(offset_tl)
        }
    }

    /// Recording time shown `offset_tl` into the clip.
    pub fn rec_at(&self, offset_tl: i64) -> i64 {
        let edge = self.edge_at(offset_tl);
        if self.fx.reversed {
            (edge - 1).max(self.src_in_rec_ns)
        } else {
            edge
        }
    }

    /// How far into the clip recording time `rec` plays.
    pub fn tl_at(&self, rec: i64) -> i64 {
        let played = if self.fx.reversed {
            self.src_out_rec_ns - rec
        } else {
            rec - self.src_in_rec_ns
        };
        self.after(played.clamp(0, self.src_len()))
    }

    /// Where the clip plays what it has of `a..b`, from its own start.
    pub fn span_at(&self, a: i64, b: i64) -> Option<(i64, i64)> {
        let (a, b) = (a.max(self.src_in_rec_ns), b.min(self.src_out_rec_ns));
        let (x, y) = (self.tl_at(a), self.tl_at(b));
        (a < b).then_some((x.min(y), x.max(y)))
    }

    /// What of it plays `a..b` of the source, and how far into it that starts.
    pub(crate) fn part(&self, a: i64, b: i64) -> Option<(i64, Clip)> {
        let (from, to) = self.span_at(a, b)?;
        let mut c = self.clone();
        if self.fx.ramp.is_none() {
            c.src_in_rec_ns = c.src_in_rec_ns.max(a);
            c.src_out_rec_ns = c.src_out_rec_ns.min(b);
            return Some((from, c));
        }
        if to < self.tl_len() {
            c = c.cut(to).0;
        }
        if from > 0 {
            c = c.cut(from).1;
        }
        Some((from, c))
    }

    /// Whether it plays forwards at one speed.
    pub fn is_even(&self) -> bool {
        !self.fx.reversed && self.fx.ramp.is_none()
    }

    /// With the edge that is `edge` on the timeline moved to `rec`, within `reach` and with no
    /// more than `most` of the source.
    pub(crate) fn trimmed(&self, edge: Edge, rec: i64, reach: (i64, i64), most: i64) -> Clip {
        let mut c = self.clone();
        let most = most.max(MIN_CLIP_NS);
        if (edge == Edge::Start) != self.fx.reversed {
            let last = c.src_out_rec_ns - MIN_CLIP_NS;
            let first = reach.0.max(c.src_out_rec_ns.saturating_sub(most));
            c.src_in_rec_ns = rec.clamp(first, last.max(first));
        } else {
            let first = c.src_in_rec_ns + MIN_CLIP_NS;
            let last = reach.1.min(c.src_in_rec_ns.saturating_add(most));
            c.src_out_rec_ns = rec.clamp(first, last.max(first));
        }
        c
    }

    /// The two pieces of this clip when it is cut `at_tl` into it.
    pub(crate) fn cut(&self, at_tl: i64) -> (Clip, Clip) {
        let (mut left, mut right) = (self.clone(), self.fresh());
        right.transition = None;
        if self.is_hold() {
            let whole = i64::from(self.speed.den);
            let den = (at_tl * whole / self.tl_len().max(1)).clamp(1, whole - 1) as u32;
            left.speed.den = den;
            right.speed.den = self.speed.den - den;
            return (left, right);
        }
        let edge = self.edge_at(at_tl);
        if self.fx.reversed {
            left.src_in_rec_ns = edge;
            right.src_out_rec_ns = edge;
        } else {
            left.src_out_rec_ns = edge;
            right.src_in_rec_ns = edge;
        }
        if let Some(r) = &self.fx.ramp {
            let len = self.tl_len();
            let (a, b) = r.cut(at_tl as f64 / len.max(1) as f64);
            left.speed = Speed::over(left.src_len(), at_tl);
            right.speed = Speed::over(right.src_len(), len - at_tl);
            (left.fx.ramp, right.fx.ramp) = (a, b);
        }
        (left, right)
    }
}

impl Speed {
    const MOST: i64 = 1_000_000;

    /// The speed that plays `src` in `tl`, as close as a fraction of small numbers comes.
    pub fn over(src: i64, tl: i64) -> Speed {
        let (mut a, mut b) = (src.max(1), tl.max(1));
        let (mut last, mut here) = ((0i64, 1i64), (1i64, 0i64));
        while b != 0 {
            let q = a / b;
            let next = (
                q.saturating_mul(here.0).saturating_add(last.0),
                q.saturating_mul(here.1).saturating_add(last.1),
            );
            if next.0 > Self::MOST || next.1 > Self::MOST {
                break;
            }
            (last, here) = (here, next);
            (a, b) = (b, a % b);
        }
        Speed {
            num: here.0.clamp(1, Self::MOST) as u32,
            den: here.1.clamp(1, Self::MOST) as u32,
        }
    }

    /// The speed closest to `factor`.
    pub fn near(factor: f64) -> Speed {
        Self::over((factor * 10_000.0).round() as i64, 10_000)
    }
}

/// The crop the whole recording has: that of every clip which shows the recording's own picture,
/// when they agree.
pub(crate) fn common_crop(edl: &Edl, own_end: i64) -> Option<&Crop> {
    let own = |c: &&Clip| !c.hidden && c.source.is_none() && c.src_in_rec_ns < own_end;
    let mut crops = edl.clips.iter().filter(own).map(|c| c.fx.crop.as_ref());
    let first = crops.next()??;
    crops.all(|c| c == Some(first)).then_some(first)
}

impl ProjectV1 {
    /// How large the recording's own pictures are as `edl` shows them; they give the frame its
    /// original shape. A crop shapes it only when there is one picture and all of it has that crop.
    pub fn shapes(&self, edl: &Edl) -> Vec<SizePx> {
        let size = |s: &crate::project::ScreenSegment| SizePx {
            w: s.content_px.w,
            h: s.content_px.h,
        };
        let mut sizes: Vec<SizePx> = self.first_sections().map(size).collect();
        let own_end = self.recording.joined.first().map(|p| p.start_rec_ns);
        if let ([only], Some(c)) = (
            sizes.as_mut_slice(),
            common_crop(edl, own_end.unwrap_or(i64::MAX)),
        ) {
            *only = c.size_on(*only);
        }
        sizes
    }
}

#[cfg(test)]
mod tests;
