//! Recorder settings (`<data dir>/settings.json`), mirrored by `RecorderSettings` in
//! ui/src/lib/types.ts.

use std::path::{Path, PathBuf};

use sc_core::project::{Background, CameraKey, Fit, FrameStyle, Rgba};
use sc_geometry::Aspect;
use serde::{Deserialize, Serialize};

use crate::dto::SourceSpecDto;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasDto {
    pub aspect: Aspect,
    pub background: Background,
    #[serde(default)]
    pub background_image: Option<String>,
    /// Fill crops the main picture to the frame's shape instead of fitting it inside.
    #[serde(default = "contain")]
    pub fit: Fit,
    #[serde(default)]
    pub frame: Option<FrameStyle>,
}

fn contain() -> Fit {
    Fit::Contain
}

impl Default for CanvasDto {
    fn default() -> Self {
        CanvasDto {
            aspect: Aspect::Original,
            background: Background::Solid {
                color: Rgba([0.07, 0.07, 0.08, 1.0]),
            },
            background_image: None,
            fit: Fit::Contain,
            frame: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SystemAudioDto {
    #[default]
    Off,
    All,
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ResolutionDto {
    #[default]
    #[serde(rename = "native")]
    Native,
    #[serde(rename = "1x")]
    OneX,
}

/// What opens when a recording is saved (SPEC Recording flow).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AfterRecording {
    #[default]
    Editor,
    Saved,
    /// Export with the settings the export sheet used last, then show the Saved window.
    QuickExport,
}

/// The camera format to aim for; Auto is the best format up to 1080p at 30 fps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraQuality {
    #[default]
    Auto,
    P720,
    P1080x60,
    P2160,
}

impl CameraQuality {
    pub fn limit(self) -> sc_platform::CameraLimit {
        let (w, h, fps) = match self {
            CameraQuality::Auto => (1920, 1080, 30),
            CameraQuality::P720 => (1280, 720, 30),
            CameraQuality::P1080x60 => (1920, 1080, 60),
            CameraQuality::P2160 => (3840, 2160, 30),
        };
        sc_platform::CameraLimit {
            max: sc_geometry::SizePx { w, h },
            max_fps: fps,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecorderSettings {
    pub source: Option<SourceSpecDto>,
    pub canvas: CanvasDto,
    pub camera: Option<String>,
    pub camera_quality: CameraQuality,
    pub mic: Option<String>,
    pub system_audio: SystemAudioDto,
    pub fps: u32,
    pub resolution: ResolutionDto,
    pub cursor: bool,
    pub click_highlight: bool,
    pub camera_key: CameraKey,
    #[serde(alias = "bubble_shown")]
    pub preview_shown: bool,
    /// Where the preview window was last moved to (global points, top-left).
    pub preview_at: Option<sc_geometry::PointF>,
    /// Where the recording control bar was last moved to (global points, top-left).
    pub bar_at: Option<sc_geometry::PointF>,
    pub after_recording: AfterRecording,
    /// Seconds of 3-2-1 before recording starts (0 = none).
    pub countdown_s: u32,
    /// After an export made from the Saved window (or right after recording), move the
    /// recording's raw files to the Trash.
    pub delete_raw_after_export: bool,
    /// Frame rate, drops and drift in the recording bar.
    pub debug_overlay: bool,
    /// Keys per global shortcut action (`""` = none); see `shortcuts::ACTIONS`.
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// The link device id of a phone chosen as the camera instead of `camera` (ADR-086).
    pub phone_camera: Option<String>,
    /// The link device id of a phone chosen as the microphone instead of `mic` (ADR-086).
    pub phone_mic: Option<String>,
    /// The language new recordings are captioned in by themselves (ADR-098).
    pub auto_captions: Option<String>,
    /// New recordings get zooms that follow their clicks (ADR-099).
    pub auto_zoom: bool,
    /// New recordings keep the pointer out of the picture, to change how it looks later (ADR-116).
    pub pointer_apart: bool,
    /// New recordings show the keyboard shortcuts pressed (ADR-109).
    pub show_shortcuts: bool,
    /// Copying through iCloud (ADR-101).
    pub icloud: bool,
}

pub fn default_camera_key() -> CameraKey {
    CameraKey::default_placement()
}

impl Default for RecorderSettings {
    fn default() -> Self {
        RecorderSettings {
            source: None,
            canvas: CanvasDto::default(),
            camera: None,
            camera_quality: CameraQuality::Auto,
            mic: None,
            system_audio: SystemAudioDto::Off,
            fps: 30,
            resolution: ResolutionDto::Native,
            cursor: true,
            click_highlight: false,
            camera_key: default_camera_key(),
            // A portal stream can't leave the app's own windows out, so on Linux the Preview would
            // appear in every recording of its screen.
            preview_shown: !cfg!(target_os = "linux"),
            preview_at: None,
            bar_at: None,
            after_recording: AfterRecording::Editor,
            countdown_s: 3,
            delete_raw_after_export: false,
            debug_overlay: false,
            shortcuts: crate::shortcuts::defaults(),
            phone_camera: None,
            phone_mic: None,
            auto_captions: None,
            auto_zoom: false,
            pointer_apart: false,
            show_shortcuts: false,
            icloud: false,
        }
    }
}

impl RecorderSettings {
    /// Rejects values the recorder cannot honour (fps other than 30/60).
    pub fn validate(&self) -> Result<(), String> {
        if self.fps != 30 && self.fps != 60 {
            return Err(format!("fps must be 30 or 60, got {}", self.fps));
        }
        if self.countdown_s > 10 {
            return Err(format!(
                "countdown_s must be 0 to 10, got {}",
                self.countdown_s
            ));
        }
        let k = &self.camera_key;
        let finite = [
            k.center_norm.x,
            k.center_norm.y,
            k.size_norm,
            k.zoom,
            k.pan_norm.x,
            k.pan_norm.y,
            k.corner_radius,
        ];
        if finite.iter().any(|v| !v.is_finite()) {
            return Err("camera_key has a non-finite value".into());
        }
        Ok(())
    }
}

/// The pick id of the last portal pick on Linux, which survives relaunches.
#[cfg(target_os = "linux")]
pub const LAST_PICK: &str = "last";

pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(data_dir: &Path) -> SettingsStore {
        SettingsStore {
            path: data_dir.join("settings.json"),
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A missing file gives the defaults; an unreadable one is logged and gives the defaults.
    pub fn load(&self) -> RecorderSettings {
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return RecorderSettings::default();
            }
            Err(e) => {
                tracing::warn!(path = %self.path.display(), "read settings: {e}");
                return RecorderSettings::default();
            }
        };
        match serde_json::from_slice::<RecorderSettings>(&bytes) {
            Ok(s) if s.validate().is_ok() => s,
            Ok(_) | Err(_) => {
                tracing::warn!(path = %self.path.display(), "settings.json invalid; using defaults");
                RecorderSettings::default()
            }
        }
    }

    /// A system-picker pick lives only as long as the process. On Linux the portal can reopen
    /// the last one (`LAST_PICK`) from its restore token; any other saved pick is stale at launch.
    #[cfg(target_os = "linux")]
    pub fn keep_only_restorable_pick(&self, restorable: bool) {
        let mut s = self.load();
        let stale = match &s.source {
            Some(SourceSpecDto::Picked { pick_id, .. }) => !(restorable && pick_id == LAST_PICK),
            _ => false,
        };
        if stale {
            s.source = None;
            if let Err(e) = self.save(&s) {
                tracing::warn!("forget the last picked source: {e}");
            }
        }
    }

    pub fn save(&self, s: &RecorderSettings) -> Result<(), String> {
        s.validate()?;
        let bytes = serde_json::to_vec_pretty(s).map_err(|e| format!("encode settings: {e}"))?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        sc_core::fsio::atomic_write(&self.path, &bytes)
            .map_err(|e| format!("write {}: {e}", self.path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_core::project::GradientStop;
    use sc_geometry::{PointF, RectPt};

    fn temp_dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("sc-app-settings-{name}-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(&d).expect("temp dir");
        d
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn at_launch_only_a_restorable_pick_is_kept() {
        let dir = temp_dir("pick");
        let store = SettingsStore::new(&dir);
        let with = |pick_id: &str| RecorderSettings {
            source: Some(SourceSpecDto::Picked {
                pick_id: pick_id.into(),
                region_pt: None,
            }),
            ..RecorderSettings::default()
        };
        store.save(&with(LAST_PICK)).expect("save");
        store.keep_only_restorable_pick(true);
        assert_eq!(store.load().source, with(LAST_PICK).source);
        store.keep_only_restorable_pick(false);
        assert_eq!(store.load().source, None);
        store.save(&with("an-old-uuid")).expect("save");
        store.keep_only_restorable_pick(true);
        assert_eq!(store.load().source, None);
        let region = RecorderSettings {
            source: Some(SourceSpecDto::Region {
                display_id: "1".into(),
                region_pt: RectPt {
                    x: 0.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0,
                },
            }),
            ..RecorderSettings::default()
        };
        store.save(&region).expect("save");
        store.keep_only_restorable_pick(false);
        assert_eq!(store.load().source, region.source);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_through_file() {
        let dir = temp_dir("rt");
        let store = SettingsStore::new(&dir);
        assert_eq!(store.load(), RecorderSettings::default());
        let s = RecorderSettings {
            source: Some(SourceSpecDto::Region {
                display_id: "1".into(),
                region_pt: RectPt {
                    x: 10.0,
                    y: 20.0,
                    w: 640.0,
                    h: 360.0,
                },
            }),
            canvas: CanvasDto {
                aspect: Aspect::R16x9,
                background: Background::Radial {
                    stops: vec![GradientStop {
                        at: 0.0,
                        color: Rgba([1.0, 0.0, 0.0, 1.0]),
                        extra: Default::default(),
                    }],
                    center_norm: PointF { x: 0.5, y: 0.5 },
                    radius_norm: 0.7,
                },
                background_image: Some("/tmp/bg.png".into()),
                fit: Fit::Cover,
                frame: Some(FrameStyle {
                    padding_1080: 60.0,
                    radius_1080: 24.0,
                    shadow: 0.5,
                    extra: Default::default(),
                }),
            },
            camera: Some("cam-1".into()),
            camera_quality: CameraQuality::P1080x60,
            mic: None,
            system_audio: SystemAudioDto::App,
            fps: 60,
            resolution: ResolutionDto::OneX,
            cursor: false,
            click_highlight: true,
            camera_key: CameraKey {
                mirror: true,
                zoom: 1.5,
                ..default_camera_key()
            },
            preview_shown: false,
            preview_at: None,
            bar_at: Some(sc_geometry::PointF { x: 10.0, y: 20.0 }),
            after_recording: AfterRecording::QuickExport,
            countdown_s: 5,
            delete_raw_after_export: true,
            debug_overlay: true,
            shortcuts: [("record".to_string(), "Control+Alt+KeyR".to_string())].into(),
            phone_camera: Some("3c9e7b2a-1f4d-4a8e-b6c5-0d2e4f6a8b1c".into()),
            phone_mic: None,
            auto_captions: Some("en-US".into()),
            auto_zoom: true,
            pointer_apart: true,
            show_shortcuts: true,
            icloud: true,
        };
        store.save(&s).expect("save");
        assert_eq!(store.load(), s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn matches_ui_json_shape() {
        let json = r##"{"source":{"kind":"display","display_id":"main"},
            "canvas":{"aspect":"9:16","background":{"kind":"solid","color":[0,0,0,1]},"background_image":null},
            "camera":null,"mic":"m","system_audio":"all","fps":30,"resolution":"1x",
            "cursor":true,"click_highlight":false}"##;
        let s: RecorderSettings = serde_json::from_str(json).expect("parse");
        assert_eq!(s.canvas.aspect, Aspect::R9x16);
        assert_eq!(s.resolution, ResolutionDto::OneX);
        assert_eq!(s.system_audio, SystemAudioDto::All);
        let back = serde_json::to_value(&s).expect("encode");
        assert_eq!(back["resolution"], "1x");
        assert_eq!(back["canvas"]["aspect"], "9:16");
        assert_eq!(back["source"]["kind"], "display");
    }

    #[test]
    fn bad_file_and_bad_fps_fall_back() {
        let dir = temp_dir("bad");
        let store = SettingsStore::new(&dir);
        std::fs::write(store.path(), b"{not json").expect("write");
        assert_eq!(store.load(), RecorderSettings::default());
        let s = RecorderSettings {
            fps: 25,
            ..RecorderSettings::default()
        };
        assert!(store.save(&s).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
