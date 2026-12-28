//! Sounds laid over the timeline: voice-overs (ADR-106) and music (ADR-122). A sound starts at a
//! timeline time and plays part of its own file, so cuts under it never cut into it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::edit::{Doc, LEAST_ROOM_NS, Limits, MIN_TEXT_NS, src_of, tl_of};
use crate::effects::Effects;
use crate::fsio::Placed;
use crate::project::{
    AudioInfo, Clip, DeviceInfo, Extra, ProjectV1, Speed, Track, TrackHealth, TrackKind,
    container_codec,
};
use crate::takes::{ext_of, fresh_id};
use crate::{Error, Result};

pub const MIN_SOUND_NS: i64 = MIN_TEXT_NS;

/// Where music asked for at `tl` starts: at the beginning when the video is over there.
pub fn music_start(tl: i64, total_ns: i64) -> i64 {
    if total_ns - tl < LEAST_ROOM_NS { 0 } else { tl }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: String,
    /// The `sound_tracks` entry it plays.
    pub track_id: String,
    pub start_tl_ns: i64,
    /// What it plays, in the time of its own file.
    pub src_in_ns: i64,
    pub src_out_ns: i64,
    #[serde(default, skip_serializing_if = "none")]
    pub fade_in_ns: i64,
    #[serde(default, skip_serializing_if = "none")]
    pub fade_out_ns: i64,
    /// How much quieter it gets while someone speaks, in dB; 0 leaves it alone.
    #[serde(default, skip_serializing_if = "none")]
    pub duck_db: f64,
    /// How fast it plays, at the same pitch.
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub speed: Speed,
    #[serde(flatten)]
    pub extra: Extra,
}

fn normal() -> Speed {
    Speed::ONE
}

fn is_normal(s: &Speed) -> bool {
    s.is_one()
}

fn none<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// On a sound track's `extra`: what it is called.
const NAME_KEY: &str = "name";

/// What a file in `sound_tracks` came from; a voice-over has no name.
pub fn name_of(t: &Track) -> Option<&str> {
    t.extra.get(NAME_KEY)?.as_str()
}

impl Sound {
    pub const MAX_FADE_NS: i64 = 10_000_000_000;
    pub const SPEED: std::ops::RangeInclusive<f64> = 0.25..=4.0;
    /// How slow and how fast [`fit`] makes one.
    pub const FITS: (f64, f64) = (0.5, 2.0);
    /// What music added to a project starts with.
    pub const MUSIC_DUCK_DB: f64 = 12.0;
    pub const MUSIC_FADE_OUT_NS: i64 = 2_000_000_000;

    /// How much of it its fades leave at `tl`, 0 to 1, on a timeline `total` long: it fades out
    /// where it stops being heard. Neither fade is longer than half of what is heard.
    pub fn faded(&self, tl: i64, total: i64) -> f64 {
        let end = self.end_tl_ns().min(total);
        let half = (end - self.start_tl_ns) / 2;
        let part = |from_edge: i64, len: i64| {
            let len = len.min(half);
            if len <= 0 {
                1.0
            } else {
                let x = (from_edge as f64 / len as f64).clamp(0.0, 1.0);
                0.5 - 0.5 * (std::f64::consts::PI * x).cos()
            }
        };
        part(tl - self.start_tl_ns, self.fade_in_ns) * part(end - tl, self.fade_out_ns)
    }

    /// How long it plays.
    pub fn len(&self) -> i64 {
        tl_of(self.src_out_ns - self.src_in_ns, self.speed)
    }

