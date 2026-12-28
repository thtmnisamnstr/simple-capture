//! Adding to the open project from outside: pictures (ADR-121), music (ADR-122), other
//! recordings, whole or in part (ADR-124), videos over the video (ADR-129), sound effects
//! (ADR-131) and stickers (ADR-134). Each is one undo step. Speech is in `editor_speech`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use sc_core::edit::EditOp;
use sc_core::films::join_film;
use sc_core::join::{Incoming, Only};
use sc_core::pictures::Picture;
use sc_core::project::{ProjectV1, TrackKind};
use sc_core::sounds::VoiceFile;
use sc_core::takes::{Joined, effect_again, effect_track, join_effect, join_sound};
use sc_export::{film, sound};
use sc_geometry::SizePx;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::{arg, opt_arg as opt};
use crate::core::{Core, Reply, lock};
use crate::editor::{Gone, Session};

/// Where a sound is written, inside its project, until it is part of it.
pub(crate) const ADDING_DIR: &str = ".adding";
/// The error of an adding that was canceled, which nobody has to be told.
pub(crate) const STOPPED: &str = "stopped";
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_millis(100);
const STICKER_SIZE: f64 = 0.35;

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

/// The size of the picture `src`, once it can be read.
fn picture_size(src: &Path) -> Result<SizePx, String> {
    let read = std::fs::read(src).map_err(|e| e.to_string());
    let read = read.and_then(|b| sc_text::decode_image(&b).map_err(|e| e.to_string()));
    let img = read.map_err(|e| format!("This picture can't be read. {e}"))?;
    Ok(img.size)
}

/// The latest a sound can start in `s`.
fn room_for_sound(s: &Session) -> i64 {
    (s.duration() - sc_core::sounds::MIN_SOUND_NS).max(0)
}

fn unless_stopped(e: String, stop: &AtomicBool) -> String {
    if stop.load(Ordering::SeqCst) {
        STOPPED.into()
    } else {
        e
    }
}

