//! The recording's pointer log (`cursor.jsonl`): button presses, and where the pointer was in the
//! recorded picture. One JSON object per line, `t` in recording nanoseconds, the rest in global
//! points: `x`, `y` with `b` (buttons down; left out where they can't be known), `r` (where the
//! recorded window is now) and `c` (the pointer's look from now on, `null` while it is hidden).

use std::path::Path;

use sc_geometry::{PointF, RectPt};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Error;
use crate::fsio::Copied;
use crate::project::{ProjectV1, ScreenSegment, ScreenSettings};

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

/// On `recording.screen`'s `extra`: the system could not show clicks, so rings are drawn from the
/// log.
pub const RINGS_KEY: &str = "own_clicks";
/// On a section's `extra`: its own [`Mode`], where joined recordings differ in it.
const MODE_KEY: &str = "pointer_kept";

pub fn is_apart(project: &ProjectV1) -> bool {
    has(&project.recording.screen, APART_KEY)
}

fn has(s: &ScreenSettings, key: &str) -> bool {
    s.extra.get(key) == Some(&Value::Bool(true))
}

/// What is drawn from the log over a section's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The pointer and its clicks, as the project's `pointer` says.
    Apart,
    /// Rings at the clicks.
    Rings,
    /// Nothing: whatever was shown is in the picture.
    InPicture,
}

pub(crate) fn mode(s: &ScreenSettings) -> Mode {
    if has(s, APART_KEY) {
        Mode::Apart
    } else if s.click_highlight && has(s, RINGS_KEY) {
        Mode::Rings
    } else {
        Mode::InPicture
    }
}

pub fn mode_of(p: &ProjectV1, s: &ScreenSegment) -> Mode {
    let own = s.extra.get(MODE_KEY);
    own.and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_else(|| mode(&p.recording.screen))
}

/// Writes `m` on a section that has no mode of its own.
pub(crate) fn keep_mode(s: &mut ScreenSegment, m: Mode) {
    if let Ok(v) = serde_json::to_value(m) {
        s.extra.entry(MODE_KEY).or_insert(v);
    }
}

/// The first number no look in `dir` has.
pub(crate) fn next_look(dir: &Path) -> u32 {
    looks_in(dir).map(|(n, _)| n + 1).max().unwrap_or(0)
}

fn looks_in(dir: &Path) -> impl Iterator<Item = (u32, std::path::PathBuf)> {
    let files = std::fs::read_dir(dir.join(LOOKS_DIR)).into_iter().flatten();
    files.flatten().filter_map(|f| {
        let path = f.path();
        let n = path.file_name()?.to_str()?.strip_suffix(".png")?;
        Some((n.parse().ok()?, path))
    })
}

/// Copies the looks of the recording in `from` into `dir`, numbered on from `shift`.
pub(crate) fn copy_looks(
    from: &Path,
    dir: &Path,
    shift: u32,
    files: &mut Copied,
) -> crate::Result<()> {
    let to = dir.join(LOOKS_DIR);
    for (n, path) in looks_in(from) {
        std::fs::create_dir_all(&to).map_err(|e| Error::io_at(e, "create folder", &to))?;
        files.add(&path, &to.join(format!("{}.png", n.saturating_add(shift))))?;
    }
    Ok(())
}

