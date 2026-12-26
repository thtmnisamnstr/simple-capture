//! Pictures laid over the video (ADR-121): a logo, a photo, a screenshot. Like text, a picture
//! lives on the edited timeline and is placed on the canvas; it is drawn under the text.

use std::path::Path;

use sc_geometry::{PointF, SizePx};
use serde::{Deserialize, Serialize};

use crate::edit::{Doc, EditOp, LEAST_ROOM_NS, MIN_TEXT_NS, Timed};
use crate::fsio::Copied;
use crate::project::{Extra, is_project_relative};
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub id: String,
    /// A PNG or JPEG inside the project, in `assets/`.
    pub file: String,
    /// Its size, upright.
    pub px: SizePx,
    pub start_tl_ns: i64,
    pub end_tl_ns: i64,
    /// Higher ones are drawn on top.
    #[serde(default)]
    pub layer: i32,
    /// Its middle, as fractions of the canvas.
    pub center_norm: PointF,
    /// Its longer side, as a share of the canvas's shorter one.
    pub size_norm: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default = "one")]
    pub opacity: f64,
    /// 0 is square, 1 as round as it gets.
    #[serde(default)]
    pub corner_radius: f64,
    /// How long it takes to fade in and out; 0 shows and goes at once.
    #[serde(default)]
    pub fade_ns: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

fn one() -> f64 {
    1.0
}

impl Picture {
    pub const SIZE: std::ops::RangeInclusive<f64> = 0.02..=6.0;
    pub const START_SIZE: f64 = 0.5;
    pub const START_LEN_NS: i64 = 5_000_000_000;
    pub const FADE_NS: i64 = 300_000_000;
    pub const MAX_FADE_NS: i64 = 5_000_000_000;

    /// `file` in the middle of the canvas from `at_tl_ns` on, on a timeline `total_ns` long; over
    /// the last seconds when that is where it ends.
    pub fn new(file: String, px: SizePx, at_tl_ns: i64, total_ns: i64) -> Picture {
        let latest = if total_ns - at_tl_ns < LEAST_ROOM_NS {
            total_ns - Self::START_LEN_NS
        } else {
            at_tl_ns
        };
        let start = latest.max(0);
        Picture {
            id: crate::ids::new_id(),
            file,
            px,
            start_tl_ns: start,
            end_tl_ns: (start + Self::START_LEN_NS)
                .min(total_ns)
                .max(start + MIN_TEXT_NS),
            layer: 0,
            center_norm: PointF { x: 0.5, y: 0.5 },
            size_norm: Self::START_SIZE,
            rotation_deg: 0.0,
            opacity: 1.0,
            corner_radius: 0.0,
            fade_ns: Self::FADE_NS,
            extra: Extra::new(),
        }
    }

    /// Its width and height in pixels on `canvas`.
    pub fn size_on(&self, canvas: SizePx) -> (f64, f64) {
        let long = self.size_norm * f64::from(canvas.w.min(canvas.h));
        let (w, h) = (f64::from(self.px.w.max(1)), f64::from(self.px.h.max(1)));
        let k = long / w.max(h);
        (w * k, h * k)
    }

    /// How much of it shows at `tl`, from 0 to its own opacity; `None` when it isn't there.
    pub fn opacity_at(&self, tl: i64) -> Option<f64> {
        if tl < self.start_tl_ns || self.end_tl_ns <= tl {
            return None;
        }
        let fade = self.fade_ns.min((self.end_tl_ns - self.start_tl_ns) / 2);
        let edge = (tl - self.start_tl_ns).min(self.end_tl_ns - tl);
        let shown = if fade > 0 {
            (edge as f64 / fade as f64).min(1.0)
        } else {
            1.0
        };
        Some(shown * self.opacity)
    }

    fn checked(&self) -> Result<Picture> {
        let c = self.center_norm;
        let numbers = [
            c.x,
            c.y,
            self.size_norm,
            self.rotation_deg,
            self.opacity,
            self.corner_radius,
        ];
        if !numbers.iter().all(|v| v.is_finite()) {
            return Err(Error::Invalid("a picture needs a place".into()));
        }
        if self.px.w == 0 || self.px.h == 0 || !is_project_relative(&self.file) {
            return Err(Error::Invalid("that picture can't be shown".into()));
        }
        if self.end_tl_ns - self.start_tl_ns < MIN_TEXT_NS {
            return Err(Error::Invalid("a picture must last at least 0.1 s".into()));
        }
        let (lo, hi) = Self::SIZE.into_inner();
        Ok(Picture {
            start_tl_ns: self.start_tl_ns.max(0),
            center_norm: PointF {
                x: c.x.clamp(-1.0, 2.0),
                y: c.y.clamp(-1.0, 2.0),
            },
            size_norm: self.size_norm.clamp(lo, hi),
            opacity: self.opacity.clamp(0.0, 1.0),
            corner_radius: self.corner_radius.clamp(0.0, 1.0),
            fade_ns: self.fade_ns.clamp(0, Self::MAX_FADE_NS),
            ..self.clone()
        })
    }
}

impl Timed for Picture {
    fn span(&self) -> (i64, i64) {
        (self.start_tl_ns, self.end_tl_ns)
    }
    fn set_span(&mut self, start: i64, end: i64) {
        (self.start_tl_ns, self.end_tl_ns) = (start, end);
    }
    fn renew_id(&mut self) {
        self.id = crate::ids::new_id();
    }
}

pub(crate) fn upsert(d: &mut Doc, item: &Picture) -> Result<()> {
    let item = item.checked()?;
    match d.pictures.iter().position(|p| p.id == item.id) {
        Some(i) => d.pictures[i] = item,
        None => d.pictures.push(item),
    }
    Ok(())
}

/// Whether the file of a picture put there by `op` is in the project: one copied in another
/// project is not, and a project that misses a file no longer opens.
pub fn check_file(op: &EditOp, project_dir: &Path) -> Result<()> {
    match op {
        EditOp::UpsertPicture { item } if !project_dir.join(&item.file).is_file() => Err(
            Error::Invalid("That picture isn't in this recording. Add it again.".into()),
        ),
        _ => Ok(()),
    }
}

/// Copies a PNG or JPEG into the project's `assets/` and returns its name there. The same picture
/// again uses the same file.
pub fn copy_asset(src: &Path, project_dir: &Path) -> Result<String> {
    Ok(crate::project::copy_image_asset(src, project_dir, "picture")?.file)
}

/// [`copy_asset`], taken out again with the rest of `files`.
pub(crate) fn copy_with(src: &Path, project_dir: &Path, files: &mut Copied) -> Result<String> {
    let copied = crate::project::copy_image_asset(src, project_dir, "picture")?;
    if copied.new {
        files.made(project_dir.join(&copied.file));
    }
    Ok(copied.file)
}

#[cfg(test)]
mod tests;
