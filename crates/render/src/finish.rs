//! What is done to a frame's own picture before it is placed (ADR-126, ADR-128): turned, cut out
//! of its background, and coloured. Runs on the prefiltered texels. The shader in `stage.rs`
//! mirrors [`FinishPlan::texel`] line for line.

use sc_core::image::RgbaImage;
use sc_core::look::{Adjust, Look};
use sc_geometry::{PointF, RectPx, SizePx};
use sc_platform::Mask;

use crate::maths::{self, ScreenPlan};

/// Quarter turns clockwise, then mirrored left to right.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Turn {
    pub quarters: u8,
    pub flip: bool,
}

impl Turn {
    pub fn is_none(self) -> bool {
        self.quarters.is_multiple_of(4) && !self.flip
    }

    /// How large a picture of `size` is once turned.
    pub fn size(self, size: SizePx) -> SizePx {
        if self.quarters.is_multiple_of(2) {
            size
        } else {
            SizePx {
                w: size.h,
                h: size.w,
            }
        }
    }

    /// Where `(x, y)` of a turned picture is in the picture as recorded, `w` by `h`: the point is
    /// `(o + a·x + b·y)` per axis, returned as `[ax, bx, ox, ay, by, oy]`.
    fn back(self, w: f64, h: f64) -> [f64; 6] {
        let turned_w = if self.quarters.is_multiple_of(2) {
            w
        } else {
            h
        };
        let (s, o) = if self.flip {
            (-1.0, turned_w)
        } else {
            (1.0, 0.0)
        };
        match self.quarters % 4 {
            0 => [s, 0.0, o, 0.0, 1.0, 0.0],
            1 => [0.0, 1.0, 0.0, -s, 0.0, h - o],
            2 => [-s, 0.0, w - o, 0.0, -1.0, h],
            _ => [0.0, -1.0, w, s, 0.0, o],
        }
    }

    /// [`Turn::back`] for whole pixels: `[ax, bx, ox, ay, by, oy]`.
    pub(crate) fn back_px(self, frame: SizePx) -> [i32; 6] {
        let m = self.back(f64::from(frame.w), f64::from(frame.h));
        let at = |a: f64, b: f64, o: f64| (a * 0.5 + b * 0.5 + o - 0.5).round() as i32;
        [
            m[0] as i32,
            m[1] as i32,
            at(m[0], m[1], m[2]),
            m[3] as i32,
            m[4] as i32,
            at(m[3], m[4], m[5]),
        ]
    }

    /// `at`, in fractions of the picture as recorded, in fractions of it turned.
    pub fn point(self, at: PointF) -> PointF {
        let (x, y) = match self.quarters % 4 {
            0 => (at.x, at.y),
            1 => (1.0 - at.y, at.x),
            2 => (1.0 - at.x, 1.0 - at.y),
            _ => (at.y, 1.0 - at.x),
        };
        PointF {
            x: if self.flip { 1.0 - x } else { x },
            y,
        }
    }

    /// A part of a picture of `size` as it was recorded, once that is turned.
    pub fn rect_px(self, r: RectPx, size: SizePx) -> RectPx {
        let (w, h) = (size.w as i32, size.h as i32);
        let (right, below) = (w - r.x - r.w as i32, h - r.y - r.h as i32);
        let (x, y) = match self.quarters % 4 {
            0 => (r.x, r.y),
            1 => (below, r.x),
            2 => (right, below),
            _ => (r.y, right),
        };
        let part = self.size(SizePx { w: r.w, h: r.h });
        let turned_w = self.size(size).w as i32;
        RectPx {
            x: if self.flip {
                turned_w - x - part.w as i32
            } else {
                x
            },
            y,
            w: part.w,
            h: part.h,
        }
    }

    /// `[x, y, w, h]` likewise.
    pub fn rect(self, r: [f64; 4]) -> [f64; 4] {
        let at = |x, y| self.point(PointF { x, y });
        let (a, b) = (at(r[0], r[1]), at(r[0] + r[2], r[1] + r[3]));
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        [x, y, (a.x - b.x).abs(), (a.y - b.y).abs()]
    }
}

