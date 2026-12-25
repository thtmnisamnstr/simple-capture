//! "Find Text to Hide" in the editor (ADR-113): the search itself is `sc_decode::sensitive`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::core::{Core, Reply};

/// The number of the search that is wanted: a new one, or Cancel, ends the one before.
static WANTED: AtomicU64 = AtomicU64::new(0);
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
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
        let mine = WANTED.fetch_add(1, Ordering::SeqCst) + 1;
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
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
                WANTED.load(Ordering::SeqCst) == mine
            },
        );
        Ok(json!(found?))
    }

    pub fn sensitive_stop(&self) -> Reply {
        WANTED.fetch_add(1, Ordering::SeqCst);
        Ok(json!(null))
    }
}