    /// It as a clip of its own file, which knows when each moment of that plays.
    pub fn as_clip(&self) -> Clip {
        Clip {
            id: self.id.clone(),
            src_in_rec_ns: self.src_in_ns,
            src_out_rec_ns: self.src_out_ns,
            speed: self.speed,
            muted: false,
            hidden: false,
            source: None,
            transition: None,
            fx: Effects::default(),
            extra: Extra::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() <= 0
    }

    pub fn end_tl_ns(&self) -> i64 {
        self.start_tl_ns + self.len()
    }
}

pub(crate) fn upsert(d: &mut Doc, item: &Sound, lim: &Limits) -> Result<()> {
    let mut s = checked(item, lim)?;
    s.start_tl_ns = s.start_tl_ns.clamp(0, (d.duration() - MIN_SOUND_NS).max(0));
    put(d, s);
    Ok(())
}

fn put(d: &mut Doc, s: Sound) {
    match d.sounds.iter().position(|x| x.id == s.id) {
        Some(i) => d.sounds[i] = s,
        None => d.sounds.push(s),
    }
}

fn checked(item: &Sound, lim: &Limits) -> Result<Sound> {
    let Some(&len) = lim.sounds.get(&item.track_id) else {
        return Err(Error::Invalid(format!("no sound {}", item.track_id)));
    };
    let mut s = item.clone();
    s.src_in_ns = s.src_in_ns.clamp(0, len);
    s.src_out_ns = s.src_out_ns.clamp(0, len);
    if !Sound::SPEED.contains(&s.speed.factor()) || s.speed.den == 0 {
        return Err(Error::Invalid("a sound can't play at that speed".into()));
    }
    if s.len() < MIN_SOUND_NS {
        return Err(Error::Invalid("a sound must last at least 0.1 s".into()));
    }
    s.fade_in_ns = s.fade_in_ns.clamp(0, Sound::MAX_FADE_NS);
    s.fade_out_ns = s.fade_out_ns.clamp(0, Sound::MAX_FADE_NS);
    s.duck_db = if s.duck_db.is_finite() {
        s.duck_db.clamp(0.0, 40.0)
    } else {
        0.0
    };
    Ok(s)
}

/// The latest a sound can be put, past the end of the video or not.
const LATEST_NS: i64 = 24 * 60 * 60 * 1_000_000_000;

pub(crate) fn place(
    d: &mut Doc,
    items: &[Sound],
    delete: &[String],
    level_of: Option<&str>,
    lim: &Limits,
) -> Result<()> {
    d.sounds.retain(|s| !delete.contains(&s.id));
    let level = level_of.and_then(|t| d.audio_mix.get(t)).cloned();
    for item in items {
        let mut s = checked(item, lim)?;
        if let Some(l) = &level {
            d.audio_mix.insert(s.track_id.clone(), l.clone());
        }
        s.start_tl_ns = s.start_tl_ns.clamp(0, LATEST_NS);
        put(d, s);
    }
    Ok(())
}

/// Speech faster than this is hard to follow, so [`sync`] makes room another way.
const HURRIED: f64 = 1.5;
/// Between a sound that moved and the next one of its file, which it pushes on.
const APART_NS: i64 = 100_000_000;

fn speed_of(factor: f64) -> Speed {
    Speed {
        num: (factor * 1000.0).round() as u32,
        den: 1000,
    }
}

fn position(d: &Doc, id: &str) -> Result<usize> {
    let at = d.sounds.iter().position(|s| s.id == id);
    at.ok_or_else(|| Error::Invalid(format!("no sound {id}")))
}

/// Where the last sound of the same file before `s` ends.
fn free_from(d: &Doc, s: &Sound) -> i64 {
    let before = d
        .sounds
        .iter()
        .filter(|x| x.track_id == s.track_id && x.id != s.id && x.start_tl_ns < s.start_tl_ns);
    before.map(Sound::end_tl_ns).max().unwrap_or(0)
}

/// Moves on the sounds of the same file that started after `was`, as far as `s` runs into them.
fn push_on(d: &mut Doc, s: &Sound, was: i64) {
    let mut later: Vec<usize> = (0..d.sounds.len())
        .filter(|i| {
            let x = &d.sounds[*i];
            x.track_id == s.track_id && x.id != s.id && x.start_tl_ns > was
        })
        .collect();
    later.sort_by_key(|i| d.sounds[*i].start_tl_ns);
    let mut end = s.end_tl_ns();
    for i in later {
        let x = &mut d.sounds[i];
        if x.start_tl_ns >= end {
            break;
        }
        x.start_tl_ns = end + APART_NS;
        end = x.end_tl_ns();
    }
}

pub(crate) fn sync(d: &mut Doc, id: &str, src: i64, at_tl: i64) -> Result<()> {
    let i = position(d, id)?;
    let s = d.sounds[i].clone();
    let at_tl = at_tl.clamp(0, (d.duration() - MIN_SOUND_NS).max(0));
    let free = free_from(d, &s);
    let no_room = || {
        Error::Invalid("There is no room there for what is said before it. Put it later.".into())
    };
    let into = tl_of(src - s.src_in_ns, s.speed);
    if into < MIN_SOUND_NS {
        if at_tl < free && at_tl < s.start_tl_ns {
            return Err(no_room());
        }
        d.sounds[i].start_tl_ns = at_tl;
        let moved = d.sounds[i].clone();
        push_on(d, &moved, s.start_tl_ns);
        return Ok(());
    }
    if tl_of(s.src_out_ns - src, s.speed) < MIN_SOUND_NS {
        return Err(Error::Invalid(
            "There is nothing of the sound left after that.".into(),
        ));
    }
    let (mut start, mut speed) = (s.start_tl_ns, s.speed);
    let room = at_tl - start;
    if room < into {
        let hurried = HURRIED.max(s.speed.factor());
        let needed = s.speed.factor() * into as f64 / room.max(1) as f64;
        if needed <= hurried {
            speed = speed_of((needed * 1000.0).ceil() / 1000.0);
        } else {
            speed = speed_of(hurried);
            start = at_tl - tl_of(src - s.src_in_ns, speed);
            if start < free {
                return Err(no_room());
            }
        }
    }
    let first = &mut d.sounds[i];
    first.start_tl_ns = start;
    first.src_out_ns = src;
    first.speed = speed;
    first.fade_out_ns = 0;
    first.fade_in_ns = first.fade_in_ns.min(first.len());
    let second = Sound {
        id: crate::ids::new_id(),
        start_tl_ns: at_tl,
        src_in_ns: src,
        fade_in_ns: 0,
        ..s.clone()
    };
    d.sounds.insert(i + 1, second.clone());
    push_on(d, &second, s.start_tl_ns);
    Ok(())
}

pub(crate) fn fit(d: &mut Doc, id: &str, end_tl: i64) -> Result<()> {
    let i = position(d, id)?;
    let s = d.sounds[i].clone();
    let room = end_tl - s.start_tl_ns;
    let factor = (s.src_out_ns - s.src_in_ns) as f64 / room.max(1) as f64;
    if room < MIN_SOUND_NS || factor > Sound::FITS.1 {
        return Err(Error::Invalid(
            "It would be too fast to understand. Put the playhead further right.".into(),
        ));
    }
    if factor < Sound::FITS.0 {
        return Err(Error::Invalid(
            "It would be too slow to understand. Put the playhead further left.".into(),
        ));
    }
    d.sounds[i].speed = speed_of(factor);
    let fitted = d.sounds[i].clone();
    push_on(d, &fitted, s.start_tl_ns);
    Ok(())
}

pub(crate) fn split(d: &mut Doc, id: &str, at_tl: i64) -> Result<()> {
    let i = d
        .sounds
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| Error::Invalid(format!("no sound {id}")))?;
    let s = d.sounds[i].clone();
    if at_tl - s.start_tl_ns < MIN_SOUND_NS || s.end_tl_ns() - at_tl < MIN_SOUND_NS {
        return Err(Error::Invalid(
            "move the playhead onto the sound to split it".into(),
        ));
    }
    let cut = s.src_in_ns + src_of(at_tl - s.start_tl_ns, s.speed);
    let first = &mut d.sounds[i];
    first.src_out_ns = cut;
    first.fade_out_ns = 0;
    // A fade that went on past the cut ends at it, so the level doesn't jump there.
    first.fade_in_ns = first.fade_in_ns.min(first.len());
    d.sounds.insert(
        i + 1,
        Sound {
            id: crate::ids::new_id(),
            start_tl_ns: at_tl,
            src_in_ns: cut,
            fade_in_ns: 0,
            fade_out_ns: s.fade_out_ns.min(s.src_out_ns - cut),
            ..s
        },
    );
    Ok(())
}

