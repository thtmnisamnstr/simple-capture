//! The pointer log behind zooms made from clicks, our own click highlights (where the system
//! cannot draw them) and a pointer kept apart from the picture: `cursor.jsonl`, read at most every
//! 16 ms with a line per change. [`sc_core::pointer`] describes the lines.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use sc_core::pointer::{FILE_NAME, LOOKS_DIR, Look};
use sc_core::project::SourceDescriptor;
use sc_geometry::RectPt;
use sc_platform::{LookNow, PointerLook, WindowId};

use super::shared::{Shared, lock};

/// Writes each shortcut pressed while recording to `keys.jsonl` until the result is dropped.
pub(crate) fn log_shortcuts(sh: Arc<Shared>) -> Option<Box<dyn std::any::Any + Send>> {
    let file = std::fs::File::create(sh.dir.join(sc_core::keys::FILE_NAME)).ok()?;
    let log = sh.clone();
    let on = move |s: sc_core::keys::Shortcut| {
        if !log.paused.load(Ordering::Acquire) {
            let _ = writeln!(&file, "{}", s.line(log.now() - log.start_host()));
        }
    };
    sh.platform
        .desktop()
        .watch_shortcuts(Box::new(on))
        .inspect_err(|e| tracing::warn!("no keyboard shortcuts in this recording: {e}"))
        .ok()
}

const EVERY: Duration = Duration::from_millis(16);

pub(crate) struct PointerLog {
    stop: Arc<AtomicBool>,
    window: Arc<Mutex<Option<WindowId>>>,
    apart: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

struct Writer {
    sh: Arc<Shared>,
    out: std::io::BufWriter<std::fs::File>,
    lines: u32,
    at: Option<(f64, f64, Option<u8>)>,
    window: Option<(WindowId, RectPt)>,
    /// The look now: its id, or `None` while hidden; outer `None` before the first.
    look: Option<Option<u64>>,
    /// Numbers of the looks saved, by id.
    saved: HashMap<u64, Look>,
}

impl Writer {
    fn line(&mut self, mut v: serde_json::Value) {
        v["t"] = (self.sh.now() - self.sh.start_host()).into();
        let _ = writeln!(self.out, "{v}");
        self.lines += 1;
        if self.lines.is_multiple_of(30) {
            let _ = self.out.flush();
        }
    }

    fn window(&mut self, id: Option<WindowId>) {
        let Some(id) = id else {
            self.window = None;
            return;
        };
        if let Ok(r) = self.sh.platform.screen().window_rect(id)
            && self.window != Some((id, r))
        {
            self.window = Some((id, r));
            self.line(serde_json::json!({ "r": r }));
        }
    }

    fn look(&mut self) {
        let last = self.look.flatten();
        let now = match self.sh.platform.desktop().pointer_look(last) {
            Ok(LookNow::Same) | Err(_) => return,
            Ok(LookNow::Hidden) => None,
            Ok(LookNow::New(l)) => match self.saved.get(&l.id) {
                Some(k) => Some((l.id, *k)),
                None => self.save(&l).map(|k| (l.id, k)),
            },
        };
        let id = now.map(|n| n.0);
        if self.look != Some(id) {
            self.look = Some(id);
            self.line(serde_json::json!({ "c": now.map(|n| n.1) }));
        }
    }

    fn save(&mut self, l: &PointerLook) -> Option<Look> {
        let look = Look {
            n: self.saved.len() as u32,
            w: l.size.x,
            h: l.size.y,
            x: l.hot.x,
            y: l.hot.y,
        };
        let dir = self.sh.dir.join(LOOKS_DIR);
        let png = l.image.to_plain_png().ok_or("it has no pixels".to_string());
        let wrote = png.and_then(|png| {
            std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(dir.join(format!("{}.png", look.n)), png))
                .map_err(|e| e.to_string())
        });
        if let Err(e) = wrote {
            tracing::warn!("save a picture of the pointer: {e}");
            return None;
        }
        self.saved.insert(l.id, look);
        Some(look)
    }

    fn pointer(&mut self) {
        let Ok(p) = self.sh.platform.desktop().pointer() else {
            return;
        };
        let now = (p.at.x.round(), p.at.y.round(), p.buttons);
        if self.at == Some(now) {
            return;
        }
        self.at = Some(now);
        let tenth = |v: f64| (v * 10.0).round() / 10.0;
        let mut v = serde_json::json!({ "x": tenth(p.at.x), "y": tenth(p.at.y) });
        if let Some(b) = p.buttons {
            v["b"] = b.into();
        }
        self.line(v);
    }
}

impl PointerLog {
    /// `apart`: the pointer is not in the picture, so note what it looks like too.
    pub(crate) fn spawn(sh: Arc<Shared>, apart: bool) -> Option<PointerLog> {
        let desktop = sh.platform.desktop();
        if !desktop.sees_pointer() {
            desktop.pointer().ok()?;
        }
        let file = std::fs::File::create(sh.dir.join(FILE_NAME)).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let window = Arc::new(Mutex::new(None));
        let apart = Arc::new(AtomicBool::new(apart));
        let (flag, followed, looks) = (stop.clone(), window.clone(), apart.clone());
        let join = std::thread::Builder::new()
            .name("sc-pointer".into())
            .spawn(move || {
                let mut w = Writer {
                    out: std::io::BufWriter::new(file),
                    lines: 0,
                    at: None,
                    window: None,
                    look: None,
                    saved: HashMap::new(),
                    sh,
                };
                while !flag.load(Ordering::Acquire) {
                    if !w.sh.paused.load(Ordering::Acquire) {
                        w.window(*lock(&followed));
                        if looks.load(Ordering::Acquire) {
                            w.look();
                        }
                        w.pointer();
                    }
                    std::thread::sleep(EVERY);
                }
                let _ = w.out.flush();
            })
            .ok()?;
        Some(PointerLog {
            stop,
            window,
            apart,
            join: Some(join),
        })
    }

    pub(crate) fn note_looks(&self) {
        self.apart.store(true, Ordering::Release);
    }

    /// Notes from now on where the window in `source` is, if it is one.
    pub(crate) fn follow(&self, source: &SourceDescriptor) {
        *lock(&self.window) = match source {
            SourceDescriptor::Window { window_id, .. } => Some(WindowId(*window_id)),
            _ => None,
        };
    }

    pub(crate) fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
