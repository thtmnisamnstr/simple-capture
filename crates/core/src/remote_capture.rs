//! A phone recording sound or picture for a Mac recording (ADR-086): the capture folder the phone
//! sends (`capture.json` is [`CaptureManifest`], the contract the iPhone app mirrors), the
//! project's record of it ([`RemoteCapture`]), and [`merge_capture`], which moves the phone's
//! files into the project as its camera and an extra microphone.
//!
//! The phone stamps its samples in Mac recording time through its live clock mapping `L`
//! (`applied`), so file time is recording time and paused spans stay in the files, as on the Mac.
//! The merge only shifts each track by what the final clock fit says `L` got wrong.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::clocksync::ClockFit;
use crate::project::{
    AudioInfo, AudioMixEntry, CameraKey, CameraOverlay, ColorInfo, DeviceInfo, Extra, ProjectState,
    ProjectV1, Track, TrackHealth, TrackKind, VideoInfo, is_project_relative,
};
use crate::takes::{ext_of, fresh_id, move_file};
use crate::{Error, Result};

pub const CAPTURE_FILE: &str = "capture.json";
pub const CAPTURE_VERSION: u32 = 1;
/// The id of the phone's camera track: the recording's own camera.
pub const CAMERA_TRACK: &str = "camera";
/// `DeviceInfo::unique_id` of a phone's tracks is this followed by its link device id.
pub const DEVICE_PREFIX: &str = "sc-link:";
/// A clock correction that changes by more than this across a track is reported.
pub const RESIDUAL_WARN_NS: i64 = 20_000_000;