#[derive(Debug, Clone, Default)]
pub struct Finish<'a> {
    pub turn: Turn,
    /// Clockwise, about the middle of the layer's `src`, which has to reach far enough around
    /// what is shown.
    pub angle_deg: f64,
    /// What a crop leaves of the layer's `src`, in fractions of it: a vignette and a picture
    /// behind fill that. `None` for all of it.
    pub part: Option<[f64; 4]>,
    pub grade: Option<Grade>,
    pub cut: Option<Cut<'a>>,
    /// Corners of the picture, in its own pixels.
    pub radius_px: f64,
}

impl Finish<'_> {
    pub(crate) fn see_through(&self) -> bool {
        self.radius_px > 0.0
            || (self.cut.as_ref()).is_some_and(|c| matches!(c.behind, Behind::Nothing))
    }

    pub(crate) fn is_plain(&self) -> bool {
        self.turn.is_none()
            && self.angle_deg == 0.0
            && self.grade.is_none()
            && self.cut.is_none()
            && self.radius_px <= 0.0
    }
}

/// What is taken out of the picture and what shows there instead.
#[derive(Debug, Clone)]
pub struct Cut<'a> {
    pub by: CutBy<'a>,
    pub behind: Behind<'a>,
}

#[derive(Debug, Clone)]
pub enum CutBy<'a> {
    /// What has nearly this colour goes. `near` is how far off it still goes completely and
    /// `soft` how much further until it stays, both 0 to 1; `spill` takes the colour's shine off
    /// what stays.
    Color {
        rgb: [u8; 3],
        near: f32,
        soft: f32,
        spill: f32,
    },
    /// What stays, over the whole frame as it was recorded.
    Mask(&'a Mask),
}

#[derive(Debug, Clone)]
pub enum Behind<'a> {
    /// Whatever the layer is drawn over.
    Nothing,
    Color([u8; 3]),
    /// Fills what shows of the layer's `src`, cropped to it. Same key ⇒ same pixels.
    Picture {
        image: &'a RgbaImage,
        key: u64,
    },
    /// A small picture of the whole frame as it was recorded: its blurred self.
    Frame(&'a RgbaImage),
}

/// A [`Look`] in whole numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grade {
    /// Red, green and blue from red, green, blue and 1, in 4096ths.
    pub(crate) matrix: [[i32; 4]; 3],
    pub(crate) curve: [i32; 256],
    /// 0..=256.
    pub(crate) vignette: i32,
}

impl Grade {
    /// `None` when the look changes nothing.
    pub fn of(look: &Look) -> Option<Grade> {
        let look = look.checked()?;
        if look.is_off() {
            return None;
        }
        let mut m = IDENTITY;
        let mut curve: [f64; 256] = std::array::from_fn(|i| i as f64 / 255.0);
        let mut vignette = 0.0f64;
        let s = look.strength;
        let filter = look.the_filter().filter(|_| s > 0.0);
        if let Some(f) = filter {
            let a = f.adjust.map(|v| v * s);
            m = over(&colour(&a), &m);
            for (row, (dark, bright)) in m.iter_mut().zip(f.dark.iter().zip(&f.bright)) {
                let k = 1.0 + (bright - dark) * s;
                for v in row.iter_mut() {
                    *v *= k;
                }
                row[3] += dark * s;
            }
            curve = curve.map(|v| tone(&a, v));
            vignette = a.vignette;
        }
        let a = look.adjust;
        m = over(&colour(&a), &m);
        curve = curve.map(|v| tone(&a, v));
        vignette = 1.0 - (1.0 - vignette) * (1.0 - a.vignette);
        let mut last = 0;
        Some(Grade {
            matrix: std::array::from_fn(|r| {
                std::array::from_fn(|c| {
                    let k = if c == 3 { 255.0 } else { 1.0 };
                    ((m[r][c] * k).clamp(-2048.0, 2048.0) * 4096.0).round() as i32
                })
            }),
            curve: std::array::from_fn(|i| {
                last = last.max((curve[i].clamp(0.0, 1.0) * 255.0).round() as i32);
                last
            }),
            vignette: (vignette * 256.0).round() as i32,
        })
    }

    /// `rgb` (0..=255 each) graded, before the vignette.
    #[inline]
    pub fn apply(&self, rgb: [i32; 3]) -> [i32; 3] {
        self.matrix.map(|m| {
            let v = (m[0] * rgb[0] + m[1] * rgb[1] + m[2] * rgb[2] + m[3] + 2048) >> 12;
            self.curve[v.clamp(0, 255) as usize]
        })
    }
}

