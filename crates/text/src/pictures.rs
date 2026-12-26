//! Pictures laid over the video (ADR-121), scaled and rounded for one canvas.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use sc_core::image::RgbaImage;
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

    /// The pictures on at `tl`, lowest first. One that can't be read is left out, told once.
    pub fn frames(
        &mut self,
        items: &[Picture],
        tl: i64,
        canvas: SizePx,
        project_dir: &Path,
        mut on_error: impl FnMut(&Picture, Error),
    ) -> Vec<TextFrame> {
        let mut on: Vec<(&Picture, f64)> = items
            .iter()
            .filter_map(|p| Some((p, p.opacity_at(tl)?)))
            .collect();
        on.sort_by_key(|(p, _)| p.layer);
        let mut out = Vec::with_capacity(on.len());
        for (p, opacity) in on {
            if self.failed.contains(&p.file) {
                continue;
            }
            match self.frame(p, opacity as f32, canvas, project_dir) {
                Ok(f) => out.push(f),
                Err(e) => {
                    self.failed.insert(p.file.clone());
                    on_error(p, e);
                }
            }
        }
        let now: HashSet<u64> = out.iter().map(|f| f.key).collect();
        let bytes: usize = self.drawn.values().map(|i| i.data.len()).sum();
        if bytes > KEEP_BYTES {
            self.drawn.retain(|k, _| now.contains(k));
        }
        out
    }

    fn frame(
        &mut self,
        p: &Picture,
        opacity: f32,
        canvas: SizePx,
        project_dir: &Path,
    ) -> Result<TextFrame> {
        let (w, h) = p.size_on(canvas);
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
        )
            .hash(&mut hash);
        let key = hash.finish();
        let image = match self.drawn.get(&key) {
            Some(i) => i.clone(),
            None => {
                let i = Arc::new(draw(self.image(p, project_dir)?, size, p.corner_radius)?);
                self.drawn.insert(key, i.clone());
                i
            }
        };
        let (s, c) = (p.rotation_deg as f32).to_radians().sin_cos();
        let (kx, ky) = (w as f32 / size.w as f32, h as f32 / size.h as f32);
        let (cx, cy) = (
            (p.center_norm.x * f64::from(canvas.w)) as f32,
            (p.center_norm.y * f64::from(canvas.h)) as f32,
        );
        let (ax, ay) = (image.size.w as f32 / 2.0, image.size.h as f32 / 2.0);
        let m = [kx * c, kx * s, -ky * s, ky * c];
        let to_canvas = [
            m[0],
            m[1],
            m[2],
            m[3],
            cx - m[0] * ax - m[2] * ay,
            cy - m[1] * ax - m[3] * ay,
        ];
        let corner = |dx: f32, dy: f32| {
            let (x, y) = (dx * size.w as f32 / 2.0, dy * size.h as f32 / 2.0);
            (cx + m[0] * x + m[2] * y, cy + m[1] * x + m[3] * y)
        };
        Ok(TextFrame {
            id: p.id.clone(),
            image,
            key,
            to_canvas,
            opacity,
            quad: [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ],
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

fn draw(image: &Image, size: SizePx, corner_radius: f64) -> Result<RgbaImage> {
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
    canvas.draw_image_rect_with_sampling_options(
        image,
        None,
        dst,
        sampling(w / image.width().max(1) as f32),
        &Paint::default(),
    );
    drop(canvas);
    Ok(out)
}
