//! Camera takes recorded after the recording (ADR-080): moving a take's files into the project,
//! the tracks that describe them, and the edit that puts the take on the camera lane. The Mac
//! editor and the phone both add takes through here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::edit::{Doc, EditOp, Limits, apply};
use crate::effects::Effects;
use crate::fsio::{Placed, same_content};
use crate::project::{
    Clip, Extra, ProjectState, ProjectV1, SourceDescriptor, Speed, Track, TrackKind,
};
use crate::sounds::{Sound, VoiceFile, import_sound, placed, placed_music};
use crate::speech::{SPEECH_NAME, Speech, changed, laid_out};
use crate::{Error, Result};

/// A take as recorded, before it is part of a project. Times are the take's own clock: its
/// tracks' `first_sample_offset_ns` and `t0_rec_ns`/`end_rec_ns` all count from the same zero.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTake {
    /// The camera track (kind `camera`); its `id`, `file` and `take` are replaced.
    pub camera: Track,
    /// Where the camera file is now; it is moved into the project's `tracks/`.
    pub camera_from: PathBuf,
    /// The microphone recorded with the camera (kind `mic`) and where its file is now.
    pub mic: Option<(Track, PathBuf)>,
    /// Take time at which the timeline started playing: where the take's clip starts.
    pub t0_rec_ns: i64,
    /// Take time at which the take stopped: where its clip ends.
    pub end_rec_ns: i64,
}

/// `base-<from>`, `base-<from + 1>`, …: the first that no track uses and no file in `tracks/` has,
/// except `file` itself, which a crash can have left there under its new name.
pub(crate) fn fresh_id(
    p: &ProjectV1,
    dir: &Path,
    base: &str,
    ext: &str,
    from: u32,
    file: &Path,
) -> String {
    (from..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| {
            let mut tracks = p.all_tracks();
            let at = dir.join("tracks").join(format!("{id}.{ext}"));
            !tracks.any(|t| &t.id == id) && (!at.exists() || same_content(&at, file))
        })
        .unwrap_or_else(|| format!("{base}-{}", crate::ids::new_id()))
}

pub(crate) fn ext_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .map_or_else(|| "mov".to_string(), str::to_ascii_lowercase)
}

/// Puts the take's files into `<dir>/tracks/` under fresh ids (`camera-2`, `mic-2`, …) and
/// appends their tracks, marked with `take`, to `p`. Does not save `p` and does not touch the
/// timeline. Returns the camera's track id.
fn import_take(p: &mut ProjectV1, dir: &Path, take: &NewTake) -> Result<(String, Placed)> {
    if take.camera.kind != TrackKind::Camera {
        return Err(Error::Invalid(
            "a take's picture must be a camera track".into(),
        ));
    }
    if take
        .mic
        .as_ref()
        .is_some_and(|(m, _)| m.kind != TrackKind::Mic)
    {
        return Err(Error::Invalid(
            "a take's sound must be a microphone track".into(),
        ));
    }
    let tracks = dir.join("tracks");
    std::fs::create_dir_all(&tracks).map_err(|e| Error::io_at(e, "create folder", &tracks))?;
    let cam_ext = ext_of(&take.camera_from);
    let cam_id = fresh_id(p, dir, "camera", &cam_ext, 2, &take.camera_from);
    let mut plan = vec![(
        take.camera.clone(),
        take.camera_from.clone(),
        cam_id.clone(),
        cam_ext,
    )];
    if let Some((m, from)) = &take.mic {
        let ext = ext_of(from);
        let mut q = p.clone();
        q.recording.tracks.push(Track {
            id: cam_id.clone(),
            ..take.camera.clone()
        });
        plan.push((
            m.clone(),
            from.clone(),
            fresh_id(&q, dir, "mic", &ext, 2, from),
            ext,
        ));
    }
    let mut files = Placed::default();
    let mut added = Vec::new();
    for (mut t, from, id, ext) in plan {
        let rel = format!("tracks/{id}.{ext}");
        files.add(&from, &dir.join(&rel))?;
        t.id = id;
        t.file = rel;
        t.segment_id = None;
        t.take = Some(cam_id.clone());
        added.push(t);
    }
    p.recording.tracks.extend(added);
    Ok((cam_id, files))
}

