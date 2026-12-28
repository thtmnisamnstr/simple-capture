//! The export sheet's back end (SPEC Export): settings remembered per format, named presets, the
//! encoders a device has, the sheet's options and an estimate before starting.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sc_core::folder::LocalDateTime;
use sc_core::project::ProjectV1;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::encode::video_encoder;
use crate::plan::{ExportRequest, Plan, estimate as estimate_plan, output_size, plan, reference};
use crate::recipe::MIX_RATE;
use crate::separate::separate;
use crate::settings::{AudioCodec, Encoder, ExportSettings, Format, VideoCodec, less_compatible};

/// `export.json` in the app's data folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportStore {
    pub last_format: Option<Format>,
    pub per_format: BTreeMap<String, ExportSettings>,
    pub presets: Vec<NamedSettings>,
    /// Security-scoped bookmarks (hex) of the export folders the person picked on the Mac, by
    /// path.
    #[cfg(target_os = "macos")]
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_bookmarks: BTreeMap<String, String>,
    /// Keys from another version, kept when the store is saved again.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl ExportStore {
    /// The last format with its remembered settings.
    pub fn last_settings(&self) -> ExportSettings {
        let format = self.last_format.unwrap_or(Format::Mp4);
        self.per_format
            .get(&format_key(format))
            .cloned()
            .unwrap_or_else(|| ExportSettings::for_format(format))
            .normalized()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedSettings {
    pub name: String,
    pub settings: ExportSettings,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

/// A device's own limit on what it exports: `Err` is the sentence
/// shown.
pub type Allowed<'a> = &'a dyn Fn(&ExportSettings) -> Result<(), String>;

/// The codecs the sheet offers, in its order.
const VIDEO: [VideoCodec; 7] = [
    VideoCodec::H264,
    VideoCodec::Hevc,
    VideoCodec::Av1,
    VideoCodec::Vp9,
    VideoCodec::Vp8,
    VideoCodec::Prores,
    VideoCodec::Webp,
];

/// The format's name in `per_format`: its JSON value (`"mp4"`, `"gif"`, …).
pub fn format_key(f: Format) -> String {
    serde_json::to_value(f)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn store_path(data: &Path) -> PathBuf {
    data.join("export.json")
}

/// The saved store; a missing or unreadable file is an empty one.
pub fn load(data: &Path) -> ExportStore {
    std::fs::read(store_path(data))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save(data: &Path, s: &ExportStore) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    sc_core::fsio::atomic_write(&store_path(data), &bytes).map_err(|e| e.to_string())
}

/// Remembers `settings` as the last used and as its format's settings.
pub fn remember(data: &Path, settings: &ExportSettings) -> Result<(), String> {
    let mut store = load(data);
    store.last_format = Some(settings.format);
    store
        .per_format
        .insert(format_key(settings.format), settings.clone());
    save(data, &store)
}

/// Saves `settings` as preset `name`, replacing one of that name: the store after.
pub fn save_preset(
    data: &Path,
    name: String,
    settings: ExportSettings,
) -> Result<ExportStore, String> {
    let mut store = load(data);
    store.presets.retain(|p| p.name != name);
    store.presets.push(NamedSettings {
        name,
        settings,
        extra: serde_json::Map::new(),
    });
    save(data, &store)?;
    Ok(store)
}

/// Deletes preset `name`: the store after.
pub fn delete_preset(data: &Path, name: &str) -> Result<ExportStore, String> {
    let mut store = load(data);
    store.presets.retain(|p| p.name != name);
    save(data, &store)?;
    Ok(store)
}

/// `{"video": {codec: {"best", "fast"}}, "gifski"}`: `encoder_ok` says whether this device has
/// the encoder [`video_encoder`] names for a codec and speed.
pub fn availability(encoder_ok: impl Fn(VideoCodec, Encoder) -> bool, gifski: bool) -> Value {
    let mut video = serde_json::Map::new();
    for v in VIDEO {
        let k = serde_json::to_value(v).unwrap_or(Value::Null);
        video.insert(
            k.as_str().unwrap_or("").into(),
            json!({ "best": encoder_ok(v, Encoder::Best), "fast": encoder_ok(v, Encoder::Fast) }),
        );
    }
    json!({ "video": video, "gifski": gifski })
}

/// `encoder_ok` for a device that can run every encoder `probe_ok` accepts by name.
pub fn named_encoder_ok(probe_ok: impl Fn(&str) -> bool) -> impl Fn(VideoCodec, Encoder) -> bool {
    move |v, e| video_encoder(v, e).is_some_and(&probe_ok)
}

/// What the export sheet opens with for the project in `project_dir`. `formats` lists the formats
/// a device offers when it offers fewer than all.
pub fn options(
    project: &ProjectV1,
    project_dir: &Path,
    data: &Path,
    available: Value,
    formats: Option<&[Format]>,
) -> Value {
    let (refsize, ratio) = reference(project);
    let mut v = json!({
        "store": load(data),
        "places": crate::places::list(),
        "available": available,
        "recording_fps": project.recording.screen.fps_requested,
        "reference": refsize,
        "ratio": [ratio.num, ratio.den],
        "default_dir": project_dir.parent(),
        "newer": sc_core::uses::newer_notice(project),
    });
    if let Some(f) = formats {
        v["formats"] = json!(f);
    }
    v
}

/// The canvas, length, file and size range the sheet shows before an export starts. `allowed`
/// first checks the normalized settings against the device's own limit.
pub fn estimate(
    project: &ProjectV1,
    project_dir: &Path,
    settings: &ExportSettings,
    range: Option<(i64, i64)>,
    out_path: Option<PathBuf>,
    now: LocalDateTime,
    allowed: Option<Allowed<'_>>,
) -> Result<Value, String> {
    if let Some(ok) = allowed {
        ok(&settings.clone().normalized())?;
    }
    let req = ExportRequest {
        project_dir: project_dir.to_path_buf(),
        settings: settings.clone(),
        out_path,
        canvas: None,
        range,
    };
    if req.settings.clone().normalized().separate {
        return estimate_separate(project, &req, now);
    }
    let project = &*settings.framed(project).map_err(|e| e.to_string())?;
    let p = plan(project, &req, now).map_err(|e| e.to_string())?;
    let e = estimate_plan(&p);
    Ok(json!({
        "canvas": p.canvas,
        "fps": p.fps,
        "frames": p.frames,
        "duration_ns": p.duration_ns,
        "file": p.out_path,
        "bytes_low": e.bytes_low,
        "bytes_high": e.bytes_high,
        "seconds": e.seconds,
        "audio": p.audio,
        "less_compatible": less_compatible(settings.format, settings.video, settings.audio),
        "too_large_for_fast": too_large_for_fast(settings, &p),
        "size_preview": output_size(project, settings),
        "notes": crate::places::notes(settings, p.canvas, p.fps, p.duration_ns),
    }))
}

/// The same for a folder of separate files, all of them together, with their names in `files`.
fn estimate_separate(
    project: &ProjectV1,
    req: &ExportRequest,
    now: LocalDateTime,
) -> Result<Value, String> {
    let s = separate(project, req, now).map_err(|e| e.to_string())?;
    let sound_bytes = s.samples * 8 * s.sounds.len() as u64;
    let each: Vec<_> = s.videos.iter().map(estimate_plan).collect();
    let paths = s.videos.iter().map(|v| &v.out_path);
    let paths = paths.chain(s.sounds.iter().map(|w| &w.path));
    let names: Vec<_> = paths.filter_map(|p| p.file_name()?.to_str()).collect();
    let first = s.videos.first();
    let set = &req.settings;
    Ok(json!({
        "canvas": first.map(|v| v.canvas),
        "fps": first.map(|v| v.fps),
        "frames": s.videos.iter().map(|v| v.frames).sum::<u64>(),
        "duration_ns": s.samples as i64 * 1_000_000_000 / i64::from(MIX_RATE),
        "file": s.folder,
        "files": names,
        "bytes_low": each.iter().map(|e| e.bytes_low).sum::<u64>() + sound_bytes,
        "bytes_high": each.iter().map(|e| e.bytes_high).sum::<u64>() + sound_bytes,
        "seconds": each.iter().map(|e| e.seconds).sum::<f64>(),
        "audio": !s.sounds.is_empty(),
        "less_compatible": less_compatible(set.format, set.video, AudioCodec::None),
        "too_large_for_fast": s.videos.iter().any(|v| too_large_for_fast(set, v)),
        "size_preview": output_size(project, set),
    }))
}

fn too_large_for_fast(st: &ExportSettings, p: &Plan) -> bool {
    st.encoder == Encoder::Fast && st.video == VideoCodec::H264 && p.canvas.w.max(p.canvas.h) > 4096
}
