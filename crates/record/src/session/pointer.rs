//! The pointer log behind zooms made from clicks, our own click highlights (where the system
//! cannot draw them) and a pointer kept apart from the picture: `cursor.jsonl`, read at most every
//! 16 ms with a line per change. [`sc_core::pointer`] describes the lines.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use sc_core::pointer::{FILE_NAME, LOOKS_DIR, Look, MOVING_NS};
use sc_core::project::SourceDescriptor;
use sc_geometry::{PointF, RectPt};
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

/// Where the pointer went, at `t` in the recording.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spot {
    t: i64,
    at: PointF,
    buttons: Option<u8>,
}

/// Leaves out the spots that a reader puts back: it joins lines up to [`MOVING_NS`] apart with an
/// even move and takes a longer gap for a rest, so no gap gets longer than that.
#[derive(Debug, Default)]
struct Path {
    written: Option<Spot>,
    held: Vec<Spot>,
}

impl Path {
    /// `s`, and the spot before it when the way bends there, as far as they need a line now.
    fn go(&mut self, s: Spot) -> [Option<Spot>; 2] {
        let bend = if self.even(&s) { None } else { self.stay() };
        if self.even(&s) {
            self.held.push(s);
            return [bend, None];
        }
        self.written = Some(s);
        [bend, Some(s)]
    }

    /// The pointer is still where it went last, which then needs its line.
    fn stay(&mut self) -> Option<Spot> {
        let last = self.held.pop()?;
        self.held.clear();
        self.written = Some(last);
        Some(last)
    }

    /// Whether everything held lies on an even move from the last line to `to`.
    fn even(&self, to: &Spot) -> bool {
        /// Half a pixel of a 2x display.
        const NEAR: f64 = 0.25;
        let Some(from) = self.written else {
            return false;
        };
        from.buttons == to.buttons
            && to.t - from.t <= MOVING_NS
            && self.held.iter().all(|s| {
                let k = (s.t - from.t) as f64 / (to.t - from.t) as f64;
                let off = |a: f64, b: f64, v: f64| (a + (b - a) * k - v).abs();
                off(from.at.x, to.at.x, s.at.x) <= NEAR && off(from.at.y, to.at.y, s.at.y) <= NEAR
            })
    }
}

struct Writer {
    sh: Arc<Shared>,
    out: std::io::BufWriter<std::fs::File>,
    lines: u32,
    at: Option<(f64, f64, Option<u8>)>,
    path: Path,
    /// Readings since the look was last asked for.
    unseen: u32,
    window: Option<(WindowId, RectPt)>,
    /// The look now: its id, or `None` while hidden; outer `None` before the first.
    look: Option<Option<u64>>,
    /// Numbers of the looks saved, by id.
    saved: HashMap<u64, Look>,
}

impl Writer {
    fn now(&self) -> i64 {
        self.sh.now() - self.sh.start_host()
    }

