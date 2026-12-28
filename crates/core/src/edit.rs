//! The editable part of a project, edit operations that return a new value, and an unlimited
//! undo/redo history (ARCHITECTURE §7). Clips hold recording-time ranges; text items and the
//! playhead live on the edited timeline.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use sc_geometry::{Ratio, SizePx};

use crate::captions::CaptionLook;
use crate::cutout::Cutout;
use crate::effects::{Crop, Effects};
use crate::join::{Part, Piece, part_span};
use crate::look::Look;
use crate::motion;
use crate::pictures::Picture;
use crate::project::{
    Annotation, AnnotationKind, AudioMixEntry, CameraKey, CameraLayout, CameraOverlay, Canvas,
    Clip, Cover, Edl, Extra, Fades, Marker, Output, PointerStyle, ProjectV1, Redaction,
    SegmentFraming, SoundFix, Speed, TextItem, TrackKind, Transition, Zoom, is_project_relative,
};
use crate::ramp::Ramp;
use crate::sounds::{self, Sound};
use crate::voice_effect::VoiceEffect;
use crate::{Error, Result};

/// Shortest clip an edit may leave behind.
pub const MIN_CLIP_NS: i64 = 10_000_000;
/// Shortest text item an edit may leave behind.
pub const MIN_TEXT_NS: i64 = 100_000_000;
/// Something added with less than this left goes earlier, where it can be seen or heard.
pub const LEAST_ROOM_NS: i64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub edl: Edl,
    #[serde(default)]
    pub camera_edl: Option<Edl>,
    pub text: Vec<TextItem>,
    #[serde(default)]
    pub redactions: Vec<Redaction>,
    #[serde(default)]
    pub zooms: Vec<Zoom>,
    #[serde(default)]
    pub annotations: Vec<Annotation>,
    #[serde(default)]
    pub sounds: Vec<Sound>,
    #[serde(default)]
    pub sound_fix: SoundFix,
    #[serde(default)]
    pub pointer: PointerStyle,
    #[serde(default)]
    pub pictures: Vec<Picture>,
    #[serde(default)]
    pub fades: Fades,
    #[serde(default)]
    pub markers: Vec<Marker>,
    pub camera_layout: CameraLayout,
    pub audio_mix: BTreeMap<String, AudioMixEntry>,
    pub output: Output,
}

impl Doc {
    pub fn of(p: &ProjectV1) -> Doc {
        Doc {
            edl: p.edl.clone(),
            camera_edl: p.camera_edl.clone(),
            text: p.text.clone(),
            redactions: p.redactions.clone(),
            zooms: p.zooms.clone(),
            annotations: p.annotations.clone(),
            sounds: p.sounds.clone(),
            sound_fix: p.sound_fix.clone(),
            pointer: p.pointer.clone(),
            pictures: p.pictures.clone(),
            fades: p.fades.clone(),
            markers: p.recording.markers.clone(),
            camera_layout: p.camera_layout.clone(),
            audio_mix: p.audio_mix.clone(),
            output: p.output.clone(),
        }
    }

    pub fn apply_to(&self, p: &mut ProjectV1) {
        p.edl = self.edl.clone();
        p.camera_edl = self.camera_edl.clone();
        p.text = self.text.clone();
        p.redactions = self.redactions.clone();
        p.zooms = self.zooms.clone();
        p.annotations = self.annotations.clone();
        p.sounds = self.sounds.clone();
        p.sound_fix = self.sound_fix.clone();
        p.pointer = self.pointer.clone();
        p.pictures = self.pictures.clone();
        p.fades = self.fades.clone();
        p.recording.markers = self.markers.clone();
        p.camera_layout = self.camera_layout.clone();
        p.audio_mix = self.audio_mix.clone();
        p.output = self.output.clone();
        crate::uses::refresh(p);
    }

    pub fn duration(&self) -> i64 {
        duration(&self.edl)
    }

    /// True while the camera follows the screen's clips.
    pub fn linked(&self) -> bool {
        self.camera_edl.is_none()
    }

    /// The clips the camera and the microphone play.
    pub fn camera_clips(&self) -> &Edl {
        self.camera_edl.as_ref().unwrap_or(&self.edl)
    }
}

/// One of the two picture tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Track {
    Screen,
    Camera,
}

impl Speed {
    pub const ONE: Speed = Speed { num: 1, den: 1 };

    pub fn is_one(self) -> bool {
        self.num == self.den
    }

    pub fn factor(self) -> f64 {
        f64::from(self.num) / f64::from(self.den.max(1))
    }
}

impl Clip {
    pub(crate) fn fresh(&self) -> Clip {
        Clip {
            id: crate::ids::new_id(),
            ..self.clone()
        }
    }
}

pub(crate) fn tl_of(src_len: i64, speed: Speed) -> i64 {
    (i128::from(src_len) * i128::from(speed.den) / i128::from(speed.num.max(1))) as i64
}

pub(crate) fn src_of(tl_len: i64, speed: Speed) -> i64 {
    (i128::from(tl_len) * i128::from(speed.num) / i128::from(speed.den.max(1))) as i64
}

/// Timeline start of each clip, plus the total as the last entry.
pub fn starts(edl: &Edl) -> Vec<i64> {
    let mut out = Vec::with_capacity(edl.clips.len() + 1);
    let mut t = 0;
    out.push(0);
    for c in &edl.clips {
        t += c.tl_len();
        out.push(t);
    }
    out
}

/// The whole recording as clips that leave out the paused spans (`(start, end)` in recording
/// time); stretches shorter than [`MIN_CLIP_NS`] are dropped.
pub fn edl_between_pauses(duration_ns: i64, pauses_rec: &[(i64, i64)]) -> Edl {
    let mut spans: Vec<(i64, i64)> = pauses_rec
        .iter()
        .map(|(a, b)| ((*a).clamp(0, duration_ns), (*b).clamp(0, duration_ns)))
        .filter(|(a, b)| b > a)
        .collect();
    spans.sort_unstable();
    let mut clips = Vec::new();
    let mut at = 0;
    for (a, b) in spans.into_iter().chain([(duration_ns, duration_ns)]) {
        if a - at >= MIN_CLIP_NS {
            clips.push(Clip {
                fx: Default::default(),
                id: format!("c{}", clips.len()),
                src_in_rec_ns: at,
                src_out_rec_ns: a,
                speed: Speed::ONE,
                muted: false,
                hidden: false,
                source: None,
                transition: None,
                extra: Extra::new(),
            });
        }
        at = at.max(b);
    }
    Edl {
        clips,
        extra: Extra::new(),
    }
}

/// A recording marker where it shows on the edited timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineMarker {
    pub id: String,
    pub tl_ns: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Where each marker shows on the timeline of `edl` (the screen clips), sorted by time. A marker
