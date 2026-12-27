//! Joining another recording onto this one (ADR-124). Its files are copied in, its recording time
//! follows this recording's, and its edited timeline goes in at one place as one edit. Only its
//! camera can go in too, as camera takes (ADR-080).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::edit::{Doc, EditOp, Limits, MIN_CLIP_NS, apply, starts};
use crate::effects::Crop;
use crate::films::Film;
use crate::fsio::Copied;
use crate::pictures::Picture;
use crate::pointer;
use crate::project::{
    Annotation, AudioMixEntry, CameraLayout, CameraOverlay, Clip, Extra, Marker, PauseRecord,
    ProjectState, ProjectV1, Redaction, ScreenSegment, SegmentFraming, SourceDescriptor, TextItem,
    Track, TrackKind, Zoom,
};
use crate::sounds::Sound;
use crate::takes::{Joined, camera_device, ext_of, fresh_id, timeline_doc};
use crate::voice_effect::VoiceEffect;
use crate::{Error, Result};

/// A recording that was joined onto this one. It lasts until the next one starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub start_rec_ns: i64,
    /// The project it was.
    pub id: String,
    pub title: String,
    pub created_at: String,
    /// Its own camera's track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The part of a recording `rec_len` long that `rec` is in.
pub fn part_span(parts: &[Part], rec: i64, rec_len: i64) -> (i64, i64) {
    let i = parts.partition_point(|p| p.start_rec_ns <= rec);
    let start = i.checked_sub(1).map_or(0, |i| parts[i].start_rec_ns);
    let end = parts.get(i).map_or(rec_len, |p| p.start_rec_ns);
    (start, end.max(start))
}

/// The overlay of the recording's own camera at `rec`: each part has its own.
pub fn camera_at<'a>(
    layout: &'a CameraLayout,
    parts: &[Part],
    is_take: impl Fn(&str) -> bool,
    rec: i64,
) -> Option<&'a CameraOverlay> {
    let of_part = |p: &Part, o: &CameraOverlay| p.camera.as_deref() == Some(o.track_id.as_str());
    let mut all = layout.overlays.iter();
    match parts.partition_point(|p| p.start_rec_ns <= rec) {
        0 => all.find(|o| !is_take(&o.track_id) && !parts.iter().any(|p| of_part(p, o))),
        i => all.find(|o| of_part(&parts[i - 1], o)),
    }
}

impl ProjectV1 {
    /// The recording's own camera at `rec` as `layout` has it.
    pub fn camera_track_at(&self, layout: &CameraLayout, rec: i64) -> Option<String> {
        let tracks = &self.recording.tracks;
        let is_take = |id: &str| tracks.iter().any(|t| t.id == id && t.take.is_some());
        camera_at(layout, &self.recording.joined, is_take, rec).map(|o| o.track_id.clone())
    }

    /// The sections recorded before anything was joined; they give the frame its original shape.
    pub fn first_sections(&self) -> impl Iterator<Item = &ScreenSegment> {
        let end = self.recording.joined.first().map(|p| p.start_rec_ns);
        let all = self.recording.screen.segments.iter();
        all.filter(move |s| end.is_none_or(|e| s.start_rec_ns < e))
    }
}

/// What [`EditOp::Insert`] puts on the timeline. Times on the timeline count from the piece's own
/// start.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Piece {
    pub clips: Vec<Clip>,
    /// The camera's and the microphone's own clips, when they were unlinked.
    pub camera_clips: Option<Vec<Clip>>,
    /// Only the screen: there is neither camera nor microphone.
    pub bare: bool,
    pub text: Vec<TextItem>,
    pub pictures: Vec<Picture>,
    pub sounds: Vec<Sound>,
    pub redactions: Vec<Redaction>,
    pub annotations: Vec<Annotation>,
    pub zooms: Vec<Zoom>,
    pub markers: Vec<Marker>,
    pub overlays: Vec<CameraOverlay>,
    pub audio_mix: BTreeMap<String, AudioMixEntry>,
    pub framing: BTreeMap<String, SegmentFraming>,
}

/// How much of another recording to add.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Only {
    /// The picture and everything drawn on it, without camera and sound.
    Screen,
    /// The camera and the microphone recorded with it, over what is there.
    Camera,
}