const MAX_REPEATS: i64 = 500;

/// Plays the sound again and again after itself, to the end of the timeline. Its fade out moves
/// to the last one.
pub(crate) fn repeat(d: &mut Doc, id: &str) -> Result<()> {
    let i = d
        .sounds
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| Error::Invalid(format!("no sound {id}")))?;
    let first = d.sounds[i].clone();
    let total = d.duration();
    if first.len() < MIN_SOUND_NS {
        return Err(Error::Invalid("there is no sound in it".into()));
    }
    let room = total - first.end_tl_ns();
    if room < MIN_SOUND_NS {
        return Err(Error::Invalid("this sound already plays to the end".into()));
    }
    if room / first.len() >= MAX_REPEATS {
        return Err(Error::Invalid(
            "this sound is too short to repeat to the end".into(),
        ));
    }
    let mut copies = Vec::new();
    let mut at = first.end_tl_ns();
    while total - at >= MIN_SOUND_NS {
        let len = first.len().min(total - at);
        copies.push(Sound {
            id: crate::ids::new_id(),
            start_tl_ns: at,
            src_out_ns: first.src_in_ns + src_of(len, first.speed),
            fade_in_ns: 0,
            fade_out_ns: 0,
            ..first.clone()
        });
        at += len;
    }
    if let Some(last) = copies.last_mut() {
        last.fade_out_ns = first.fade_out_ns;
        d.sounds[i].fade_out_ns = 0;
    }
    d.sounds.splice(i + 1..i + 1, copies);
    Ok(())
}

/// `[a, b)` left the timeline. A sound that lay inside it goes with it; one that only starts in it
/// starts at the cut, and one that started earlier plays on over what follows.
pub(crate) fn ripple_remove(sounds: &mut Vec<Sound>, a: i64, b: i64) {
    sounds.retain_mut(|s| {
        if s.start_tl_ns >= b {
            s.start_tl_ns -= b - a;
        } else if s.start_tl_ns >= a {
            if s.end_tl_ns() <= b {
                return false;
            }
            s.start_tl_ns = a;
        }
        true
    });
}

