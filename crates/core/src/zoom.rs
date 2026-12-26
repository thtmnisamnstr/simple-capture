//! Zooms on the screen picture (ADR-099): how a zoom moves the view, how an edit keeps zooms
//! apart, and zooms made from the recording's clicks.

use sc_geometry::PointF;

use crate::pointer::PicturePress;
use crate::project::{Extra, Zoom};
use crate::{Error, Result};

pub const MIN_SCALE: f64 = 1.1;
pub const MAX_SCALE: f64 = 4.0;
pub const DEFAULT_SCALE: f64 = 1.8;
pub const MIN_ZOOM_NS: i64 = 300_000_000;
/// How long the view takes to move in, out or across to the next zoom.
pub const RAMP_NS: i64 = 700_000_000;
/// An end dropped this close to another zoom touches it, so the view moves straight across.
const SNAP_NS: i64 = 100_000_000;

const WHOLE: [f64; 4] = [0.0, 0.0, 1.0, 1.0];

/// The part of the picture (x, y, w, h as fractions) a zoom shows once it is all the way in.
fn target(z: &Zoom, place: &impl Fn(PointF) -> PointF) -> [f64; 4] {
    let side = 1.0 / z.scale.clamp(1.0, MAX_SCALE);
    let at = place(z.focus_norm);
    let edge = |v: f64| (v - side / 2.0).clamp(0.0, 1.0 - side);
    [edge(at.x), edge(at.y), side, side]
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// `place` turns fractions of the whole picture into fractions of the part that is drawn: they
/// differ when Fill crops it.
pub fn view_at(zooms: &[Zoom], rec: i64, place: impl Fn(PointF) -> PointF) -> Option<[f64; 4]> {
    if zooms.is_empty() {
        return None;
    }
    let Some(z) = zooms
        .iter()
        .filter(|z| z.start_rec_ns <= rec && rec < z.end_rec_ns)
        .max_by_key(|z| z.start_rec_ns)
    else {
        return Some(WHOLE);
    };
    let ramp = RAMP_NS.min((z.end_rec_ns - z.start_rec_ns) / 2).max(1);
    let part = |ns: i64| ease(ns as f64 / ramp as f64);
    let here = target(z, &place);
    let before = zooms
        .iter()
        .find(|o| o.id != z.id && o.end_rec_ns == z.start_rec_ns);
    let after = zooms.iter().any(|o| o.start_rec_ns == z.end_rec_ns);
    let mix = |from: [f64; 4], k: f64| [0, 1, 2, 3].map(|i| from[i] + (here[i] - from[i]) * k);
    if rec - z.start_rec_ns < ramp {
        return Some(mix(
            before.map_or(WHOLE, |b| target(b, &place)),
            part(rec - z.start_rec_ns),
        ));
    }
    if z.end_rec_ns - rec < ramp && !after {
        return Some(mix(WHOLE, part(z.end_rec_ns - rec)));
    }
    Some(here)
}

pub(crate) fn upsert(zooms: &mut Vec<Zoom>, item: &Zoom, rec_len_ns: i64) -> Result<()> {
    let mut z = item.clone();
    let f = z.focus_norm;
    if ![z.scale, f.x, f.y].iter().all(|v| v.is_finite()) {
        return Err(Error::Invalid("a zoom needs a place".into()));
    }
    z.scale = z.scale.clamp(MIN_SCALE, MAX_SCALE);
    z.focus_norm = PointF {
        x: f.x.clamp(0.0, 1.0),
        y: f.y.clamp(0.0, 1.0),
    };
    z.start_rec_ns = z.start_rec_ns.clamp(0, rec_len_ns);
    z.end_rec_ns = z.end_rec_ns.clamp(0, rec_len_ns);
    let middle = z.start_rec_ns + (z.end_rec_ns - z.start_rec_ns) / 2;
    for o in zooms.iter().filter(|o| o.id != z.id) {
        if o.start_rec_ns + (o.end_rec_ns - o.start_rec_ns) / 2 <= middle {
            if z.start_rec_ns < o.end_rec_ns + SNAP_NS {
                z.start_rec_ns = o.end_rec_ns;
            }
        } else if z.end_rec_ns > o.start_rec_ns - SNAP_NS {
            z.end_rec_ns = o.start_rec_ns;
        }
    }
    if z.end_rec_ns - z.start_rec_ns < MIN_ZOOM_NS {
        return Err(Error::Invalid(
            "there is no room for a zoom here; move or shorten the one beside it".into(),
        ));
    }
    zooms.retain(|o| o.id != z.id);
    let at = zooms.partition_point(|o| o.start_rec_ns < z.start_rec_ns);
    zooms.insert(at, z);
    Ok(())
}

/// Swaps the zooms made from clicks for `made`; ones the user placed or changed stay, and a made
/// one that would overlap them is left out.
pub(crate) fn replace_auto(zooms: &mut Vec<Zoom>, made: &[Zoom]) {
    zooms.retain(|z| !z.auto);
    let kept = zooms.clone();
    zooms.extend(
        made.iter()
            .filter(|m| {
                !kept
                    .iter()
                    .any(|k| m.start_rec_ns < k.end_rec_ns && k.start_rec_ns < m.end_rec_ns)
            })
            .cloned(),
    );
    zooms.sort_by_key(|z| z.start_rec_ns);
}

const LEAD_NS: i64 = 800_000_000;
const HOLD_NS: i64 = 1_600_000_000;
/// Clicks further apart than this are separate zooms.
const TOGETHER_NS: i64 = 3_000_000_000;
/// Two zooms with less than this between them are joined: out and straight in again is restless.
const JOIN_NS: i64 = 1_500_000_000;
/// The click that pauses, stops or switches the source is not worth a zoom.
const LAST_NS: i64 = 1_000_000_000;

/// Zooms that follow the recording's clicks. `sections` are the spans in recording time that show
/// one source without a pause; a zoom stays inside its own.
pub fn from_presses(presses: &[PicturePress], sections: &[(i64, i64)]) -> Vec<Zoom> {
    let reach = 0.7 / DEFAULT_SCALE;
    struct Group {
        section: usize,
        from: i64,
        to: i64,
        lo: PointF,
        hi: PointF,
    }
    let mut groups: Vec<Group> = Vec::new();
    for p in presses {
        let Some(section) = sections
            .iter()
            .position(|s| s.0 <= p.t_rec_ns && p.t_rec_ns < s.1 - LAST_NS)
        else {
            continue;
        };
        if let Some(g) = groups.last_mut()
            && g.section == section
            && p.t_rec_ns - g.to <= TOGETHER_NS
        {
            let lo = PointF {
                x: g.lo.x.min(p.at.x),
                y: g.lo.y.min(p.at.y),
            };
            let hi = PointF {
                x: g.hi.x.max(p.at.x),
                y: g.hi.y.max(p.at.y),
            };
            if hi.x - lo.x <= reach && hi.y - lo.y <= reach {
                (g.lo, g.hi, g.to) = (lo, hi, p.t_rec_ns);
                continue;
            }
        }
        groups.push(Group {
            section,
            from: p.t_rec_ns,
            to: p.t_rec_ns,
            lo: p.at,
            hi: p.at,
        });
    }
    let mut out: Vec<Zoom> = Vec::new();
    let mut last_section = usize::MAX;
    for g in groups {
        let (a, b) = sections[g.section];
        let mut start = (g.from - LEAD_NS).max(a);
        let stop = (g.to + HOLD_NS).min(b);
        if let Some(prev) = out.last_mut()
            && last_section == g.section
            && start - prev.end_rec_ns < JOIN_NS
        {
            start = start.max(prev.start_rec_ns + MIN_ZOOM_NS);
            prev.end_rec_ns = start;
        }
        if stop - start < MIN_ZOOM_NS {
            continue;
        }
        last_section = g.section;
        out.push(Zoom {
            id: crate::ids::new_id(),
            start_rec_ns: start,
            end_rec_ns: stop,
            scale: DEFAULT_SCALE,
            focus_norm: PointF {
                x: (g.lo.x + g.hi.x) / 2.0,
                y: (g.lo.y + g.hi.y) / 2.0,
            },
            auto: true,
            extra: Extra::new(),
        });
    }
    out
}

/// The spans in recording time that show one source without a pause.
pub fn sections(p: &crate::project::ProjectV1) -> Vec<(i64, i64)> {
    let end = p.duration_ns().unwrap_or(0);
    let start = p.recording.start_host_ns;
    let mut sections = Vec::new();
    for s in &p.recording.screen.segments {
        let mut from = s.start_rec_ns;
        let to = s.end_rec_ns.unwrap_or(end);
        for pause in &p.recording.pauses {
            let (a, b) = (pause.start_host_ns - start, pause.end_host_ns - start);
            if a < to && b > from {
                sections.push((from, a));
                from = b;
            }
        }
        sections.push((from, to));
    }
    sections.retain(|s| s.0 < s.1);
    sections
}

/// The zooms the clicks recorded in `dir` ask for, or the places its pointer rested where clicks
/// can't be told; empty without a pointer log.
pub fn from_clicks(p: &crate::project::ProjectV1, dir: &std::path::Path) -> Vec<Zoom> {
    from_presses(&crate::pointer::in_picture(p, dir), &sections(p))
}

/// Saves [`from_clicks`] zooms into the new recording in `dir`: how many it got.
pub fn zoom_new(dir: &std::path::Path) -> Result<usize> {
    let mut p = crate::project::ProjectV1::load(dir)?;
    let made = from_clicks(&p, dir);
    if !p.zooms.is_empty() || made.is_empty() {
        return Ok(0);
    }
    p.zooms = made;
    p.save(dir)?;
    Ok(p.zooms.len())
}

#[cfg(test)]
mod tests;
