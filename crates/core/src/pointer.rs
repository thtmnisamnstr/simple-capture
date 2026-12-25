//! The recording's pointer log (`cursor.jsonl`): button presses, and where the pointer was in the
//! recorded picture. One JSON object per line, `t` in recording nanoseconds, the rest in global
//! points: `x`, `y` with `b` (buttons down; left out where they can't be known), `r` (where the
//! recorded window is now) and `c` (the pointer's look from now on, `null` while it is hidden).

use std::path::Path;

use sc_geometry::{PointF, RectPt};
use serde::{Deserialize, Serialize};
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

/// A press inside the recorded picture, as fractions of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PicturePress {
    pub t_rec_ns: i64,
    pub at: PointF,
}

/// On `recording.screen`'s `extra`: the pointer is not in the picture but drawn from the log, as
/// the project's `pointer` says (ADR-116).
pub const APART_KEY: &str = "own_pointer";
/// The pointer's looks, `<n>.png` for each [`Look`].
pub const LOOKS_DIR: &str = "pointers";

pub fn is_apart(project: &ProjectV1) -> bool {
    project.recording.screen.extra.get(APART_KEY) == Some(&Value::Bool(true))
}

/// A picture of the pointer: its number, size and hot spot in points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub n: u32,
    pub w: f64,
    pub h: f64,
    pub x: f64,
    pub y: f64,
}