/// shows inside every clip that isn't hidden and whose source range holds its time, both ends
/// included (a marker placed while paused sits on the cut the pause left); one in a cut-out range
/// doesn't show, and one in a duplicated clip shows once per copy. The same id at the same time shows once. On a held frame it shows where the
/// frame starts, and not again where the recording goes on.
pub fn markers_on_timeline(edl: &Edl, markers: &[Marker]) -> Vec<TimelineMarker> {
    let st = starts(edl);
    let mut out: Vec<TimelineMarker> = Vec::new();
    for m in markers {
        let mut held_here = false;
        for (c, start) in edl.clips.iter().zip(&st) {
            let after_hold = std::mem::take(&mut held_here);
            if c.hidden || c.source.is_some() {
                continue;
            }
            held_here = c.is_hold() && c.src_in_rec_ns == m.t_rec_ns;
            if (c.is_hold() && !held_here) || (after_hold && c.src_in_rec_ns == m.t_rec_ns) {
                continue;
            }
            if (c.src_in_rec_ns..=c.src_out_rec_ns).contains(&m.t_rec_ns) {
                let tl_ns = start + c.tl_at(m.t_rec_ns);
                if !out.iter().any(|o| o.id == m.id && o.tl_ns == tl_ns) {
                    out.push(TimelineMarker {
                        id: m.id.clone(),
                        tl_ns,
                        label: m.label.clone(),
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.tl_ns.cmp(&b.tl_ns).then_with(|| a.id.cmp(&b.id)));
    out
}

pub fn duration(edl: &Edl) -> i64 {
    edl.clips.iter().map(Clip::tl_len).sum()
}

/// Where timeline time `tl` falls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Located {
    pub index: usize,
    pub rec_ns: i64,
}

/// The clip under `tl` (`0 ≤ tl < duration`), found by binary search over the clip starts.
pub fn locate(edl: &Edl, tl: i64) -> Option<Located> {
    locate_in(edl, &starts(edl), tl)
}

pub fn locate_in(edl: &Edl, starts: &[i64], tl: i64) -> Option<Located> {
    if tl < 0 || edl.clips.is_empty() || tl >= *starts.last()? {
        return None;
    }
    let index = starts.partition_point(|s| *s <= tl).saturating_sub(1);
    let clip = edl.clips.get(index)?;
    Some(Located {
        index,
        rec_ns: clip.rec_at(tl - starts[index]),
    })
}

/// The transition that plays at one moment, over the cut before clip `index`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing<'a> {
    pub index: usize,
    pub kind: &'a str,
    /// How far it is, from 0 to 1.
    pub amount: f64,
    /// Before the cut: the clip that ends still plays.
    pub before_cut: bool,
}

/// The transition playing at `tl`. It is centred on its cut and never reaches past the middle of
/// either clip, so two never play at once.
pub fn crossing<'a>(edl: &'a Edl, starts: &[i64], tl: i64) -> Option<Crossing<'a>> {
    let here = locate_in(edl, starts, tl)?.index;
    [here, here + 1].into_iter().find_map(|index| {
        let half = crossing_half(edl, index)?;
        let from = starts[index] - half;
        (from..from + 2 * half).contains(&tl).then(|| Crossing {
            index,
            kind: edl.clips[index].transition.as_ref().map_or("", |t| &t.kind),
            amount: (tl - from) as f64 / (2 * half) as f64,
            before_cut: tl < starts[index],
        })
    })
}

/// How long the transition into clip `index` plays on each side of the cut.
pub fn crossing_half(edl: &Edl, index: usize) -> Option<i64> {
    let (a, b) = (edl.clips.get(index.checked_sub(1)?)?, edl.clips.get(index)?);
    let t = b.transition.as_ref()?.checked();
    let shown = !a.hidden && !b.hidden && Transition::KINDS.contains(&t.kind.as_str());
    let half = (t.len_ns / 2).min(a.tl_len() / 2).min(b.tl_len() / 2);
    (shown && half > 0).then_some(half)
}

/// Clips, text and pictures lifted out of the timeline by copy or cut. Their times are relative to
/// the start of the copied piece.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Clipboard {
    pub clips: Vec<Clip>,
    pub text: Vec<TextItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Picture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
}

