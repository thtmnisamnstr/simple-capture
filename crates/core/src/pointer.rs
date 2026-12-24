//! Button presses from the recording's pointer log (`cursor.jsonl`), and where they fall in the
//! recorded picture.

use std::path::Path;

use sc_geometry::{PointF, RectPt};
use serde_json::Value;

use crate::project::ProjectV1;

pub const FILE_NAME: &str = "cursor.jsonl";
/// On a section's `extra`: where its picture was on screen, in global points.
pub const SECTION_KEY: &str = "screen_pt";

/// A button press in global points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub t_rec_ns: i64,
    pub at: PointF,
}

/// A press inside the picture of section `segment`, as fractions of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PicturePress {
    pub segment: usize,
    pub t_rec_ns: i64,
    pub at: PointF,
}

/// The presses in recording order; empty when the recording has no pointer log.
pub fn presses(dir: &Path) -> Vec<Press> {
    let Ok(text) = std::fs::read_to_string(dir.join(FILE_NAME)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut held = 0u64;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let (Some(t), Some(x), Some(y), Some(b)) = (
            v["t"].as_i64(),
            v["x"].as_f64(),
            v["y"].as_f64(),
            v["b"].as_u64(),
        ) else {
            continue;
        };
        if b & !held != 0 {
            out.push(Press {
                t_rec_ns: t,
                at: PointF { x, y },
            });
        }
        held = b;
    }
    out
}

/// `at` as fractions of a picture that was at `on`; `None` outside it.
pub fn fraction(at: PointF, on: RectPt) -> Option<PointF> {
    if on.w <= 0.0 || on.h <= 0.0 {
        return None;
    }
    let f = PointF {
        x: (at.x - on.x) / on.w,
        y: (at.y - on.y) / on.h,
    };
    ((0.0..=1.0).contains(&f.x) && (0.0..=1.0).contains(&f.y)).then_some(f)
}

pub fn section_rect(s: &crate::project::ScreenSegment) -> Option<RectPt> {
    serde_json::from_value(s.extra.get(SECTION_KEY)?.clone()).ok()
}

/// Whether the recording kept a pointer log whose presses can be found in its picture.
pub fn has_log(project: &ProjectV1, dir: &Path) -> bool {
    let placed = |s| section_rect(s).is_some();
    project.recording.screen.segments.iter().any(placed) && dir.join(FILE_NAME).is_file()
}

pub fn in_picture(project: &ProjectV1, dir: &Path) -> Vec<PicturePress> {
    let segments = &project.recording.screen.segments;
    let on: Vec<Option<RectPt>> = segments.iter().map(section_rect).collect();
    if on.iter().all(Option::is_none) {
        return Vec::new();
    }
    presses(dir)
        .into_iter()
        .filter_map(|p| {
            let i = segments.iter().rposition(|s| {
                s.start_rec_ns <= p.t_rec_ns && s.end_rec_ns.is_none_or(|e| p.t_rec_ns < e)
            })?;
            Some(PicturePress {
                segment: i,
                t_rec_ns: p.t_rec_ns,
                at: fraction(p.at, on[i]?)?,
            })
        })
        .collect()
}
