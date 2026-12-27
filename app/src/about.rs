//! The About window's licenses and the Diagnostics window's self-test.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use crate::core::{Core, Reply};

/// The bundle's `licenses` resource folder (staged in app/gen/licenses), else `None` in a
/// development build, which reads the repository's own files.
fn licenses_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    use tauri::Manager;
    app.path()
        .resource_dir()
        .ok()
        .map(|r| r.join("licenses"))
        .filter(|d| d.is_dir())
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The page the About window links to; App Store review asks for an in-app privacy policy link.
const PRIVACY_POLICY: &str =
    "https://github.com/thtmnisamnstr/simple-capture/blob/main/docs/PRIVACY.md";

#[cfg(not(target_os = "macos"))]
const FFMPEG_LICENSE: &str = "GPL-2.0-or-later";
#[cfg(not(target_os = "macos"))]
const FFMPEG_NOTE: &str = "A separate program the app runs to encode exports, built with x264, x265, SVT-AV1, libvpx, \
     Opus and Vorbis, and with networking turned off. Its complete source code is attached to \
     this version's release on GitHub.";

#[cfg(target_os = "macos")]
const FFMPEG_LICENSE: &str = "LGPL-2.1-or-later";
#[cfg(target_os = "macos")]
const FFMPEG_NOTE: &str = "A separate program the app runs to encode exports, built with SVT-AV1, libvpx, Opus and \
     Vorbis, and with networking turned off. Its complete source code is attached to this \
     version's release on GitHub.";

struct Entry {
    title: &'static str,
    license: &'static str,
    note: &'static str,
    files: Vec<PathBuf>,
    source: bool,
}

fn files_in(dir: &Path, filter: impl Fn(&str) -> bool + Copy) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            v.extend(files_in(&p, filter));
        } else if p.file_name().and_then(|n| n.to_str()).is_some_and(filter) {
            v.push(p);
        }
    }
    v.sort();
    v
}

/// How the names of the license texts of text to speech start (third_party/voice/build.sh).
const VOICE_TEXTS: &[&str] = &[
    "voice-",
    "kokoro-",
    "onnx",
    "abseil-",
    "cpuinfo-",
    "date-",
    "eigen-",
    "flatbuffers-",
    "gsl-",
    "kleidiai-",
    "nlohmann-json-",
    "protobuf-",
    "re2-",
    "safeint-",
];

fn entries(bundled: Option<PathBuf>) -> Vec<Entry> {
    let (app_license, helpers, notices, native) = match &bundled {
        Some(d) => (
            d.join("LICENSE"),
            d.join("helpers"),
            Some(d.join("THIRD_PARTY_RUST.html")),
            d.join("native"),
        ),
        None => (
            repo().join("LICENSE"),
            repo()
                .join("third_party/out")
                .join(sc_helpers::platform_dir_name())
                .join("licenses"),
            None,
            repo().join("third_party/native/all"),
        ),
    };
    let fonts = sc_text::fonts::default_fonts_dir();
    let mut out = vec![Entry {
        title: "simple-capture",
        license: "MIT",
        note: "This app. It never connects to the internet: what you record leaves this computer only when you copy or share it.",
        files: [app_license].into_iter().filter(|p| p.is_file()).collect(),
        source: false,
    }];
    out.push(Entry {
        title: "FFmpeg export helper",
        license: FFMPEG_LICENSE,
        note: FFMPEG_NOTE,
        files: files_in(&helpers, |n| !n.starts_with("gifski")),
        source: true,
    });
    if !cfg!(target_os = "macos") {
        out.push(Entry {
            title: "gifski GIF helper",
            license: "AGPL-3.0-or-later",
            note: "A separate program the app runs to make GIFs, built with libimagequant \
                   (GPL-3.0-or-later) and code from gifsicle (GPL-2.0). Its source code is published with each release.",
            files: files_in(&helpers, |n| n.starts_with("gifski")),
            source: true,
        });
    }
    out.push(Entry {
        title: "Fonts for text overlays",
        license: "OFL-1.1, Apache-2.0",
        note: "Inter, Montserrat, Oswald, Playfair Display, Bebas Neue, Abril Fatface, Pacifico, \
               Caveat, Baloo 2, Tilt Neon, Sedgwick Ave Display, Courier Prime, Special Elite \
               and Noto Color Emoji.",
        files: files_in(&fonts, |n| n.starts_with("LICENSE")),
        source: false,
    });
    out.push(Entry {
        title: "Rust libraries",
        license: "MIT, Apache-2.0, BSD and others",
        note: "Every library compiled into the app, with its license text.",
        files: notices.into_iter().filter(|p| p.is_file()).collect(),
        source: false,
    });
    let voice = |n: &str| VOICE_TEXTS.iter().any(|p| n.starts_with(p));
    out.push(Entry {
        title: "Text to speech",
        license: "Apache-2.0, MIT, MPL-2.0, BSD and others",
        note: "The Kokoro-82M voice, misaki’s word lists, and ONNX Runtime with the libraries in it. \
               voice-NOTICE.txt says which is which, and where Eigen’s source code is.",
        files: files_in(&native, voice),
        source: false,
    });
    out.push(Entry {
        title: "Graphics, text and interface libraries",
        license: "BSD, MIT, FreeType License and others",
        note: "Skia, FreeType, HarfBuzz, ICU, libjpeg-turbo, libpng, zlib, Wuffs, Svelte and \
               others. Portions of this software are copyright © 2026 The FreeType Project \
               (www.freetype.org). All rights reserved. This software is based in part on the \
               work of the Independent JPEG Group.",
        files: files_in(&native, |n| !voice(n)),
        source: false,
    });
    out
}