impl Clipboard {
    pub fn len(&self) -> i64 {
        self.clips.iter().map(Clip::tl_len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Start,
    End,
}

/// One user edit, as sent by the editor UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum EditOp {
    /// Splits every track at the time, or only `track` once the camera is unlinked.
    Split {
        at_tl_ns: i64,
        #[serde(default)]
        track: Option<Track>,
    },
    Trim {
        clip_id: String,
        edge: Edge,
        rec_ns: i64,
    },
    DeleteRange {
        a_tl_ns: i64,
        b_tl_ns: i64,
    },
    /// Ripple-deletes every `(start, end)` timeline range at once, as one edit.
    DeleteRanges {
        ranges: Vec<(i64, i64)>,
    },
    DeleteClips {
        ids: Vec<String>,
    },
    Paste {
        at_tl_ns: i64,
        clipboard: Clipboard,
    },
    Duplicate {
        ids: Vec<String>,
    },
    MoveClip {
        id: String,
        to_index: usize,
    },
    SetSpeed {
        ids: Vec<String>,
        speed: Speed,
    },
    SetMuted {
        ids: Vec<String>,
        muted: bool,
    },
    SetReversed {
        ids: Vec<String>,
        reversed: bool,
    },
    /// A speed that changes while the clips play (ADR-127); `None` leaves them at its average.
    SetRamp {
        ids: Vec<String>,
        #[serde(default)]
        ramp: Option<Ramp>,
    },
    SetCrop {
        ids: Vec<String>,
        #[serde(default)]
        crop: Option<Crop>,
    },
    SetLook {
        ids: Vec<String>,
        #[serde(default)]
        look: Option<Look>,
    },
    SetCutout {
        ids: Vec<String>,
        #[serde(default)]
        cutout: Option<Cutout>,
    },
    SetCameraLook {
        overlay_id: String,
        #[serde(default)]
        look: Option<Look>,
    },
    SetCameraCutout {
        overlay_id: String,
        #[serde(default)]
        cutout: Option<Cutout>,
    },
    SetCameraTurn {
        overlay_id: String,
        quarter_turns: u8,
    },
    /// Keeps the picture still at the time for `len_ns` (ADR-105).
    Hold {
        at_tl_ns: i64,
        len_ns: i64,
    },
    SetHoldLength {
        id: String,
        len_ns: i64,
    },
    SetCameraKey {
        overlay_id: String,
        key: CameraKey,
    },
    DeleteCameraKey {
        overlay_id: String,
        t_rec_ns: i64,
    },
    /// One fixed placement, `key` at time 0, for the whole recording.
    SetCameraStatic {
        overlay_id: String,
        key: CameraKey,
    },
    SetTrackMix {
        track_id: String,
        gain_db: f64,
        muted: bool,
    },
    /// Gives every caption the look `id`, or that of the caption `like`.
    SetCaptionLook {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        like: Option<String>,
    },
    /// `None` plays the track as it was recorded.
    SetVoiceEffect {
        track_id: String,
        effect: Option<VoiceEffect>,
    },
    SetPointer {
        style: PointerStyle,
    },
    SetSoundFix {
        even_loudness: bool,
        less_noise: bool,
    },
    SetFades {
        in_ns: i64,
        out_ns: i64,
    },
    /// How these clips take over from the one before each; `None` makes them cuts.
    SetTransition {
        ids: Vec<String>,
        #[serde(default)]
        transition: Option<Transition>,
    },
    UpsertPicture {
        item: Picture,
    },
    DeletePictures {
        ids: Vec<String>,
    },
    SplitPicture {
        id: String,
        at_tl_ns: i64,
    },
    /// Another recording's clips and what goes with them (ADR-124); its files are in the project.
    Insert {
        at_tl_ns: i64,
        piece: Box<Piece>,
    },
    /// All of them, as one step.
    Several {
        ops: Vec<EditOp>,
    },
    SetCanvas {
        canvas: Canvas,
    },
    /// `None` lets the app choose a moment.
    SetCover {
        cover: Option<Cover>,
    },
    UpsertText {
        item: TextItem,
    },
    DeleteText {
        ids: Vec<String>,
    },
    UpsertSound {
        item: Sound,
    },
    DeleteSounds {
        ids: Vec<String>,
    },
    SplitSound {
        id: String,
        at_tl_ns: i64,
    },
    /// Again and again, to the end of the timeline.
    RepeatSound {
        id: String,
    },
    /// Several at once, in place of the ones in `delete` (ADR-135). Unlike a sound that is moved,
    /// they may start after the end of the video.
    PlaceSounds {
        items: Vec<Sound>,
        #[serde(default)]
        delete: Vec<String>,
        /// The sound track whose level theirs get.
        #[serde(default)]
        level_of: Option<String>,
    },
    /// What the sound plays at `src_ns` of its file is heard at the time. What comes before it in
    /// the sound stays before it, faster if it has to.
    SyncSound {
        id: String,
        src_ns: i64,
        at_tl_ns: i64,
    },
    /// Plays the sound faster or slower, so that it ends at the time.
    FitSound {
        id: String,
        end_tl_ns: i64,
    },
    UpsertRedaction {
        item: Redaction,
    },
    /// Several at once; see [`crate::sensitive`].
    AddRedactions {
        items: Vec<Redaction>,
    },
    DeleteRedactions {
        ids: Vec<String>,
    },
    UpsertZoom {
        item: Zoom,
    },
    DeleteZooms {
        ids: Vec<String>,
    },
    UpsertAnnotation {
        item: Annotation,
    },
    DeleteAnnotations {
        ids: Vec<String>,
    },
    UpsertMarker {
        marker: Marker,
    },
    DeleteMarkers {
        ids: Vec<String>,
    },
    /// Swaps the zooms made from clicks for these.
    SetAutoZooms {
        items: Vec<Zoom>,
    },
    /// Linking drops the camera's own clips and the gaps in the screen track; unlinking gives the
    /// camera a copy of the screen's clips to edit on its own.
    SetLinked {
        linked: bool,
    },
    /// Moves an unlinked clip along its track, as far as its neighbours allow.
    SlideClip {
        id: String,
        by_tl_ns: i64,
    },
    /// One recorded section's own framing; `None` goes back to the canvas default.
    SetSegmentFraming {
        segment_id: String,
        framing: Option<SegmentFraming>,
    },
    /// Puts a camera take (ADR-079) on the camera lane at `at_tl_ns`, over whatever camera was
    /// there: its `src_in_rec_ns..src_out_rec_ns` (the take's clock), cut short at the end of the
    /// timeline. Unlinks the camera first. The take gets its own overlay, placed by `key` or, by
    /// default, like the camera it covers.
    AddCameraTake {
        track_id: String,
        at_tl_ns: i64,
        src_in_rec_ns: i64,
        src_out_rec_ns: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<CameraKey>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<Speed>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        muted: bool,
        /// What the clip has; its look, cut-out and turn go to the take's new overlay.
        #[serde(flatten)]
        fx: Effects,
    },
}

fn lengths(tracks: &[crate::project::Track]) -> BTreeMap<String, i64> {
    let one = |t: &crate::project::Track| (t.id.clone(), t.duration_ns.unwrap_or(0));
    tracks.iter().map(one).collect()
}

/// Fixed facts the edits are checked against.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Limits {
    pub rec_len_ns: i64,
    /// Each camera take's length in its own clock, by its camera track id (ADR-079).
    pub takes: BTreeMap<String, i64>,
    /// Each `sound_tracks` file's length.
    pub sounds: BTreeMap<String, i64>,
    /// Each `film_tracks` file's.
    pub films: BTreeMap<String, i64>,
    pub joined: Vec<Part>,
    /// The recording has a microphone of its own, which plays with the camera's clips.
    pub own_mic: bool,
    /// The shape `Aspect::Original` shows for a recording of several pictures.
    pub original: Option<Ratio>,
    /// The size of the picture of a recording that has only one.
    pub only: Option<SizePx>,
}

impl Limits {
    /// The recording's length and the project's camera takes.
    pub fn of(p: &ProjectV1, rec_len_ns: i64) -> Limits {
        let sizes = p.shapes(&Edl {
            clips: Vec::new(),
            extra: Extra::new(),
        });
        Limits {
            rec_len_ns,
            takes: p
                .recording
                .tracks
                .iter()
                .filter(|t| t.take.as_deref() == Some(t.id.as_str()))
                .map(|t| {
                    let len = t
                        .duration_ns
                        .map_or(i64::MAX, |d| t.first_sample_offset_ns.saturating_add(d));
                    (t.id.clone(), len)
                })
                .collect(),
            sounds: lengths(&p.sound_tracks),
            films: lengths(&p.film_tracks),
            joined: p.recording.joined.clone(),
            own_mic: p
                .recording
                .tracks
                .iter()
                .any(|t| t.kind == TrackKind::Mic && t.take.is_none()),
            original: (sizes.len() > 1).then_some(p.output.canvas.ratio),
            only: match sizes.as_slice() {
                [only] => Some(*only),
                _ => None,
            },
        }
    }

    /// The shape of the frame `doc` is shown in.
    pub fn shape(&self, doc: &Doc) -> Option<Ratio> {
        let own_end = self.joined.first().map_or(i64::MAX, |p| p.start_rec_ns);
        let only = self.only.map(|size| {
            Ratio::of(
                crate::effects::common_crop(&doc.edl, own_end).map_or(size, |c| c.size_on(size)),
            )
        });
        let canvas = &doc.output.canvas;
        canvas.aspect.ratio().or(only).or(self.original)
    }

    /// The limits an editor of `doc` works within: the recording's length (at least as long as
    /// any clip of the recording reaches) and the project's camera takes.
    pub fn for_project(p: &ProjectV1, doc: &Doc) -> Limits {
        let rec_len = p.duration_ns().unwrap_or_else(|| doc.duration()).max(
            doc.edl
                .clips
                .iter()
                .chain(doc.camera_clips().clips.iter())
                .filter(|c| !c.hidden && c.source.is_none())
                .map(|c| c.src_out_rec_ns)
                .max()
                .unwrap_or(0),
        );
        Limits::of(p, rec_len)
    }

