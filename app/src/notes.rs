//! Speaker notes: a window to read from while recording. It is left out of the recording like the
//! app's other windows (Linux can't do that; the window says so).

use std::path::Path;
use std::sync::Arc;

use sc_geometry::PointF;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{LogicalPosition, Manager};

use crate::core::{Core, Reply};

const FILE: &str = "notes.json";
const MAX_BYTES: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub text: String,
    pub font_px: f64,
    pub lines_per_min: f64,
    /// Scroll by itself from when a recording starts.
    pub follow_recording: bool,
}

impl Default for Notes {
    fn default() -> Notes {
        Notes {
            text: String::new(),
            font_px: 24.0,
            lines_per_min: 20.0,
            follow_recording: true,
        }
    }
}

impl Notes {
    fn load(dir: &Path) -> Notes {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(mut self, dir: &Path) -> Result<(), String> {
        if self.text.len() > MAX_BYTES {
            return Err("These notes are too long to keep.".into());
        }
        self.font_px = self.font_px.clamp(12.0, 72.0);
        self.lines_per_min = self.lines_per_min.clamp(2.0, 120.0);
        let bytes = serde_json::to_vec_pretty(&self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        sc_core::fsio::atomic_write(&dir.join(FILE), &bytes).map_err(|e| e.to_string())
    }
}

/// Top centre of the display, where the eyes are close to a laptop's camera.
fn place(frame: sc_geometry::RectPt, width: f64) -> PointF {
    PointF {
        x: frame.x + ((frame.w - width) / 2.0).max(0.0),
        y: frame.y + 40.0,
    }
}

impl Core {
    pub fn notes_action(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        match action {
            "notes" => serde_json::to_value(Notes::load(&self.data_dir)).map_err(|e| e.to_string()),
            "notes_save" => {
                let notes = args.get("notes").cloned().unwrap_or_default();
                serde_json::from_value::<Notes>(notes)
                    .map_err(|e| e.to_string())?
                    .save(&self.data_dir)?;
                Ok(Value::Null)
            }
            "notes_toggle" => self.notes_toggle(),
            other => Err(format!("unknown notes action {other:?}")),
        }
    }

    fn notes_toggle(&self) -> Reply {
        let w = self
            .app
            .get_webview_window("notes")
            .ok_or("the notes window is missing")?;
        if w.is_visible().unwrap_or(false) {
            self.hide_window("notes");
            return Ok(json!({ "shown": false }));
        }
        if !self
            .notes_placed
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            let displays = self.platform.screen().displays().unwrap_or_default();
            let at = self.display_under_cursor().ok();
            let display = displays
                .iter()
                .find(|d| Some(&d.id.0) == at.as_ref())
                .or(displays.first());
            let size = w
                .outer_size()
                .map(|s| s.to_logical::<f64>(w.scale_factor().unwrap_or(1.0)).width);
            if let (Some(d), Ok(width)) = (display, size) {
                let p = place(d.frame_pt, width);
                if let Err(e) = w.set_position(LogicalPosition::new(p.x, p.y)) {
                    tracing::warn!("place notes: {e}");
                }
            }
        }
        self.show_window("notes", true)?;
        Ok(json!({ "shown": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_kept_and_odd_files_start_empty() {
        let dir = std::env::temp_dir().join(format!("sc-notes-{}", sc_core::ids::new_id()));
        assert_eq!(Notes::load(&dir), Notes::default());
        let n = Notes {
            text: "Say hello.\nShow the timeline.".into(),
            font_px: 500.0,
            ..Notes::default()
        };
        n.clone().save(&dir).expect("saved");
        let back = Notes::load(&dir);
        assert_eq!((back.text, back.font_px), (n.text, 72.0));
        let long = Notes {
            text: "x".repeat(MAX_BYTES + 1),
            ..Notes::default()
        };
        assert!(long.save(&dir).is_err());
        std::fs::write(dir.join(FILE), "not json").expect("write");
        assert_eq!(Notes::load(&dir), Notes::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_window_starts_under_the_camera() {
        let d = sc_geometry::RectPt {
            x: 1000.0,
            y: 0.0,
            w: 1600.0,
            h: 900.0,
        };
        assert_eq!(place(d, 500.0), PointF { x: 1550.0, y: 40.0 });
        assert_eq!(place(d, 2000.0).x, 1000.0);
    }
}
