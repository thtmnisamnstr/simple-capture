use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sc_core::captions::{Transcript, apply_to_new, caption_closed, uncaptioned_track};
use sc_core::edit::Limits;
use sc_core::project::{ProjectV1, TrackKind};
use sc_core::takes::timeline_doc;
use sc_platform::Decoder;
use serde_json::json;

use super::{Busy, Recognizer, transcribe_track};
use crate::core::{Core, lock};

/// Recognizes the recording in `dir`; None when it has no sound or has captions already.
pub fn recognize_new(
    decoder: Arc<dyn Decoder>,
    dir: &Path,
    locale: &str,
    rec: &Recognizer,
) -> Result<Option<(TrackKind, Transcript)>, String> {
    let p = ProjectV1::load(dir).map_err(|e| e.to_string())?;
    let Some(track) = uncaptioned_track(&p) else {
        return Ok(None);
    };
    let len = Limits::for_project(&p, &timeline_doc(&p)).rec_len_ns;
    transcribe_track(decoder, dir, &p, track, len, locale, rec, &mut |_| {})
        .map(|t| Some((track, t)))
}

fn find(dir: &Path, root: &Path, id: &str) -> Option<PathBuf> {
    let is_it = |d: &Path| ProjectV1::load(d).is_ok_and(|p| p.id == id);
    if is_it(dir) {
        return Some(dir.to_path_buf());
    }
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|d| sc_core::folder::is_project_dir(d) && is_it(d))
}

const RETRY: Duration = Duration::from_millis(500);

impl Core {
    /// Captions the new recording in `dir` when the settings ask for it. Returns once it is done,
    /// so an export that follows has them.
    pub fn auto_caption(self: &Arc<Self>, dir: &Path) {
        let Some(locale) = self.settings.load().auto_captions else {
            return;
        };
        let Ok(id) = ProjectV1::load(dir).map(|p| p.id) else {
            return;
        };
        let say = |state: &str, dir: &Path, more: serde_json::Value| {
            let mut v = json!({ "state": state, "project_dir": dir });
            if let (Some(v), Some(more)) = (v.as_object_mut(), more.as_object()) {
                v.extend(more.clone());
            }
            self.emit("captions-auto", v);
        };
        say("making", dir, json!({}));
        let done = self.auto_caption_steps(dir, &id, &locale);
        let now = find(dir, &self.projects_dir(), &id).unwrap_or_else(|| dir.to_path_buf());
        match done {
            Ok(count) => say("done", &now, json!({ "count": count })),
            Err(e) => {
                tracing::warn!(dir = %now.display(), "captions for a new recording: {e}");
                say("failed", &now, json!({ "error": e }));
            }
        }
    }

    fn auto_caption_steps(
        self: &Arc<Self>,
        dir: &Path,
        id: &str,
        locale: &str,
    ) -> Result<usize, String> {
        let made = {
            let _busy = loop {
                match Busy::take() {
                    Ok(b) => break b,
                    Err(_) => std::thread::sleep(RETRY),
                }
            };
            recognize_new(
                self.platform.decoder(),
                dir,
                locale,
                &Recognizer::from_env()?,
            )?
        };
        let Some((track, t)) = made else {
            return Ok(0);
        };
        loop {
            let dir = find(dir, &self.projects_dir(), id).ok_or("The recording was deleted.")?;
            let alone = lock(&self.opening);
            if self.editor_dir().as_deref() == Some(dir.as_path()) {
                if !self.take_active() {
                    return self.with_session(|s| {
                        let (count, changed) = apply_to_new(&mut s.history, &s.limits, track, &t)?;
                        if changed {
                            self.doc_changed(s);
                        }
                        Ok(count)
                    });
                }
            } else if !self.exporting(&dir) {
                return caption_closed(&dir, track, &t);
            }
            drop(alone);
            std::thread::sleep(RETRY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renamed_recording_is_found_by_its_id() {
        let root = std::env::temp_dir().join(format!("sc-auto-{}", sc_core::ids::new_id()));
        let now = root.join("2026-12-23 10.00.00 New name.sc");
        std::fs::create_dir_all(&now).expect("dir");
        let mut p = ProjectV1::new_recording(
            "r1".into(),
            "New name".into(),
            "2026-12-23T10:00:00+00:00".into(),
            "0.2.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        p.save(&now).expect("save");
        let before = root.join("2026-12-23 10.00.00 Recording.sc");
        assert_eq!(find(&before, &root, "r1"), Some(now.clone()));
        assert_eq!(find(&now, &root, "r1"), Some(now.clone()));
        p.id = "r2".into();
        p.save(&now).expect("save");
        assert_eq!(
            find(&now, &root, "r1"),
            None,
            "another project took its place"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