/// Another recording whose files are in the project's folder and not in the project yet. Dropping
/// it takes them out again.
#[derive(Debug)]
pub struct Incoming {
    from: PathBuf,
    other: ProjectV1,
    doc: Doc,
    len_ns: i64,
    only: Option<Only>,
    tracks: Vec<Track>,
    sound_tracks: Vec<Track>,
    film_tracks: Vec<Track>,
    /// The new id of each of its tracks.
    ids: BTreeMap<String, String>,
    pictures: BTreeMap<String, String>,
    /// For [`Only::Camera`], what to put where.
    camera: Vec<CameraSpan>,
    files: Copied,
}

/// Which list of a project's tracks one goes into.
#[derive(Debug, Clone, Copy)]
enum Place {
    Recording,
    Sound,
    Film,
}

/// A stretch of the other timeline on which one camera track shows.
#[derive(Debug, Clone)]
struct CameraSpan {
    track: String,
    at: i64,
    clip: Clip,
}

impl Incoming {
    /// Reads the recording in `from` and copies what `only` needs into `dir`, the folder of `p`.
    /// This can take a while on a disk that can't clone files.
    pub fn copy(p: &ProjectV1, dir: &Path, from: &Path, only: Option<Only>) -> Result<Incoming> {
        let other = ProjectV1::load(from)?;
        if other.state == ProjectState::Recording {
            return Err(Error::Invalid(
                "that recording isn't finished; open it once first".into(),
            ));
        }
        let doc = timeline_doc(&other);
        if doc.duration() <= 0 {
            return Err(Error::Invalid("there is nothing in that recording".into()));
        }
        let camera = match only {
            Some(Only::Camera) => camera_spans(&other, &doc),
            _ => Vec::new(),
        };
        if only == Some(Only::Camera) && camera.is_empty() {
            return Err(Error::Invalid("that recording has no camera".into()));
        }
        let mut inc = Incoming {
            from: from.to_path_buf(),
            len_ns: Limits::for_project(&other, &doc).rec_len_ns,
            only,
            tracks: Vec::new(),
            sound_tracks: Vec::new(),
            film_tracks: Vec::new(),
            ids: BTreeMap::new(),
            pictures: BTreeMap::new(),
            files: Copied::default(),
            camera,
            doc,
            other,
        };
        inc.copy_tracks(p, dir)?;
        if only != Some(Only::Camera) {
            for pic in &inc.doc.pictures {
                if !inc.pictures.contains_key(&pic.file) {
                    let src = crate::project::file_in(from, &pic.file)?;
                    let file = crate::pictures::copy_with(&src, dir, &mut inc.files)?;
                    inc.pictures.insert(pic.file.clone(), file);
                }
            }
        }
        Ok(inc)
    }

    fn wanted(&self) -> Vec<(Track, Place)> {
        let all = &self.other.recording.tracks;
        let films = || {
            let shown = self.doc.pictures.iter().filter_map(|p| p.film.as_ref());
            let shown: Vec<&str> = shown.map(|f| f.track_id.as_str()).collect();
            let all = self.other.film_tracks.iter();
            all.filter(move |t| shown.contains(&t.id.as_str()))
                .map(|t| (t.clone(), Place::Film))
        };
        let shown = |take: &str| {
            let clips = &self.doc.camera_clips().clips;
            clips
                .iter()
                .any(|c| !c.hidden && c.source.as_deref() == Some(take))
        };
        match self.only {
            Some(Only::Screen) => all
                .iter()
                .filter(|t| t.kind == TrackKind::Screen)
                .map(|t| (t.clone(), Place::Recording))
                .chain(films())
                .collect(),
            Some(Only::Camera) => {
                let mut out: Vec<(Track, Place)> = Vec::new();
                for id in self.camera.iter().map(|s| &s.track) {
                    if out.iter().any(|(t, _)| &t.id == id) {
                        continue;
                    }
                    if let Some(t) = all.iter().find(|t| &t.id == id) {
                        let mut t = t.clone();
                        if t.device.is_none() {
                            t.device = camera_device(&self.other, &t);
                        }
                        out.push((
                            Track {
                                kind: TrackKind::Camera,
                                ..t
                            },
                            Place::Recording,
                        ));
                    }
                }
                out
            }
            None => {
                let sounds = &self.other.sound_tracks;
                let heard = crate::films::sounds(&self.doc);
                let used = |id: &str| heard.iter().any(|s| s.track_id == id);
                all.iter()
                    .filter(|t| t.take.as_deref().is_none_or(shown))
                    .map(|t| (t.clone(), Place::Recording))
                    .chain(
                        sounds
                            .iter()
                            .filter(|t| used(&t.id))
                            .map(|t| (t.clone(), Place::Sound)),
                    )
                    .chain(films())
                    .collect()
            }
        }
    }

