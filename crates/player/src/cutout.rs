//! Green screen (ADR-128): which part of a frame stays and what shows behind it, found once for
//! each frame.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use sc_core::cutout::{Behind as Wanted, Cutout};
use sc_core::image::RgbaImage;
use sc_core::project::{Background, Fit, Rgba};
use sc_geometry::{PointF, SizePx};
use sc_platform::{Decoder, FrameBuffer, Mask, PeopleFinder, Result};
use sc_render::{Behind, Cut, CutBy};
use sc_text::BackgroundCache;

/// How much of a coloured wall's shine goes from what stays.
const SPILL: f32 = 0.6;
/// The long side of the picture the blur is made on.
const BLUR_PX: u32 = 256;
/// Both of a transition's clips and the camera, now and a frame ago.
const KEEP: usize = 6;

/// A [`Cutout`] found on one frame.
#[derive(Clone)]
pub(crate) struct Found {
    by: By,
    behind: Backing,
}

#[derive(Clone)]
enum By {
    Mask(Arc<Mask>),
    Color { rgb: [u8; 3], near: f32, soft: f32 },
}

#[derive(Clone)]
enum Backing {
    Nothing,
    Color([u8; 3]),
    Picture(Arc<RgbaImage>),
    Blurred(Arc<RgbaImage>),
}

impl Found {
    pub fn cut(&self) -> Cut<'_> {
        Cut {
            by: match &self.by {
                By::Mask(m) => CutBy::Mask(m),
                By::Color { rgb, near, soft } => CutBy::Color {
                    rgb: *rgb,
                    near: *near,
                    soft: *soft,
                    spill: SPILL,
                },
            },
            behind: match &self.behind {
                Backing::Nothing => Behind::Nothing,
                Backing::Color(c) => Behind::Color(*c),
                Backing::Picture(image) => Behind::Picture {
                    image,
                    key: Arc::as_ptr(image) as u64,
                },
                Backing::Blurred(image) => Behind::Frame(image),
            },
        }
    }
}

pub(crate) struct Cutouts {
    people: Option<Arc<dyn PeopleFinder>>,
    masks: VecDeque<(FrameBuffer, Arc<Mask>)>,
    blurred: VecDeque<(FrameBuffer, (u64, bool), Arc<RgbaImage>)>,
    pictures: BackgroundCache,
    /// Better edges instead of keeping up with playback.
    pub finely: bool,
    told: bool,
}

fn same(a: &FrameBuffer, b: &FrameBuffer) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(&a.0), Arc::as_ptr(&b.0))
}

fn bytes(c: Rgba) -> [u8; 3] {
    let v = |i: usize| (c.0[i].clamp(0.0, 1.0) * 255.0).round() as u8;
    [v(0), v(1), v(2)]
}

impl Cutouts {
    pub fn new(decoder: &dyn Decoder) -> Cutouts {
        Cutouts {
            people: decoder.people(),
            masks: VecDeque::new(),
            blurred: VecDeque::new(),
            pictures: BackgroundCache::new(3),
            finely: false,
            told: false,
        }
    }

    /// `None` leaves the picture whole: for a kind only a later version knows, on a system that
    /// can't find people, and when looking for them failed.
    pub fn find(
        &mut self,
        wanted: Option<&Cutout>,
        frame: &FrameBuffer,
        canvas: SizePx,
        project_dir: &Path,
    ) -> Option<Found> {
        let c = wanted?.checked();
        let by = match c.by.as_str() {
            Cutout::COLOR => By::Color {
                rgb: bytes(c.color),
                near: c.reach as f32,
                soft: c.soft as f32,
            },
            Cutout::PERSON => By::Mask(match self.mask(frame)? {
                Ok(m) => m,
                Err(e) => {
                    if !std::mem::replace(&mut self.told, true) {
                        tracing::warn!("sc_player: looking for people: {e}");
                    }
                    return None;
                }
            }),
            _ => return None,
        };
        let behind = match &c.behind {
            Wanted::Nothing | Wanted::Other(_) => Backing::Nothing,
            Wanted::Color { color } => Backing::Color(bytes(*color)),
            Wanted::Blur { amount } => match self.blur(frame, &by, *amount) {
                Ok(i) => Backing::Blurred(i),
                Err(e) => {
                    tracing::warn!("sc_player: blurring a background: {e}");
                    return None;
                }
            },
            Wanted::Picture { file } => {
                let bg = Background::Image {
                    asset: file.clone(),
                    sha256: String::new(),
                    fit: Fit::Cover,
                    focus_norm: PointF { x: 0.5, y: 0.5 },
                };
                match self.pictures.get(&bg, canvas, project_dir) {
                    Ok(i) => Backing::Picture(i),
                    Err(e) => {
                        tracing::warn!("sc_player: background {file}: {e}");
                        Backing::Nothing
                    }
                }
            }
        };
        Some(Found { by, behind })
    }