    /// How far `clip` may reach in the clock of what it plays: over its take, or over the part of
    /// the recording it is from.
    pub fn reach(&self, clip: &Clip) -> (i64, i64) {
        match clip.source.as_deref().and_then(|s| self.takes.get(s)) {
            Some(len) => (0, *len),
            None => {
                let part = |rec| part_span(&self.joined, rec, self.rec_len_ns);
                (part(clip.src_in_rec_ns).0, part(clip.src_out_rec_ns - 1).1)
            }
        }
    }

    pub fn is_take(&self, track_id: &str) -> bool {
        self.takes.contains_key(track_id)
    }
}

/// `p` in another frame shape, by the edit the editor makes for it.
pub fn set_aspect(p: &mut ProjectV1, aspect: sc_geometry::Aspect) -> Result<()> {
    let doc = Doc::of(p);
    let lim = Limits::for_project(p, &crate::takes::timeline_doc(p));
    let mut canvas = doc.output.canvas.clone();
    canvas.aspect = aspect;
    apply(&doc, &EditOp::SetCanvas { canvas }, &lim)?.apply_to(p);
    Ok(())
}

pub fn apply(doc: &Doc, op: &EditOp, lim: &Limits) -> Result<Doc> {
    let mut d = doc.clone();
    match op {
        EditOp::Split { at_tl_ns, track } => {
            if *track != Some(Track::Camera) {
                split_at(&mut d.edl, *at_tl_ns);
            }
            if *track != Some(Track::Screen)
                && let Some(cam) = d.camera_edl.as_mut()
            {
                split_at(cam, *at_tl_ns);
            }
        }
        EditOp::Hold { at_tl_ns, len_ns } => hold::hold(&mut d, *at_tl_ns, *len_ns)?,
        EditOp::SetHoldLength { id, len_ns } => hold::set_len(&mut d, id, *len_ns)?,
        EditOp::Trim { clip_id, .. } if hold::is_hold(&d, clip_id) => {
            return Err(Error::Invalid(
                "a held frame has a length, not an in and out point".into(),
            ));
        }
        EditOp::Trim {
            clip_id,
            edge,
            rec_ns,
        } if !d.linked() => tracks::trim(&mut d, clip_id, *edge, *rec_ns, lim)?,
        EditOp::Trim {
            clip_id,
            edge,
            rec_ns,
        } => trim(&mut d, clip_id, *edge, *rec_ns, lim)?,
        EditOp::DeleteRange { a_tl_ns, b_tl_ns } => {
            delete_range(&mut d, (*a_tl_ns).min(*b_tl_ns), (*a_tl_ns).max(*b_tl_ns));
        }
        EditOp::DeleteRanges { ranges } => delete_ranges(&mut d, ranges)?,
        EditOp::DeleteClips { ids } if !d.linked() => tracks::delete_clips(&mut d, ids)?,
        EditOp::DeleteClips { ids } => delete_clips(&mut d, ids)?,
        EditOp::Paste {
            at_tl_ns,
            clipboard,
        } if !d.linked() => tracks::paste(&mut d, *at_tl_ns, clipboard),
        EditOp::Paste {
            at_tl_ns,
            clipboard,
        } => paste(&mut d, *at_tl_ns, clipboard),
        EditOp::Duplicate { ids } if !d.linked() => tracks::duplicate(&mut d, ids)?,
        EditOp::Duplicate { ids } => {
            let cb = copy_clips(&d, ids)?;
            let at = clip_ranges(&d.edl, ids)?
                .iter()
                .map(|r| r.1)
                .max()
                .unwrap_or(0);
            paste(&mut d, at, &cb);
        }
        EditOp::MoveClip { id, to_index } => {
            let edl = tracks::edl_mut(&mut d, tracks::track_of(doc, id)?);
            let from = index_of(edl, id)?;
            let c = edl.clips.remove(from);
            let to = (*to_index).min(edl.clips.len());
            edl.clips.insert(to, c);
        }
        EditOp::SetSpeed { ids, speed } => {
            let ids = hold::without_holds(&d, ids);
            if speed.num == 0 || speed.den == 0 {
                return Err(Error::Invalid("speed must be positive".into()));
            }
            respeed(&mut d, &ids, |c| {
                c.speed = *speed;
                c.fx.ramp = None;
            })?;
        }
        EditOp::SetRamp { ids, ramp } => {
            let ids = hold::without_holds(&d, ids);
            let ramp = ramp.as_ref().and_then(Ramp::checked);
            respeed(&mut d, &ids, |c| {
                if let Some(r) = &ramp {
                    c.speed = Speed::near(r.mean());
                }
                c.fx.ramp = ramp.clone();
            })?;
        }
        EditOp::SetReversed { ids, reversed } => {
            let ids = hold::without_holds(&d, ids);
            each_clip(&mut d, &ids, |c| c.fx.reversed = *reversed)?;
        }
        EditOp::SetCrop { ids, crop } => {
            let crop = crop.as_ref().and_then(Crop::checked);
            each_picture(&mut d, ids, |c| c.fx.crop = crop.clone())?;
        }
        EditOp::SetLook { ids, look } => {
            let look = look.as_ref().and_then(Look::checked);
            each_picture(&mut d, ids, |c| c.fx.look = look.clone())?;
        }
        EditOp::SetCutout { ids, cutout } => {
            let cutout = cutout.as_ref().map(Cutout::checked);
            each_picture(&mut d, ids, |c| c.fx.cutout = cutout.clone())?;
        }
        EditOp::SetCameraLook { overlay_id, look } => {
            overlay_mut(&mut d, overlay_id)?.look = look.as_ref().and_then(Look::checked);
        }
        EditOp::SetCameraCutout { overlay_id, cutout } => {
            overlay_mut(&mut d, overlay_id)?.cutout = cutout.as_ref().map(Cutout::checked);
        }
        EditOp::SetCameraTurn {
            overlay_id,
            quarter_turns,
        } => overlay_mut(&mut d, overlay_id)?.quarter_turns = quarter_turns % 4,
        EditOp::SetMuted { ids, muted } => {
            let ids = hold::without_holds(&d, ids);
            each_clip(&mut d, &ids, |c| c.muted = *muted)?;
        }
        EditOp::SetCameraKey { overlay_id, key } => {
            let keys = keys_mut(&mut d, overlay_id)?;
            match keys.iter().position(|k| k.t_rec_ns == key.t_rec_ns) {
                Some(i) => keys[i] = key.clone(),
                None => {
                    let at = keys.partition_point(|k| k.t_rec_ns < key.t_rec_ns);
                    keys.insert(at, key.clone());
                }
            }
        }
        EditOp::DeleteCameraKey {
            overlay_id,
            t_rec_ns,
        } => {
            let keys = keys_mut(&mut d, overlay_id)?;
            if keys.len() > 1 {
                keys.retain(|k| k.t_rec_ns != *t_rec_ns);
            }
        }
        EditOp::SetCameraStatic { overlay_id, key } => {
            let keys = keys_mut(&mut d, overlay_id)?;
            keys.clear();
            keys.push(CameraKey {
                t_rec_ns: 0,
                ..key.clone()
            });
        }
        EditOp::SetTrackMix {
            track_id,
            gain_db,
            muted,
        } => {
            let gain_db = gain_db.clamp(-60.0, 12.0);
            d.audio_mix
                .entry(track_id.clone())
                .and_modify(|m| (m.gain_db, m.muted) = (gain_db, *muted))
                .or_insert_with(|| AudioMixEntry {
                    gain_db,
                    muted: *muted,
                    effect: None,
                    extra: Extra::new(),
                });
        }
        EditOp::SetCaptionLook { id, like } => {
            let look = match (id, like) {
                (Some(id), None) => CaptionLook::by_id(id),
                (None, Some(like)) => {
                    let item = d.text.iter().find(|t| &t.id == like);
                    item.map(CaptionLook::of_item)
                }
                _ => None,
            };
            let look = look.ok_or_else(|| Error::Invalid("no such look for captions".into()))?;
            let shape = lim.shape(&d);
            crate::captions::set_look(&mut d, &look, shape);
        }
        EditOp::SetVoiceEffect { track_id, effect } => {
            if let Some(VoiceEffect::Other(name)) = effect {
                return Err(Error::Invalid(format!("no voice effect {name:?}")));
            }
            let mix = d.audio_mix.entry(track_id.clone());
            mix.or_insert_with(|| AudioMixEntry {
                gain_db: 0.0,
                muted: false,
                effect: None,
                extra: Extra::new(),
            })
            .effect = effect.clone();
        }
        EditOp::SetPointer { style } => d.pointer = style.checked(),
        EditOp::SetSoundFix {
            even_loudness,
            less_noise,
        } => {
            d.sound_fix.even_loudness = *even_loudness;
            d.sound_fix.less_noise = *less_noise;
        }
        EditOp::SetFades { in_ns, out_ns } => {
            d.fades.in_ns = (*in_ns).clamp(0, Fades::MAX_NS);
            d.fades.out_ns = (*out_ns).clamp(0, Fades::MAX_NS);
        }
        EditOp::SetTransition { ids, transition } => {
            set_transition(&mut d, ids, transition.as_ref())?;
        }
        EditOp::UpsertPicture { item } => crate::pictures::upsert(&mut d, item, lim)?,
        EditOp::SplitPicture { id, at_tl_ns } => crate::pictures::split(&mut d, id, *at_tl_ns)?,
        EditOp::DeletePictures { ids } => d.pictures.retain(|p| !ids.contains(&p.id)),
        EditOp::Insert { at_tl_ns, piece } => tracks::insert(&mut d, *at_tl_ns, piece, lim),
        EditOp::Several { ops } => {
            for op in ops {
                d = apply(&d, op, lim)?;
            }
            return Ok(d);
        }
        EditOp::SetCanvas { canvas } => {
            d.output.canvas = canvas.checked();
        }
        EditOp::SetCover { cover } => {
            let file = cover.as_ref().and_then(|c| c.file.as_deref());
            if file.is_some_and(|f| !is_project_relative(f)) {
                return Err(Error::Invalid("that picture can't be shown".into()));
            }
            let last = (d.duration() - 1).max(0);
            d.output.cover = cover.clone().map(|c| Cover {
                at_tl_ns: c.at_tl_ns.map(|t| t.clamp(0, last)),
                ..c
            });
        }
        EditOp::UpsertText { item } => {
            if item.end_tl_ns - item.start_tl_ns < MIN_TEXT_NS {
                return Err(Error::Invalid(
                    "a text item must last at least 0.1 s".into(),
                ));
            }
            let item = TextItem {
                motion: motion::checked(&item.motion),
                ..item.clone()
            };
            match d.text.iter().position(|t| t.id == item.id) {
                Some(i) => d.text[i] = item,
                None => d.text.push(item),
            }
        }
        EditOp::DeleteText { ids } => d.text.retain(|t| !ids.contains(&t.id)),
        EditOp::UpsertSound { item } => sounds::upsert(&mut d, item, lim)?,
        EditOp::DeleteSounds { ids } => d.sounds.retain(|s| !ids.contains(&s.id)),
        EditOp::SplitSound { id, at_tl_ns } => sounds::split(&mut d, id, *at_tl_ns)?,
        EditOp::RepeatSound { id } => sounds::repeat(&mut d, id)?,
        EditOp::PlaceSounds {
            items,
            delete,
            level_of,
        } => sounds::place(&mut d, items, delete, level_of.as_deref(), lim)?,
        EditOp::SyncSound {
            id,
            src_ns,
            at_tl_ns,
        } => sounds::sync(&mut d, id, *src_ns, *at_tl_ns)?,
        EditOp::FitSound { id, end_tl_ns } => sounds::fit(&mut d, id, *end_tl_ns)?,
        EditOp::UpsertRedaction { item } => upsert_redaction(&mut d, item, lim)?,
        EditOp::AddRedactions { items } => crate::sensitive::add_all(&mut d, items, lim)?,
        EditOp::DeleteRedactions { ids } => d.redactions.retain(|t| !ids.contains(&t.id)),
        EditOp::UpsertZoom { item } => crate::zoom::upsert(&mut d.zooms, item, lim.rec_len_ns)?,
        EditOp::UpsertAnnotation { item } => upsert_annotation(&mut d, item, lim)?,
        EditOp::DeleteAnnotations { ids } => d.annotations.retain(|a| !ids.contains(&a.id)),
        EditOp::UpsertMarker { marker } => {
            crate::markers::upsert(&mut d, marker, lim.rec_len_ns)?;
        }
        EditOp::DeleteMarkers { ids } => d.markers.retain(|m| !ids.contains(&m.id)),
        EditOp::DeleteZooms { ids } => d.zooms.retain(|z| !ids.contains(&z.id)),
        EditOp::SetAutoZooms { items } => crate::zoom::replace_auto(&mut d.zooms, items),
        EditOp::SetLinked { linked } => tracks::set_linked(&mut d, *linked, lim)?,
        EditOp::SlideClip { id, by_tl_ns } => tracks::slide(&mut d, id, *by_tl_ns)?,
        EditOp::SetSegmentFraming {
            segment_id,
            framing,
        } => {
            let map = d.output.segment_framing.get_or_insert_with(BTreeMap::new);
            match framing {
                Some(f) => {
                    let mut f = f.clone();
                    let clamp = |v: f64| {
                        if v.is_finite() {
                            v.clamp(0.0, 1.0)
                        } else {
                            0.5
                        }
                    };
                    f.focus_norm.x = clamp(f.focus_norm.x);
                    f.focus_norm.y = clamp(f.focus_norm.y);
                    map.insert(segment_id.clone(), f);
                }
                None => {
                    map.remove(segment_id);
                }
            }
            if map.is_empty() {
                d.output.segment_framing = None;
            }
        }
        EditOp::AddCameraTake {
            track_id,
            at_tl_ns,
            src_in_rec_ns,
            src_out_rec_ns,
            key,
            speed,
            muted,
            fx,
        } => tracks::add_take(
            &mut d,
            tracks::NewTakeClip {
                track_id,
                at: *at_tl_ns,
                src_in: *src_in_rec_ns,
                src_out: *src_out_rec_ns,
                key: key.as_ref(),
                speed: speed.unwrap_or(Speed::ONE),
                muted: *muted,
                fx,
            },
            lim,
        )?,
    }
    if d.edl.clips.is_empty() && !doc.edl.clips.is_empty() {
        return Err(Error::Invalid(
            "the timeline needs at least one clip".into(),
        ));
    }
    let (from, to) = (lim.shape(doc), lim.shape(&d));
    crate::captions::refit_captions(&mut d, from, to);
    Ok(d)
}