/// `capture.json`, written by the phone last, once its files are complete.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureManifest {
    pub v: u32,
    pub session: String,
    /// The link device id of the Mac that armed the capture.
    pub mac_device_id: String,
    /// The Mac recording's `start_host_ns`; recording time 0.
    pub start_mac_ns: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_mac_ns: Option<i64>,
    /// The Mac's pauses as the phone heard them, `[start, end)` in Mac host time.
    #[serde(default)]
    pub pauses_mac: Vec<[i64; 2]>,
    pub device: CaptureDevice,
    pub tracks: Vec<CaptureTrack>,
    /// Each change of the phone's live mapping from its host time to Mac host time.
    #[serde(default)]
    pub applied: Vec<AppliedSync>,
    /// `stopped`, `interrupted:<reason>`, `no_space`, `mac_lost` or `user`.
    pub ended: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureDevice {
    pub name: String,
    pub model: String,
    pub id: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureTrack {
    /// `camera` or `mic`.
    pub kind: TrackKind,
    /// Relative to the capture folder, e.g. `tracks/camera.mov`.
    pub file: String,
    pub codec: String,
    /// Recording time of the first sample, which is also its file time.
    pub first_sample_rec_ns: i64,
    pub duration_ns: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<CaptureVideo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<CaptureAudio>,
    pub health: CaptureHealth,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureVideo {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureAudio {
    pub sample_rate: u32,
    pub channels: u16,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureHealth {
    pub frames: u64,
    pub dropped: u64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// From phone host time `at_phone_ns` on, `L(h) = at_mac_ns + slope·(h − at_phone_ns)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppliedSync {
    pub at_phone_ns: i64,
    pub at_mac_ns: i64,
    pub slope: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

impl CaptureManifest {
    pub fn load(capture_dir: &Path) -> Result<CaptureManifest> {
        let path = capture_dir.join(CAPTURE_FILE);
        let bytes = std::fs::read(&path).map_err(|e| Error::io_at(e, "read", &path))?;
        let m: CaptureManifest = serde_json::from_slice(&bytes)
            .map_err(|e| Error::Json(format!("{}: {e}", path.display())))?;
        if m.v != CAPTURE_VERSION {
            return Err(Error::Invalid(format!(
                "{}: capture version {} (this build reads {CAPTURE_VERSION})",
                path.display(),
                m.v
            )));
        }
        if let Some(a) = m
            .applied
            .iter()
            .find(|a| !(a.slope.is_finite() && a.slope > 0.0))
        {
            return Err(Error::Invalid(format!(
                "{}: clock slope {} is not positive",
                path.display(),
                a.slope
            )));
        }
        Ok(m)
    }

    /// The phone's live mapping, inverted: the phone host time it gave Mac time `mac_ns`.
    /// `None` before the first sync.
    pub fn live_phone_of_mac(&self, mac_ns: i64) -> Option<i64> {
        let seg = self
            .applied
            .iter()
            .rev()
            .find(|a| a.at_mac_ns <= mac_ns)
            .or_else(|| self.applied.first())?;
        Some(seg.at_phone_ns + ((mac_ns - seg.at_mac_ns) as f64 / seg.slope).round() as i64)
    }
}

/// A phone's part in a recording, kept in `recording.remote_captures`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteCapture {
    pub device_id: String,
    pub device_name: String,
    pub model: String,
    pub session: String,
    /// The phone is the recording's microphone; otherwise its sound is a muted backup.
    pub mic: bool,
    /// The phone is the recording's camera.
    pub camera: bool,
    /// `front` or `back`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
    pub state: RemoteCaptureState,
    /// The ids of the tracks merged from the phone.
    #[serde(default)]
    pub tracks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<CaptureSync>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteCaptureState {
    Pending,
    Merged,
    Failed,
    Discarded,
}

/// The clock fit a merge used, and the correction it applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSync {
    pub anchor_mac_ns: i64,
    pub offset_ns: i64,
    pub skew_ppm: f64,
    pub rtt_ns: i64,
    pub residual_ns: i64,
    pub correction_ns: i64,
    pub bursts: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

/// One track a merge added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedTrack {
    pub id: String,
    pub kind: TrackKind,
    /// Added to the phone's own recording times: `F⁻¹(h) − L(h)` at the track's middle.
    pub correction_ns: i64,
    /// How far the correction strays from that at the track's start and end.
    pub residual_ns: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeReport {
    pub tracks: Vec<MergedTrack>,
    pub warnings: Vec<String>,
}

/// What the final fit says the phone's live mapping got wrong, at recording time `rec_ns`.
fn error_at(m: &CaptureManifest, fit: &ClockFit, rec_ns: i64) -> Option<i64> {
    let mac = m.start_mac_ns.saturating_add(rec_ns);
    let h = m.live_phone_of_mac(mac)?;
    Some(fit.mac_of_phone(h) - mac)
}

/// `(correction, residual)` for a track: the error at its middle, and the largest difference
/// from that at its start and end. Without a fit or a live mapping, `(0, 0)`.
fn correction(m: &CaptureManifest, t: &CaptureTrack, fit: Option<&ClockFit>) -> (i64, i64) {
    let Some(f) = fit else { return (0, 0) };
    let a = t.first_sample_rec_ns;
    let b = a.saturating_add(t.duration_ns.max(0));
    let mid = a + (b - a) / 2;
    let Some(c) = error_at(m, f, mid) else {
        return (0, 0);
    };
    let residual = [a, b]
        .iter()
        .filter_map(|x| error_at(m, f, *x))
        .map(|e| (e - c).abs())
        .max()
        .unwrap_or(0);
    (c, residual)
}

fn video_info(v: &CaptureVideo) -> VideoInfo {
    let bt709 = || "bt709".to_string();
    VideoInfo {
        size_px: sc_geometry::SizePx {
            w: v.width,
            h: v.height,
        },
        nominal_fps: v.fps,
        vfr: true,
        keyframe_interval_s: 1.0,
        color: ColorInfo {
            primaries: bt709(),
            transfer: bt709(),
            matrix: bt709(),
            range: "limited".into(),
            extra: Extra::new(),
        },
        extra: Extra::new(),
    }
}

/// Merges the finished capture in `capture_dir` into the project in `project_dir`, which must
/// be finalized or recovered and list the capture's session in `recording.remote_captures`.
///
/// The phone's camera (when it is the recording's camera) becomes track `camera` with overlay
/// `cam0`, the recording's own camera; its microphone becomes a fresh `mic-N`, muted unless the
/// phone is the recording's microphone. Each track's `first_sample_offset_ns` is
/// `reader_origin + correction`: `reader_origin(path, track)` is where the platform's reader
/// starts that file (0 for video), and the correction comes from `fit` (0 without one). The
/// files are moved into `tracks/`; when anything fails they are moved back and project.json is
/// left as it was.
pub fn merge_capture(
    project_dir: &Path,
    capture_dir: &Path,
    fit: Option<&ClockFit>,
    reader_origin: &dyn Fn(&Path, &CaptureTrack) -> Result<i64>,
) -> Result<MergeReport> {
    let mut p = ProjectV1::load(project_dir)?;
    if !matches!(p.state, ProjectState::Finalized | ProjectState::Recovered) {
        return Err(Error::Invalid(format!(
            "a phone's recording can't be added to a project that is {:?}",
            p.state
        )));
    }
    let m = CaptureManifest::load(capture_dir)?;
    if m.start_mac_ns != p.recording.start_host_ns {
        return Err(Error::Invalid(format!(
            "capture {} started at {} but the recording at {}",
            m.session, m.start_mac_ns, p.recording.start_host_ns
        )));
    }
    let Some(at) = p
        .recording
        .remote_captures
        .iter()
        .position(|r| r.session == m.session)
    else {
        return Err(Error::Invalid(format!(
            "the recording does not expect capture {}",
            m.session
        )));
    };
    let entry = p.recording.remote_captures[at].clone();
    if entry.device_id != m.device.id {
        return Err(Error::Invalid(format!(
            "capture {} comes from device {}, not {}",
            m.session, m.device.id, entry.device_id
        )));
    }
    if entry.state == RemoteCaptureState::Merged {
        return Err(Error::Invalid(format!(
            "capture {} is already merged",
            m.session
        )));
    }

    let device = DeviceInfo {
        name: entry.device_name.clone(),
        unique_id: format!("{DEVICE_PREFIX}{}", entry.device_id),
        model_id: Some(entry.model.clone()).filter(|s| !s.is_empty()),
        format: None,
        extra: Extra::new(),
    };
    let mut warnings = Vec::new();
    let mut q = p.clone();
    let mut plan: Vec<(Track, PathBuf, MergedTrack)> = Vec::new();
    for t in &m.tracks {
        if !is_project_relative(&t.file) {
            return Err(Error::Invalid(format!(
                "capture {} names {:?}, which is not inside its folder",
                m.session, t.file
            )));
        }
        let from = capture_dir.join(&t.file);
        let ext = ext_of(&from);
        let id = match t.kind {
            TrackKind::Camera if !entry.camera => {
                warnings.push(format!(
                    "{} was not chosen as the camera; its picture is left out",
                    entry.device_name
                ));
                continue;
            }
            TrackKind::Camera => {
                if q.recording.tracks.iter().any(|x| x.id == CAMERA_TRACK) {
                    return Err(Error::Invalid(
                        "the recording already has a camera track".into(),
                    ));
                }
                CAMERA_TRACK.to_string()
            }
            TrackKind::Mic => fresh_id(&q, project_dir, "mic", &ext, 2),
            k => {
                return Err(Error::Invalid(format!(
                    "a phone's capture can't hold a {k:?} track"
                )));
            }
        };
        let origin = reader_origin(&from, t)?;
        let (correction_ns, residual_ns) = correction(&m, t, fit);
        if residual_ns > RESIDUAL_WARN_NS {
            warnings.push(format!(
                "{id}: the clocks drifted {} ms apart during the recording",
                residual_ns / 1_000_000
            ));
        }
        let track = Track {
            id: id.clone(),
            kind: t.kind,
            segment_id: None,
            file: format!("tracks/{id}.{ext}"),
            container: if ext == "sctrk" {
                "sctrk".into()
            } else {
                "mov_fragmented".into()
            },
            codec: t.codec.clone(),
            first_sample_offset_ns: origin + correction_ns,
            duration_ns: Some(t.duration_ns),
            video: t.video.as_ref().map(video_info),
            audio: t.audio.as_ref().map(|a| AudioInfo {
                sample_rate: a.sample_rate,
                channels: a.channels,
                extra: Extra::new(),
            }),
            device: Some(device.clone()),
            health: TrackHealth {
                frames: t.health.frames,
                dropped: t.health.dropped,
                writer_not_ready: 0,
                gaps: Vec::new(),
                extra: Extra::new(),
            },
            fragment_interval_s: 1.0,
            take: None,
            extra: Extra::new(),
        };
        q.recording.tracks.push(track.clone());
        plan.push((
            track,
            from,
            MergedTrack {
                id,
                kind: t.kind,
                correction_ns,
                residual_ns,
            },
        ));
    }

    let tracks_dir = project_dir.join("tracks");
    std::fs::create_dir_all(&tracks_dir)
        .map_err(|e| Error::io_at(e, "create folder", &tracks_dir))?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let put_back = |moved: &[(PathBuf, PathBuf)]| {
        for (a, b) in moved.iter().rev() {
            let _ = move_file(b, a);
        }
    };
    for (t, from, _) in &plan {
        let to = project_dir.join(&t.file);
        if let Err(e) = move_file(from, &to) {
            put_back(&moved);
            return Err(e);
        }
        moved.push((from.clone(), to));
    }

    for (t, _, _) in &plan {
        p.recording.tracks.push(t.clone());
        if t.kind == TrackKind::Mic {
            p.audio_mix.insert(
                t.id.clone(),
                AudioMixEntry {
                    gain_db: 0.0,
                    muted: !entry.mic,
                    extra: Extra::new(),
                },
            );
        }
    }
    let has_camera = plan.iter().any(|(t, _, _)| t.kind == TrackKind::Camera);
    if has_camera
        && !p
            .camera_layout
            .overlays
            .iter()
            .any(|o| o.track_id == CAMERA_TRACK)
    {
        let id = if p.camera_layout.overlays.iter().any(|o| o.id == "cam0") {
            format!("cam0-{}", crate::ids::new_id())
        } else {
            "cam0".to_string()
        };
        p.camera_layout.overlays.insert(
            0,
            CameraOverlay {
                id,
                track_id: CAMERA_TRACK.into(),
                keyframes: vec![CameraKey::default_placement()],
                extra: Extra::new(),
            },
        );
    }
    let r = &mut p.recording.remote_captures[at];
    r.state = RemoteCaptureState::Merged;
    r.tracks = plan.iter().map(|(t, _, _)| t.id.clone()).collect();
    r.ended = Some(m.ended.clone());
    if let Some(f) = fit {
        r.sync = Some(CaptureSync {
            anchor_mac_ns: f.anchor_mac_ns,
            offset_ns: f.offset_ns,
            skew_ppm: f.skew_ppm(),
            rtt_ns: f.rtt_ns,
            residual_ns: f.residual_ns,
            correction_ns: plan.first().map_or(0, |(_, _, x)| x.correction_ns),
            bursts: f.bursts,
            extra: Extra::new(),
        });
    }
    if let Err(e) = p.save(project_dir) {
        put_back(&moved);
        return Err(e);
    }
    Ok(MergeReport {
        tracks: plan.into_iter().map(|(_, _, x)| x).collect(),
        warnings,
    })
}

#[cfg(test)]
mod tests;