fn allowed(bundled: Option<PathBuf>, path: &Path) -> bool {
    entries(bundled)
        .iter()
        .flat_map(|e| e.files.iter())
        .any(|f| f == path)
}

/// One of the license files the About window lists.
pub fn is_license_file(app: &tauri::AppHandle, path: &Path) -> bool {
    allowed(licenses_dir(app), path)
}

impl Core {
    pub fn app_action(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        match action {
            "about" => Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "licenses": entries(licenses_dir(&self.app)).iter().map(|e| json!({
                    "title": e.title,
                    "license": e.license,
                    "note": e.note,
                    "source": e.source,
                    "files": e.files.iter().map(|f| json!({
                        "name": f.file_name().map(|n| n.to_string_lossy().into_owned()),
                        "path": f,
                        "html": f.extension().is_some_and(|x| x == "html"),
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })),
            "license_text" => {
                let path = PathBuf::from(
                    args.get("path")
                        .and_then(Value::as_str)
                        .ok_or("missing argument \"path\"")?,
                );
                if !is_license_file(&self.app, &path) {
                    return Err("not a license file".into());
                }
                std::fs::read_to_string(&path)
                    .map(Value::String)
                    .map_err(|e| e.to_string())
            }
            "diagnostics_run" => self.diagnostics_run(),
            a if a.starts_with("notes") => self.notes_action(a, args),
            "pause" => self.pause_recording(),
            "resume" => self.resume_recording(),
            "recording_devices" => self.recording_devices(),
            "switch_device" => {
                let text = |k: &str| args[k].as_str().ok_or(format!("switch_device needs {k}"));
                self.switch_device(text("kind")?, text("id")?)
            }
            "restart" => self.restart_recording(),
            "cancel_countdown" => self.cancel_countdown(),
            #[cfg(target_os = "macos")]
            "open_iphone_mirroring" => {
                match sc_capture_macos::workspace::open_app("com.apple.ScreenContinuity") {
                    Ok(()) => Ok(Value::Null),
                    Err(sc_platform::Error::NotFound(_)) => {
                        Err("iPhone Mirroring needs macOS 15 or later".into())
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            "open_privacy_policy" => crate::core::open_url(PRIVACY_POLICY).map(|()| Value::Null),
            "open_source_release" => crate::core::open_url(concat!(
                "https://github.com/thtmnisamnstr/simple-capture/releases/tag/v",
                env!("CARGO_PKG_VERSION")
            ))
            .map(|()| Value::Null),
            "tray_item" => crate::tray::on_item(
                self,
                args.get("id")
                    .and_then(Value::as_str)
                    .ok_or("missing argument \"id\"")?,
            ),
            "rec_status" => Ok(json!({
                "paused": self.is_paused(),
                "elapsed_ns": self.elapsed_ns(),
            })),
            "library" => {
                let root = self.projects_dir();
                let (items, one_id_twice) = crate::library::scan(&root);
                if one_id_twice {
                    self.separate_ids(&root);
                }
                Ok(json!({
                    "root": root,
                    "free_bytes": self.platform.free_disk_bytes(&root).ok(),
                    "items": items,
                }))
            }
            "library_trash" => {
                let dir = self.library_dir(args)?;
                if self.editor_dir().as_deref() == Some(dir.as_path()) {
                    self.editor_close_then(false)?;
                    self.hide_window("editor");
                }
                self.platform
                    .desktop()
                    .trash(&dir)
                    .map_err(|e| e.to_string())?;
                self.emit("library-changed", json!({}));
                Ok(Value::Null)
            }
            "shortcuts" => Ok(self.shortcuts_state()),
            "shortcut_set" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("missing argument \"id\"")?;
                let keys = args.get("keys").and_then(Value::as_str).unwrap_or("");
                self.set_shortcut(id, keys)
            }
            "shortcuts_pause" => {
                let paused = args.get("paused").and_then(Value::as_bool).unwrap_or(false);
                self.pause_shortcuts(paused)
            }
            "library_item" => {
                let dir = self.library_dir(args)?;
                serde_json::to_value(crate::library::summarize(&dir)).map_err(|e| e.to_string())
            }
            "library_rename" => {
                let dir = self.library_dir(args)?;
                let title = args
                    .get("title")
                    .and_then(Value::as_str)
                    .ok_or("missing argument \"title\"")?;
                let to = self.rename_recording(&dir, title)?;
                Ok(json!({ "dir": to }))
            }
            "library_duplicate" => {
                let dir = self.library_dir(args)?;
                if self.editor_dir().as_deref() == Some(&dir) {
                    self.editor_save_now();
                }
                let to = crate::library::duplicate(&self.projects_dir(), &dir)?;
                self.emit("library-changed", json!({}));
                Ok(json!({ "dir": to }))
            }
            "library_import" => self.library_import(),
            #[cfg(target_os = "macos")]
            "library_import_video" => self.import_video_choose(),
            #[cfg(target_os = "macos")]
            "library_import_video_cancel" => self.import_video_cancel(),
            "library_share" => {
                let dir = self.library_dir(args)?;
                self.share_path(&dir, args)
            }
            "share_file" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("missing argument \"path\"")?;
                let path = std::path::Path::new(path);
                if !path.is_file() {
                    return Err(format!("{} is not a file", path.display()));
                }
                self.share_path(path, args)
            }
            a if crate::link::ACTIONS.contains(&a) => self.link_action(a, args),
            a if crate::icloud::ACTIONS.contains(&a) => self.cloud_action(a, args),
            "library_export" => {
                let dir = self.library_dir(args)?;
                self.editor_open(&dir)?;
                self.emit("editor-export-sheet", json!({}));
                Ok(Value::Null)
            }
            other => Err(format!("unknown app action {other:?}")),
        }
    }

    pub(crate) fn library_dir(&self, args: &Value) -> Result<PathBuf, String> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or("missing argument \"name\"")?;
        let dir = crate::library::project_in(&self.projects_dir(), name)
            .ok_or("no such recording in the library")?;
        // A folder whose project does not load is still listed (unreadable) and can be trashed.
        let recording = sc_core::project::ProjectV1::load(&dir)
            .is_ok_and(|p| p.state == sc_core::project::ProjectState::Recording);
        if recording && self.phase().is_recording() {
            return Err("This recording is still in progress.".into());
        }
        Ok(dir)
    }

    /// "Add from folder…": the person picks a `.sc` folder, which is copied into the Library
    /// through `.sc-incoming` and landed (`import::import_folder`). `null` when they cancel.
    fn library_import(&self) -> Reply {
        let (tx, rx) = std::sync::mpsc::channel();
        self.platform.desktop().choose_folder(Box::new(move |p| {
            let _ = tx.send(p);
        }));
        let Some(src) = rx
            .recv()
            .map_err(|_| "the folder chooser went away".to_string())?
        else {
            return Ok(Value::Null);
        };
        let root = self.projects_dir();
        let free = self.platform.free_disk_bytes(&root).ok();
        let dir = crate::document::import_package(&src, &root, free)?;
        self.emit("library-changed", json!({}));
        Ok(json!({ "dir": dir }))
    }

    fn diagnostics_run(self: &Arc<Self>) -> Reply {
        if self.phase().is_recording() {
            return Err("Stop the recording first.".into());
        }
        if self.diagnostics_busy.swap(true, Ordering::SeqCst) {
            return Err("The self-test is already running.".into());
        }
        let core = self.clone();
        let spawned = std::thread::Builder::new()
            .name("self-test".into())
            .spawn(move || {
                let o = sc_diagnostics::run(core.platform.clone(), &mut |l| {
                    core.emit("diagnostics-line", json!({ "line": l }));
                });
                let report = sc_diagnostics::write_report(
                    &o,
                    &core.data_dir.join("self-test"),
                    &*core.platform,
                );
                core.emit(
                    "diagnostics-done",
                    json!({
                        "passed": o.passed,
                        "failed": o.failed,
                        "skipped": o.skipped,
                        "text": o.text,
                        "report": report.as_ref().ok(),
                        "error": report.as_ref().err().map(ToString::to_string),
                    }),
                );
                core.diagnostics_busy.store(false, Ordering::SeqCst);
            });
        if let Err(e) = spawned {
            self.diagnostics_busy.store(false, Ordering::SeqCst);
            return Err(e.to_string());
        }
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_license_is_listed() {
        let tmp = std::env::temp_dir().join(format!("sc-about-{}", sc_core::ids::new_id()));
        let mut names = vec![
            "LICENSE",
            "THIRD_PARTY_RUST.html",
            "helpers/ffmpeg/ffmpeg-LICENSE.md",
            "native/skia-LICENSE",
            "native/freetype-FTL.TXT",
            "native/voice-NOTICE.txt",
            "native/onnxruntime-LICENSE",
        ];
        if !cfg!(target_os = "macos") {
            names.push("helpers/gifski/gifski-LICENSE");
            names.push("helpers/gifski/gifski-dependencies.txt");
            names.push("helpers/gifski/gifski-gifsicle-NOTICE.txt");
        }
        for n in names {
            let path = tmp.join(n);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "text").unwrap();
            assert!(allowed(Some(tmp.clone()), &path), "{n}");
        }
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