    fn mask(&mut self, frame: &FrameBuffer) -> Option<Result<Arc<Mask>>> {
        if let Some((_, m)) = self.masks.iter().find(|(f, _)| same(f, frame)) {
            return Some(Ok(m.clone()));
        }
        let found = self.people.as_ref()?.mask(frame, self.finely);
        Some(found.map(|m| {
            let m = Arc::new(m);
            self.masks.push_front((frame.clone(), m.clone()));
            self.masks.truncate(KEEP);
            m
        }))
    }

    fn blur(&mut self, frame: &FrameBuffer, by: &By, amount: f64) -> Result<Arc<RgbaImage>> {
        let key = (amount.to_bits(), matches!(by, By::Mask(_)));
        let known = self
            .blurred
            .iter()
            .find(|b| same(&b.0, frame) && b.1 == key);
        if let Some((_, _, i)) = known {
            return Ok(i.clone());
        }
        let mask = match by {
            By::Mask(m) => Some(&**m),
            By::Color { .. } => None,
        };
        let i = Arc::new(blurred(frame, mask, amount)?);
        self.blurred.push_front((frame.clone(), key, i.clone()));
        self.blurred.truncate(KEEP);
        Ok(i)
    }
}

/// A small copy of `frame` out of focus. What the mask keeps does not bleed into it, or a glow in
/// the colours of the person would be around them.
fn blurred(frame: &FrameBuffer, mask: Option<&Mask>, amount: f64) -> Result<RgbaImage> {
    let size = frame.0.size();
    let k = f64::from(BLUR_PX) / f64::from(size.w.max(size.h).max(1));
    let side = |v: u32| ((f64::from(v) * k.min(1.0)).round() as usize).max(2);
    let (w, h) = (side(size.w), side(size.h));
    let mut px = vec![[0f32; 4]; w * h];
    frame.0.with_nv12(&mut |v| {
        let (fw, fh) = (v.size.w as usize, v.size.h as usize);
        let (lift, gain) = if v.full_range {
            (0.0, 1.0)
        } else {
            (16.0, 255.0 / 219.0)
        };
        let tint = if v.full_range { 1.0 } else { 255.0 / 224.0 };
        for (y, row) in px.chunks_exact_mut(w).enumerate() {
            for (x, p) in row.iter_mut().enumerate() {
                // Four samples of each cell: enough for a picture that is blurred next.
                let mut sum = [0f32; 3];
                for (dx, dy) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
                    let (sx, sy) = ((4 * x + dx) * fw / (4 * w), (4 * y + dy) * fh / (4 * h));
                    let uv = sy / 2 * v.uv_stride + sx / 2 * 2;
                    let get = |s: &[u8], i: usize| f32::from(s.get(i).copied().unwrap_or(128));
                    sum[0] += (get(v.y, sy * v.y_stride + sx) - lift) * gain;
                    sum[1] += (get(v.uv, uv) - 128.0) * tint;
                    sum[2] += (get(v.uv, uv + 1) - 128.0) * tint;
                }
                let [l, cb, cr] = sum.map(|s| s / 4.0);
                let goes = mask.map_or(1.0, |m| {
                    let at = |v: usize, n: usize, side: u32| (2 * v + 1) * side as usize / (2 * n);
                    let i = at(y, h, m.size.h) * m.stride + at(x, w, m.size.w);
                    1.0 - f32::from(m.data.get(i).copied().unwrap_or(0)) / 255.0
                });
                let goes = goes.max(0.001);
                *p = [
                    (l + 1.5748 * cr) * goes,
                    (l - 0.1873 * cb - 0.4681 * cr) * goes,
                    (l + 1.8556 * cb) * goes,
                    goes,
                ];
            }
        }
    })?;
    let radius = 1 + (amount.clamp(0.0, 1.0) * f64::from(BLUR_PX) / 16.0).round() as usize;
    for _ in 0..3 {
        smear(&mut px, w, h, radius);
    }
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    let data = px
        .iter()
        .flat_map(|p| [byte(p[0] / p[3]), byte(p[1] / p[3]), byte(p[2] / p[3]), 255])
        .collect();
    Ok(RgbaImage {
        size: SizePx {
            w: w as u32,
            h: h as u32,
        },
        stride: w * 4,
        data,
    })
}