    fn line(&mut self, t: i64, mut v: serde_json::Value) {
        v["t"] = t.into();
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
            self.line(self.now(), serde_json::json!({ "r": r }));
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
            self.line(self.now(), serde_json::json!({ "c": now.map(|n| n.1) }));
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

    /// Whether the pointer went somewhere or a button changed.
    fn pointer(&mut self) -> bool {
        let Ok(p) = self.sh.platform.desktop().pointer() else {
            self.rest();
            return false;
        };
        let now = (p.at.x.round(), p.at.y.round(), p.buttons);
        if self.at == Some(now) {
            self.rest();
            return false;
        }
        self.at = Some(now);
        let spots = self.path.go(Spot {
            t: self.now(),
            at: p.at,
            buttons: p.buttons,
        });
        spots.into_iter().flatten().for_each(|s| self.spot(&s));
        true
    }

    fn rest(&mut self) {
        if let Some(s) = self.path.stay() {
            self.spot(&s);
        }
    }

    fn spot(&mut self, s: &Spot) {
        let tenth = |v: f64| (v * 10.0).round() / 10.0;
        let mut v = serde_json::json!({ "x": tenth(s.at.x), "y": tenth(s.at.y) });
        if let Some(b) = s.buttons {
            v["b"] = b.into();
        }
        self.line(s.t, v);
    }

    /// Asking for the look costs the most, and over a pointer at rest it seldom changes: there a
    /// change is seen up to 64 ms late.
    fn look_after(&mut self, moved: bool) {
        self.unseen += 1;
        if moved || self.unseen >= 4 || self.look.is_none() {
            self.unseen = 0;
            self.look();
        }
    }
}

impl PointerLog {
    /// `apart`: the pointer is not in the picture, so note what it looks like too.
    pub(crate) fn spawn(sh: Arc<Shared>, apart: bool) -> Option<PointerLog> {
        let desktop = sh.platform.desktop();
        if !apart && !desktop.sees_pointer() {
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
                    path: Path::default(),
                    unseen: 0,
                    window: None,
                    look: None,
                    saved: HashMap::new(),
                    sh,
                };
                while !flag.load(Ordering::Acquire) {
                    if w.sh.paused.load(Ordering::Acquire) {
                        w.rest();
                    } else {
                        w.window(*lock(&followed));
                        let moved = w.pointer();
                        if looks.load(Ordering::Acquire) {
                            w.look_after(moved);
                        }
                    }
                    std::thread::sleep(EVERY);
                }
                w.rest();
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

#[cfg(test)]
mod tests {
    use super::*;
    use sc_core::pointer::Log;

    const MS: i64 = 1_000_000;

    fn log(spots: &[Spot]) -> (Log, usize) {
        let dir = std::env::temp_dir().join(format!("sc-path-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let lines: Vec<String> = spots
            .iter()
            .map(|s| {
                let (x, y) = (s.at.x, s.at.y);
                serde_json::json!({ "t": s.t, "x": x, "y": y, "b": s.buttons }).to_string()
            })
            .collect();
        std::fs::write(dir.join(FILE_NAME), lines.join("\n")).expect("write");
        let log = Log::read(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        (log, lines.len())
    }

    /// Ten seconds read every 17 ms: even moves, a curve, rests, two clicks and a drag.
    fn readings() -> Vec<Spot> {
        (0..600i64)
            .map(|i| {
                let s = i as f64;
                let (x, y) = match i {
                    0..150 => (s * 6.0, s * 2.5),
                    150..220 => (900.0, 375.0),
                    220..400 => {
                        let a = (s - 220.0) / 20.0;
                        (900.0 + 200.0 * a.sin(), 575.0 - 200.0 * a.cos())
                    }
                    400..430 => (1_000.0, 400.0),
                    _ => (1_000.0 - (s - 430.0) * 4.0, 400.0),
                };
                let down = matches!(i, 60..64 | 180..186 | 500..540);
                Spot {
                    t: i * 17 * MS,
                    at: PointF { x, y },
                    buttons: Some(u8::from(down)),
                }
            })
            .collect()
    }

    #[test]
    fn a_thinned_path_plays_back_the_same() {
        let all = readings();
        let mut path = Path::default();
        let (mut full, mut thin) = (Vec::new(), Vec::new());
        for s in &all {
            if full
                .last()
                .is_some_and(|l: &Spot| (l.at, l.buttons) == (s.at, s.buttons))
            {
                thin.extend(path.stay());
                continue;
            }
            full.push(*s);
            thin.extend(path.go(*s).into_iter().flatten());
        }
        thin.extend(path.stay());

        let ((full, before), (thin, after)) = (log(&full), log(&thin));
        assert!(after * 10 < before * 7, "{after} of {before} lines");
        assert_eq!(full.presses, thin.presses);
        assert_eq!(full.presses.len(), 3);
        let on = RectPt {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        for t in (0..600 * 17).map(|ms| ms * MS) {
            for smooth in [None, Some((0, 600 * 17 * MS))] {
                let a = full.at(t, 0, on, smooth).expect("a place");
                let b = thin.at(t, 0, on, smooth).expect("a place");
                let off = (a.x - b.x).abs().max((a.y - b.y).abs());
                assert!(off <= 0.2501, "off by {off} at {} ms", t / MS);
            }
            assert_eq!(full.pressed(t), thin.pressed(t));
            assert_eq!(full.in_use(t), thin.in_use(t));
        }
    }
}