    fn copy_tracks(&mut self, p: &ProjectV1, dir: &Path) -> Result<()> {
        let folder = dir.join("tracks");
        std::fs::create_dir_all(&folder).map_err(|e| Error::io_at(e, "create folder", &folder))?;
        crate::fsio::clear_partial(&folder);
        let mut names = p.clone();
        for (track, place) in self.wanted() {
            let (id, file) = self.copy_track(&mut names, dir, &track)?;
            self.ids.insert(track.id.clone(), id.clone());
            let mics: Vec<Track> = match self.only {
                Some(Only::Camera) => mics_of(&self.other, &track.id).cloned().collect(),
                _ => Vec::new(),
            };
            let old_id = track.id.clone();
            let (take, segment_id) = match self.only {
                Some(Only::Camera) => (Some(id.clone()), None),
                _ => (track.take.clone(), track.segment_id.clone()),
            };
            let t = Track {
                id,
                file,
                take,
                segment_id,
                ..track
            };
            let camera = t.id.clone();
            match place {
                Place::Recording => self.tracks.push(t),
                Place::Sound => self.sound_tracks.push(t),
                Place::Film => self.film_tracks.push(t),
            }
            for mic in mics {
                let (id, file) = self.copy_track(&mut names, dir, &mic)?;
                self.ids.insert(format!("{old_id}/{}", mic.id), id.clone());
                self.tracks.push(Track {
                    id,
                    file,
                    segment_id: None,
                    take: Some(camera.clone()),
                    ..mic
                });
            }
        }
        Ok(())
    }

    fn copy_track(
        &mut self,
        names: &mut ProjectV1,
        dir: &Path,
        t: &Track,
    ) -> Result<(String, String)> {
        let src = t.path_in(&self.from)?;
        let ext = ext_of(&src);
        let base = match t.kind {
            TrackKind::Screen => "screen",
            TrackKind::Camera => "camera",
            TrackKind::Mic if t.id.starts_with("voice") => "voice",
            TrackKind::Mic => "mic",
            TrackKind::SystemAudio => "system",
            TrackKind::DeviceAudio => "device",
            TrackKind::Music => "music",
        };
        let id = fresh_id(names, dir, base, &ext, 2, &src);
        let file = format!("tracks/{id}.{ext}");
        self.files.add(&src, &dir.join(&file))?;
        names.recording.tracks.push(Track {
            id: id.clone(),
            ..t.clone()
        });
        Ok((id, file))
    }

