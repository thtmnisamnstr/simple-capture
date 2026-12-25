//! "Find Text to Hide" in the editor (ADR-113): the search itself is `sc_decode::sensitive`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::core::{Core, Reply};

static BUSY: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
const TELL_EVERY: Duration = Duration::from_millis(200);

impl Core {
    pub fn sensitive_find(&self) -> Reply {
        let reader = self
            .platform
            .text_reader()
            .ok_or("This computer can't read the text in a picture.")?;
        let (dir, project, doc) = self.with_session(|s| {
            let doc = s.history.doc().clone();
            Ok((s.dir.clone(), s.project.clone(), doc))
        })?;
        if BUSY.swap(true, Ordering::SeqCst) {
            return Err("Already looking. Wait for it to finish.".into());
        }
        STOP.store(false, Ordering::SeqCst);
        let mut told: Option<Instant> = None;
        let found = sc_decode::sensitive::scan(
            &project,
            &doc,
            &dir,
            self.platform.decoder(),
            &*reader,
            &mut |fraction| {
                if told.is_none_or(|t| t.elapsed() >= TELL_EVERY) {
                    told = Some(Instant::now());
                    self.emit("sensitive-progress", json!({ "fraction": fraction }));
                }
                !STOP.load(Ordering::SeqCst)
            },
        );
        BUSY.store(false, Ordering::SeqCst);
        Ok(json!(found?))
    }

    pub fn sensitive_stop(&self) -> Reply {
        STOP.store(true, Ordering::SeqCst);
        Ok(json!(null))
    }
}
