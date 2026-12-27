//! Pictures laid over the video (ADR-121), scaled and rounded for one canvas.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use sc_core::effects::Crop;
use sc_core::image::RgbaImage;
use sc_core::motion::{Pose, drawn_scale};
use sc_core::pictures::Picture;
use sc_core::{Error, Result};
use sc_geometry::SizePx;
use skia_safe::{Canvas, ClipOp, Data, Image, Paint, RRect, Rect};

use crate::background::sampling;
use crate::engine::TextFrame;
use crate::raster::{blank, rgba_info};

/// The longest side drawn; a bigger one is stretched by the renderer.
const MAX_PX: f64 = 4096.0;
/// Clear pixels around the drawing, so turned edges stay smooth.
const MARGIN: u32 = 1;
const KEEP_BYTES: usize = 192 << 20;
const KEEP_DECODED: usize = 3;

#[derive(Default)]
pub struct PictureCache {
    decoded: VecDeque<(String, Image)>,
    drawn: HashMap<u64, Arc<RgbaImage>>,
    failed: HashSet<String>,
}

impl PictureCache {
    /// Tries the files again that could not be read.
    pub fn retry(&mut self) {
        self.failed.clear();
    }

    /// `p` where `pose` has it on `canvas`. `None` for one that can't be read, told once.
    pub fn frame(
        &mut self,
        (p, pose): (&Picture, &Pose),
        canvas: SizePx,
        project_dir: &Path,
        on_error: impl FnOnce(Error),
    ) -> Option<TextFrame> {
        if self.failed.contains(&p.file) {
            return None;
        }
        match self.draw(p, pose, canvas, project_dir) {
            Ok(f) => Some(f),
            Err(e) => {
                self.failed.insert(p.file.clone());
                on_error(e);
                None
            }
        }
    }

    /// Lets go of old drawings when there are too many; `now` are the ones showing.
    pub fn trim(&mut self, now: &[u64]) {
        let bytes: usize = self.drawn.values().map(|i| i.data.len()).sum();
        if bytes > KEEP_BYTES {
            self.drawn.retain(|k, _| now.contains(k));
        }
    }

    fn draw(
        &mut self,
        p: &Picture,
        pose: &Pose,
        canvas: SizePx,
        project_dir: &Path,
    ) -> Result<TextFrame> {
        let k = drawn_scale(pose.scale);
        let (w, h) = p.size_on(canvas);
        let (w, h) = (w * k, h * k);
        let fit = (MAX_PX / w.max(h)).min(1.0);
        let side = |v: f64| (v * fit).round().max(1.0) as u32;
        let size = SizePx {
            w: side(w),
            h: side(h),
        };
        let mut hash = DefaultHasher::new();
        (
            "picture",
            &p.file,
            size.w,
            size.h,
            p.corner_radius.to_bits(),
            p.crop.as_ref().map(|c| {
                let r = c.rect_norm;
                let r = [r.x, r.y, r.w, r.h].map(f64::to_bits);
                (r, c.quarter_turns, c.flip)
            }),
        )
            .hash(&mut hash);
        let key = hash.finish();
        let image = match self.drawn.get(&key) {
            Some(i) => i.clone(),
            None => {
                let image = self.image(p, project_dir)?;
                let i = Arc::new(draw(image, size, p.corner_radius, p.crop.as_ref())?);
                self.drawn.insert(key, i.clone());
                i
            }
        };
        let spot = Spot::new(p, pose, canvas, size, MARGIN as f32);
        Ok(TextFrame {
            id: p.id.clone(),
            image,
            key,
            to_canvas: spot.to_canvas,
            opacity: pose.opacity as f32,
            quad: spot.quad,
            unresolved: 0,
        })
    }

    fn image(&mut self, p: &Picture, project_dir: &Path) -> Result<&Image> {
        if let Some(i) = self.decoded.iter().position(|(f, _)| *f == p.file) {
            self.decoded.swap(0, i);
        } else {
            let path = sc_core::project::file_in(project_dir, &p.file)?;
            let bytes = sc_core::project::read_background_file(&path)?;
            let image = Image::from_encoded(Data::new_copy(&bytes))
                .and_then(|i| i.make_raster_image(None, None))
                .ok_or_else(|| Error::Invalid("it is not a PNG or JPEG".into()))?;
            self.decoded.push_front((p.file.clone(), image));
            self.decoded.truncate(KEEP_DECODED);
        }
        self.decoded
            .front()
            .map(|(_, i)| i)
            .ok_or_else(|| Error::Other("no picture".into()))
    }
}