/// The log `name` of `dir` followed by that of `from`, a recording `len` long that starts at `at`;
/// its looks are numbered on from `shift`. `None` when `from` has none.
pub(crate) fn joined_log(
    dir: &Path,
    from: &Path,
    name: &str,
    (at, len): (i64, i64),
    shift: u32,
) -> Option<String> {
    let theirs = std::fs::read_to_string(from.join(name)).ok()?;
    let own = std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let read = |l: &str| {
        let v: Value = serde_json::from_str(l).ok()?;
        Some((v["t"].as_i64()?, v))
    };
    let mut out = String::with_capacity(own.len() + theirs.len() + theirs.len() / 4);
    for l in own.lines() {
        if read(l).is_some_and(|(t, _)| t < at) {
            out.push_str(l);
            out.push('\n');
        }
    }
    if name == FILE_NAME {
        out.push_str(&format!("{{\"t\":{at},\"part\":true}}\n"));
    }
    for (t, mut v) in theirs.lines().filter_map(read) {
        if !(0..=len).contains(&t) {
            continue;
        }
        v["t"] = (t + at).into();
        if let Some(n) = v["c"]["n"].as_u64() {
            v["c"]["n"] = (n + u64::from(shift)).into();
        }
        out.push_str(&v.to_string());
        out.push('\n');
    }
    Some(out)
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
    /// Another recording, joined to this one, starts here.
    #[serde(default)]
    part: bool,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Look>>, D::Error> {
    Option::deserialize(d).map(Some)
}

/// A pointer log read into memory, in recording order.
#[derive(Debug, Clone, Default)]
pub struct Log {
    pub presses: Vec<Press>,
    /// One for each recording joined together: where the pointer was in one says nothing about
    /// the next.
    parts: Vec<Stretch>,
}

#[derive(Debug, Clone, Default)]
struct Stretch {
    from: i64,
    at: Vec<(i64, PointF)>,
    /// When a button went down or up.
    edges: Vec<i64>,
    looks: Vec<(i64, Option<Look>)>,
    places: Vec<(i64, RectPt)>,
    /// Lines say which buttons are down.
    knows_buttons: bool,
}

/// How far to each side smoothing looks.
const SMOOTH_NS: i64 = 180_000_000;
const SMOOTH_STEPS: i32 = 8;
/// The log has a line at least this often while the pointer moves; a longer gap is a rest.
pub const MOVING_NS: i64 = 40_000_000;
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
        let mut presses = Vec::new();
        let mut parts = Vec::new();
        let mut part = Stretch::default();
        let mut held = 0u64;
        for line in text.lines() {
            let Ok(l) = serde_json::from_str::<Line>(line) else {
                continue;
            };
            if l.part {
                let next = Stretch {
                    from: l.t,
                    ..Stretch::default()
                };
                parts.push(std::mem::replace(&mut part, next));
                held = 0;
            }
            if let Some(look) = l.c {
                part.looks.push((l.t, look));
            }
            if let Some(r) = l.r {
                part.places.push((l.t, r));
            }
            let (Some(x), Some(y)) = (l.x, l.y) else {
                continue;
            };
            let at = PointF { x, y };
            part.at.push((l.t, at));
            let Some(b) = l.b else { continue };
            part.knows_buttons = true;
            if b != held {
                part.edges.push(l.t);
            }
            if b & !held != 0 {
                presses.push(Press { t_rec_ns: l.t, at });
            }
            held = b;
        }
        parts.push(part);
        Log { presses, parts }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(|p| p.at.is_empty())
    }

    /// The part of the log that `t` is in.
    fn part(&self, t: i64) -> Option<&Stretch> {
        let i = self.parts.partition_point(|p| p.from <= t);
        self.parts.get(i.saturating_sub(1))
    }

    /// Where the recorded picture was at `t`, in a section that began at `since` at `on`.
    fn place(&self, t: i64, since: i64, on: RectPt) -> RectPt {
        let places = self.part(since).map_or(&[][..], |p| &p.places);
        let own = &places[places.partition_point(|p| p.0 < since)..];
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
        within(
            along(&self.part(since)?.at, t, mix)?,
            self.place(t, since, on),
        )
    }

    /// [`Log::raw`] in the section that began at `since` with its picture at `on`. `smooth`
    /// evens out the path inside the span `whole`; it still meets every click where it was made.
    pub fn at(&self, t: i64, since: i64, on: RectPt, smooth: Option<(i64, i64)>) -> Option<PointF> {
        let Some((from, to)) = smooth else {
            return self.raw(t, since, on);
        };
        let edges = &self.part(since)?.edges;
        let i = edges.partition_point(|e| *e <= t);
        let click = [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter_map(|i| edges.get(i))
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
        let looks = &self.part(t)?.looks;
        let i = looks.partition_point(|l| l.0 <= t);
        looks.get(i.saturating_sub(1))?.1
    }

    /// 1 while a button is down, less just before and after.
    pub fn pressed(&self, t: i64) -> f64 {
        const EASE_NS: i64 = 90_000_000;
        /// A quick click still shows.
        const LEAST_NS: i64 = 120_000_000;
        let Some(edges) = self.part(t).map(|p| &p.edges) else {
            return 0.0;
        };
        let i = edges.partition_point(|e| *e <= t + EASE_NS);
        let near = i.saturating_sub(4)..i;
        near.filter_map(|i| {
            let down = edges[i];
            self.presses
                .binary_search_by_key(&down, |p| p.t_rec_ns)
                .ok()?;
            let up = edges.get(i + 1).copied().unwrap_or(i64::MAX);
            let up = up.max(down + LEAST_NS);
            let off = (down - t).max(t - up).max(0);
            Some(1.0 - (off as f64 / EASE_NS as f64).min(1.0))
        })
        .fold(0.0, f64::max)
    }

    /// 1 while the pointer is in use, less as it fades after [`STILL_NS`] of rest; it is back
    /// when it moves.
    pub fn in_use(&self, t: i64) -> f64 {
        let at = self.part(t).map_or(&[][..], |p| &p.at);
        let i = at.partition_point(|l| l.0 <= t);
        let Some(last) = i.checked_sub(1).map(|i| at[i].0) else {
            return 1.0;
        };
        let faded = |ns: i64| 1.0 - (ns as f64 / STILL_FADE_NS as f64).clamp(0.0, 1.0);
        let gone = faded(t - last - STILL_NS);
        let back = at.get(i).map_or(0.0, |n| faded(n.0 - t));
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
        let at = self.part(since).map_or(&[][..], |p| &p.at);
        for (t, _) in at.iter().filter(|a| a.0 >= since && a.0 < end) {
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

/// Whether the log in `dir` tells clicks in any part of it; true without one.
pub fn knows_clicks(dir: &Path) -> bool {
    use std::io::BufRead;
    let Ok(f) = std::fs::File::open(dir.join(FILE_NAME)) else {
        return true;
    };
    let mut places = std::io::BufReader::new(f)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_str::<Line>(&l).ok())
        .filter(|l| l.x.is_some())
        .peekable();
    places.peek().is_none() || places.any(|l| l.b.is_some())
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
    let whole = project.duration_ns().unwrap_or(0);
    let mut out = Vec::new();
    for (s, on) in segments.iter().zip(on) {
        let Some(on) = on else { continue };
        let since = s.start_rec_ns;
        if log.part(since).is_some_and(|p| p.knows_buttons) {
            let end = s.end_rec_ns.unwrap_or(i64::MAX);
            let here = log.presses.iter();
            let here = here.filter(|p| since <= p.t_rec_ns && p.t_rec_ns < end);
            out.extend(here.filter_map(|p| {
                Some(PicturePress {
                    t_rec_ns: p.t_rec_ns,
                    at: log.press_in(p, since, on)?,
                })
            }));
        } else {
            out.extend(log.rests(since, s.end_rec_ns.unwrap_or(whole), on));
        }
    }
    out
}

impl Log {
    /// Where `p` was in the picture of the section that began at `since` at `on`; `None` outside.
    pub fn press_in(&self, p: &Press, since: i64, on: RectPt) -> Option<PointF> {
        fraction(p.at, self.place(p.t_rec_ns, since, on))
    }
}

#[cfg(test)]
mod tests;
