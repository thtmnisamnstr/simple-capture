//! Adding to the open project from outside: pictures (ADR-121), music (ADR-122) and other
//! recordings, whole or in part (ADR-124). Each is one undo step.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, MutexGuard, mpsc};

use sc_core::edit::EditOp;
use sc_core::join::{Incoming, Only};
use sc_core::pictures::Picture;
use sc_core::project::{ProjectV1, TrackKind};
use sc_core::sounds::VoiceFile;
use sc_core::takes::join_sound;
use sc_export::sound;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::{arg, opt_arg as opt};
use crate::core::{Core, Reply, lock};

/// Where a sound is written, inside its project, until it is part of it.
const ADDING_DIR: &str = ".adding";

/// What of another recording to join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Part {
    All,
    Screen,
    Camera,
    Sound,
}

pub fn sweep(project_dir: &Path) {
    let _ = std::fs::remove_dir_all(project_dir.join(ADDING_DIR));
}

fn name_of(p: &Path) -> String {
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Music");
    stem.chars().take(100).collect()
}

fn is_one_of(p: &Path, types: &[&str]) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| types.iter().any(|t| e.eq_ignore_ascii_case(t)))
}

const PICTURES: [&str; 3] = ["png", "jpg", "jpeg"];
const VIDEOS: [&str; 5] = ["mp4", "mov", "m4v", "mkv", "webm"];

impl Core {
    pub fn editor_add(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        let added = self.add_asked(action, args);
        if added.is_err() {
            self.emit("editor-add", json!({ "state": "stopped" }));
        }
        added
    }

    fn add_asked(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        match action {
            "add_picture" => {
                let (tx, rx) = mpsc::channel();
                self.platform.desktop().choose_image(Box::new(move |p| {
                    let _ = tx.send(p);
                }));
                self.add_chosen(rx, |c, p| c.add_picture(p))
            }
            "add_music" => {
                let (tx, rx) = mpsc::channel();
                self.platform.desktop().choose_file(
                    "Music and Sound",
                    sound::TYPES,
                    Box::new(move |p| {
                        let _ = tx.send(p);
                    }),
                );
                self.add_chosen(rx, |c, p| c.add_music(p))
            }
            "add_recording" => self.add_recording(
                &arg::<PathBuf>(args, "project_dir")?,
                opt(args, "part")?.unwrap_or(Part::All),
                arg(args, "at_tl_ns")?,
            ),
            other => Err(format!("unknown editor action {other:?}")),
        }
    }

    /// `null` when the person cancels.
    fn add_chosen(
        self: &Arc<Self>,
        chosen: mpsc::Receiver<Option<PathBuf>>,
        add: impl FnOnce(&Arc<Self>, &Path) -> Reply,
    ) -> Reply {
        match chosen.recv() {
            Ok(Some(p)) => add(self, &p),
            _ => Ok(Value::Null),
        }
    }

    /// Files dropped on the editor: pictures and sounds go in at the playhead.
    pub fn editor_drop(self: &Arc<Self>, paths: &[PathBuf]) {
        if self.take_active() {
            return;
        }
        for p in paths {
            let added = if is_one_of(p, &PICTURES) {
                self.add_picture(p)
            } else if is_one_of(p, &VIDEOS) && cfg!(target_os = "macos") {
                Err("Import the video in the Library first, then join it to this one.".into())
            } else if is_one_of(p, sound::TYPES) && !is_one_of(p, &VIDEOS) {
                self.add_music(p)
            } else {
                Err("Pictures (PNG or JPEG) and sound files can be dropped here.".into())
            };
            if let Err(e) = added {
                self.emit("editor-add", json!({ "state": "failed", "error": e }));
            }
        }
    }

    fn adding(&self, name: &str) {
        self.emit("editor-add", json!({ "state": "adding", "name": name }));
    }