/// A take or a voice-over that is now in a project, on disk too. An open editor takes over
/// `project` and `limits` and applies `op` to its history.
#[derive(Debug)]
pub struct Joined {
    pub project: ProjectV1,
    pub limits: Limits,
    pub op: EditOp,
}

/// Saves `p`, which lists `files`, with `op` applied to `doc`.
pub(crate) fn join(
    mut p: ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    op: EditOp,
    files: Placed,
) -> Result<Joined> {
    let limits = Limits::of(&p, rec_len_ns);
    apply(doc, &op, &limits)?.apply_to(&mut p);
    files.save(&p, dir)?;
    Ok(Joined {
        project: p,
        limits,
        op,
    })
}

/// Adds a take at `at_tl_ns` to the project an editor has open with `doc`, and saves it.
pub fn join_take(
    p: &ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    take: &NewTake,
    at_tl_ns: i64,
) -> Result<Joined> {
    let mut p = p.clone();
    let (track_id, files) = import_take(&mut p, dir, take)?;
    let op = EditOp::AddCameraTake {
        track_id,
        at_tl_ns,
        src_in_rec_ns: take.t0_rec_ns.max(0),
        src_out_rec_ns: take.end_rec_ns,
        key: None,
        speed: None,
        muted: false,
        fx: Effects::default(),
    };
    join(p, doc, rec_len_ns, dir, op, files)
}

/// Adds a voice-over, whose file is `from`, at `at_tl_ns` to the project an editor has open with
/// `doc`, and saves it. `t0_ns` into the file is what was said when the timeline was there.
#[allow(clippy::too_many_arguments)]
pub fn join_voice(
    p: &ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    voice: &VoiceFile,
    from: &Path,
    at_tl_ns: i64,
    t0_ns: i64,
) -> Result<Joined> {
    let mut p = p.clone();
    let (track, files) = import_sound(&mut p, dir, voice, from, TrackKind::Mic, None)?;
    let item = placed(&p, &track, at_tl_ns, t0_ns)
        .ok_or_else(|| Error::Invalid("nothing was recorded".into()))?;
    join(p, doc, rec_len_ns, dir, EditOp::UpsertSound { item }, files)
}

/// Adds the sound file `from`, called `name`, at `at_tl_ns` as a voice or as music.
#[allow(clippy::too_many_arguments)]
pub fn join_sound(
    p: &ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    (sound, from): (&VoiceFile, &Path),
    kind: TrackKind,
    name: &str,
    at_tl_ns: i64,
) -> Result<Joined> {
    let mut p = p.clone();
    let (track, files) = import_sound(&mut p, dir, sound, from, kind, Some(name))?;
    let item = match kind {
        TrackKind::Music => placed_music(&p, &track, at_tl_ns, doc.duration()),
        _ => placed(&p, &track, at_tl_ns, 0),
    };
    let item = item.ok_or_else(|| Error::Invalid("there is no sound in it".into()))?;
    join(p, doc, rec_len_ns, dir, EditOp::UpsertSound { item }, files)
}

/// Marks the track of a sound effect (ADR-131) with the effect's id.
pub const EFFECT_KEY: &str = "effect";

/// The project's own copy of the sound effect `id`.
pub fn effect_track<'a>(p: &'a ProjectV1, dir: &Path, id: &str) -> Option<&'a str> {
    let its = |t: &&Track| t.extra.get(EFFECT_KEY).and_then(|v| v.as_str()) == Some(id);
    let there = |t: &&Track| dir.join(&t.file).is_file();
    let mut tracks = p.sound_tracks.iter().filter(its).filter(there);
    tracks.next().map(|t| t.id.as_str())
}