fn overlay_mut<'a>(d: &'a mut Doc, overlay_id: &str) -> Result<&'a mut CameraOverlay> {
    let mut overlays = d.camera_layout.overlays.iter_mut();
    overlays
        .find(|o| o.id == overlay_id)
        .ok_or_else(|| Error::Invalid(format!("no camera overlay {overlay_id}")))
}

fn keys_mut<'a>(d: &'a mut Doc, overlay_id: &str) -> Result<&'a mut Vec<CameraKey>> {
    Ok(&mut overlay_mut(d, overlay_id)?.keyframes)
}

/// Changes clips on whichever track they are without changing how long they are.
fn each_clip(d: &mut Doc, ids: &[String], change: impl Fn(&mut Clip)) -> Result<()> {
    for id in ids {
        let track = tracks::track_of(d, id)?;
        let edl = tracks::edl_mut(d, track);
        let i = index_of(edl, id)?;
        change(&mut edl.clips[i]);
    }
    Ok(())
}

/// The camera's clips are left as they are: its overlay has the look of the whole camera.
fn each_picture(d: &mut Doc, ids: &[String], change: impl Fn(&mut Clip)) -> Result<()> {
    let mut any = false;
    for c in d.edl.clips.iter_mut().filter(|c| ids.contains(&c.id)) {
        change(c);
        any = true;
    }
    if any {
        Ok(())
    } else {
        Err(Error::Invalid(
            "none of these clips has a picture of its own".into(),
        ))
    }
}