    /// Puts it at `at_tl_ns` into the project an editor has open with `doc`, and saves it.
    pub fn join(
        self,
        p: &ProjectV1,
        doc: &Doc,
        rec_len_ns: i64,
        dir: &Path,
        at_tl_ns: i64,
    ) -> Result<Joined> {
        let mut p = p.clone();
        if self.only == Some(Only::Camera) {
            let op = self.camera_op(doc, at_tl_ns)?;
            p.recording.tracks.extend(self.tracks);
            return save(p, doc, rec_len_ns, dir, op, self.files);
        }
        let at_rec = rec_len_ns.max(p.duration_ns().unwrap_or(0));
        let sections = self.sections(at_rec);
        let piece = self.piece(at_rec, &sections);
        let mut files = self.files;

        let shift = pointer::next_look(dir);
        pointer::copy_looks(&self.from, dir, shift, &mut files)?;
        for (name, shift) in [(pointer::FILE_NAME, shift), (crate::keys::FILE_NAME, 0)] {
            if let Some(text) =
                pointer::joined_log(dir, &self.from, name, (at_rec, self.len_ns), shift)
            {
                files.replace(&dir.join(name), text.as_bytes())?;
            }
        }
        let theirs = pointer::mode(&self.other.recording.screen);
        let own = pointer::mode(&p.recording.screen);
        if theirs == pointer::Mode::Apart {
            let key = pointer::APART_KEY.to_string();
            p.recording.screen.extra.insert(key, true.into());
        }
        let r = &mut p.recording;
        for s in &mut r.screen.segments {
            s.end_rec_ns = s.end_rec_ns.or(Some(at_rec));
            pointer::keep_mode(s, own);
        }
        r.screen
            .segments
            .extend(sections.into_iter().map(|(_, mut s)| {
                pointer::keep_mode(&mut s, theirs);
                s
            }));
        let new_id = |id: &str| self.ids.get(id).cloned();
        let old_segments = &self.other.recording.screen.segments;
        r.tracks.extend(self.tracks.into_iter().map(|mut t| {
            t.take = t.take.as_deref().and_then(new_id);
            if t.take.is_none() {
                t.first_sample_offset_ns += at_rec;
            }
            t.segment_id = t.segment_id.and_then(|id| {
                let i = old_segments.iter().position(|s| s.id == id)?;
                let from = r.screen.segments.len() - old_segments.len();
                Some(r.screen.segments[from + i].id.clone())
            });
            t
        }));
        p.sound_tracks.extend(self.sound_tracks);
        p.film_tracks.extend(self.film_tracks);
        let r = &mut p.recording;
        let camera_of = |rec| {
            let track = self.other.camera_track_at(&self.doc.camera_layout, rec)?;
            new_id(&track)
        };
        r.joined.push(Part {
            start_rec_ns: at_rec,
            id: self.other.id.clone(),
            title: self.other.title.clone(),
            created_at: self.other.created_at.clone(),
            camera: camera_of(-1),
            extra: Extra::new(),
        });
        r.joined
            .extend(self.other.recording.joined.iter().map(|q| Part {
                start_rec_ns: q.start_rec_ns + at_rec,
                camera: camera_of(q.start_rec_ns),
                ..q.clone()
            }));
        let by = r.start_host_ns.saturating_add(at_rec) - self.other.recording.start_host_ns;
        r.pauses
            .extend(self.other.recording.pauses.iter().map(|q| PauseRecord {
                start_host_ns: q.start_host_ns.saturating_add(by),
                end_host_ns: q.end_host_ns.saturating_add(by),
                ..q.clone()
            }));
        let end = r.start_host_ns.saturating_add(at_rec + self.len_ns);
        r.stop_host_ns = Some(end);
        let op = EditOp::Insert {
            at_tl_ns,
            piece: Box::new(piece),
        };
        let joined = save(p, doc, at_rec + self.len_ns, dir, op, files)?;
        forget_derived(dir);
        Ok(joined)
    }

