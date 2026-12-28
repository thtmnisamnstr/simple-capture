//! Pictures laid over the video (ADR-121): a logo, a photo, a screenshot. Like text, a picture
//! lives on the edited timeline and is placed on the canvas; it is drawn under the text.

use std::path::Path;

use sc_geometry::{PointF, SizePx};
use serde::{Deserialize, Serialize};

use crate::cutout::Cutout;
use crate::edit::{Doc, EditOp, LEAST_ROOM_NS, Limits, MIN_TEXT_NS, Timed};
use crate::effects::Crop;
use crate::films::Film;
use crate::fsio::Copied;
use crate::look::Look;
use crate::motion::{self, MotionKey, Pose};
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
    /// A video instead; `file` is then a picture of its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film: Option<Film>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
    /// Only for a video, like `cutout`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout: Option<Cutout>,
    /// Moves it while it shows, instead of `center_norm` (ADR-130).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motion: Vec<MotionKey>,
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
            film: None,
            crop: None,
            look: None,
            cutout: None,
            motion: Vec::new(),
            extra: Extra::new(),
        }
    }

    /// Its width and height in pixels on `canvas`.
    pub fn size_on(&self, canvas: SizePx) -> (f64, f64) {
        let long = self.size_norm * f64::from(canvas.w.min(canvas.h));
        let px = self.crop.as_ref().map_or(self.px, |c| c.size_on(self.px));
        let (w, h) = (f64::from(px.w.max(1)), f64::from(px.h.max(1)));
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

    /// Where it is and how it looks at `tl`, its own fade included.
    pub fn pose_at(&self, tl: i64) -> Option<Pose> {
        let shown = self.opacity_at(tl)?;
        let still = Pose {
            center: self.center_norm,
            scale: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
        };
        let p = motion::pose_at(&self.motion, tl - self.start_tl_ns).unwrap_or(still);
        Some(Pose {
            rotation_deg: self.rotation_deg + p.rotation_deg,
            opacity: shown * p.opacity,
            ..p
        })
    }

    fn checked(&self, lim: &Limits) -> Result<Picture> {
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
        let start_tl_ns = self.start_tl_ns.max(0);
        let mut len = self.end_tl_ns - start_tl_ns;
        let mut film = None;
        if let Some(f) = &self.film {
            let (f, most) = f.checked(len, lim)?;
            (film, len) = (Some(f), most);
        }
        if len < MIN_TEXT_NS {
            return Err(Error::Invalid("a picture must last at least 0.1 s".into()));
        }
        let (lo, hi) = Self::SIZE.into_inner();
        Ok(Picture {
            start_tl_ns,
            end_tl_ns: start_tl_ns + len,
            // Its own turn does what straightening does for a clip.
            crop: self.crop.as_ref().and_then(|c| {
                let upright = Crop {
                    angle_deg: 0.0,
                    ..c.clone()
                };
                upright.checked()
            }),
            look: self
                .look
                .as_ref()
                .filter(|_| film.is_some())
                .and_then(Look::checked),
            cutout: self
                .cutout
                .as_ref()
                .filter(|_| film.is_some())
                .map(Cutout::checked),
            motion: motion::checked(&self.motion),
            film,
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
    fn cut_start(&mut self, by: i64) {
        self.motion = motion::from(&self.motion, by);
        if let Some(f) = &mut self.film {
            f.src_in_ns = f.src_at(by);
        }
    }
    fn moved(&mut self, to: &dyn Fn(i64) -> i64) {
        let (start, end) = self.span();
        if self.film.is_some() {
            self.set_span(to(start), to(start) + end - start);
        } else {
            motion::moved(&mut self.motion, start, to);
            self.set_span(to(start), to(end));
        }
    }
}

/// Cuts it in two at `at_tl`.
pub(crate) fn split(d: &mut Doc, id: &str, at_tl: i64) -> Result<()> {
    let i = d
        .pictures
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| Error::Invalid(format!("no picture {id}")))?;
    let p = &mut d.pictures[i];
    if at_tl - p.start_tl_ns < MIN_TEXT_NS || p.end_tl_ns - at_tl < MIN_TEXT_NS {
        return Err(Error::Invalid(
            "move the playhead onto the picture to split it".into(),
        ));
    }
    let mut second = p.clone();
    second.renew_id();
    second.cut_start(at_tl - p.start_tl_ns);
    second.start_tl_ns = at_tl;
    p.end_tl_ns = at_tl;
    // It would fade out and in again in the middle.
    p.fade_ns = 0;
    second.fade_ns = 0;
    d.pictures.insert(i + 1, second);
    Ok(())
}

pub(crate) fn upsert(d: &mut Doc, item: &Picture, lim: &Limits) -> Result<()> {
    let item = item.checked(lim)?;
    match d.pictures.iter().position(|p| p.id == item.id) {
        Some(i) => d.pictures[i] = item,
        None => d.pictures.push(item),
    }
    Ok(())
}

/// Whether the file of a picture put there by `op` is in the project: one copied in another
/// project is not, and a project that misses a file no longer opens.
pub fn check_file(op: &EditOp, project_dir: &Path) -> Result<()> {
    let file = match op {
        EditOp::UpsertPicture { item } => Some(&item.file),
        EditOp::SetCover { cover: Some(c) } => c.file.as_ref(),
        _ => None,
    };
    if file.is_some_and(|f| !project_dir.join(f).is_file()) {
        return Err(Error::Invalid(
            "That picture isn't in this recording. Add it again.".into(),
        ));
    }
    Ok(())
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