    /// Nothing is added while a take records over the timeline it would change.
    fn one_at_a_time(&self) -> Result<MutexGuard<'_, ()>, String> {
        let held = lock(&self.editor.adding);
        if self.take_active() {
            return Err("Stop recording first, then add it.".into());
        }
        Ok(held)
    }

    /// Tells the page what is on the timeline now, so it can select it.
    fn added(&self, what: Value) -> Reply {
        let v = json!({ "state": "added", "item": what });
        self.emit("editor-add", v.clone());
        Ok(v)
    }

    fn add_picture(self: &Arc<Self>, src: &Path) -> Reply {
        let _held = self.one_at_a_time()?;
        let dir = self.with_session(|s| Ok(s.dir.clone()))?;
        let px = std::fs::read(src)
            .map_err(|e| e.to_string())
            .and_then(|b| sc_text::decode_image(&b).map_err(|e| e.to_string()))
            .map_err(|e| format!("This picture can't be read. {e}"))?
            .size;
        let file = sc_core::pictures::copy_asset(src, &dir).map_err(|e| e.to_string())?;
        let id = self.with_session(|s| {
            if s.dir != dir {
                return Err("The project was closed first.".into());
            }
            let doc = s.history.doc();
            let mut item = Picture::new(file, px, s.playhead, doc.duration());
            item.layer = doc.pictures.iter().map(|p| p.layer + 1).max().unwrap_or(0);
            let id = item.id.clone();
            s.history.seal();
            s.history
                .apply(&EditOp::UpsertPicture { item }, &s.limits, None)
                .map_err(|e| e.to_string())?;
            s.history.seal();
            self.doc_changed(s);
            Ok(id)
        })?;
        self.added(json!({ "picture": id }))
    }

    fn add_music(self: &Arc<Self>, src: &Path) -> Reply {
        self.add_sound(TrackKind::Music, &name_of(src), None, |out, stop| {
            let (decoder, writers) = (self.platform.decoder(), self.platform.writers());
            sound::from_file(&*decoder, &*writers, src, out, stop)
        })
    }

    /// Writes a sound with `make` and puts it at `at_tl`, or where the playhead is now.
    fn add_sound(
        self: &Arc<Self>,
        kind: TrackKind,
        name: &str,
        at_tl: Option<i64>,
        make: impl FnOnce(&Path, &AtomicBool) -> sc_platform::Result<VoiceFile>,
    ) -> Reply {
        self.adding(name);
        let (id, dir, here, gone) = self.with_session(|s| {
            let here = sc_core::sounds::music_start(s.playhead, s.duration());
            Ok((s.id, s.dir.clone(), here, s.gone.0.clone()))
        })?;
        let _held = self.one_at_a_time()?;
        sweep(&dir);
        let out = dir.join(ADDING_DIR);
        let mut sound_id = None;
        let added = make(&out, &gone)
            .map_err(|e| e.to_string())
            .and_then(|voice| {
                let from = voice
                    .path_in(&out)
                    .ok_or("The sound could not be written.")?;
                self.join_open(id, &dir, |s| {
                    let room = (s.duration() - sc_core::sounds::MIN_SOUND_NS).max(0);
                    let at = at_tl.unwrap_or(here).clamp(0, room);
                    let len = s.limits.rec_len_ns;
                    let sound = (&voice, from.as_path());
                    let joined = join_sound(
                        &s.project,
                        s.history.doc(),
                        len,
                        &dir,
                        sound,
                        kind,
                        name,
                        at,
                    )
                    .map_err(|e| e.to_string())?;
                    if let EditOp::UpsertSound { item } = &joined.op {
                        sound_id = Some(item.id.clone());
                    }
                    Ok((joined, at))
                })
            });
        sweep(&dir);
        added?;
        self.added(json!({ "sound": sound_id }))
    }

    fn add_recording(self: &Arc<Self>, from: &Path, part: Part, at_tl: i64) -> Reply {
        let _ = self.editor_pause();
        let (id, dir) = self.with_session(|s| Ok((s.id, s.dir.clone())))?;
        if from == dir {
            return Err("This recording is already open here.".into());
        }
        if self.still_collecting(from) {
            return Err("That recording is still being copied from its phone.".into());
        }
        let title = ProjectV1::load(from).map_err(|e| e.to_string())?.title;
        let only = match part {
            Part::Sound => {
                return self.add_sound(TrackKind::Mic, &title, Some(at_tl), |out, stop| {
                    let (decoder, writers) = (self.platform.decoder(), self.platform.writers());
                    sound::from_recording(decoder, &*writers, from, out, stop)
                });
            }
            Part::All => None,
            Part::Screen => Some(Only::Screen),
            Part::Camera => Some(Only::Camera),
        };
        self.adding(&title);
        let _held = self.one_at_a_time()?;
        // Only now: what was added before this one took names of its own.
        let project = self.with_session(|s| Ok(s.project.clone()))?;
        let incoming = Incoming::copy(&project, &dir, from, only).map_err(|e| e.to_string())?;
        self.join_open(id, &dir, |s| {
            let at = at_tl.clamp(0, s.duration());
            let len = s.limits.rec_len_ns;
            incoming
                .join(&s.project, s.history.doc(), len, &dir, at)
                .map(|j| (j, at))
                .map_err(|e| e.to_string())
        })?;
        self.added(json!({ "recording": title }))
    }
}