fn index_of(edl: &Edl, id: &str) -> Result<usize> {
    edl.clips
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| Error::Invalid(format!("no clip {id}")))
}

/// Timeline ranges of the given clips, in timeline order.
fn clip_ranges(edl: &Edl, ids: &[String]) -> Result<Vec<(i64, i64)>> {
    let st = starts(edl);
    let mut idx = ids
        .iter()
        .map(|id| index_of(edl, id))
        .collect::<Result<Vec<_>>>()?;
    idx.sort_unstable();
    idx.dedup();
    Ok(idx.into_iter().map(|i| (st[i], st[i + 1])).collect())
}

/// Splits the clip under `tl` and returns the index of the clip that starts at `tl` (the
/// clip count when `tl` is at or past the end). Cuts closer than [`MIN_CLIP_NS`] to an
/// existing edge snap to that edge.
pub fn split_at(edl: &mut Edl, tl: i64) -> usize {
    let st = starts(edl);
    let total = *st.last().unwrap_or(&0);
    if tl <= 0 {
        return 0;
    }
    if tl >= total {
        return edl.clips.len();
    }
    let i = st.partition_point(|s| *s <= tl).saturating_sub(1);
    let (s, e) = (st[i], st[i + 1]);
    if tl - s < MIN_CLIP_NS {
        return i;
    }
    if e - tl < MIN_CLIP_NS {
        return i + 1;
    }
    let (left, right) = edl.clips[i].cut(tl - s);
    edl.clips[i] = left;
    edl.clips.insert(i + 1, right);
    i + 1
}

fn delete_range(d: &mut Doc, a: i64, b: i64) {
    let total = d.duration();
    let (a, b) = (a.clamp(0, total), b.clamp(0, total));
    if b - a <= 0 {
        return;
    }
    let i = split_at(&mut d.edl, a);
    let j = split_at(&mut d.edl, b);
    let removed: i64 = d.edl.clips[i..j].iter().map(Clip::tl_len).sum();
    d.edl.clips.drain(i..j);
    let new_a = starts(&d.edl)[i];
    if let Some(cam) = d.camera_edl.as_mut() {
        tracks::cut(cam, new_a, new_a + removed);
    }
    ripple_remove_all(d, new_a, new_a + removed);
}

/// Blur boxes showing at one moment that the renderer draws.
pub const MAX_REDACTIONS: usize = 8;

pub(crate) fn upsert_redaction(d: &mut Doc, item: &Redaction, lim: &Limits) -> Result<()> {
    let mut item = item.clone();
    item.start_rec_ns = item.start_rec_ns.clamp(0, lim.rec_len_ns);
    item.end_rec_ns = item.end_rec_ns.clamp(0, lim.rec_len_ns);
    if item.end_rec_ns - item.start_rec_ns < MIN_TEXT_NS {
        return Err(Error::Invalid("a blur box must last at least 0.1 s".into()));
    }
    let r = &mut item.rect_norm;
    if ![r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) || r.w <= 0.0 || r.h <= 0.0 {
        return Err(Error::Invalid("a blur box needs a size".into()));
    }
    r.x = r.x.clamp(0.0, 1.0);
    r.y = r.y.clamp(0.0, 1.0);
    r.w = r.w.min(1.0 - r.x);
    r.h = r.h.min(1.0 - r.y);
    if r.w <= 0.0 || r.h <= 0.0 {
        return Err(Error::Invalid("a blur box must be on the picture".into()));
    }
    let others: Vec<&Redaction> = d.redactions.iter().filter(|o| o.id != item.id).collect();
    let busiest = std::iter::once(item.start_rec_ns)
        .chain(others.iter().map(|o| o.start_rec_ns))
        .filter(|t| (item.start_rec_ns..item.end_rec_ns).contains(t))
        .map(|t| {
            others
                .iter()
                .filter(|o| o.start_rec_ns <= t && t < o.end_rec_ns)
                .count()
        })
        .max()
        .unwrap_or(0);
    if busiest >= MAX_REDACTIONS {
        return Err(Error::Invalid(format!(
            "at most {MAX_REDACTIONS} blur boxes can show at once"
        )));
    }
    match d.redactions.iter().position(|t| t.id == item.id) {
        Some(i) => d.redactions[i] = item,
        None => d.redactions.push(item),
    }
    Ok(())
}

const MIN_ANNOTATION: f64 = 0.005;

fn upsert_annotation(d: &mut Doc, item: &Annotation, lim: &Limits) -> Result<()> {
    let mut item = item.clone();
    item.start_rec_ns = item.start_rec_ns.clamp(0, lim.rec_len_ns);
    item.end_rec_ns = item.end_rec_ns.clamp(0, lim.rec_len_ns);
    if item.end_rec_ns - item.start_rec_ns < MIN_TEXT_NS {
        return Err(Error::Invalid("a drawing must last at least 0.1 s".into()));
    }
    let (a, b) = (&mut item.from_norm, &mut item.to_norm);
    if ![a.x, a.y, b.x, b.y, item.width_1080]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err(Error::Invalid("a drawing needs a place".into()));
    }
    for v in [&mut a.x, &mut a.y, &mut b.x, &mut b.y] {
        *v = v.clamp(0.0, 1.0);
    }
    let (w, h) = ((a.x - b.x).abs(), (a.y - b.y).abs());
    let small = match item.kind {
        AnnotationKind::Arrow => w.max(h) < MIN_ANNOTATION,
        _ => w.min(h) < MIN_ANNOTATION,
    };
    if small {
        return Err(Error::Invalid("a drawing needs a size".into()));
    }
    item.width_1080 = item.width_1080.clamp(1.0, 60.0);
    match d.annotations.iter().position(|t| t.id == item.id) {
        Some(i) => d.annotations[i] = item,
        None => d.annotations.push(item),
    }
    Ok(())
}