/// The sound of `track` once more, at `at_tl_ns`.
pub fn effect_again(p: &ProjectV1, track: &str, at_tl_ns: i64) -> Option<Sound> {
    placed(p, track, at_tl_ns, 0)
}

/// Adds the sound effect `id`, written to `from`, at `at_tl_ns`.
pub fn join_effect(
    p: &ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    (sound, from): (&VoiceFile, &Path),
    id: &str,
    at_tl_ns: i64,
) -> Result<Joined> {
    let mut p = p.clone();
    let name = crate::sfx::name(id);
    let (track, files) = import_sound(&mut p, dir, sound, from, TrackKind::Music, name)?;
    if let Some(t) = p.sound_tracks.iter_mut().find(|t| t.id == track) {
        t.extra.insert(EFFECT_KEY.into(), id.into());
    }
    let item = effect_again(&p, &track, at_tl_ns)
        .ok_or_else(|| Error::Invalid("there is no sound in it".into()))?;
    join(p, doc, rec_len_ns, dir, EditOp::UpsertSound { item }, files)
}

/// Where the sentences of new speech go.
#[derive(Debug, Clone, Copy)]
pub enum SpeechPlace<'a> {
    /// One after another from the time, the first ones at `starts`.
    At { at_tl_ns: i64, starts: &'a [i64] },
    /// Where those of this speech track are (see [`crate::speech::changed`]).
    Instead(&'a str),
}

/// Adds speech (ADR-135), written to `from`.
pub fn join_speech(
    p: &ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    (sound, from): (&VoiceFile, &Path),
    speech: &Speech,
    place: SpeechPlace<'_>,
) -> Result<Joined> {
    let mut p = p.clone();
    let kind = TrackKind::Mic;
    let (track, files) = import_sound(&mut p, dir, sound, from, kind, Some(SPEECH_NAME))?;
    let op = match place {
        SpeechPlace::At { at_tl_ns, starts } => EditOp::PlaceSounds {
            items: laid_out(&track, speech, at_tl_ns, starts),
            delete: Vec::new(),
            level_of: None,
        },
        SpeechPlace::Instead(old) => {
            let was = p.sound_tracks.iter().find(|t| t.id == old);
            let was = was.and_then(Speech::read);
            let was = was.ok_or_else(|| Error::Invalid(format!("no speech {old}")))?;
            let (items, delete) = changed(doc, (old, &was), (&track, speech));
            EditOp::PlaceSounds {
                items,
                delete,
                level_of: Some(old.to_string()),
            }
        }
    };
    if let Some(t) = p.sound_tracks.iter_mut().find(|t| t.id == track) {
        speech.write(t);
    }
    join(p, doc, rec_len_ns, dir, op, files)
}

/// Where a take is recorded, inside its project, until it is part of it.
pub const TAKES_DIR: &str = ".takes";
const NOTE_FILE: &str = "take.json";

/// What it takes to add a recorded take later, written beside its recording: a take that could
/// not be added, or was cut off by a crash, is offered again when the project is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeNote {
    /// The playhead the take was recorded from.
    pub at_tl_ns: i64,
    /// Host time and the timeline time heard at that moment, once the timeline rolled.
    #[serde(default)]
    pub rolled: Option<(i64, i64)>,
}

impl TakeNote {
    pub fn save(&self, project_dir: &Path) -> Result<()> {
        let path = project_dir.join(TAKES_DIR).join(NOTE_FILE);
        std::fs::write(&path, serde_json::to_vec(self)?)
            .map_err(|e| Error::io_at(e, "write", &path))
    }
}

/// A take in a project's `.takes/` that is not part of the project.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptTake {
    pub note: TakeNote,
    pub rec_dir: PathBuf,
    /// None when the recording was cut off and is not repaired yet.
    pub duration_ns: Option<i64>,
    /// Set when it is a voice-over: only sound, in `rec_dir`.
    pub voice: Option<VoiceFile>,
}