/// The pictures on at `tl`, lowest first.
pub fn shown(items: &[Picture], tl: i64) -> Vec<(&Picture, Pose)> {
    let on = |p| Some((p, Picture::pose_at(p, tl)?));
    let mut on: Vec<_> = items.iter().filter_map(on).collect();
    on.sort_by_key(|(p, _)| p.layer);
    on
}

/// Where a picture is on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// From the pixels of its drawing, `margin` around it included.
    pub to_canvas: [f32; 6],
    /// Its corners, clockwise from the top left.
    pub quad: [(f32, f32); 4],
}

impl Spot {
    /// For a drawing of `p` that is `size` big inside a `margin`.
    pub fn new(p: &Picture, pose: &Pose, canvas: SizePx, size: SizePx, margin: f32) -> Spot {
        let (w, h) = p.size_on(canvas);
        let (dw, dh) = (size.w as f32, size.h as f32);
        let k = |on: f64, drawn: f32| (on * pose.scale) as f32 / drawn;
        let (kx, ky) = (k(w, dw), k(h, dh));
        let (s, c) = (pose.rotation_deg as f32).to_radians().sin_cos();
        let (cx, cy) = (
            (pose.center.x * f64::from(canvas.w)) as f32,
            (pose.center.y * f64::from(canvas.h)) as f32,
        );
        let (ax, ay) = (dw / 2.0 + margin, dh / 2.0 + margin);
        let m = [kx * c, kx * s, -ky * s, ky * c];
        let corner = |dx: f32, dy: f32| {
            let (x, y) = (dx * dw / 2.0, dy * dh / 2.0);
            (cx + m[0] * x + m[2] * y, cy + m[1] * x + m[3] * y)
        };
        Spot {
            to_canvas: [
                m[0],
                m[1],
                m[2],
                m[3],
                cx - m[0] * ax - m[2] * ay,
                cy - m[1] * ax - m[3] * ay,
            ],
            quad: [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ],
        }
    }
}

fn draw(image: &Image, size: SizePx, corner_radius: f64, crop: Option<&Crop>) -> Result<RgbaImage> {
    let whole = SizePx {
        w: size.w + 2 * MARGIN,
        h: size.h + 2 * MARGIN,
    };
    let mut out = blank(whole)?;
    let info = rgba_info(whole)?;
    let stride = out.stride;
    let canvas = Canvas::from_raster_direct(&info, &mut out.data, Some(stride), None)
        .ok_or_else(|| Error::Other(format!("Skia rejected a {}x{} raster", whole.w, whole.h)))?;
    let (w, h) = (size.w as f32, size.h as f32);
    let dst = Rect::from_xywh(MARGIN as f32, MARGIN as f32, w, h);
    let r = corner_radius as f32 * w.min(h) / 2.0;
    if r > 0.0 {
        canvas.clip_rrect(RRect::new_rect_xy(dst, r, r), ClipOp::Intersect, true);
    }
    let (iw, ih) = (image.width().max(1) as f32, image.height().max(1) as f32);
    let whole = Crop::default();
    let crop = crop.unwrap_or(&whole);
    let r = crop.rect_norm;
    let (rw, rh) = (w / r.w as f32, h / r.h as f32);
    canvas.clip_rect(dst, ClipOp::Intersect, true);
    canvas.translate((dst.left - r.x as f32 * rw, dst.top - r.y as f32 * rh));
    if crop.flip {
        canvas.translate((rw, 0.0));
        canvas.scale((-1.0, 1.0));
    }
    // The turned picture, of which the crop is a part, is now `rw` by `rh`.
    let (tw, th) = if crop.quarter_turns % 2 == 1 {
        (rh, rw)
    } else {
        (rw, rh)
    };
    canvas.translate((rw / 2.0, rh / 2.0));
    canvas.rotate(90.0 * f32::from(crop.quarter_turns % 4), None);
    canvas.draw_image_rect_with_sampling_options(
        image,
        None,
        Rect::from_xywh(-tw / 2.0, -th / 2.0, tw, th),
        sampling((tw / iw).max(th / ih)),
        &Paint::default(),
    );
    drop(canvas);
    Ok(out)
}
