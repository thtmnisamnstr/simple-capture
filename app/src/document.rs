//! Sending with AirDrop and the share sheet (ADR-077). A `.sc` project folder is a document
//! package (`com.simplecapture.project`, declared in app/macos/Info.bundle.plist), so Finder,
//! AirDrop and Messages treat it as one item. Opening one (double-click, or AirDrop's "Open")
//! copies it into the Library the way "Add from folder…" does; it is never overwritten or
//! merged. "Share…" shows the system share menu for a Library project or an exported file. Off
//! the Mac the share actions answer `{"available": false}` and nothing opens packages.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::core::{Core, Reply, lock};

const SHARE_WINDOWS: [&str; 2] = ["library", "editor"];

/// Packages opened before the app finished starting; handled at `Ready`.
static PENDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// `.scpair` files (ADR-078): a pairing code as a tiny file, AirDropped from another device.
pub const PAIR_EXTENSION: &str = "scpair";
const PAIR_FILE_MAX: u64 = 4096;

/// The pairing code files among opened paths.
pub fn pair_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(PAIR_EXTENSION))
        })
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= PAIR_FILE_MAX))
        .cloned()
        .collect()
}

/// A `.scpair` file's code text (UTF-8, as both apps write it), trimmed.
pub fn read_pair_file(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| "This pairing code can't be read.".to_string())?;
    let code = text.trim();
    if code.is_empty() || code.len() > 600 || code.chars().any(char::is_control) {
        return Err("This file is not a pairing code.".into());
    }
    Ok(code.to_owned())
}

/// Who showed the code in an opened `.scpair` file: the name inside `SCPAIR1…`/`SCPAIR2…` text
/// (its fourth part, base64url UTF-8), else the file's `Pair with <name>` name.
pub fn pair_file_name(path: &Path, code: &str) -> Option<String> {
    let inside = code
        .split('.')
        .nth(3)
        .filter(|_| code.starts_with("SCPAIR"))
        .and_then(base64url)
        .and_then(|b| String::from_utf8(b).ok());
    let named = || {
        path.file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("Pair with "))
            .map(str::to_owned)
    };
    inside
        .or_else(named)
        .map(|n| {
            n.chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect::<String>()
        })
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
}

pub(crate) fn base64url(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// What `link-pair-ask` carries for an opened `.scpair` file (ADR-082): the Library asks
/// "Pair with “<name>”?" and only Pair hands `code` to Enter a Code.
pub fn pair_ask(path: &Path) -> Result<Value, String> {
    let code = read_pair_file(path)?;
    let name = pair_file_name(path, &code);
    Ok(json!({ "name": name, "code": code }))
}

/// Writes the shown code as `Pair with <name>.scpair` in `<cache>/pairing/`, replacing any
/// earlier code file there, for the share menu.
pub fn write_pair_file(cache: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let dir = cache.join("pairing");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | ':' | '\\') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim();
    let file = dir.join(format!(
        "Pair with {}.{PAIR_EXTENSION}",
        if clean.is_empty() {
            "simple-capture"
        } else {
            clean
        }
    ));
    std::fs::write(&file, text).map_err(|e| format!("write {}: {e}", file.display()))?;
    Ok(file)
}

pub fn packages(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|p| sc_core::folder::is_project_dir(p))
        .collect()
}

/// Copies the project package `src` into the Library at `root` through `.sc-incoming` and lands
/// it (`import::import_folder`, the "Add from folder…" path): `total × 1.1` must fit in `free`
/// when known; never overwrites; "Already on this Mac" when that copy is already there.
pub fn import_package(src: &Path, root: &Path, free: Option<u64>) -> Result<PathBuf, String> {
    let need = crate::import::project_bytes(src)?;
    if let Some(free) = free
        && need.saturating_add(need / 10) > free
    {
        return Err("There isn't enough free space for this recording.".into());
    }
    crate::import::sweep(root);
    crate::import::import_folder(src, root)
}

