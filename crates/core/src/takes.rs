//! Camera takes recorded after the recording (ADR-080): moving a take's files into the project,
//! the tracks that describe them, and the edit that puts the take on the camera lane. The Mac
//! editor and the phone both add takes through here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::edit::{Doc, EditOp, Limits, apply};
use crate::project::{
    CameraKey, Clip, Extra, ProjectState, ProjectV1, SourceDescriptor, Speed, Track, TrackKind,
};
use crate::sounds::VoiceFile;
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

/// The track ids a take was given in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedTake {
    pub camera_track: String,
    pub mic_track: Option<String>,
}

/// `base`, else `base-2`, `base-3`, …: the first that no track uses and no file in `tracks/` has.
pub(crate) fn fresh_id(p: &ProjectV1, dir: &Path, base: &str, ext: &str, from: u32) -> String {
    (from..)
        .map(|n| {
            if n <= 1 {
                base.to_string()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|id| {
            !p.recording.tracks.iter().any(|t| &t.id == id)
                && !dir.join("tracks").join(format!("{id}.{ext}")).exists()
        })
        .unwrap_or_else(|| format!("{base}-{}", crate::ids::new_id()))
}

pub(crate) fn ext_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .map_or_else(|| "mov".to_string(), str::to_ascii_lowercase)
}

/// Renames `from` to `to`, copying (then removing `from`) across volumes.
pub(crate) fn move_file(from: &Path, to: &Path) -> Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map_err(|e| Error::io_at(e, "copy", from))?;
    std::fs::remove_file(from).map_err(|e| Error::io_at(e, "remove", from))
}

/// Moves the take's files into `<dir>/tracks/` under fresh ids (`camera-2`, `mic-2`, …) and
/// appends their tracks, marked with `take`, to `p`. Does not save `p` and does not touch the
/// timeline; a failed move puts back what was moved.
pub fn import_take(p: &mut ProjectV1, dir: &Path, take: &NewTake) -> Result<ImportedTake> {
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
    let cam_id = fresh_id(p, dir, "camera", &cam_ext, 2);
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
            fresh_id(&q, dir, "mic", &ext, 2),
            ext,
        ));
    }
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut added = Vec::new();
    for (mut t, from, id, ext) in plan {
        let rel = format!("tracks/{id}.{ext}");
        let to = dir.join(&rel);
        if let Err(e) = move_file(&from, &to) {
            for (a, b) in moved.iter().rev() {
                let _ = move_file(b, a);
            }
            return Err(e);
        }
        moved.push((from, to));
        t.id = id;
        t.file = rel;
        t.segment_id = None;
        t.take = Some(cam_id.clone());
        added.push(t);
    }
    let mic_track = added.get(1).map(|t| t.id.clone());
    p.recording.tracks.extend(added);
    Ok(ImportedTake {
        camera_track: cam_id,
        mic_track,
    })
}

/// Moves an imported take's files back to where `take` says they came from. `p` is the project
/// `import_take` added the take to.
pub fn put_back(p: &ProjectV1, dir: &Path, imported: &ImportedTake, take: &NewTake) {
    for t in p
        .recording
        .tracks
        .iter()
        .filter(|t| t.take.as_deref() == Some(imported.camera_track.as_str()))
    {
        let from = if t.kind == TrackKind::Camera {
            &take.camera_from
        } else {
            match &take.mic {
                Some((_, f)) => f,
                None => continue,
            }
        };
        let _ = move_file(&dir.join(&t.file), from);
    }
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

/// The edit that puts an imported take on the camera lane at `at_tl_ns`.
pub fn take_op(
    imported: &ImportedTake,
    take: &NewTake,
    at_tl_ns: i64,
    key: Option<CameraKey>,
) -> EditOp {
    EditOp::AddCameraTake {
        track_id: imported.camera_track.clone(),
        at_tl_ns,
        src_in_rec_ns: take.t0_rec_ns.max(0),
        src_out_rec_ns: take.end_rec_ns,
        key,
    }
}

/// The document an editor would open: `p`'s, with one clip over the whole recording when it
/// has no clips yet.
pub fn timeline_doc(p: &ProjectV1) -> Doc {
    let mut doc = Doc::of(p);
    if doc.edl.clips.is_empty()
        && let Some(d) = p.duration_ns().filter(|d| *d > 0)
    {
        doc.edl.clips.push(Clip {
            id: "c0".into(),
            src_in_rec_ns: 0,
            src_out_rec_ns: d,
            speed: Speed::ONE,
            muted: false,
            hidden: false,
            source: None,
            extra: Extra::new(),
        });
    }
    doc
}

/// Adds a take to the project in `dir` that no editor has open: moves its files in, puts it on
/// the camera lane at `at_tl_ns` and saves `project.json`. Not undoable (there is no history
/// outside an editor); everything is put back when it fails.
pub fn add_camera_take(
    dir: &Path,
    take: &NewTake,
    at_tl_ns: i64,
    key: Option<CameraKey>,
) -> Result<ImportedTake> {
    let mut p = ProjectV1::load(dir)?;
    if !matches!(p.state, ProjectState::Finalized | ProjectState::Recovered) {
        return Err(Error::Invalid(format!(
            "a take can't be added to a project that is {:?}",
            p.state
        )));
    }
    let before = p.clone();
    let imported = import_take(&mut p, dir, take)?;
    let doc = timeline_doc(&p);
    let lim = Limits::for_project(&p, &doc);
    let next = match apply(&doc, &take_op(&imported, take, at_tl_ns, key), &lim) {
        Ok(d) => d,
        Err(e) => {
            put_back(&p, dir, &imported, take);
            return Err(e);
        }
    };
    next.apply_to(&mut p);
    if let Err(e) = p.save(dir) {
        put_back(&p, dir, &imported, take);
        let _ = before.save(dir);
        return Err(e);
    }
    Ok(imported)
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
    let device = p
        .recording
        .screen
        .segments
        .iter()
        .find(|s| Some(&s.id) == screen.segment_id.as_ref())
        .and_then(|s| match &s.source {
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
        });
    let mut camera = screen.clone();
    camera.kind = TrackKind::Camera;
    camera.segment_id = None;
    if camera.device.is_none() {
        camera.device = device;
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
