//! The edit as files of its own for another editor (ADR-125): the screen, the camera and each
//! kind of sound, all as long as the timeline and starting where it does.

use std::path::PathBuf;

use sc_core::edit::Doc;
use sc_core::folder::LocalDateTime;
use sc_core::project::{ProjectV1, TrackKind};
use sc_geometry::{Ratio, SizePx};
use sc_platform::{Error, Result};
use sc_player::video::Show;

use crate::audio::mix_samples;
use crate::plan::{ExportRequest, Plan, file_stem, free_folder, out_dir, plan, reference, sized};
use crate::settings::{AudioCodec, ExportSettings};

#[derive(Debug, Clone, PartialEq)]
pub struct Separate {
    pub folder: PathBuf,
    pub videos: Vec<Plan>,
    pub sounds: Vec<SoundFile>,
    pub start_ns: i64,
    /// How long each sound is, at 48 kHz.
    pub samples: u64,
}

/// A WAV of `tracks` together, at the levels the edit gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundFile {
    pub path: PathBuf,
    pub tracks: Vec<String>,
}

/// What a camera track that doesn't say its size is exported at.
const CAMERA_PX: SizePx = SizePx { w: 1280, h: 720 };

/// The pixel size of the biggest camera the timeline shows.
fn camera_size(project: &ProjectV1, doc: &Doc) -> Option<SizePx> {
    let own = |rec| project.camera_track_at(&doc.camera_layout, rec);
    let linked = doc.linked();
    let shown = doc.camera_clips().clips.iter();
    let tracks = shown.filter(|c| linked || !c.hidden).filter_map(|c| {
        let source = c.source.clone().filter(|_| !linked);
        source.or_else(|| own(c.src_in_rec_ns))
    });
    tracks
        .filter_map(|id| {
            let t = project.recording.tracks.iter().find(|t| t.id == id)?;
            let known = t.video.as_ref().map(|v| v.size_px);
            Some(known.filter(|s| s.w > 1 && s.h > 1).unwrap_or(CAMERA_PX))
        })
        .max_by_key(|s| u64::from(s.w) * u64::from(s.h))
}

fn sound_kinds(project: &ProjectV1, doc: &Doc) -> Vec<(&'static str, Vec<String>)> {
    let mut out: Vec<(&str, Vec<String>)> = [
        "Microphone",
        "System Audio",
        "Device Audio",
        "Voice-over",
        "Music",
    ]
    .map(|n| (n, Vec::new()))
    .into();
    for (t, laid_over) in sc_player::audio::heard(project, doc) {
        let i = match (&t.kind, laid_over) {
            (TrackKind::Music, _) => 4,
            (_, true) => 3,
            (TrackKind::SystemAudio, _) => 1,
            (TrackKind::DeviceAudio, _) => 2,
            _ => 0,
        };
        out[i].1.push(t.id.clone());
    }
    out.retain(|(_, tracks)| !tracks.is_empty());
    out
}

/// Plans the files of `req`, whose `out_path` and `canvas` are not used.
pub fn separate(project: &ProjectV1, req: &ExportRequest, now: LocalDateTime) -> Result<Separate> {
    let doc = sc_player::timeline_doc(project);
    let settings = ExportSettings {
        separate: false,
        audio: AudioCodec::None,
        ..req.settings.clone().normalized()
    };
    let one = |canvas: SizePx| ExportRequest {
        settings: settings.clone(),
        out_path: Some(PathBuf::new()),
        canvas: Some(canvas),
        ..req.clone()
    };
    let (screen, ratio) = reference(project);
    let whole = plan(project, &one(sized(&settings, screen, ratio)), now)?;
    let title = sc_core::folder::titled_stem(&req.project_dir, &project.title);
    let ext = settings.extension();
    let stem = file_stem(&settings.name, &title, now, whole.canvas, whole.fps, ext);
    let folder = free_folder(&out_dir(req, &settings)?, &stem)?;

    let mut videos = Vec::new();
    let mut add = |name: &str, show: Show, p: Plan| {
        videos.push(Plan {
            out_path: folder.join(format!("{name}.{ext}")),
            show,
            ..p
        });
    };
    let on_screen = doc.edl.clips.iter().any(|c| !c.hidden);
    if on_screen && !project.recording.screen.segments.is_empty() {
        add("Screen", Show::Screen, whole.clone());
    }
    if let Some(size) = camera_size(project, &doc) {
        let canvas = sized(&settings, size, Ratio::of(size));
        add("Camera", Show::Camera, plan(project, &one(canvas), now)?);
    }
    let sounds: Vec<SoundFile> = sound_kinds(project, &doc)
        .into_iter()
        .map(|(name, tracks)| SoundFile {
            path: folder.join(format!("{name}.wav")),
            tracks,
        })
        .collect();
    if videos.is_empty() && sounds.is_empty() {
        return Err(Error::Other("sc_export: there is nothing to export".into()));
    }
    Ok(Separate {
        folder,
        videos,
        sounds,
        start_ns: whole.start_ns,
        samples: mix_samples(whole.fps, whole.frames),
    })
}