/// Where in a project a voice-over is recorded.
pub fn voice_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(TAKES_DIR).join("voice")
}

/// The take waiting in `project_dir`; None for one that ended before the timeline rolled.
pub fn kept_take(project_dir: &Path) -> Option<KeptTake> {
    let takes = project_dir.join(TAKES_DIR);
    let note: TakeNote =
        serde_json::from_slice(&std::fs::read(takes.join(NOTE_FILE)).ok()?).ok()?;
    note.rolled?;
    let voice = voice_dir(project_dir);
    if let Some(v) = VoiceFile::load(&voice) {
        return Some(KeptTake {
            note,
            rec_dir: voice,
            duration_ns: v.duration_ns,
            voice: Some(v),
        });
    }
    let rec_dir = std::fs::read_dir(&takes)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|d| has_media(&d.join("tracks")))?;
    let duration_ns = ProjectV1::load(&rec_dir)
        .ok()
        .filter(|p| p.state != ProjectState::Recording)
        .and_then(|p| p.duration_ns());
    Some(KeptTake {
        note,
        rec_dir,
        duration_ns,
        voice: None,
    })
}

fn has_media(tracks: &Path) -> bool {
    std::fs::read_dir(tracks).is_ok_and(|d| {
        d.flatten()
            .any(|e| e.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
    })
}

/// The document an editor would open: `p`'s, with one clip over the whole recording when it
/// has no clips yet.
pub fn timeline_doc(p: &ProjectV1) -> Doc {
    let mut doc = Doc::of(p);
    if doc.edl.clips.is_empty()
        && let Some(d) = p.duration_ns().filter(|d| *d > 0)
    {
        doc.edl.clips.push(Clip {
            fx: Default::default(),
            id: "c0".into(),
            src_in_rec_ns: 0,
            src_out_rec_ns: d,
            speed: Speed::ONE,
            muted: false,
            hidden: false,
            source: None,
            transition: None,
            extra: Extra::new(),
        });
    }
    doc
}

/// The camera that recorded the main picture `t`.
pub(crate) fn camera_device(p: &ProjectV1, t: &Track) -> Option<crate::project::DeviceInfo> {
    let mut sections = p.recording.screen.segments.iter();
    match &sections.find(|s| s.track_id == t.id)?.source {
        SourceDescriptor::Camera {
            device_id,
            device_name,
        } => Some(crate::project::DeviceInfo {
            name: device_name.clone().unwrap_or_default(),
            unique_id: device_id.clone(),
            model_id: None,
            format: None,
            extra: Extra::new(),
        }),
        _ => None,
    }
}

/// A finished camera-only recording (the recorder run with a camera as its picture, as the Mac
/// editor records a take) as a take: its first picture track becomes the camera, its first
/// microphone the sound, its whole length the clip. Files stay where they are until imported.
pub fn from_camera_recording(rec_dir: &Path) -> Result<NewTake> {
    let p = ProjectV1::load(rec_dir)?;
    let screen = p
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Screen)
        .ok_or_else(|| Error::Invalid("the take recorded no picture".into()))?;
    let mut camera = screen.clone();
    camera.kind = TrackKind::Camera;
    camera.segment_id = None;
    if camera.device.is_none() {
        camera.device = camera_device(&p, screen);
    }
    let mic = p
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Mic)
        .map(|m| Ok::<_, Error>((m.clone(), m.path_in(rec_dir)?)))
        .transpose()?;
    let end = p
        .duration_ns()
        .or_else(|| {
            screen
                .duration_ns
                .map(|d| screen.first_sample_offset_ns.saturating_add(d))
        })
        .unwrap_or(0);
    Ok(NewTake {
        camera_from: screen.path_in(rec_dir)?,
        camera,
        mic,
        t0_rec_ns: 0,
        end_rec_ns: end,
    })
}

#[cfg(test)]
mod tests;