/// `src` as a folder of the Library at `root`, when that is where it is.
pub fn in_library(src: &Path, root: &Path) -> Option<PathBuf> {
    let src = std::fs::canonicalize(src).ok()?;
    let inside = src.parent()? == std::fs::canonicalize(root).ok()?;
    inside.then(|| Some(root.join(src.file_name()?)))?
}

/// `RunEvent::Opened`: the files macOS asked the app to open.
pub fn opened(app: &tauri::AppHandle, paths: Vec<PathBuf>) {
    use tauri::Manager;
    let codes = pair_files(&paths);
    let found = packages(paths);
    if found.is_empty() && codes.is_empty() {
        return;
    }
    match app.try_state::<Arc<Core>>() {
        Some(core) => {
            let core = core.inner().clone();
            std::thread::spawn(move || {
                if !found.is_empty() {
                    core.open_packages(&found);
                }
                if let Some(code) = codes.last() {
                    core.open_pair_file(code);
                }
            });
        }
        None => {
            let mut pending = lock(&PENDING);
            pending.extend(found);
            pending.extend(codes);
        }
    }
}

pub fn flush(app: &tauri::AppHandle) {
    let waiting = std::mem::take(&mut *lock(&PENDING));
    if !waiting.is_empty() {
        opened(app, waiting);
    }
}

pub fn share_args(args: &Value) -> Result<(String, f64, f64), String> {
    let window = args
        .get("window")
        .and_then(Value::as_str)
        .ok_or("missing argument \"window\"")?;
    if !SHARE_WINDOWS.contains(&window) {
        return Err(format!(
            "argument \"window\": {window:?} has no Share button"
        ));
    }
    let num = |k: &str| {
        args.get(k)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or(format!("argument {k:?}: not a position"))
    };
    Ok((window.to_owned(), num("x")?, num("y")?))
}

impl Core {
    /// An opened `.scpair` file: the Library asks "Pair with “<name>”?" first (ADR-082); Pair
    /// opens Your Devices and listens for the device that showed the code, as "Enter a Code…"
    /// does with typed text (ADR-078).
    pub fn open_pair_file(self: &Arc<Self>, path: &Path) {
        let ask = pair_ask(path);
        if let Err(e) = self.show_window("library", true) {
            tracing::warn!("show the Library: {e}");
        }
        match ask {
            Ok(v) => self.emit("link-pair-ask", v),
            Err(e) => {
                tracing::warn!("open a pairing code file: {e}");
                self.emit("link-show", json!({ "error": e }));
            }
        }
    }

    /// Opens a recording that is in the Library in the editor. Any other lands in the Library,
    /// which is shown and told of each with `library-opened` (`{dir}` or `{path, error}`).
    pub fn open_packages(self: &Arc<Self>, paths: &[PathBuf]) {
        let root = self.projects_dir();
        let mut show = false;
        for src in paths {
            if let Some(dir) = in_library(src, &root) {
                if let Err(e) = self.editor_open(&dir) {
                    tracing::warn!(path = %src.display(), "open a project package: {e}");
                    self.emit("library-opened", json!({ "path": src, "error": e }));
                    show = true;
                }
                continue;
            }
            show = true;
            let free = self.platform.free_disk_bytes(&root).ok();
            match import_package(src, &root, free) {
                Ok(dir) => {
                    self.emit("library-changed", json!({}));
                    self.emit("library-opened", json!({ "dir": dir }));
                }
                Err(e) => {
                    tracing::warn!(path = %src.display(), "open a project package: {e}");
                    self.emit("library-opened", json!({ "path": src, "error": e }));
                }
            }
        }
        if show && let Err(e) = self.show_window("library", true) {
            tracing::warn!("show the Library: {e}");
        }
    }