type Matrix = [[f64; 4]; 3];

const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// `a` after `b`.
fn over(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            let own = if c == 3 { a[r][3] } else { 0.0 };
            (0..3).map(|i| a[r][i] * b[i][c]).sum::<f64>() + own
        })
    })
}

fn colour(a: &Adjust) -> Matrix {
    let luma = [0.2126, 0.7152, 0.0722];
    let k = 1.0 + a.saturation;
    let gain = [
        1.0 + 0.22 * a.warmth + 0.08 * a.tint,
        1.0 + 0.03 * a.warmth - 0.16 * a.tint,
        1.0 - 0.28 * a.warmth + 0.08 * a.tint,
    ];
    std::array::from_fn(|r| {
        std::array::from_fn(|c| match c {
            3 => 0.0,
            _ => gain[r] * (luma[c] * (1.0 - k) + if r == c { k } else { 0.0 }),
        })
    })
}

fn tone(a: &Adjust, v: f64) -> f64 {
    let lit = if a.brightness >= 0.0 {
        let gain = 1.0 + 1.4 * a.brightness;
        v * gain / (1.0 + (gain - 1.0) * v)
    } else {
        v * (1.0 + 0.75 * a.brightness)
    };
    let v = lit.clamp(0.0, 1.0);
    let steep = v * v * (3.0 - 2.0 * v);
    let v = if a.contrast >= 0.0 {
        let twice = steep * steep * (3.0 - 2.0 * steep);
        let to = steep + (twice - steep) * a.contrast;
        v + (to - v) * a.contrast
    } else {
        v + (0.5 + (v - 0.5) * 0.35 - v) * -a.contrast
    };
    let v = v + a.highlights * v * v * (1.0 - v) + a.shadows * v * (1.0 - v) * (1.0 - v);
    0.2 * a.fade + v * (1.0 - 0.28 * a.fade)
}

/// Maps a position to another: `x' = m0·x + m2·y + m4`, `y' = m1·x + m3·y + m5`.
type Map = [f64; 6];

/// `a` after `b`.
fn after(a: &Map, b: &Map) -> Map {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

#[derive(Debug, Clone)]
pub(crate) enum Key<'a> {
    Color {
        cb: i32,
        cr: i32,
        near: f32,
        per: f32,
        /// The channel the colour is strongest in, and how much of its shine goes, in 256ths.
        channel: i32,
        spill: i32,
    },
    Mask(&'a Mask),
}

/// A [`Finish`] in the prefiltered texels it runs on.
#[derive(Debug, Clone)]
pub(crate) struct FinishPlan<'a> {
    pub p: [i32; 2],
    /// Texel to texel, when the picture is turned by some degrees.
    pub turn: Option<[f32; 6]>,
    pub grade: Option<Grade>,
    pub key: Option<Key<'a>>,
    pub mask_map: [f32; 6],
    pub behind: Behind<'a>,
    pub behind_map: [f32; 6],
    /// Twice the middle of what the vignette is around, and its size, in texels.
    pub vignette_at: [f32; 4],
    /// Box factors, half the size and the corner radius, in the picture's pixels.
    pub round: Option<[f32; 5]>,
}

