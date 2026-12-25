//! Sounds laid over the timeline, for now voice-overs (ADR-106). A sound starts at a timeline time
//! and plays part of its own file, so cuts under it never cut into it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::edit::{Doc, Limits, MIN_TEXT_NS};
use crate::project::{
    AudioInfo, DeviceInfo, Extra, ProjectV1, Track, TrackHealth, TrackKind, container_codec,
};
use crate::takes::{ext_of, move_file};
use crate::{Error, Result};

pub const MIN_SOUND_NS: i64 = MIN_TEXT_NS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: String,
    /// The `sound_tracks` entry it plays.
    pub track_id: String,
    pub start_tl_ns: i64,
    /// What it plays, in the time of its own file.
    pub src_in_ns: i64,
    pub src_out_ns: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Sound {
    pub fn len(&self) -> i64 {
        self.src_out_ns - self.src_in_ns
    }

    pub fn is_empty(&self) -> bool {
        self.len() <= 0
    }

    pub fn end_tl_ns(&self) -> i64 {
        self.start_tl_ns + self.len()
    }
}

pub(crate) fn upsert(d: &mut Doc, item: &Sound, lim: &Limits) -> Result<()> {
    let Some(&len) = lim.sounds.get(&item.track_id) else {
        return Err(Error::Invalid(format!("no sound {}", item.track_id)));
    };
    let mut s = item.clone();
    s.src_in_ns = s.src_in_ns.clamp(0, len);
    s.src_out_ns = s.src_out_ns.clamp(0, len);
    if s.len() < MIN_SOUND_NS {
        return Err(Error::Invalid(
            "a voice-over must last at least 0.1 s".into(),
        ));
    }
    s.start_tl_ns = s.start_tl_ns.clamp(0, (d.duration() - MIN_SOUND_NS).max(0));
    match d.sounds.iter().position(|x| x.id == s.id) {
        Some(i) => d.sounds[i] = s,
        None => d.sounds.push(s),
    }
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
            "move the playhead onto the voice-over to split it".into(),
        ));
    }
    let cut = s.src_in_ns + at_tl - s.start_tl_ns;
    d.sounds[i].src_out_ns = cut;
    d.sounds.insert(
        i + 1,
        Sound {
            id: crate::ids::new_id(),
            start_tl_ns: at_tl,
            src_in_ns: cut,
            ..s
        },
    );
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

/// Moves the recorded file into `<dir>/tracks/` and lists it in `sound_tracks`. Does not save `p`
/// and does not touch the timeline. Returns the new track's id.
pub fn import_voice(
    p: &mut ProjectV1,
    dir: &Path,
    voice: &VoiceFile,
    from: &Path,
) -> Result<String> {
    let len = voice
        .duration_ns
        .filter(|d| *d >= MIN_SOUND_NS)
        .ok_or_else(|| Error::Invalid("nothing was recorded".into()))?;
    let tracks = dir.join("tracks");
    std::fs::create_dir_all(&tracks).map_err(|e| Error::io_at(e, "create folder", &tracks))?;
    let ext = ext_of(from);
    let id = (1u32..)
        .map(|n| format!("voice-{n}"))
        .find(|id| {
            !p.sound_tracks.iter().any(|t| &t.id == id)
                && !p.recording.tracks.iter().any(|t| &t.id == id)
                && !tracks.join(format!("{id}.{ext}")).exists()
        })
        .unwrap_or_else(crate::ids::new_id);
    let file = format!("tracks/{id}.{ext}");
    move_file(from, &dir.join(&file))?;
    let (container, codec) = container_codec(&ext, false);
    p.sound_tracks.push(Track {
        id: id.clone(),
        kind: TrackKind::Mic,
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
        extra: Extra::new(),
    });
    Ok(id)
}

/// The whole of a voice-over just imported, from what was said when the timeline was at `at_tl`,
/// which is `t0_ns` into its file.
pub fn placed(p: &ProjectV1, track_id: &str, at_tl: i64, t0_ns: i64) -> Option<Sound> {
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
        extra: Extra::new(),
    })
}

#[cfg(test)]
mod tests;