    /// Share…: the system share menu for `path` under the button at `x, y` in `window`.
    pub fn share_path(&self, path: &Path, args: &Value) -> Reply {
        let (window, x, y) = share_args(args)?;
        if !path.is_absolute() || !path.exists() {
            return Err(format!("{} is not there any more", path.display()));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, x, y);
            Ok(crate::link::unavailable())
        }
        #[cfg(target_os = "macos")]
        {
            use tauri::Manager;
            let _ = crate::sandbox::reach_export_folder(&self.data_dir, path);
            let w = self
                .app
                .get_webview_window(&window)
                .ok_or("that window is not open")?;
            let raw = w.ns_window().map_err(|e| e.to_string())? as usize;
            let scale = w.scale_factor().map_err(|e| e.to_string())?;
            let height = f64::from(w.inner_size().map_err(|e| e.to_string())?.height) / scale;
            let p = path.to_string_lossy().into_owned();
            w.run_on_main_thread(move || unsafe {
                crate::objc::show_share_picker(raw as *mut std::ffi::c_void, &p, x, y, height)
            })
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_core::project::{ProjectState, ProjectV1};

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tmp(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("sc-doc-{name}-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(&d).expect("tmp");
        Tmp(d)
    }

    fn package(dir: &Path, id: &str) {
        std::fs::create_dir_all(dir.join("tracks")).expect("tracks");
        let mut p = ProjectV1::new_recording(
            id.into(),
            "From my iPhone".into(),
            "2026-12-03T10:00:00-08:00".into(),
            "0.1.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        p.state = ProjectState::Finalized;
        p.save(dir).expect("save");
    }

    #[test]
    fn an_opened_package_lands_in_the_library_once_and_stays_where_it_was() {
        let downloads = tmp("downloads");
        let library = tmp("library");
        let src = downloads.0.join("From my iPhone.sc");
        package(&src, "0f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b");
        std::fs::write(downloads.0.join("notes.txt"), b"x").expect("file");
        let found = packages([
            src.clone(),
            downloads.0.join("notes.txt"),
            downloads.0.join("missing.sc"),
            downloads.0.clone(),
        ]);
        assert_eq!(found, vec![src.clone()]);

        let dir = import_package(&src, &library.0, None).expect("lands");
        assert_eq!(dir.parent(), Some(library.0.as_path()));
        let p = ProjectV1::load(&dir).expect("loads");
        assert_eq!(p.id, "0f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b");
        assert!(src.join("project.json").is_file(), "the original stays");
        assert_eq!(crate::library::list(&library.0).len(), 1);

        assert_eq!(
            import_package(&src, &library.0, None),
            Err(crate::import::ALREADY_HERE.into()),
            "never twice, never overwritten"
        );
        assert_eq!(crate::library::list(&library.0).len(), 1);
        assert!(
            import_package(&src, &library.0, Some(0))
                .expect_err("no room")
                .contains("free space")
        );
    }

    #[test]
    fn a_recording_in_the_library_is_known_by_its_folder() {
        let library = tmp("in-library");
        let dir = library.0.join("One.sc");
        package(&dir, "0f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b");
        let there = Some(dir.clone());
        assert_eq!(in_library(&dir, &library.0), there);
        #[cfg(unix)]
        {
            let link = tmp("in-library-link").0.with_extension("link");
            std::os::unix::fs::symlink(&library.0, &link).expect("link");
            assert_eq!(in_library(&link.join("One.sc"), &library.0), there);
            let _ = std::fs::remove_file(&link);
        }
        package(
            &dir.join("inside.sc"),
            "1f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b",
        );
        assert_eq!(in_library(&dir.join("inside.sc"), &library.0), None);
        assert_eq!(in_library(&tmp("elsewhere").0, &library.0), None);
        assert_eq!(in_library(&library.0.join("gone.sc"), &library.0), None);
    }

    #[test]
    fn pairing_code_files_are_read_and_written_as_the_phone_does() {
        let d = tmp("pair");
        let text = "SCPAIR2.7KQ4MX2D9P.89abcdef.QWRh4oCZcyBNYWM";
        let file = write_pair_file(&d.0, "Ada’s Mac/mini", text).expect("write");
        assert_eq!(
            file.file_name().and_then(|n| n.to_str()),
            Some("Pair with Ada’s Mac-mini.scpair")
        );
        assert_eq!(read_pair_file(&file), Ok(text.into()));
        let again = write_pair_file(&d.0, "", "7KQ4M-X2D9P").expect("again");
        assert!(!file.exists(), "one code file at a time");
        assert_eq!(
            again.file_name().and_then(|n| n.to_str()),
            Some("Pair with simple-capture.scpair")
        );

        std::fs::write(d.0.join("big.scpair"), vec![b'A'; 5000]).expect("big");
        std::fs::write(d.0.join("empty.scpair"), b" \n").expect("empty");
        std::fs::write(d.0.join("code.txt"), text).expect("txt");
        let found = pair_files(&[
            again.clone(),
            d.0.join("big.scpair"),
            d.0.join("code.txt"),
            d.0.join("missing.scpair"),
            d.0.join("empty.scpair"),
        ]);
        assert_eq!(found, vec![again.clone(), d.0.join("empty.scpair")]);
        assert!(read_pair_file(&d.0.join("empty.scpair")).is_err());
        assert!(packages([again]).is_empty(), "a code file is not a project");
    }

    /// ADR-082: an opened code file is not paired at once; the Library asks with this name.
    #[test]
    fn an_opened_code_file_asks_with_the_name_of_who_showed_it() {
        let d = tmp("ask");
        let file = write_pair_file(
            &d.0,
            "Ada’s Mac",
            "SCPAIR2.7KQ4MX2D9P.89abcdef.QWRh4oCZcyBNYWM",
        )
        .expect("write");
        assert_eq!(
            pair_ask(&file),
            Ok(
                json!({ "name": "Ada’s Mac", "code": "SCPAIR2.7KQ4MX2D9P.89abcdef.QWRh4oCZcyBNYWM" })
            )
        );
        let typed = write_pair_file(&d.0, "Bob’s iPad", "7KQ4M-X2D9P").expect("write");
        assert_eq!(pair_ask(&typed).expect("ask")["name"], "Bob’s iPad");
        let bare = d.0.join("code.scpair");
        std::fs::write(&bare, "SCPAIR2.7KQ4MX2D9P.89abcdef.!!").expect("write");
        assert_eq!(pair_ask(&bare).expect("ask")["name"], Value::Null);
        assert_eq!(
            base64url("QWRh4oCZcyBNYWM").as_deref(),
            Some("Ada’s Mac".as_bytes())
        );
        assert_eq!(base64url("YQ=="), Some(b"a".to_vec()));
        assert!(pair_ask(&d.0.join("missing.scpair")).is_err());
    }

    #[test]
    fn share_arguments_are_checked() {
        assert_eq!(
            share_args(&json!({ "window": "library", "x": 10.5, "y": 300 })),
            Ok(("library".into(), 10.5, 300.0))
        );
        for bad in [
            json!({ "x": 1, "y": 1 }),
            json!({ "window": "panel", "x": 1, "y": 1 }),
            json!({ "window": "editor", "x": -1, "y": 1 }),
            json!({ "window": "editor", "x": 1 }),
        ] {
            assert!(share_args(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_bundle_declares_the_project_package() {
        let plist = include_str!("../macos/Info.bundle.plist").replace("\r\n", "\n");
        for want in [
            "<string>com.simplecapture.project</string>",
            "<string>com.apple.package</string>",
            "<string>public.composite-content</string>",
            "<string>simple-capture project</string>",
            "<key>LSHandlerRank</key>\n            <string>Owner</string>",
            "<key>CFBundleTypeRole</key>\n            <string>Editor</string>",
            "<key>public.filename-extension</key>\n                <array>\n                    <string>sc</string>",
            "<string>com.simplecapture.pairing</string>",
            "<string>public.data</string>",
            "<key>public.filename-extension</key>\n                <array>\n                    <string>scpair</string>",
            "<key>CFBundleTypeRole</key>\n            <string>Viewer</string>",
        ] {
            assert!(plist.contains(want), "Info.bundle.plist lacks {want}");
        }
    }
}
