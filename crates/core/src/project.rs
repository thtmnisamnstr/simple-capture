//! project.json v1 (ARCHITECTURE §6), field for field. Every struct keeps unknown fields in
//! `extra`, so a rewrite never drops data written by a newer version.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use sc_geometry::{Aspect, PointF, Ratio, RectPt, RectPx, SizePx};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::voice_effect::VoiceEffect;
use crate::{ClockKind, Error, Result};

pub type Extra = Map<String, Value>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectV1 {
    pub schema_version: u32,
    pub id: String,
    pub created_at: String,
    pub app_version: String,
    pub state: ProjectState,
    pub title: String,
    pub recording: Recording,
    pub camera_layout: CameraLayout,
    pub edl: Edl,
    /// The camera's own clips once it is unlinked from the screen; `None` while it follows `edl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_edl: Option<Edl>,
    pub audio_mix: BTreeMap<String, AudioMixEntry>,
    pub text: Vec<TextItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redactions: Vec<Redaction>,
    /// In recording order, never overlapping (ADR-099).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zooms: Vec<Zoom>,
    /// Arrows, boxes and highlights; later ones are drawn on top (ADR-100).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    /// Files recorded or added for `sounds`, each on its own clock (ADR-106). Not in
    /// `recording.tracks`, where 0.1.x would play them from the start of the recording.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sound_tracks: Vec<Track>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<crate::sounds::Sound>,
    /// The videos that `pictures` play, each on its own clock (ADR-129).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub film_tracks: Vec<Track>,
    #[serde(default, skip_serializing_if = "SoundFix::is_off")]
    pub sound_fix: SoundFix,
    /// How a pointer recorded apart from the picture is drawn (ADR-116).
    #[serde(default, skip_serializing_if = "PointerStyle::is_default")]
    pub pointer: PointerStyle,
    /// Logos and photos over the video, under the text (ADR-121).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<crate::pictures::Picture>,
    #[serde(default, skip_serializing_if = "Fades::is_off")]
    pub fades: Fades,
    pub output: Output,
    pub export_presets: ExportPresets,
    pub fonts: Vec<FontRef>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    Recording,
    Finalized,
    Recovered,
    Damaged,
}

/// A box over the screen picture that hides what is under it. Its span is in recording time,
/// like camera keyframes, so it stays on the content it hides through every cut, move, paste,
/// duplicate and speed change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Redaction {
    pub id: String,
    pub start_rec_ns: i64,
    pub end_rec_ns: i64,
    /// Left, top, width and height as fractions of the screen picture, so the box stays on the
    /// same content when the frame shape or background changes.
    pub rect_norm: RectNorm,
    pub style: RedactStyle,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RectNorm {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedactStyle {
    Pixelate,
    Black,
}

/// A mark over the screen picture, in recording time and fractions of the picture like a
/// [`Redaction`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub start_rec_ns: i64,
    pub end_rec_ns: i64,
    pub kind: AnnotationKind,
    /// An arrow's tail, or a corner.
    pub from_norm: PointF,
    /// An arrow's tip, or the opposite corner.
    pub to_norm: PointF,
    pub color: Rgba,
    /// Line width in 1080ths of the output's short side, before any zoom.
    pub width_1080: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Arrow,
    Box,
    Highlight,
    /// A later version's kind: kept, not drawn.
    #[serde(untagged)]
    Other(String),
}