pub(crate) fn ripple_insert(sounds: &mut [Sound], at: i64, len: i64) {
    for s in sounds.iter_mut().filter(|s| s.start_tl_ns >= at) {
        s.start_tl_ns += len;
    }
}

/// A voice-over as recorded, not yet in a project. Its file starts at the first sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceFile {
    /// File name beside the note, in the folder it was recorded in.
    pub file: String,
    pub first_host_ns: i64,
    pub sample_rate: u32,
    pub channels: u16,
    /// Absent until the recording ended normally.
    #[serde(default)]
    pub duration_ns: Option<i64>,
    #[serde(default)]
    pub device: Option<DeviceInfo>,
}

const VOICE_NOTE: &str = "voice.json";

impl VoiceFile {
    pub fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join(VOICE_NOTE);
        std::fs::write(&path, serde_json::to_vec(self)?)
            .map_err(|e| Error::io_at(e, "write", &path))
    }

    /// The voice-over recorded into `dir`, when its file has anything in it.
    pub fn load(dir: &Path) -> Option<VoiceFile> {
        let v: VoiceFile =
            serde_json::from_slice(&std::fs::read(dir.join(VOICE_NOTE)).ok()?).ok()?;
        let len = std::fs::metadata(v.path_in(dir)?).ok()?.len();
        (len > 0).then_some(v)
    }

    pub fn path_in(&self, dir: &Path) -> Option<PathBuf> {
        crate::project::file_in(dir, &self.file).ok()
    }
}

/// Puts the file into `<dir>/tracks/` and lists it in `sound_tracks` as a voice or music. Does not
/// save `p` and does not touch the timeline. Returns the new track's id.
pub(crate) fn import_sound(
    p: &mut ProjectV1,
    dir: &Path,
    voice: &VoiceFile,
    from: &Path,
    kind: TrackKind,
    name: Option<&str>,
) -> Result<(String, Placed)> {
    let len = voice
        .duration_ns
        .filter(|d| *d >= MIN_SOUND_NS)
        .ok_or_else(|| Error::Invalid("there is no sound in it".into()))?;
    let tracks = dir.join("tracks");
    std::fs::create_dir_all(&tracks).map_err(|e| Error::io_at(e, "create folder", &tracks))?;
    let ext = ext_of(from);
    let base = if kind == TrackKind::Music {
        "music"
    } else {
        "voice"
    };
    let id = fresh_id(p, dir, base, &ext, 1, from);
    let file = format!("tracks/{id}.{ext}");
    let mut files = Placed::default();
    files.add(from, &dir.join(&file))?;
    let (container, codec) = container_codec(&ext, false);
    let mut extra = Extra::new();
    if let Some(name) = name {
        extra.insert(NAME_KEY.into(), name.into());
    }
    p.sound_tracks.push(Track {
        id: id.clone(),
        kind,
        segment_id: None,
        file,
        container,
        codec,
        first_sample_offset_ns: 0,
        duration_ns: Some(len),
        video: None,
        audio: Some(AudioInfo {
            sample_rate: voice.sample_rate,
            channels: voice.channels,
            extra: Extra::new(),
        }),
        device: voice.device.clone(),
        health: TrackHealth {
            frames: 0,
            dropped: 0,
            writer_not_ready: 0,
            gaps: Vec::new(),
            extra: Extra::new(),
        },
        fragment_interval_s: 0.0,
        take: None,
        extra,
    });
    Ok((id, files))
}

/// The whole of a sound just imported, from what was said when the timeline was at `at_tl`,
/// which is `t0_ns` into its file.
pub(crate) fn placed(p: &ProjectV1, track_id: &str, at_tl: i64, t0_ns: i64) -> Option<Sound> {
    let len = p
        .sound_tracks
        .iter()
        .find(|t| t.id == track_id)?
        .duration_ns?;
    Some(Sound {
        id: crate::ids::new_id(),
        track_id: track_id.to_string(),
        start_tl_ns: at_tl,
        src_in_ns: t0_ns.clamp(0, len),
        src_out_ns: len,
        fade_in_ns: 0,
        fade_out_ns: 0,
        duck_db: 0.0,
        speed: Speed::ONE,
        extra: Extra::new(),
    })
}

/// Music just imported, from `at_tl` to the end of a timeline `total` long at the most.
pub(crate) fn placed_music(p: &ProjectV1, track_id: &str, at_tl: i64, total: i64) -> Option<Sound> {
    let whole = placed(p, track_id, at_tl, 0)?;
    Some(Sound {
        src_out_ns: whole.src_out_ns.min((total - at_tl).max(MIN_SOUND_NS)),
        fade_out_ns: Sound::MUSIC_FADE_OUT_NS,
        duck_db: Sound::MUSIC_DUCK_DB,
        ..whole
    })
}

#[cfg(test)]
mod tests;
