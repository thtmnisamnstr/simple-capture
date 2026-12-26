//! A held frame (ADR-105) is an ordinary clip played very slowly, so 0.1.x shows it too.

use super::{
    Clip, Doc, Edl, MIN_TEXT_NS, Speed, Track, duration, index_of, locate, retime_all,
    ripple_insert_all, split_at, starts, tracks,
};
use crate::project::Extra;
use crate::{Error, Result};

pub const HOLD_SRC_NS: i64 = 10_000;
pub const MIN_HOLD_NS: i64 = MIN_TEXT_NS;
pub const MAX_HOLD_NS: i64 = 600_000_000_000;

impl Clip {
    pub fn is_hold(&self) -> bool {
        !self.hidden && self.src_len() == HOLD_SRC_NS && self.speed.num == 1 && self.speed.den > 1
    }

    /// The two pieces of this clip when it is cut `at_tl` into it.
    pub(super) fn cut(&self, at_tl: i64) -> (Clip, Clip) {
        let (mut left, mut right) = (self.clone(), self.fresh());
        right.transition = None;
        if self.is_hold() {
            let den = (at_tl / HOLD_SRC_NS).clamp(1, i64::from(self.speed.den) - 1) as u32;
            left.speed.den = den;
            right.speed.den = self.speed.den - den;
        } else {
            let rec = self.rec_at(at_tl);
            left.src_out_rec_ns = rec;
            right.src_in_rec_ns = rec;
        }
        (left, right)
    }
}

pub(super) fn is_hold(d: &Doc, id: &str) -> bool {
    let has = |e: &Edl| e.clips.iter().any(|c| c.id == id && c.is_hold());
    has(&d.edl) || d.camera_edl.as_ref().is_some_and(has)
}

/// Speed and mute mean nothing for a held frame, which changes only its length.
pub(super) fn without_holds(d: &Doc, ids: &[String]) -> Vec<String> {
    ids.iter().filter(|id| !is_hold(d, id)).cloned().collect()
}

fn speed_for(len: i64) -> Speed {
    let den = len.clamp(MIN_HOLD_NS, MAX_HOLD_NS) / HOLD_SRC_NS;
    Speed {
        num: 1,
        den: den as u32,
    }
}

/// What `edl` shows at `tl` as a held frame; at the end of the track, its last frame.
fn frame_at(edl: &Edl, tl: i64, speed: Speed) -> Option<Clip> {
    let total = duration(edl);
    let l = locate(edl, tl.min(total - 1))?;
    let c = &edl.clips[l.index];
    if c.hidden {
        return None;
    }
    let src_in = if tl >= total {
        c.src_out_rec_ns
    } else {
        l.rec_ns
    }
    .min(c.src_out_rec_ns - HOLD_SRC_NS)
    .max(0);
    Some(Clip {
        id: crate::ids::new_id(),
        src_in_rec_ns: src_in,
        src_out_rec_ns: src_in + HOLD_SRC_NS,
        speed,
        muted: true,
        hidden: false,
        source: c.source.clone(),
        transition: None,
        extra: Extra::new(),
    })
}

/// Keeps the picture still at `at` for `len` and moves everything after it along. At a frame that
/// is held already, that one lasts longer.
pub(super) fn hold(d: &mut Doc, at: i64, len: i64) -> Result<()> {
    let at = at.clamp(0, d.duration());
    let speed = speed_for(len);
    if let Some(l) = locate(&d.edl, at)
        && d.edl.clips[l.index].is_hold()
    {
        let c = &d.edl.clips[l.index];
        let (id, longer) = (
            c.id.clone(),
            c.tl_len() + i64::from(speed.den) * HOLD_SRC_NS,
        );
        return set_len(d, &id, longer);
    }
    let Some(screen) = frame_at(&d.edl, at, speed) else {
        return Err(Error::Invalid(
            "there is no picture here to hold; move the playhead onto a clip".into(),
        ));
    };
    let len = screen.tl_len();
    let i = split_at(&mut d.edl, at);
    let at = starts(&d.edl)[i];
    if let Some(cam) = d.camera_edl.as_mut()
        && at < duration(cam)
    {
        let held = frame_at(cam, at, speed).unwrap_or_else(|| tracks::gap(len));
        let j = split_at(cam, at);
        cam.clips.insert(j, held);
    }
    d.edl.clips.insert(i, screen);
    ripple_insert_all(d, at, len);
    Ok(())
}

/// How long the held frame `id` lasts. On the screen track everything after it moves along; an
/// unlinked camera's own held frame needs room before the next clip.
pub(super) fn set_len(d: &mut Doc, id: &str, len: i64) -> Result<()> {
    let track = tracks::track_of(d, id)?;
    let i = index_of(tracks::edl_mut(d, track), id)?;
    if !tracks::edl_mut(d, track).clips[i].is_hold() {
        return Err(Error::Invalid("that clip is not a held frame".into()));
    }
    let speed = speed_for(len);
    if track == Track::Camera {
        return tracks::set_speed(d, &[id.to_string()], speed);
    }
    let old = d.edl.clone();
    let (start, end) = (starts(&old)[i], starts(&old)[i + 1]);
    d.edl.clips[i].speed = speed;
    let by = d.edl.clips[i].tl_len() - (end - start);
    retime_all(d, &old);
    if let Some(cam) = d.camera_edl.as_mut()
        && end <= duration(cam)
    {
        let st = starts(cam);
        let same = (0..cam.clips.len())
            .find(|&k| cam.clips[k].is_hold() && (st[k], st[k + 1]) == (start, end));
        match same {
            Some(k) => cam.clips[k].speed = speed,
            None if by > 0 => {
                let k = split_at(cam, end);
                cam.clips.insert(k, tracks::gap(by));
            }
            None => tracks::cut(cam, end + by, end),
        }
    }
    Ok(())
}