impl<'a> FinishPlan<'a> {
    /// `None` when the texels are used as they are. `frame` is the frame's size as recorded.
    pub(crate) fn new(
        finish: &Finish<'a>,
        plan: &ScreenPlan,
        frame: SizePx,
    ) -> Option<FinishPlan<'a>> {
        let [sx, sy, sw, sh] = plan.src.map(f64::from);
        let [kx, ky] = plan.k.map(f64::from);
        let [pw, ph] = plan.p;
        let angle = if finish.angle_deg.is_finite() {
            finish.angle_deg
        } else {
            0.0
        };
        let turn: Option<Map> = (angle.abs() > 1e-6).then(|| {
            let (sin, cos) = angle.to_radians().sin_cos();
            let (cx, cy) = (sw / 2.0 / kx, sh / 2.0 / ky);
            let (a, b, c, d) = (cos, -sin * kx / ky, sin * ky / kx, cos);
            [a, b, c, d, cx - a * cx - c * cy, cy - b * cx - d * cy]
        });
        let radius = finish.radius_px.max(0.0).min(sw.min(sh) / 2.0);
        let grade = finish.grade.clone();
        if turn.is_none() && grade.is_none() && finish.cut.is_none() && radius <= 0.0 {
            return None;
        }
        let vignette_at = match finish.part {
            None => [pw, ph, pw, ph].map(|v| v as f32),
            Some([x, y, w, h]) => {
                let (across, down) = (sw / kx, sh / ky);
                let mid = [(2.0 * x + w) * across, (2.0 * y + h) * down];
                [mid[0], mid[1], w * across, h * down].map(|v| v as f32)
            }
        };
        let (fw, fh) = (f64::from(frame.w), f64::from(frame.h));
        let back = finish.turn.back(fw, fh);
        let to_frame = |to: SizePx| -> [f32; 6] {
            let (tw, th) = (f64::from(to.w) / fw, f64::from(to.h) / fh);
            let placed: Map = [kx, 0.0, 0.0, ky, sx, sy];
            let there: Map = [
                back[0] * tw,
                back[3] * th,
                back[1] * tw,
                back[4] * th,
                back[2] * tw,
                back[5] * th,
            ];
            let m = after(&there, &placed);
            turn.map_or(m, |t| after(&m, &t)).map(|v| v as f32)
        };
        let mut mask_map = [0.0; 6];
        let mut behind_map = [0.0; 6];
        let mut behind = Behind::Nothing;
        let key = finish.cut.as_ref().map(|cut| {
            behind = cut.behind.clone();
            match &cut.behind {
                Behind::Picture { image, .. } => {
                    let (iw, ih) = (f64::from(image.size.w), f64::from(image.size.h));
                    let [x, y, w, h] = finish.part.unwrap_or([0.0, 0.0, 1.0, 1.0]);
                    let (x, y, w, h) = (x * sw, y * sh, w * sw, h * sh);
                    let k = (iw / w).min(ih / h);
                    let off = [(iw - w * k) / 2.0 - x * k, (ih - h * k) / 2.0 - y * k];
                    behind_map = [kx * k, 0.0, 0.0, ky * k, off[0], off[1]].map(|v| v as f32);
                }
                Behind::Frame(image) => behind_map = to_frame(image.size),
                _ => {}
            }
            match cut.by {
                CutBy::Color {
                    rgb,
                    near,
                    soft,
                    spill,
                } => {
                    let [r, g, b] = rgb.map(i32::from);
                    let (cb, cr) = chroma(r, g, b);
                    let channel = if g >= r && g >= b {
                        1
                    } else if b >= r {
                        2
                    } else {
                        0
                    };
                    let reach = |v: f32| v.clamp(0.0, 1.0) * 128.0;
                    Key::Color {
                        cb,
                        cr,
                        near: reach(near),
                        per: 1.0 / reach(soft).max(1.0),
                        channel,
                        spill: (spill.clamp(0.0, 1.0) * 256.0).round() as i32,
                    }
                }
                CutBy::Mask(mask) => {
                    mask_map = to_frame(mask.size);
                    Key::Mask(mask)
                }
            }
        });
        Some(FinishPlan {
            p: [pw, ph],
            turn: turn.map(|t| t.map(|v| v as f32)),
            grade,
            key,
            mask_map,
            behind,
            behind_map,
            vignette_at,
            round: (radius > 0.0).then(|| [kx, ky, sw / 2.0, sh / 2.0, radius].map(|v| v as f32)),
        })
    }

    pub(crate) fn run(&self, pre: &[[u8; 4]]) -> Vec<[u8; 4]> {
        let [w, h] = self.p;
        let mut out = Vec::with_capacity(pre.len());
        for y in 0..h {
            for x in 0..w {
                out.push(self.texel(pre, x, y).map(|v| v as u8));
            }
        }
        out
    }

    /// Premultiplied.
    fn texel(&self, pre: &[[u8; 4]], x: i32, y: i32) -> [i32; 4] {
        let [w, h] = self.p;
        let at = |x: i32, y: i32| -> [i32; 3] {
            let t = pre[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
            [t[0], t[1], t[2]].map(i32::from)
        };
        let mut v = match &self.turn {
            None => at(x, y),
            Some(m) => {
                let (tx, ty, wx, wy) = maths::text_sample(m, x, y);
                let (a, b) = (at(tx, ty), at(tx + 1, ty));
                let (c, d) = (at(tx, ty + 1), at(tx + 1, ty + 1));
                std::array::from_fn(|i| maths::bilerp(a[i], b[i], c[i], d[i], wx, wy))
            }
        };
        let mut keep = 256;
        match &self.key {
            None => {}
            Some(Key::Color {
                cb,
                cr,
                near,
                per,
                channel,
                spill,
            }) => {
                let (b, r) = chroma(v[0], v[1], v[2]);
                let d2 = (b - cb) * (b - cb) + (r - cr) * (r - cr);
                let t = (((d2 as f32).sqrt() - near) * per).clamp(0.0, 1.0);
                keep = (t * 256.0 + 0.5).floor() as i32;
                let c = *channel as usize;
                let most = v[(c + 1) % 3].max(v[(c + 2) % 3]);
                if v[c] > most {
                    v[c] -= ((v[c] - most) * spill + 128) >> 8;
                }
            }
            Some(Key::Mask(mask)) => {
                let (mw, mh) = (mask.size.w as i32, mask.size.h as i32);
                let at = |x: i32, y: i32| {
                    let i = y.clamp(0, mh - 1) as usize * mask.stride + x.clamp(0, mw - 1) as usize;
                    i32::from(mask.data[i])
                };
                let (tx, ty, wx, wy) = maths::text_sample(&self.mask_map, x, y);
                let m = maths::bilerp(
                    at(tx, ty),
                    at(tx + 1, ty),
                    at(tx, ty + 1),
                    at(tx + 1, ty + 1),
                    wx,
                    wy,
                );
                keep = m + (m >> 7);
            }
        }
        if let Some(g) = &self.grade {
            v = g.apply(v);
        }
        let mut a = 255;
        if keep < 256 {
            let back = match &self.behind {
                Behind::Nothing => None,
                Behind::Color(c) => Some(c.map(i32::from)),
                Behind::Picture { image, .. } | Behind::Frame(image) => {
                    let (iw, ih) = (image.size.w as i32, image.size.h as i32);
                    let at = |x: i32, y: i32| -> [i32; 3] {
                        let o = y.clamp(0, ih - 1) as usize * image.stride
                            + x.clamp(0, iw - 1) as usize * 4;
                        [image.data[o], image.data[o + 1], image.data[o + 2]].map(i32::from)
                    };
                    let (tx, ty, wx, wy) = maths::text_sample(&self.behind_map, x, y);
                    let (a, b) = (at(tx, ty), at(tx + 1, ty));
                    let (c, d) = (at(tx, ty + 1), at(tx + 1, ty + 1));
                    Some(std::array::from_fn(|i| {
                        maths::bilerp(a[i], b[i], c[i], d[i], wx, wy)
                    }))
                }
            };
            match back {
                Some(b) => v = std::array::from_fn(|i| maths::mix256(v[i], b[i], keep)),
                None => {
                    v = v.map(|c| maths::mix256(c, 0, keep));
                    a = maths::mix256(255, 0, keep);
                }
            }
        }
        if let Some(g) = &self.grade
            && g.vignette > 0
        {
            let [mx, my, w, h] = self.vignette_at;
            let fx = ((2 * x + 1) as f32 - mx) / w;
            let fy = ((2 * y + 1) as f32 - my) / h;
            let t = ((fx * fx + fy * fy - 0.3) / 1.7).clamp(0.0, 1.0);
            let s = t * t * (3.0 - 2.0 * t);
            let k = 256 - (s * g.vignette as f32 * 0.9 + 0.5).floor() as i32;
            v = v.map(|c| maths::mix256(c, 0, k));
        }
        if let Some([kx, ky, hw, hh, r]) = self.round {
            let px = (x as f32 + 0.5) * kx - hw;
            let py = (y as f32 + 0.5) * ky - hh;
            let k = maths::coverage(maths::sdf_rrect(px, py, hw, hh, r) / kx.max(ky));
            if k < 256 {
                v = v.map(|c| maths::mix256(c, 0, k));
                a = maths::mix256(a, 0, k);
            }
        }
        [v[0], v[1], v[2], a]
    }
}

/// Full-range BT.709 chroma, each around 0.
#[inline]
fn chroma(r: i32, g: i32, b: i32) -> (i32, i32) {
    (
        (-7_509 * r - 25_259 * g + 32_768 * b + 32_768) >> 16,
        (32_768 * r - 29_763 * g - 3_005 * b + 32_768) >> 16,
    )
}