impl Core {
    pub fn editor_add(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        let added = self.add_asked(action, args);
        if added.is_err() {
            self.emit("editor-add", json!({ "state": "stopped" }));
        }
        match added {
            Err(e) if e == STOPPED => Ok(Value::Null),
            other => other,
        }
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
            // Only into the project's folder, for an edit that is about to name it.
            "add_asset" => {
                let (tx, rx) = mpsc::channel();
                self.platform.desktop().choose_image(Box::new(move |p| {
                    let _ = tx.send(p);
                }));
                self.add_chosen(rx, |c, p| {
                    picture_size(p)?;
                    let dir = c.with_session(|s| Ok(s.dir.clone()))?;
                    let file = sc_core::pictures::copy_asset(p, &dir);
                    Ok(json!({ "file": file.map_err(|e| e.to_string())? }))
                })
            }
            "add_video" => {
                let (tx, rx) = mpsc::channel();
                self.platform.desktop().choose_file(
                    "Videos",
                    film::TYPES,
                    Box::new(move |p| {
                        let _ = tx.send(p);
                    }),
                );
                self.add_chosen(rx, |c, p| c.add_video(p))
            }
            "add_cancel" => self.with_session(|s| {
                s.adding = Gone::default();
                Ok(Value::Null)
            }),
            "add_sticker" => self.add_sticker(&arg::<String>(args, "id")?),
            "add_effect" => self.add_effect(&arg::<String>(args, "id")?),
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

    /// Files dropped on the editor go in at the playhead.
    pub fn editor_drop(self: &Arc<Self>, paths: &[PathBuf]) {
        if self.take_active() {
            return;
        }
        for p in paths {
            let added = if is_one_of(p, &PICTURES) {
                self.add_picture(p)
            } else if is_one_of(p, film::TYPES) {
                self.add_video(p)
            } else if is_one_of(p, sound::TYPES) {
                self.add_music(p)
            } else {
                Err("Pictures (PNG or JPEG), videos and sound files can be dropped here.".into())
            };
            match added {
                Err(e) if e == STOPPED => self.emit("editor-add", json!({ "state": "stopped" })),
                Err(e) => self.emit("editor-add", json!({ "state": "failed", "error": e })),
                Ok(_) => {}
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

    /// Set when the adding that starts now has to stop: it was canceled, or the project closed.
    /// The one before it has ended, as only one runs.
    fn stop_sign(&self, editor_id: u64) -> Result<Arc<AtomicBool>, String> {
        self.with_session(|s| {
            if s.id != editor_id {
                return Err(STOPPED.into());
            }
            s.adding = Gone::default();
            Ok(s.adding.0.clone())
        })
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
        let px = picture_size(src)?;
        let file = sc_core::pictures::copy_asset(src, &dir).map_err(|e| e.to_string())?;
        self.place_picture(&dir, file, px, |_| ())
    }

    /// A sticker or an emoji (ADR-134).
    fn add_sticker(self: &Arc<Self>, sticker: &str) -> Reply {
        use sc_text::stickers::{SIDE, picture};
        let _held = self.one_at_a_time()?;
        let dir = self.with_session(|s| Ok(s.dir.clone()))?;
        let img = picture(sticker, SIDE).map_err(|e| e.to_string())?;
        let png = sc_text::encode_png(&img).map_err(|e| e.to_string())?;
        let out = dir.join(ADDING_DIR);
        let made = out.join("sticker.png");
        let file = std::fs::create_dir_all(&out)
            .and_then(|()| std::fs::write(&made, png))
            .map_err(|e| format!("write {}: {e}", made.display()))
            .and_then(|()| sc_core::pictures::copy_asset(&made, &dir).map_err(|e| e.to_string()));
        sweep(&dir);
        self.place_picture(&dir, file?, img.size, |p| {
            p.size_norm = STICKER_SIZE;
            p.extra.insert("sticker".into(), sticker.into());
        })
    }

    /// Puts a picture that is in the project's folder at the playhead, over the others.
    fn place_picture(
        self: &Arc<Self>,
        dir: &Path,
        file: String,
        px: SizePx,
        change: impl FnOnce(&mut Picture),
    ) -> Reply {
        let id = self.with_session(|s| {
            if s.dir != dir {
                return Err("The project was closed first.".into());
            }
            let doc = s.history.doc();
            let mut item = Picture::new(file, px, s.playhead, doc.duration());
            item.layer = doc.pictures.iter().map(|p| p.layer + 1).max().unwrap_or(0);
            change(&mut item);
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

    /// A video laid over the video (ADR-129).
    fn add_video(self: &Arc<Self>, src: &Path) -> Reply {
        let name = name_of(src);
        self.adding(&name);
        let (id, dir, at) = self.with_session(|s| Ok((s.id, s.dir.clone(), s.playhead)))?;
        let _held = self.one_at_a_time()?;
        let stop = self.stop_sign(id)?;
        sweep(&dir);
        let out = dir.join(ADDING_DIR);
        let mut told = Instant::now();
        let mut progress = |fraction: f64| {
            if told.elapsed() >= PROGRESS_EVERY {
                told = Instant::now();
                let v = json!({ "state": "adding", "name": name, "fraction": fraction });
                self.emit("editor-add", v);
            }
        };
        let mut picture_id = None;
        let added = self
            .write_film(src, &out, &stop, &mut progress)
            .and_then(|video| {
                let (decoder, writers) = (self.platform.decoder(), self.platform.writers());
                film::finish(&*decoder, &*writers, (src, &name), video, &out, &stop)
                    .map_err(|e| e.to_string())
            })
            .and_then(|(film, first, px)| {
                if stop.load(Ordering::SeqCst) {
                    return Err(STOPPED.into());
                }
                let file =
                    sc_core::pictures::copy_asset(&first, &dir).map_err(|e| e.to_string())?;
                self.join_open(id, &dir, |s| {
                    let doc = s.history.doc();
                    let mut item = Picture::new(file, px, at, doc.duration());
                    item.layer = doc.pictures.iter().map(|p| p.layer + 1).max().unwrap_or(0);
                    let from = item.start_tl_ns;
                    picture_id = Some(item.id.clone());
                    join_film(&s.project, doc, s.limits.rec_len_ns, &dir, &film, item)
                        .map(|j| (j, from))
                        .map_err(|e| e.to_string())
                })
            });
        sweep(&dir);
        added.map_err(|e| unless_stopped(e, &stop))?;
        self.added(json!({ "picture": picture_id }))
    }

    /// The pictures of the video `src` as this system records them, in the folder `out`.
    #[cfg(target_os = "macos")]
    fn write_film(
        &self,
        src: &Path,
        out: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(f64),
    ) -> Result<PathBuf, String> {
        use sc_capture_macos::import as clip;
        let info = clip::probe_clip(src).map_err(|e| e.to_string())?;
        let free = self.platform.free_disk_bytes(&self.projects_dir()).ok();
        crate::video_import::room_for(&info, free)?;
        std::fs::create_dir_all(out).map_err(|e| format!("create {}: {e}", out.display()))?;
        let file = out.join("film.mov");
        clip::transcode(src, &info, &file, None, stop, progress).map_err(|e| e.to_string())?;
        Ok(file)
    }

    #[cfg(not(target_os = "macos"))]
    fn write_film(
        &self,
        src: &Path,
        out: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(f64),
    ) -> Result<PathBuf, String> {
        let (decoder, writers) = (self.platform.decoder(), self.platform.writers());
        film::write_video(&*decoder, &*writers, src, out, stop, progress).map_err(|e| e.to_string())
    }

    fn add_music(self: &Arc<Self>, src: &Path) -> Reply {
        self.add_sound(TrackKind::Music, &name_of(src), None, |out, stop| {
            let (decoder, writers) = (self.platform.decoder(), self.platform.writers());
            sound::from_file(&*decoder, &*writers, src, out, stop)
        })
    }

    /// The sound effect `effect` (ADR-131) at the playhead, from the project's own copy when it
    /// has one.
    fn add_effect(self: &Arc<Self>, effect: &str) -> Reply {
        let name = sc_core::sfx::name(effect).ok_or("There is no such sound effect.")?;
        let again = {
            let _held = self.one_at_a_time()?;
            self.with_session(|s| {
                let Some(track) = effect_track(&s.project, &s.dir, effect) else {
                    return Ok(None);
                };
                let at = s.playhead.clamp(0, room_for_sound(s));
                let Some(item) = effect_again(&s.project, track, at) else {
                    return Ok(None);
                };
                let id = item.id.clone();
                s.history.seal();
                s.history
                    .apply(&EditOp::UpsertSound { item }, &s.limits, None)
                    .map_err(|e| e.to_string())?;
                s.history.seal();
                self.doc_changed(s);
                Ok(Some(id))
            })?
        };
        if again.is_some() {
            return self.added(json!({ "sound": again }));
        }
        let at = self.with_session(|s| Ok(s.playhead))?;
        self.add_made(
            name,
            Some(at),
            |out, _| sound::from_effect(&*self.platform.writers(), effect, out),
            |s, dir, sound, at| {
                let (doc, len) = (s.history.doc(), s.limits.rec_len_ns);
                join_effect(&s.project, doc, len, dir, sound, effect, at)
            },
        )
    }

    /// Writes a sound with `make` and puts it at `at_tl`, or where the playhead is now.
    fn add_sound(
        self: &Arc<Self>,
        kind: TrackKind,
        name: &str,
        at_tl: Option<i64>,
        make: impl FnOnce(&Path, &AtomicBool) -> sc_platform::Result<VoiceFile>,
    ) -> Reply {
        self.add_made(name, at_tl, make, |s, dir, sound, at| {
            let (doc, len) = (s.history.doc(), s.limits.rec_len_ns);
            join_sound(&s.project, doc, len, dir, sound, kind, name, at)
        })
    }

    pub(crate) fn add_made(
        self: &Arc<Self>,
        name: &str,
        at_tl: Option<i64>,
        make: impl FnOnce(&Path, &AtomicBool) -> sc_platform::Result<VoiceFile>,
        join: impl FnOnce(&Session, &Path, (&VoiceFile, &Path), i64) -> sc_core::Result<Joined>,
    ) -> Reply {
        self.adding(name);
        let (id, dir, here) = self.with_session(|s| {
            let here = sc_core::sounds::music_start(s.playhead, s.duration());
            Ok((s.id, s.dir.clone(), here))
        })?;
        let _held = self.one_at_a_time()?;
        let stop = self.stop_sign(id)?;
        sweep(&dir);
        let out = dir.join(ADDING_DIR);
        let mut sound_id = None;
        let added = make(&out, &stop)
            .map_err(|e| e.to_string())
            .and_then(|voice| {
                let from = voice
                    .path_in(&out)
                    .ok_or("The sound could not be written.")?;
                self.join_open(id, &dir, |s| {
                    let at = at_tl.unwrap_or(here).clamp(0, room_for_sound(s));
                    let sound = (&voice, from.as_path());
                    let joined = join(s, &dir, sound, at).map_err(|e| e.to_string())?;
                    sound_id = match &joined.op {
                        EditOp::UpsertSound { item } => Some(item.id.clone()),
                        EditOp::PlaceSounds { items, .. } => items.first().map(|s| s.id.clone()),
                        _ => None,
                    };
                    Ok((joined, at))
                })
            });
        sweep(&dir);
        added.map_err(|e| unless_stopped(e, &stop))?;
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