/// A stretch of recording time in which the screen picture is shown larger around one place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zoom {
    pub id: String,
    pub start_rec_ns: i64,
    pub end_rec_ns: i64,
    pub scale: f64,
    /// Fractions of the screen picture, like a blur box.
    pub focus_norm: PointF,
    /// Made from the recording's clicks and not changed since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub clock: ClockKind,
    pub start_host_ns: i64,
    pub stop_host_ns: Option<i64>,
    pub pauses: Vec<PauseRecord>,
    pub screen: ScreenSettings,
    pub tracks: Vec<Track>,
    pub system_audio: SystemAudioMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_host: Option<String>,
    /// Moments flagged while recording (the Mark hotkey or a paired phone), in recording order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Phones recording sound or picture for this recording (ADR-086), written at its start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_captures: Vec<crate::remote_capture::RemoteCapture>,
    /// Recordings joined onto this one, in recording order (ADR-124).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joined: Vec<crate::join::Part>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A moment flagged while recording. A marker placed while paused sits at the pause's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: String,
    pub t_rec_ns: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The paired device that placed it; `None` for the Mac itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_device_id: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PauseRecord {
    pub start_host_ns: i64,
    pub end_host_ns: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Capture resolution: native pixels or 1× points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Resolution {
    #[serde(rename = "native")]
    Native,
    #[serde(rename = "1x")]
    OneX,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAudioMode {
    Off,
    All,
    App,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenSettings {
    pub fps_requested: u32,
    pub resolution: Resolution,
    pub cursor: bool,
    pub click_highlight: bool,
    pub segments: Vec<ScreenSegment>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenSegment {
    pub id: String,
    pub track_id: String,
    pub start_rec_ns: i64,
    pub end_rec_ns: Option<i64>,
    pub start_reason: StartReason,
    pub end_reason: Option<EndReason>,
    pub via: Via,
    pub source: SourceDescriptor,
    pub frame_px: SizePx,
    pub content_px: RectPx,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartReason {
    RecordStart,
    UserSwitch,
    SourceLost,
    SourceResized,
    Recovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    UserSwitch,
    SourceLost,
    SourceResized,
    RecordStop,
    Recovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    OwnChooser,
    SystemPicker,
    Portal,
}

/// What a segment captured. `Region.region_pt` and `Application.crop_pt` are display-local
/// points, top-left origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceDescriptor {
    Display {
        display_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        scale: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_pt: Option<RectPt>,
    },
    Window {
        window_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_bundle_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_title: Option<String>,
        scale: f64,
    },
    Application {
        display_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_bundle_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_pid: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_name: Option<String>,
        scale: f64,
        /// The snapped union of the app's windows at segment start (ADR-039); `None` when the
        /// whole display was captured.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crop_pt: Option<RectPt>,
    },
    Region {
        display_id: String,
        scale: f64,
        region_pt: RectPt,
        method: RegionMethod,
    },
    /// A camera recorded as the main picture (camera-only recordings and spans).
    Camera {
        device_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_name: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionMethod {
    SourceRect,
    Crop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub aspect: Aspect,
    pub ratio: Ratio,
    pub fit: Fit,
    pub background: Background,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<FrameStyle>,
    /// In a frame taller than wide, the screen above the camera: the screen's share of the height
    /// (ADR-110).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_above: Option<f64>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Canvas {
    pub const SCREEN_ABOVE: std::ops::RangeInclusive<f64> = 0.25..=0.75;

    pub fn checked(&self) -> Canvas {
        let (lo, hi) = Self::SCREEN_ABOVE.into_inner();
        Canvas {
            frame: self.frame.as_ref().and_then(FrameStyle::checked),
            screen_above: self
                .screen_above
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(lo, hi)),
            ..self.clone()
        }
    }
}

/// The screen picture set into the background, in 1080ths of the output's short side (ADR-099).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameStyle {
    pub padding_1080: f64,
    pub radius_1080: f64,
    /// 0 (none) to 1.
    pub shadow: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

impl FrameStyle {
    pub const MAX_PADDING: f64 = 270.0;
    pub const MAX_RADIUS: f64 = 120.0;

    /// Values a renderer can use; `None` when nothing would show.
    pub fn checked(&self) -> Option<FrameStyle> {
        let within = |v: f64, max: f64| {
            if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                0.0
            }
        };
        let f = FrameStyle {
            padding_1080: within(self.padding_1080, Self::MAX_PADDING),
            radius_1080: within(self.radius_1080, Self::MAX_RADIUS),
            shadow: within(self.shadow, 1.0),
            extra: self.extra.clone(),
        };
        (f.padding_1080 > 0.0 || f.radius_1080 > 0.0 || f.shadow > 0.0).then_some(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Contain,
    Cover,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Background {
    Solid {
        color: Rgba,
    },
    Linear {
        stops: Vec<GradientStop>,
        angle_deg: f64,
    },
    Radial {
        stops: Vec<GradientStop>,
        center_norm: PointF,
        radius_norm: f64,
    },
    Image {
        asset: String,
        sha256: String,
        fit: Fit,
        focus_norm: PointF,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub at: f64,
    pub color: Rgba,
    #[serde(flatten)]
    pub extra: Extra,
}

/// sRGB, straight alpha, 0..1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Rgba(pub [f64; 4]);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment_id: Option<String>,
    pub file: String,
    /// `"mov_fragmented"` on macOS; `"sctrk"` for synthetic tracks.
    pub container: String,
    /// `"hevc" | "h264" | "aac"` (synthetic: `"sctrk"`).
    pub codec: String,
    pub first_sample_offset_ns: i64,
    pub duration_ns: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceInfo>,
    pub health: TrackHealth,
    pub fragment_interval_s: f64,
    /// Set on the tracks of a camera take recorded after the recording (ADR-079): the take's
    /// camera track id, on that camera track and on the microphone recorded with it. Their
    /// times are the take's own clock, not the recording's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Screen,
    Camera,
    Mic,
    SystemAudio,
    /// The sound of a plugged-in device whose screen is recorded (an iPhone over USB).
    DeviceAudio,
    /// Only in `sound_tracks` (ADR-122).
    Music,
}

impl Track {
    /// The track's file inside `dir`; an error when `file` is not [`is_project_relative`].
    pub fn path_in(&self, dir: &Path) -> Result<PathBuf> {
        file_in(dir, &self.file)
    }
}

/// True when `rel` is a non-empty relative path of plain names: no root, drive, `.` or `..`.
/// Files named in project.json and the journal must pass, so a copied or damaged project
/// can't make the app read outside its own folder.
pub fn is_project_relative(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.contains('\0')
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// The `container` and `codec` a track file recorded with extension `ext` has.
pub fn container_codec(ext: &str, video: bool) -> (String, String) {
    if ext == "sctrk" {
        ("sctrk".into(), "sctrk".into())
    } else if ext == "mp4" {
        (
            "mp4_fragmented".into(),
            if video { "h264" } else { "aac" }.into(),
        )
    } else if ext == "mkv" {
        (
            "matroska".into(),
            if video { "hevc_or_h264" } else { "aac" }.into(),
        )
    } else if video {
        ("mov_fragmented".into(), "hevc".into())
    } else {
        ("mov_fragmented".into(), "aac".into())
    }
}

/// `rel` inside the project folder `dir`; an error when it is not [`is_project_relative`].
pub fn file_in(dir: &Path, rel: &str) -> Result<PathBuf> {
    if is_project_relative(rel) {
        Ok(dir.join(rel))
    } else {
        Err(Error::Invalid(format!(
            "{rel:?} is not a file inside the project folder"
        )))
    }
}

impl TrackKind {
    pub fn is_audio(self) -> bool {
        matches!(
            self,
            TrackKind::Mic | TrackKind::SystemAudio | TrackKind::DeviceAudio | TrackKind::Music
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    pub size_px: SizePx,
    pub nominal_fps: u32,
    pub vfr: bool,
    pub keyframe_interval_s: f64,
    pub color: ColorInfo,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorInfo {
    pub primaries: String,
    pub transfer: String,
    pub matrix: String,
    pub range: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub unique_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackHealth {
    pub frames: u64,
    pub dropped: u64,
    pub writer_not_ready: u64,
    pub gaps: Vec<GapRecord>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GapRecord {
    pub at_rec_ns: i64,
    pub dur_ns: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraLayout {
    pub overlays: Vec<CameraOverlay>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraOverlay {
    pub id: String,
    pub track_id: String,
    pub keyframes: Vec<CameraKey>,
    /// Clockwise, for a camera that was on its side.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub quarter_turns: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<crate::look::Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout: Option<crate::cutout::Cutout>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraKey {
    pub t_rec_ns: i64,
    pub visible: bool,
    pub shape: CameraShape,
    pub corner_radius: f64,
    pub center_norm: PointF,
    pub size_norm: f64,
    pub zoom: f64,
    pub pan_norm: PointF,
    pub mirror: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<CameraBorder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<CameraShadow>,
    pub easing: Easing,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraShape {
    Circle,
    Square,
    #[serde(rename = "rect_4_3")]
    Rect4x3,
    #[serde(rename = "rect_16_9")]
    Rect16x9,
    #[serde(rename = "rect_3_4")]
    Rect3x4,
    #[serde(rename = "rect_9_16")]
    Rect9x16,
    Rounded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraBorder {
    pub width_px_1080: f64,
    pub color: Rgba,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraShadow {
    pub strength: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Step,
    Linear,
    EaseInOut,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edl {
    pub clips: Vec<Clip>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: String,
    pub src_in_rec_ns: i64,
    pub src_out_rec_ns: i64,
    pub speed: Speed,
    pub muted: bool,
    /// A gap on its track: it keeps its length but shows and plays nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// On the camera lane, the camera take this clip plays (its camera track id), with
    /// `src_*_rec_ns` in that take's clock; `None` plays the recording's own camera (ADR-079).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// How it takes over from the clip before it; `None` is a cut (ADR-123).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    #[serde(flatten)]
    pub fx: crate::effects::Effects,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The change from one clip to the next, played around the cut between them. It takes no time of
/// its own: before the cut the coming clip waits on its first frame, after it the one before stays
/// on its last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    /// One of [`Transition::KINDS`]; a later version's is kept and shown as a cut.
    pub kind: String,
    pub len_ns: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Transition {
    pub const DISSOLVE: &str = "dissolve";
    pub const BLACK: &str = "black";
    pub const WHITE: &str = "white";
    pub const SLIDE: &str = "slide";
    pub const SLIDE_UP: &str = "slide_up";
    pub const WIPE: &str = "wipe";
    pub const KINDS: [&str; 6] = [
        Self::DISSOLVE,
        Self::BLACK,
        Self::WHITE,
        Self::SLIDE,
        Self::SLIDE_UP,
        Self::WIPE,
    ];
    pub const LEN: std::ops::RangeInclusive<i64> = 100_000_000..=2_000_000_000;

    pub fn checked(&self) -> Transition {
        let (lo, hi) = Self::LEN.into_inner();
        Transition {
            len_ns: self.len_ns.clamp(lo, hi),
            ..self.clone()
        }
    }
}

/// The whole video fading in from black and out to it, picture and sound (ADR-123).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Fades {
    #[serde(default)]
    pub in_ns: i64,
    #[serde(default)]
    pub out_ns: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Fades {
    pub const MAX_NS: i64 = 5_000_000_000;

    pub fn is_off(&self) -> bool {
        *self == Fades::default()
    }

    /// How much of the video is there at `tl` on a timeline `total` long: 0 to 1. Neither fade is
    /// longer than half of it.
    pub fn at(&self, tl: i64, total: i64) -> f64 {
        let part = |from_edge: i64, len: i64| {
            let len = len.min(Self::MAX_NS).min(total / 2);
            if len <= 0 {
                1.0
            } else {
                (from_edge as f64 / len as f64).clamp(0.0, 1.0)
            }
        };
        part(tl, self.in_ns).min(part(total - tl, self.out_ns))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Speed {
    pub num: u32,
    pub den: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMixEntry {
    pub gain_db: f64,
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<VoiceEffect>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PointerStyle {
    pub shown: bool,
    /// Times its own size.
    pub size: f64,
    /// Evens out how it moves.
    pub smooth: bool,
    /// It fades out while it rests.
    pub hide_still: bool,
    /// [`PointerStyle::RING`], [`PointerStyle::PRESS`]; anything else shows nothing.
    pub click: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for PointerStyle {
    fn default() -> Self {
        PointerStyle {
            shown: true,
            size: 1.0,
            smooth: false,
            hide_still: false,
            click: "none".into(),
            extra: Extra::new(),
        }
    }
}

impl PointerStyle {
    pub const RING: &str = "ring";
    /// The pointer itself shrinks for a moment.
    pub const PRESS: &str = "press";
    pub const MAX_SIZE: f64 = 4.0;

    pub fn is_default(&self) -> bool {
        *self == PointerStyle::default()
    }

    /// With a size that can be drawn.
    pub fn checked(&self) -> PointerStyle {
        let size = if self.size.is_finite() {
            self.size
        } else {
            1.0
        };
        PointerStyle {
            size: size.clamp(0.5, PointerStyle::MAX_SIZE),
            ..self.clone()
        }
    }
}

/// What is done to the voices when they play (ADR-107). The recorded files stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SoundFix {
    #[serde(default)]
    pub even_loudness: bool,
    #[serde(default)]
    pub less_noise: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl SoundFix {
    pub fn is_off(&self) -> bool {
        *self == SoundFix::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub canvas: Canvas,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment_framing: Option<BTreeMap<String, SegmentFraming>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The picture that stands for the video (ADR-133): `file`, or else the video at `at_tl_ns`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cover {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_tl_ns: Option<i64>,
    /// In the project's `assets/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// How one recorded section's picture sits in the frame, instead of the canvas default: fitted
/// inside, or filling it with the crop centred on `focus_norm` (fractions of the picture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentFraming {
    pub fit: Fit,
    pub focus_norm: PointF,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPresets {
    /// Kept for the file format; the app stores its export settings in its own `export.json`.
    pub last_format: String,
    /// Kept for the file format, like `last_format`.
    pub per_format: Map<String, Value>,
    pub named: Vec<NamedPreset>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedPreset {
    pub name: String,
    pub settings: Value,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FontRef {
    pub family: String,
    pub source: FontSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_index: Option<u32>,
    pub sha256: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontSource {
    Bundled,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextItem {
    pub id: String,
    pub start_tl_ns: i64,
    pub end_tl_ns: i64,
    pub layer: i32,
    pub content: String,
    pub style: TextStyle,
    pub transform: TextTransform,
    pub anim: TextAnim,
    /// Moves it while it shows, instead of `transform`'s place (ADR-130).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motion: Vec<crate::motion::MotionKey>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub font_family: String,
    pub size_1080: f64,
    pub weight: u32,
    pub italic: bool,
    pub uppercase: bool,
    pub align: TextAlign,
    pub line_height: f64,
    pub letter_spacing: f64,
    pub opacity: f64,
    pub fill: TextFill,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<TextOutline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<TextShadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<TextGlow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<TextBackground>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoken: Option<SpokenWord>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// How the word being said stands out (ADR-132).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpokenWord {
    pub kind: SpokenKind,
    /// Of the word, or of the box behind it.
    pub color: Rgba,
    /// Of the word on its box; the text's own when missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<Rgba>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpokenKind {
    Color,
    /// It and every word before it.
    Said,
    Box,
    Grow,
    /// Only this word shows.
    Alone,
    /// A later version's: kept, and the text drawn without it.
    #[serde(untagged)]
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// `{ "solid": Rgba }` or `{ "linear": { stops, angle_deg } }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextFill {
    Solid(Rgba),
    Linear(TextLinearFill),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextLinearFill {
    pub stops: [Rgba; 2],
    pub angle_deg: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextOutline {
    pub width_1080: f64,
    pub color: Rgba,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextShadow {
    pub blur_1080: f64,
    pub offset_1080: PointF,
    pub color: Rgba,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextGlow {
    pub radius_1080: f64,
    pub color: Rgba,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBackground {
    pub kind: TextBackgroundKind,
    pub color: Rgba,
    pub radius_1080: f64,
    pub padding_1080: PointF,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextBackgroundKind {
    PerLine,
    Merged,
    /// Saved by early builds; drawn as `Merged`.
    Inverted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextTransform {
    pub center_norm: PointF,
    pub scale: f64,
    pub rotation_deg: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextAnim {
    #[serde(rename = "in", default, skip_serializing_if = "Option::is_none")]
    pub in_: Option<Anim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<Anim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emphasis: Option<Emphasis>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anim {
    pub kind: String,
    pub duration_s: f64,
    pub easing: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Emphasis {
    pub kind: EmphasisKind,
    pub period_s: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmphasisKind {
    Pulse,
    Wiggle,
    Float,
}

impl ProjectV1 {
    pub const SCHEMA_VERSION: u32 = 1;
    pub const FILE_NAME: &'static str = "project.json";

    /// A fresh project in state `recording`: 30 fps, native resolution, cursor on, no system
    /// audio, `Original` aspect (resolved at record start) with a dark solid background.
    pub fn new_recording(
        id: String,
        title: String,
        created_at: String,
        app_version: String,
        clock: ClockKind,
    ) -> ProjectV1 {
        ProjectV1 {
            schema_version: Self::SCHEMA_VERSION,
            id,
            created_at,
            app_version,
            state: ProjectState::Recording,
            title,
            recording: Recording {
                clock,
                start_host_ns: 0,
                stop_host_ns: None,
                pauses: Vec::new(),
                screen: ScreenSettings {
                    fps_requested: 30,
                    resolution: Resolution::Native,
                    cursor: true,
                    click_highlight: false,
                    segments: Vec::new(),
                    extra: Extra::new(),
                },
                tracks: Vec::new(),
                system_audio: SystemAudioMode::Off,
                permission_host: None,
                markers: Vec::new(),
                remote_captures: Vec::new(),
                joined: Vec::new(),
                extra: Extra::new(),
            },
            camera_layout: CameraLayout {
                overlays: Vec::new(),
                extra: Extra::new(),
            },
            edl: Edl {
                clips: Vec::new(),
                extra: Extra::new(),
            },
            camera_edl: None,
            audio_mix: BTreeMap::new(),
            text: Vec::new(),
            redactions: Vec::new(),
            zooms: Vec::new(),
            annotations: Vec::new(),
            sound_tracks: Vec::new(),
            film_tracks: Vec::new(),
            sounds: Vec::new(),
            sound_fix: SoundFix::default(),
            pointer: PointerStyle::default(),
            pictures: Vec::new(),
            fades: Fades::default(),
            output: Output {
                canvas: Canvas {
                    aspect: Aspect::Original,
                    ratio: Ratio::new(16, 9),
                    fit: Fit::Contain,
                    background: Background::Solid {
                        color: Rgba([0.07, 0.07, 0.08, 1.0]),
                    },
                    frame: None,
                    screen_above: None,
                    extra: Extra::new(),
                },
                segment_framing: None,
                cover: None,
                extra: Extra::new(),
            },
            export_presets: ExportPresets {
                last_format: "mp4".to_string(),
                per_format: Map::new(),
                named: Vec::new(),
                extra: Extra::new(),
            },
            fonts: Vec::new(),
            extra: Extra::new(),
        }
    }

    /// Reads `<dir>/project.json`. Unknown fields are kept in each struct's `extra`. A track
    /// whose file is not [`is_project_relative`] makes the whole project an error.
    pub fn load(dir: &Path) -> Result<ProjectV1> {
        let path = dir.join(Self::FILE_NAME);
        let bytes = std::fs::read(&path).map_err(|e| Error::io_at(e, "read", &path))?;
        let version = serde_json::from_slice::<Value>(&bytes)
            .map_err(|e| Error::Json(format!("{}: {e}", path.display())))?
            .get("schema_version")
            .and_then(Value::as_u64);
        if version != Some(u64::from(Self::SCHEMA_VERSION)) {
            return Err(Error::Invalid(format!(
                "{}: unsupported schema_version {version:?} (this build reads {})",
                path.display(),
                Self::SCHEMA_VERSION
            )));
        }
        let mut project: ProjectV1 = serde_json::from_slice(&bytes)
            .map_err(|e| Error::Json(format!("{}: {e}", path.display())))?;
        project.extra.remove(crate::edited::KEY);
        if let Some(t) = project
            .recording
            .tracks
            .iter()
            .find(|t| !is_project_relative(&t.file))
        {
            return Err(Error::Invalid(format!(
                "{}: track {} names {:?}, which is not a file inside the project folder",
                path.display(),
                t.id,
                t.file
            )));
        }
        Ok(project)
    }

    /// The recording's tracks and those of what is laid over it.
    pub fn all_tracks(&self) -> impl Iterator<Item = &Track> {
        let own = self.recording.tracks.iter();
        own.chain(&self.sound_tracks).chain(&self.film_tracks)
    }

    /// The files of tracks that are not inside `dir`; without them a project can't be edited. A
    /// picture that is gone is only not drawn.
    pub fn missing_files(&self, dir: &Path) -> Vec<String> {
        self.all_tracks()
            .filter(|t| !file_in(dir, &t.file).is_ok_and(|p| p.exists()))
            .map(|t| t.file.clone())
            .collect()
    }

    /// Writes `<dir>/project.json` atomically (temp, fsync, rename, fsync folder), with when it was
    /// last changed ([`crate::edited`]).
    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut p = self.clone();
        crate::uses::refresh(&mut p);
        match crate::edited::stamp(&p, dir) {
            Some(v) => p.extra.insert(crate::edited::KEY.into(), v),
            None => p.extra.remove(crate::edited::KEY),
        };
        let mut bytes = serde_json::to_vec_pretty(&p)?;
        bytes.push(b'\n');
        crate::fsio::atomic_write(&dir.join(Self::FILE_NAME), &bytes)
    }

    /// Recording length in RecTime: `stop − start` once stopped, otherwise the latest closed
    /// segment end. `None` while nothing is known. Paused spans stay in the tracks (ADR-048);
    /// the EDL leaves them out.
    pub fn duration_ns(&self) -> Option<i64> {
        if let Some(stop) = self.recording.stop_host_ns {
            return Some(stop.saturating_sub(self.recording.start_host_ns).max(0));
        }
        self.recording
            .screen
            .segments
            .iter()
            .filter_map(|s| s.end_rec_ns)
            .max()
    }

    /// The segment whose `[start_rec_ns, end_rec_ns)` contains `t_rec` (an open segment, with no
    /// end yet, runs on forever). `None` before the first segment and inside gaps; the caller
    /// decides whether to hold the previous segment's last frame there.
    pub fn segment_at(&self, t_rec: i64) -> Option<&ScreenSegment> {
        self.recording
            .screen
            .segments
            .iter()
            .filter(|s| s.start_rec_ns <= t_rec && s.end_rec_ns.is_none_or(|e| t_rec < e))
            .max_by_key(|s| s.start_rec_ns)
    }
}

/// The largest background image or picture accepted, in bytes.
pub const MAX_BACKGROUND_BYTES: u64 = 64 * 1024 * 1024;

/// Reads an image file: a regular file of at most [`MAX_BACKGROUND_BYTES`], so a device or pipe
/// chosen by mistake can't exhaust memory or block.
pub fn read_background_file(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| Error::io_at(e, "read image", path))?;
    let meta = file
        .metadata()
        .map_err(|e| Error::io_at(e, "read image", path))?;
    if !meta.is_file() {
        return Err(Error::Invalid(format!(
            "image is not a file: {}",
            path.display()
        )));
    }
    let too_big = || {
        Error::Invalid(format!(
            "image is larger than {} MB: {}",
            MAX_BACKGROUND_BYTES / (1024 * 1024),
            path.display()
        ))
    };
    if meta.len() > MAX_BACKGROUND_BYTES {
        return Err(too_big());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BACKGROUND_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::io_at(e, "read image", path))?;
    if bytes.len() as u64 > MAX_BACKGROUND_BYTES {
        return Err(too_big());
    }
    Ok(bytes)
}

/// Copies a PNG/JPEG (recognised by its magic bytes) into
/// `<project_dir>/assets/background-<sha256[0..12]>.<png|jpg>` and returns the cover-fit, centred
/// image background that points at it. Copying the same image twice reuses the file.
pub fn copy_background_asset(src: &Path, project_dir: &Path) -> Result<Background> {
    let copied = copy_image_asset(src, project_dir, "background")?;
    Ok(Background::Image {
        asset: copied.file,
        sha256: copied.sha256,
        fit: Fit::Cover,
        focus_norm: PointF { x: 0.5, y: 0.5 },
    })
}

/// An image in a project's `assets/`.
pub(crate) struct ImageAsset {
    pub file: String,
    pub sha256: String,
    /// It wasn't there before.
    pub new: bool,
}

/// Copies an image to `assets/<base>-<sha>.<ext>`.
pub(crate) fn copy_image_asset(src: &Path, project_dir: &Path, base: &str) -> Result<ImageAsset> {
    let bytes = read_background_file(src)?;
    let ext = image_ext(&bytes)
        .ok_or_else(|| Error::Invalid(format!("{base} must be PNG or JPEG: {}", src.display())))?;
    let sha = crate::sha::sha256_bytes(&bytes);
    let asset = format!("assets/{base}-{}.{ext}", &sha[..12]);
    let dst = project_dir.join(&asset);
    let new = !dst.exists();
    let reuse = std::fs::metadata(&dst).is_ok_and(|m| m.len() == bytes.len() as u64)
        && crate::sha::sha256_file(&dst).is_ok_and(|h| h == sha);
    if !reuse {
        let assets = project_dir.join("assets");
        std::fs::create_dir_all(&assets).map_err(|e| Error::io_at(e, "create folder", &assets))?;
        crate::fsio::atomic_write(&dst, &bytes)?;
    }
    Ok(ImageAsset {
        file: asset,
        sha256: sha,
        new,
    })
}

fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../tests/data/architecture_example.json");

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            let dir = std::env::temp_dir().join(format!(
                "sc-core-project-{}-{}",
                std::process::id(),
                crate::ids::new_id()
            ));
            std::fs::create_dir_all(&dir).expect("scratch dir");
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn with_track_file(file: &str) -> Scratch {
        let dir = Scratch::new();
        let mut v: Value = serde_json::from_str(EXAMPLE).expect("example parses");
        v["recording"]["tracks"][1]["file"] = Value::String(file.to_string());
        std::fs::write(
            dir.0.join(ProjectV1::FILE_NAME),
            serde_json::to_vec(&v).expect("ser"),
        )
        .expect("write");
        dir
    }

    #[test]
    fn plain_relative_names_are_project_files() {
        for ok in ["tracks/screen-000.mov", "camera.mov", "a/./b.mov"] {
            assert!(is_project_relative(ok), "{ok}");
        }
        let root = Path::new("/projects/x.sc");
        assert_eq!(
            file_in(root, "tracks/mic.mov").expect("inside"),
            root.join("tracks/mic.mov")
        );
    }

    #[test]
    fn absolute_parent_and_dot_paths_are_refused() {
        for bad in [
            "",
            "/etc/passwd",
            "../secret.mov",
            "tracks/../../secret.mov",
            "./tracks/mic.mov",
            "..",
            "tracks/mic\0.mov",
        ] {
            assert!(!is_project_relative(bad), "{bad:?}");
            assert!(matches!(
                file_in(Path::new("/p"), bad),
                Err(Error::Invalid(_))
            ));
        }
        #[cfg(windows)]
        for bad in ["C:\\secret.mov", "D:secret.mov", "\\\\server\\share\\x.mov"] {
            assert!(!is_project_relative(bad), "{bad:?}");
        }
    }

    #[test]
    fn load_refuses_a_track_outside_the_folder() {
        let dir = with_track_file("../../elsewhere/secret.mov");
        let err = ProjectV1::load(&dir.0).expect_err("outside track refused");
        assert!(
            matches!(&err, Error::Invalid(m) if m.contains("screen-1")),
            "{err}"
        );
        let abs = with_track_file("/Users/x/secret.mov");
        assert!(matches!(ProjectV1::load(&abs.0), Err(Error::Invalid(_))));
    }

    #[test]
    fn missing_files_names_each_absent_track() {
        let dir = with_track_file("tracks/screen-001.mov");
        let p = ProjectV1::load(&dir.0).expect("load");
        assert_eq!(p.missing_files(&dir.0).len(), p.recording.tracks.len());
        std::fs::create_dir_all(dir.0.join("tracks")).expect("tracks dir");
        for t in &p.recording.tracks {
            if t.id != "camera" && t.id != "mic" {
                std::fs::write(dir.0.join(&t.file), b"x").expect("track file");
            }
        }
        assert_eq!(
            p.missing_files(&dir.0),
            vec![
                "tracks/camera.mov".to_string(),
                "tracks/mic.mov".to_string()
            ]
        );
        std::fs::write(dir.0.join("tracks/camera.mov"), b"x").expect("camera");
        std::fs::write(dir.0.join("tracks/mic.mov"), b"x").expect("mic");
        assert!(p.missing_files(&dir.0).is_empty());
    }

    #[test]
    fn load_keeps_tracks_inside_the_folder() {
        let dir = with_track_file("tracks/screen-001.mov");
        let p = ProjectV1::load(&dir.0).expect("load");
        let t = &p.recording.tracks[1];
        assert_eq!(
            t.path_in(&dir.0).expect("inside"),
            dir.0.join("tracks/screen-001.mov")
        );
    }

    #[test]
    fn zooms_and_the_frame_are_left_out_when_unused_and_round_trip() {
        let mut p: ProjectV1 = serde_json::from_str(EXAMPLE).expect("example parses");
        let v = serde_json::to_value(&p).expect("ser");
        assert!(v.get("zooms").is_none() && v.get("annotations").is_none());
        assert!(v["output"]["canvas"].get("frame").is_none());
        let zoom = serde_json::json!({"id": "z1", "start_rec_ns": 1, "end_rec_ns": 2,
            "scale": 2.0, "focus_norm": {"x": 0.5, "y": 0.25}, "auto": true, "later": 7});
        let frame = serde_json::json!({"padding_1080": 60.0, "radius_1080": 24.0, "shadow": 0.5,
            "later": "kept"});
        p.zooms = vec![serde_json::from_value(zoom.clone()).expect("zoom")];
        p.output.canvas.frame = Some(serde_json::from_value(frame.clone()).expect("frame"));
        let v = serde_json::to_value(&p).expect("ser");
        assert_eq!(v["zooms"], serde_json::json!([zoom]));
        assert_eq!(v["output"]["canvas"]["frame"], frame);
        assert_eq!(serde_json::from_value::<ProjectV1>(v).expect("de"), p);
        p.annotations = [
            serde_json::json!({"id": "a1", "start_rec_ns": 1, "end_rec_ns": 2, "kind": "arrow",
                "from_norm": {"x": 0.1, "y": 0.2}, "to_norm": {"x": 0.3, "y": 0.4},
                "color": [1.0, 0.0, 0.0, 1.0], "width_1080": 8.0}),
            serde_json::json!({"id": "a2", "start_rec_ns": 1, "end_rec_ns": 2, "kind": "spiral",
                "from_norm": {"x": 0.1, "y": 0.2}, "to_norm": {"x": 0.3, "y": 0.4},
                "color": [1.0, 0.0, 0.0, 1.0], "width_1080": 8.0, "turns": 3}),
        ]
        .map(|v| {
            let a: Annotation = serde_json::from_value(v.clone()).expect("annotation");
            assert_eq!(serde_json::to_value(&a).expect("ser"), v);
            a
        })
        .to_vec();
        assert_eq!(
            p.annotations[1].kind,
            AnnotationKind::Other("spiral".into())
        );
        let none = FrameStyle {
            padding_1080: -5.0,
            radius_1080: f64::NAN,
            shadow: 0.0,
            extra: Extra::new(),
        };
        assert_eq!(none.checked(), None);
    }

    #[test]
    fn markers_are_left_out_when_empty_and_round_trip() {
        let mut p: ProjectV1 = serde_json::from_str(EXAMPLE).expect("example parses");
        assert!(p.recording.markers.is_empty());
        let v = serde_json::to_value(&p).expect("ser");
        assert!(v["recording"].get("markers").is_none(), "no empty list");
        p.recording.markers = vec![
            Marker {
                id: "m1".into(),
                t_rec_ns: 1_500_000_000,
                label: None,
                source_device_id: None,
                extra: Extra::new(),
            },
            Marker {
                id: "m2".into(),
                t_rec_ns: 2_000_000_000,
                label: Some("Intro done".into()),
                source_device_id: Some("phone-1".into()),
                extra: Extra::new(),
            },
        ];
        let v = serde_json::to_value(&p).expect("ser");
        assert_eq!(
            v["recording"]["markers"],
            serde_json::json!([
                {"id": "m1", "t_rec_ns": 1_500_000_000_i64},
                {"id": "m2", "t_rec_ns": 2_000_000_000_i64, "label": "Intro done",
                 "source_device_id": "phone-1"}
            ])
        );
        let back: ProjectV1 = serde_json::from_value(v).expect("de");
        assert_eq!(back.recording.markers, p.recording.markers);
    }
}