    /// Its sections in the joined recording, each with the id it had.
    fn sections(&self, at_rec: i64) -> Vec<(String, ScreenSegment)> {
        let segments = &self.other.recording.screen.segments;
        segments
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let start = if i == 0 { 0 } else { s.start_rec_ns };
                let new = ScreenSegment {
                    id: crate::ids::new_id(),
                    track_id: self.ids.get(&s.track_id).unwrap_or(&s.track_id).clone(),
                    start_rec_ns: start + at_rec,
                    end_rec_ns: Some(s.end_rec_ns.unwrap_or(self.len_ns) + at_rec),
                    ..s.clone()
                };
                (s.id.clone(), new)
            })
            .collect()
    }

    fn piece(&self, at_rec: i64, sections: &[(String, ScreenSegment)]) -> Piece {
        let d = &self.doc;
        let is_take = |id: &str| {
            let mut tracks = self.other.recording.tracks.iter();
            tracks.any(|t| t.id == id && t.take.is_some())
        };
        let new_id = crate::ids::new_id;
        let clips = |list: &[Clip]| -> Vec<Clip> {
            let one = |c: &Clip| {
                let source = c.source.as_ref().filter(|_| !c.hidden);
                let by = if source.is_some() { 0 } else { at_rec };
                Clip {
                    src_in_rec_ns: c.src_in_rec_ns + by,
                    src_out_rec_ns: c.src_out_rec_ns + by,
                    source: source.and_then(|s| self.ids.get(s).cloned()),
                    ..c.clone()
                }
            };
            list.iter().map(one).collect()
        };
        let framing = d.output.segment_framing.iter().flatten();
        let bare = self.only == Some(Only::Screen);
        let gaps = d.edl.clips.iter().any(|c| c.hidden);
        let mut piece = Piece {
            clips: clips(&d.edl.clips),
            camera_clips: match &d.camera_edl {
                _ if bare => gaps.then(Vec::new),
                cam => cam.as_ref().map(|e| clips(&e.clips)),
            },
            bare,
            text: d.text.clone(),
            pictures: d
                .pictures
                .iter()
                .filter_map(|x| {
                    let file = self.pictures.get(&x.file)?.clone();
                    let new = |id: &String| self.ids.get(id).cloned();
                    let film = match &x.film {
                        Some(f) => Some(Film {
                            track_id: new(&f.track_id)?,
                            sound_id: f.sound_id.as_ref().and_then(new),
                            ..f.clone()
                        }),
                        None => None,
                    };
                    Some(Picture {
                        file,
                        film,
                        ..x.clone()
                    })
                })
                .collect(),
            framing: framing
                .filter_map(|(id, f)| {
                    let (_, s) = sections.iter().find(|(old, _)| old == id)?;
                    Some((s.id.clone(), f.clone()))
                })
                .collect(),
            ..Piece::default()
        };
        for x in &d.redactions {
            piece.redactions.push(Redaction {
                id: new_id(),
                start_rec_ns: x.start_rec_ns + at_rec,
                end_rec_ns: x.end_rec_ns + at_rec,
                ..x.clone()
            });
        }
        for x in &d.annotations {
            piece.annotations.push(Annotation {
                id: new_id(),
                start_rec_ns: x.start_rec_ns + at_rec,
                end_rec_ns: x.end_rec_ns + at_rec,
                ..x.clone()
            });
        }
        for x in &d.zooms {
            piece.zooms.push(Zoom {
                id: new_id(),
                start_rec_ns: x.start_rec_ns + at_rec,
                end_rec_ns: x.end_rec_ns + at_rec,
                ..x.clone()
            });
        }
        for x in &d.markers {
            piece.markers.push(Marker {
                id: new_id(),
                t_rec_ns: x.t_rec_ns + at_rec,
                ..x.clone()
            });
        }
        if bare {
            return piece;
        }
        for x in &d.sounds {
            if let Some(track_id) = self.ids.get(&x.track_id) {
                piece.sounds.push(Sound {
                    track_id: track_id.clone(),
                    ..x.clone()
                });
            }
        }
        for o in &d.camera_layout.overlays {
            let Some(track_id) = self.ids.get(&o.track_id) else {
                continue;
            };
            let by = if is_take(&o.track_id) { 0 } else { at_rec };
            let mut o = o.clone();
            o.id = new_id();
            o.track_id = track_id.clone();
            for k in &mut o.keyframes {
                k.t_rec_ns += by;
            }
            piece.overlays.push(o);
        }
        for (id, mix) in &d.audio_mix {
            if let Some(id) = self.ids.get(id) {
                piece.audio_mix.insert(id.clone(), mix.clone());
            }
        }
        piece
    }

    /// The edits that lay its camera over a timeline from `at_tl_ns` on, as far as that goes.
    fn camera_op(&self, doc: &Doc, at_tl_ns: i64) -> Result<EditOp> {
        let last = doc.duration() - MIN_CLIP_NS;
        let mut ops = Vec::new();
        for s in &self.camera {
            let (at, Some(id)) = (at_tl_ns.max(0) + s.at, self.ids.get(&s.track)) else {
                continue;
            };
            if at > last || s.clip.tl_len() < MIN_CLIP_NS {
                continue;
            }
            ops.push(EditOp::AddCameraTake {
                track_id: id.clone(),
                at_tl_ns: at,
                src_in_rec_ns: s.clip.src_in_rec_ns,
                src_out_rec_ns: s.clip.src_out_rec_ns,
                key: None,
                speed: Some(s.clip.speed).filter(|v| !v.is_one()),
                muted: s.clip.muted,
                fx: s.clip.fx.clone(),
            });
        }
        if ops.is_empty() {
            return Err(Error::Invalid(
                "the camera must start before the end of the timeline".into(),
            ));
        }
        for (old, new) in &self.ids {
            let mix = old
                .split_once('/')
                .and_then(|(_, mic)| self.doc.audio_mix.get(mic));
            if let Some(m) = mix {
                ops.push(EditOp::SetTrackMix {
                    track_id: new.clone(),
                    gain_db: m.gain_db,
                    muted: m.muted,
                });
                let known = |e: &VoiceEffect| !matches!(e, VoiceEffect::Other(_));
                if m.effect.as_ref().is_some_and(known) {
                    ops.push(EditOp::SetVoiceEffect {
                        track_id: new.clone(),
                        effect: m.effect.clone(),
                    });
                }
            }
        }
        Ok(EditOp::Several { ops })
    }
}