fn set_transition(d: &mut Doc, ids: &[String], t: Option<&Transition>) -> Result<()> {
    let t = t.map(Transition::checked);
    let mut set = false;
    for id in ids {
        let i = index_of(&d.edl, id)?;
        let after_a_clip = i > 0 && !d.edl.clips[i - 1].hidden && !d.edl.clips[i].hidden;
        if t.is_none() || after_a_clip {
            d.edl.clips[i].transition = t.clone();
            set = true;
        }
    }
    if set {
        Ok(())
    } else {
        Err(Error::Invalid(
            "a transition goes between two clips that follow each other".into(),
        ))
    }
}

fn delete_ranges(d: &mut Doc, ranges: &[(i64, i64)]) -> Result<()> {
    let mut r: Vec<(i64, i64)> = ranges.iter().map(|&(a, b)| (a.min(b), a.max(b))).collect();
    r.sort_unstable();
    let mut merged: Vec<(i64, i64)> = Vec::with_capacity(r.len());
    for (a, b) in r {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    for &(a, b) in merged.iter().rev() {
        delete_range(d, a, b);
    }
    if d.edl.clips.is_empty() {
        return Err(Error::Invalid(
            "that would remove the whole recording".into(),
        ));
    }
    Ok(())
}

fn delete_clips(d: &mut Doc, ids: &[String]) -> Result<()> {
    for (a, b) in clip_ranges(&d.edl, ids)?.into_iter().rev() {
        delete_range(d, a, b);
    }
    Ok(())
}

/// The clips, text and pictures covering `[a, b)`, cut at both ends.
pub fn copy_range(d: &Doc, a: i64, b: i64) -> Clipboard {
    let mut scratch = d.clone();
    let i = split_at(&mut scratch.edl, a);
    let j = split_at(&mut scratch.edl, b);
    let st = starts(&scratch.edl);
    let (a, b) = (st[i], st[j]);
    Clipboard {
        clips: scratch.edl.clips[i..j].iter().map(Clip::fresh).collect(),
        text: within(&d.text, a, b, a),
        pictures: within(&d.pictures, a, b, a),
        track: None,
    }
}

/// The given clips in timeline order, with the text and pictures that lie inside each of them.
/// Clips from an unlinked camera track come without.
pub fn copy_clips(d: &Doc, ids: &[String]) -> Result<Clipboard> {
    if let Some(first) = ids.first()
        && tracks::track_of(d, first)? == Track::Camera
        && let Some(cam) = &d.camera_edl
    {
        let only = Doc {
            edl: cam.clone(),
            camera_edl: None,
            text: Vec::new(),
            pictures: Vec::new(),
            ..d.clone()
        };
        let ids: Vec<String> = ids
            .iter()
            .filter(|id| cam.clips.iter().any(|c| &c.id == *id))
            .cloned()
            .collect();
        return Ok(Clipboard {
            track: Some(Track::Camera),
            ..copy_clips(&only, &ids)?
        });
    }
    let mut cb = Clipboard::default();
    for (a, b) in clip_ranges(&d.edl, ids)? {
        let off = cb.len();
        let piece = copy_range(d, a, b);
        cb.text
            .extend(piece.text.into_iter().map(|t| shifted(t, off)));
        cb.pictures
            .extend(piece.pictures.into_iter().map(|p| shifted(p, off)));
        cb.clips.extend(piece.clips);
    }
    Ok(cb)
}

/// A timeline item with a start and an end.
pub trait Timed: Clone {
    fn span(&self) -> (i64, i64);
    fn set_span(&mut self, start: i64, end: i64);
    fn renew_id(&mut self);
    /// Its first `by` go; its span is set after this.
    fn cut_start(&mut self, by: i64);
    /// What was at a time is now at `to` of it.
    fn moved(&mut self, to: &dyn Fn(i64) -> i64);
}

impl Timed for TextItem {
    fn span(&self) -> (i64, i64) {
        (self.start_tl_ns, self.end_tl_ns)
    }
    fn set_span(&mut self, start: i64, end: i64) {
        (self.start_tl_ns, self.end_tl_ns) = (start, end);
    }
    fn renew_id(&mut self) {
        self.id = crate::ids::new_id();
    }
    fn cut_start(&mut self, by: i64) {
        self.motion = motion::from(&self.motion, by);
    }
    fn moved(&mut self, to: &dyn Fn(i64) -> i64) {
        let (start, end) = self.span();
        motion::moved(&mut self.motion, start, to);
        self.set_span(to(start), to(end));
    }
}

fn shifted<T: Timed>(mut t: T, by: i64) -> T {
    let (s, e) = t.span();
    t.set_span(s + by, e + by);
    t
}

fn within<T: Timed>(items: &[T], a: i64, b: i64, origin: i64) -> Vec<T> {
    items
        .iter()
        .filter(|t| t.span().0 >= a && t.span().1 <= b)
        .map(|t| {
            let mut t = shifted(t.clone(), -origin);
            t.renew_id();
            t
        })
        .collect()
}

fn ripple_remove_all(d: &mut Doc, a: i64, b: i64) {
    ripple_remove(&mut d.text, a, b);
    ripple_remove(&mut d.pictures, a, b);
    sounds::ripple_remove(&mut d.sounds, a, b);
    move_cover(d, |t| if t < b { t.min(a) } else { t - (b - a).max(0) });
}

fn move_cover(d: &mut Doc, to: impl Fn(i64) -> i64) {
    let cover = d.output.cover.as_mut();
    if let Some(t) = cover.and_then(|c| c.at_tl_ns.as_mut()) {
        *t = to(*t);
    }
}

fn ripple_insert_all(d: &mut Doc, at: i64, len: i64) {
    move_cover(d, |t| if t >= at { t + len.max(0) } else { t });
    ripple_insert(&mut d.text, at, len);
    ripple_insert(&mut d.pictures, at, len);
    sounds::ripple_insert(&mut d.sounds, at, len);
}

fn paste(d: &mut Doc, at: i64, cb: &Clipboard) {
    if cb.is_empty() {
        return;
    }
    let at = at.clamp(0, d.duration());
    let i = split_at(&mut d.edl, at);
    let at = starts(&d.edl)[i];
    let len = cb.len();
    d.edl.clips.splice(i..i, copies(&cb.clips));
    ripple_insert_all(d, at, len);
    put_in(d, cb, at);
}

/// Copies of clips for another place. The first starts with a cut: a transition belongs to the
/// two clips it joins.
fn copies(clips: &[Clip]) -> Vec<Clip> {
    let mut v: Vec<Clip> = clips.iter().map(Clip::fresh).collect();
    if let Some(first) = v.first_mut() {
        first.transition = None;
    }
    v
}

fn put_in(d: &mut Doc, cb: &Clipboard, at: i64) {
    d.text.extend(within(&cb.text, i64::MIN, i64::MAX, -at));
    d.pictures
        .extend(within(&cb.pictures, i64::MIN, i64::MAX, -at));
}

fn trim(d: &mut Doc, id: &str, edge: Edge, rec_ns: i64, lim: &Limits) -> Result<()> {
    let i = index_of(&d.edl, id)?;
    let st = starts(&d.edl);
    let c = &d.edl.clips[i];
    let new = c.trimmed(edge, rec_ns, lim.reach(c), i64::MAX);
    let shorter = c.tl_len() - new.tl_len();
    d.edl.clips[i] = new;
    let at = match edge {
        Edge::Start => st[i],
        Edge::End => st[i + 1] - shorter.max(0),
    };
    if shorter > 0 {
        ripple_remove_all(d, at, at + shorter);
    } else {
        ripple_insert_all(d, at, -shorter);
    }
    Ok(())
}

/// Changes the speed of clips and moves what is around them along.
fn respeed(d: &mut Doc, ids: &[String], change: impl Fn(&mut Clip)) -> Result<()> {
    let change = |c: &mut Clip| {
        change(c);
        if c.tl_len() < MIN_CLIP_NS {
            c.src_out_rec_ns = c.src_in_rec_ns + src_of(MIN_CLIP_NS, c.speed);
        }
    };
    if !d.linked() {
        return tracks::respeed(d, ids, change);
    }
    let old = d.edl.clone();
    each_clip(d, ids, change)?;
    retime_all(d, &old);
    Ok(())
}

/// Moves timeline items along when clips keep their order and identity but change length.
fn retime_all(d: &mut Doc, old: &Edl) {
    retime(&mut d.text, old, &d.edl);
    retime(&mut d.pictures, old, &d.edl);
    let map = time_map(old, &d.edl);
    for s in &mut d.sounds {
        s.start_tl_ns = map(s.start_tl_ns);
    }
    move_cover(d, map);
}

fn retime<T: Timed>(items: &mut [T], old: &Edl, new: &Edl) {
    let map = time_map(old, new);
    for t in items.iter_mut() {
        t.moved(&map);
        let (s, e) = t.span();
        t.set_span(s, e.max(s + MIN_TEXT_NS));
    }
}

fn time_map(old: &Edl, new: &Edl) -> impl Fn(i64) -> i64 + use<> {
    let (so, sn) = (starts(old), starts(new));
    let uneven = |(a, b): (&Clip, &Clip)| {
        (a.fx.ramp != b.fx.ramp && a.src_len() == b.src_len()).then(|| (a.clone(), b.clone()))
    };
    let ramps: Vec<_> = old.clips.iter().zip(&new.clips).map(uneven).collect();
    let (to, tn) = (*so.last().unwrap_or(&0), *sn.last().unwrap_or(&0));
    move |t: i64| -> i64 {
        if t >= to {
            return t - to + tn;
        }
        let i = so.partition_point(|s| *s <= t).saturating_sub(1);
        let (a, b) = (so[i], so[i + 1]);
        let (na, nb) = (sn[i], sn[i + 1]);
        if b == a {
            return na;
        }
        if let Some(Some((was, is))) = ramps.get(i) {
            return na + is.after(was.played(t - a));
        }
        na + ((i128::from(t - a) * i128::from(nb - na)) / i128::from(b - a)) as i64
    }
}

/// Removes `[a, b)` from a track of timeline items: later items move back, items inside it go,
/// items across an edge are cut.
pub fn ripple_remove<T: Timed>(items: &mut Vec<T>, a: i64, b: i64) {
    let len = b - a;
    if len <= 0 {
        return;
    }
    let f = |t: i64| {
        if t <= a {
            t
        } else if t < b {
            a
        } else {
            t - len
        }
    };
    items.retain_mut(|t| {
        let (s, e) = t.span();
        if (a..b).contains(&s) {
            t.cut_start(b - s);
            t.set_span(a, f(e));
        } else if s < a && a < e {
            t.moved(&f);
            t.set_span(s, f(e));
        } else {
            t.set_span(f(s), f(e));
        }
        t.span().1 - t.span().0 >= MIN_TEXT_NS
    });
}

/// Opens a gap of `len` at `at`: items that start at or after it move later.
pub fn ripple_insert<T: Timed>(items: &mut [T], at: i64, len: i64) {
    if len <= 0 {
        return;
    }
    for t in items.iter_mut().filter(|t| t.span().0 >= at) {
        let (s, e) = t.span();
        t.set_span(s + len, e + len);
    }
}

/// Undo steps kept; older ones are dropped.
pub const MAX_UNDO: usize = 500;

/// Undo/redo over whole-document snapshots (the newest `MAX_UNDO`). Consecutive commits with the same
/// coalesce key (one slider drag, one handle drag) become one undo step.
#[derive(Debug, Clone)]
pub struct History {
    doc: Doc,
    undo: Vec<Doc>,
    redo: Vec<Doc>,
    coalesce: Option<String>,
    revision: u64,
}

impl History {
    pub fn new(doc: Doc) -> History {
        History {
            doc,
            undo: Vec::new(),
            redo: Vec::new(),
            coalesce: None,
            revision: 0,
        }
    }

    pub fn doc(&self) -> &Doc {
        &self.doc
    }

    /// Bumped on every change, undo and redo included.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn apply(&mut self, op: &EditOp, lim: &Limits, coalesce: Option<&str>) -> Result<bool> {
        let next = apply(&self.doc, op, lim)?;
        Ok(self.commit(next, coalesce))
    }

    /// Makes `next` current. Returns false when nothing changed.
    pub fn commit(&mut self, next: Doc, coalesce: Option<&str>) -> bool {
        if next == self.doc {
            return false;
        }
        let merge = coalesce.is_some() && coalesce == self.coalesce.as_deref();
        let prev = std::mem::replace(&mut self.doc, next);
        if !merge {
            self.undo.push(prev);
            if self.undo.len() > MAX_UNDO {
                self.undo.drain(..self.undo.len() - MAX_UNDO);
            }
        }
        self.redo.clear();
        self.coalesce = coalesce.map(str::to_string);
        self.revision += 1;
        true
    }

    /// Makes `next` current as part of the last undo step. Returns false when nothing changed.
    pub fn amend(&mut self, next: Doc) -> bool {
        if self.undo.is_empty() || next == self.doc {
            return self.commit(next, None);
        }
        self.doc = next;
        self.redo.clear();
        self.coalesce = None;
        self.revision += 1;
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.doc, prev));
        self.coalesce = None;
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.doc, next));
        self.coalesce = None;
        self.revision += 1;
        true
    }

    /// Ends coalescing, so the next commit is its own undo step.
    pub fn seal(&mut self) {
        self.coalesce = None;
    }
}

mod hold;
pub use hold::{HOLD_SRC_NS, MAX_HOLD_NS, MIN_HOLD_NS};
mod tracks;

#[cfg(test)]
mod tests;
