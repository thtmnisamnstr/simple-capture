//! The `export-state` and `export-progress` events' JSON.

use serde_json::{Value, json};

use crate::{ExportProgress, ExportState};

pub fn export_state(id: &str, s: &ExportState) -> Value {
    match s {
        ExportState::Preparing => json!({"id": id, "state": "preparing"}),
        ExportState::Rendering => json!({"id": id, "state": "rendering"}),
        ExportState::Finalizing => json!({"id": id, "state": "finalizing"}),
        ExportState::Canceled => json!({"id": id, "state": "canceled"}),
        ExportState::Done { path } => {
            json!({"id": id, "state": "done", "path": path.to_string_lossy()})
        }
        ExportState::Failed { error } => json!({"id": id, "state": "failed", "error": error}),
    }
}

pub fn export_progress(id: &str, p: &ExportProgress) -> Value {
    json!({"id": id, "frames_done": p.frames_done, "frames_total": p.frames_total,
           "fps": p.fps, "eta_s": p.eta_s})
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn every_state_and_progress_has_its_event_shape() {
        let st = |s: ExportState| export_state("j", &s);
        assert_eq!(
            st(ExportState::Done {
                path: PathBuf::from("/o.mp4")
            }),
            json!({"id":"j","state":"done","path":"/o.mp4"})
        );
        assert_eq!(
            st(ExportState::Failed { error: "e".into() }),
            json!({"id":"j","state":"failed","error":"e"})
        );
        for (s, name) in [
            (ExportState::Preparing, "preparing"),
            (ExportState::Rendering, "rendering"),
            (ExportState::Finalizing, "finalizing"),
            (ExportState::Canceled, "canceled"),
        ] {
            assert_eq!(st(s), json!({"id":"j","state":name}));
        }
        let p = ExportProgress {
            frames_done: 3,
            frames_total: 10,
            fps: 30.0,
            eta_s: None,
        };
        assert_eq!(
            export_progress("j", &p),
            json!({"id":"j","frames_done":3,"frames_total":10,"fps":30.0,"eta_s":null})
        );
    }
}