fn save(
    mut p: ProjectV1,
    doc: &Doc,
    rec_len_ns: i64,
    dir: &Path,
    op: EditOp,
    files: Copied,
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

/// The waveforms and transcripts in `thumbs/` cover the recording as it was before it got longer.
fn forget_derived(dir: &Path) {
    let files = std::fs::read_dir(dir.join("thumbs")).into_iter().flatten();
    for f in files.flatten() {
        let name = f.file_name();
        let name = name.to_string_lossy();
        let whole = name.starts_with("peaks-") && !name.starts_with("peaks-take-");
        if whole || name.starts_with("transcript-") {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// The microphones that play with the camera `track`: its take's, or the recording's own.
fn mics_of<'a>(p: &'a ProjectV1, track: &str) -> impl Iterator<Item = &'a Track> {
    let tracks = &p.recording.tracks;
    let take = tracks
        .iter()
        .find(|t| t.id == track)
        .and_then(|t| t.take.clone());
    tracks
        .iter()
        .filter(move |t| t.kind == TrackKind::Mic && t.take == take)
}

/// Where the edited timeline shows a camera, and of a recording of only a camera, where it shows
/// its picture.
fn camera_spans(p: &ProjectV1, doc: &Doc) -> Vec<CameraSpan> {
    let clips = &doc.camera_clips().clips;
    let st = starts(doc.camera_clips());
    let mut out = Vec::new();
    for (c, at) in clips.iter().zip(&st).filter(|(c, _)| !c.hidden) {
        let own = || p.camera_track_at(&doc.camera_layout, c.src_in_rec_ns);
        if let Some(track) = c.source.clone().or_else(own) {
            let recorded = p.recording.tracks.iter().any(|t| t.id == track);
            if recorded {
                let mut clip = c.clone();
                let mut overlays = doc.camera_layout.overlays.iter();
                if let Some(o) = overlays.find(|o| o.track_id == track) {
                    clip.fx.look = o.look.clone();
                    clip.fx.cutout = o.cutout.clone();
                    clip.fx.crop = (o.quarter_turns > 0).then(|| Crop {
                        quarter_turns: o.quarter_turns,
                        ..Crop::default()
                    });
                }
                out.push(CameraSpan {
                    track,
                    at: *at,
                    clip,
                });
            }
            continue;
        }
        for s in &p.recording.screen.segments {
            let part = c.part(s.start_rec_ns, s.end_rec_ns.unwrap_or(i64::MAX));
            if let Some((from, clip)) = part
                && matches!(s.source, SourceDescriptor::Camera { .. })
            {
                out.push(CameraSpan {
                    track: s.track_id.clone(),
                    at: at + from,
                    clip,
                });
            }
        }
    }
    out
}

/// Whether the timeline of `p` has anything of a joined recording on it.
pub(crate) fn shows_joined(p: &ProjectV1) -> bool {
    let Some(first) = p.recording.joined.first() else {
        return false;
    };
    let camera = p.camera_edl.iter().flat_map(|e| &e.clips);
    p.edl
        .clips
        .iter()
        .chain(camera)
        .any(|c| !c.hidden && c.source.is_none() && c.src_out_rec_ns > first.start_rec_ns)
}

#[cfg(test)]
mod tests;