/// A box blur in both directions, the edge pixels going on past the edges.
fn smear(px: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
    let mut line = Vec::new();
    let mut pass = |start: usize, step: usize, n: usize| {
        line.clear();
        line.extend((0..n).map(|i| px[start + i * step]));
        let at = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
        let r = r as isize;
        let mut sum = [0f32; 4];
        for i in -r..=r {
            let v = at(i);
            for c in 0..4 {
                sum[c] += v[c];
            }
        }
        for i in 0..n as isize {
            px[start + i as usize * step] = sum.map(|s| s / (2 * r + 1) as f32);
            let (on, off) = (at(i + r + 1), at(i - r));
            for c in 0..4 {
                sum[c] += on[c] - off[c];
            }
        }
    };
    for y in 0..h {
        pass(y * w, 1, w);
    }
    for x in 0..w {
        pass(x, w, h);
    }
}

#[cfg(test)]
mod tests {
    use sc_platform::CpuNv12Frame;

    use super::*;

    /// Grey on the left, white on the right, where the mask keeps the white.
    fn half() -> (FrameBuffer, Mask) {
        let size = SizePx { w: 64, h: 32 };
        let mut f = CpuNv12Frame::black(size, false);
        for (i, y) in f.y.iter_mut().enumerate() {
            *y = if i % 64 < 32 { 126 } else { 235 };
        }
        let mask = Mask {
            size: SizePx { w: 2, h: 1 },
            stride: 2,
            data: vec![0, 255],
        };
        (FrameBuffer(Arc::new(f)), mask)
    }

    #[test]
    fn a_person_does_not_glow_into_the_blur_around_them() {
        let (frame, mask) = half();
        let at = |i: &RgbaImage, x: usize| i.data[(16 * i.size.w as usize + x) * 4];
        let plain = blurred(&frame, None, 0.5).expect("blurs");
        assert_eq!(plain.size, SizePx { w: 64, h: 32 });
        assert!(at(&plain, 30) > 160, "{}", at(&plain, 30));
        let kept = blurred(&frame, Some(&mask), 0.5).expect("blurs");
        assert!(at(&kept, 30).abs_diff(128) <= 2, "{}", at(&kept, 30));
        assert!(at(&kept, 2).abs_diff(128) <= 1);
    }

    #[test]
    fn a_blur_made_for_a_coloured_wall_is_not_used_for_a_person() {
        let (frame, mask) = half();
        let mut c = Cutouts {
            people: None,
            masks: VecDeque::new(),
            blurred: VecDeque::new(),
            pictures: BackgroundCache::new(1),
            finely: false,
            told: false,
        };
        let color = By::Color {
            rgb: [0, 255, 0],
            near: 0.4,
            soft: 0.1,
        };
        let wall = c.blur(&frame, &color, 0.5).expect("blurs");
        let person = c
            .blur(&frame, &By::Mask(Arc::new(mask)), 0.5)
            .expect("blurs");
        assert_ne!(wall.data, person.data);
        let again = c.blur(&frame, &color, 0.5).expect("blurs");
        assert!(Arc::ptr_eq(&wall, &again));
    }
}