#[derive(Deserialize)]
struct Line {
    t: i64,
    x: Option<f64>,
    y: Option<f64>,
    b: Option<u64>,
    r: Option<RectPt>,
    #[serde(default, deserialize_with = "present")]
    c: Option<Option<Look>>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Look>>, D::Error> {
    Option::deserialize(d).map(Some)
}

/// A pointer log read into memory, each part in recording order.
#[derive(Debug, Clone, Default)]
pub struct Log {
    at: Vec<(i64, PointF)>,
    pub presses: Vec<Press>,
    /// When a button went down or up.
    edges: Vec<i64>,
    looks: Vec<(i64, Option<Look>)>,
    places: Vec<(i64, RectPt)>,
    /// Lines say which buttons are down.
    pub knows_buttons: bool,
}

/// How far to each side smoothing looks.
const SMOOTH_NS: i64 = 180_000_000;
const SMOOTH_STEPS: i32 = 8;
/// The log has a line at least this often while the pointer moves; a longer gap is a rest.
const MOVING_NS: i64 = 40_000_000;
/// A still pointer fades out after this long.
pub const STILL_NS: i64 = 2_000_000_000;
const STILL_FADE_NS: i64 = 300_000_000;

/// The value at `t` of something logged when it changes: held through a rest, and moving evenly
/// between lines that follow each other.
fn along<T: Copy>(log: &[(i64, T)], t: i64, mix: impl Fn(T, T, f64) -> T) -> Option<T> {
    let i = log.partition_point(|l| l.0 <= t);
    let Some(before) = i.checked_sub(1).map(|i| log[i]) else {
        return log.first().map(|l| l.1);
    };
    let Some(&next) = log.get(i) else {
        return Some(before.1);
    };
    let from = before.0.max(next.0 - MOVING_NS);
    if t <= from {
        return Some(before.1);
    }
    Some(mix(
        before.1,
        next.1,
        (t - from) as f64 / (next.0 - from) as f64,
    ))
}

impl Log {
    /// Empty when the recording has no pointer log.
    pub fn read(dir: &Path) -> Log {
        let text = std::fs::read_to_string(dir.join(FILE_NAME)).unwrap_or_default();
        let mut log = Log::default();
        let mut held = 0u64;
        for line in text.lines() {
            let Ok(l) = serde_json::from_str::<Line>(line) else {
                continue;
            };
            if let Some(look) = l.c {
                log.looks.push((l.t, look));
            }
            if let Some(r) = l.r {
                log.places.push((l.t, r));
            }
            let (Some(x), Some(y)) = (l.x, l.y) else {
                continue;
            };
            let at = PointF { x, y };
            log.at.push((l.t, at));
            let Some(b) = l.b else { continue };
            log.knows_buttons = true;
            if b != held {
                log.edges.push(l.t);
            }
            if b & !held != 0 {
                log.presses.push(Press { t_rec_ns: l.t, at });
            }
            held = b;
        }
        log
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// Where the recorded picture was at `t`, in a section that began at `since` at `on`.
    fn place(&self, t: i64, since: i64, on: RectPt) -> RectPt {
        let from = self.places.partition_point(|p| p.0 < since);
        let own = &self.places[from..];
        if own.first().is_none_or(|p| t < p.0) {
            return on;
        }
        let mix = |a: RectPt, b: RectPt, k: f64| RectPt {
            x: a.x + (b.x - a.x) * k,
            y: a.y + (b.y - a.y) * k,
            w: a.w + (b.w - a.w) * k,
            h: a.h + (b.h - a.h) * k,
        };
        along(own, t, mix).unwrap_or(on)
    }

    /// The pointer at `t` as fractions of the picture, past 0 and 1 outside it.
    fn raw(&self, t: i64, since: i64, on: RectPt) -> Option<PointF> {
        let mix = |a: PointF, b: PointF, k: f64| PointF {
            x: a.x + (b.x - a.x) * k,
            y: a.y + (b.y - a.y) * k,
        };
        within(along(&self.at, t, mix)?, self.place(t, since, on))
    }

    /// [`Log::raw`] in the section that began at `since` with its picture at `on`. `smooth`
    /// evens out the path inside the span `whole`; it still meets every click where it was made.
    pub fn at(&self, t: i64, since: i64, on: RectPt, smooth: Option<(i64, i64)>) -> Option<PointF> {
        let Some((from, to)) = smooth else {
            return self.raw(t, since, on);
        };
        let i = self.edges.partition_point(|e| *e <= t);
        let click = [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter_map(|i| self.edges.get(i))
            .map(|e| (e - t).abs())
            .min();
        let reach = click.unwrap_or(SMOOTH_NS).min(SMOOTH_NS);
        let (mut x, mut y, mut sum) = (0.0, 0.0, 0.0);
        for k in -SMOOTH_STEPS..=SMOOTH_STEPS {
            let off = f64::from(k) / f64::from(SMOOTH_STEPS + 1);
            let when = t + (off * reach as f64) as i64;
            let p = self.raw(when.clamp(from, to.max(from)), since, on)?;
            let weight = 1.0 + (off * std::f64::consts::PI).cos();
            x += p.x * weight;
            y += p.y * weight;
            sum += weight;
        }
        Some(PointF {
            x: x / sum,
            y: y / sum,
        })
    }

    /// `None` while the pointer is hidden, and before its look is known.
    pub fn look(&self, t: i64) -> Option<Look> {
        let i = self.looks.partition_point(|l| l.0 <= t);
        match i.checked_sub(1) {
            Some(i) => self.looks[i].1,
            None => self.looks.first()?.1,
        }
    }

    /// 1 while a button is down, less just before and after.
    pub fn pressed(&self, t: i64) -> f64 {
        const EASE_NS: i64 = 90_000_000;
        /// A quick click still shows.
        const LEAST_NS: i64 = 120_000_000;
        let i = self.edges.partition_point(|e| *e <= t + EASE_NS);
        let near = i.saturating_sub(4)..i;
        near.filter_map(|i| {
            let down = self.edges[i];
            self.presses
                .binary_search_by_key(&down, |p| p.t_rec_ns)
                .ok()?;
            let up = self.edges.get(i + 1).copied().unwrap_or(i64::MAX);
            let up = up.max(down + LEAST_NS);
            let off = (down - t).max(t - up).max(0);
            Some(1.0 - (off as f64 / EASE_NS as f64).min(1.0))
        })
        .fold(0.0, f64::max)
    }

    /// 1 while the pointer is in use, less as it fades after [`STILL_NS`] of rest; it is back
    /// when it moves.
    pub fn in_use(&self, t: i64) -> f64 {
        let i = self.at.partition_point(|l| l.0 <= t);
        let Some(last) = i.checked_sub(1).map(|i| self.at[i].0) else {
            return 1.0;
        };
        let faded = |ns: i64| 1.0 - (ns as f64 / STILL_FADE_NS as f64).clamp(0.0, 1.0);
        let gone = faded(t - last - STILL_NS);
        let back = self.at.get(i).map_or(0.0, |n| faded(n.0 - t));
        gone.max(back)
    }

    /// Where the pointer rested after moving somewhere new, as fractions of the picture: what
    /// stands in for clicks in a log that has none to tell.
    fn rests(&self, since: i64, end: i64, on: RectPt) -> Vec<PicturePress> {
        const REST_NS: i64 = 1_200_000_000;
        const NEAR: f64 = 0.05;
        const FAR: f64 = 0.12;
        let off = |a: PointF, b: PointF| (a.x - b.x).abs().max((a.y - b.y).abs());
        let mut out: Vec<PicturePress> = Vec::new();
        let mut seen: Option<PointF> = None;
        let mut here: Option<PicturePress> = None;
        let mut take = |here: &Option<PicturePress>, until: i64| {
            let Some(h) = here else { return };
            let new = seen.is_none_or(|s| off(s, h.at) > FAR);
            if until - h.t_rec_ns >= REST_NS && new {
                if seen.is_some() {
                    out.push(*h);
                }
                seen = Some(h.at);
            }
        };
        for (t, _) in self.at.iter().filter(|a| a.0 >= since && a.0 < end) {
            let at = self
                .raw(*t, since, on)
                .filter(|p| (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y));
            if let (Some(h), Some(at)) = (&here, at)
                && off(h.at, at) <= NEAR
            {
                continue;
            }
            take(&here, *t);
            here = at.map(|at| PicturePress { t_rec_ns: *t, at });
        }
        take(&here, end);
        out
    }
}

/// The presses in recording order; empty when the recording has no pointer log.
pub fn presses(dir: &Path) -> Vec<Press> {
    Log::read(dir).presses
}

/// Whether the log in `dir` tells clicks, from its first place; true without one.
pub fn knows_clicks(dir: &Path) -> bool {
    use std::io::BufRead;
    let Ok(f) = std::fs::File::open(dir.join(FILE_NAME)) else {
        return true;
    };
    std::io::BufReader::new(f)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_str::<Line>(&l).ok())
        .find(|l| l.x.is_some())
        .is_none_or(|l| l.b.is_some())
}

/// `at` as fractions of a picture that is at `on`.
fn within(at: PointF, on: RectPt) -> Option<PointF> {
    (on.w > 0.0 && on.h > 0.0).then(|| PointF {
        x: (at.x - on.x) / on.w,
        y: (at.y - on.y) / on.h,
    })
}

/// `at` as fractions of a picture that was at `on`; `None` outside it.
pub fn fraction(at: PointF, on: RectPt) -> Option<PointF> {
    within(at, on).filter(|f| (0.0..=1.0).contains(&f.x) && (0.0..=1.0).contains(&f.y))
}

pub fn section_rect(s: &crate::project::ScreenSegment) -> Option<RectPt> {
    serde_json::from_value(s.extra.get(SECTION_KEY)?.clone()).ok()
}

/// Whether the recording kept a pointer log whose presses can be found in its picture.
pub fn has_log(project: &ProjectV1, dir: &Path) -> bool {
    let placed = |s| section_rect(s).is_some();
    project.recording.screen.segments.iter().any(placed) && dir.join(FILE_NAME).is_file()
}

/// The presses inside the recorded picture; from a log that can't tell them, where the pointer
/// came to rest instead.
pub fn in_picture(project: &ProjectV1, dir: &Path) -> Vec<PicturePress> {
    let segments = &project.recording.screen.segments;
    let on: Vec<Option<RectPt>> = segments.iter().map(section_rect).collect();
    if on.iter().all(Option::is_none) {
        return Vec::new();
    }
    let log = Log::read(dir);
    if !log.knows_buttons {
        let end = project.duration_ns().unwrap_or(0);
        return segments
            .iter()
            .zip(on)
            .filter_map(|(s, on)| Some(log.rests(s.start_rec_ns, s.end_rec_ns.unwrap_or(end), on?)))
            .flatten()
            .collect();
    }
    log.presses
        .iter()
        .filter_map(|p| {
            let i = segments.iter().rposition(|s| {
                s.start_rec_ns <= p.t_rec_ns && s.end_rec_ns.is_none_or(|e| p.t_rec_ns < e)
            })?;
            Some(PicturePress {
                t_rec_ns: p.t_rec_ns,
                at: log.press_in(p, segments[i].start_rec_ns, on[i]?)?,
            })
        })
        .collect()
}

impl Log {
    /// Where `p` was in the picture of the section that began at `since` at `on`; `None` outside.
    pub fn press_in(&self, p: &Press, since: i64, on: RectPt) -> Option<PointF> {
        fraction(p.at, self.place(p.t_rec_ns, since, on))
    }
}

#[cfg(test)]
mod tests;
