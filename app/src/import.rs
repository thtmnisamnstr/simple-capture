//! Projects copied into the Library from elsewhere (IOS_PLAN D5.2 and G.5 "Landing on the Mac"):
//! the files wait in `<Library>/.sc-incoming/<id>.part/` until they check out, then the folder
//! is moved into the Library with one rename. Nothing is ever overwritten or merged.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sc_core::folder::LocalDateTime;
use sc_core::project::ProjectV1;
use serde_json::json;

use crate::library::INCOMING;

pub const PART_SUFFIX: &str = ".part";

/// A `.part` folder untouched for this long is left over from an abandoned copy.
pub const STALE_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What [`land`] answers when the same copy of the project is already in the Library.
pub const ALREADY_HERE: &str = "Already on this Mac";

/// The bookkeeping file a device-link pull keeps inside a `.part` folder; deleted before landing.
const MANIFEST: &str = ".manifest.json";

/// Where a landed project came from, written to its project.json as `imported_from`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The phone's device id; `None` for a folder added with "Add from folder…".
    pub device_id: Option<String>,
    /// The G.5 `rev` of the files as they arrived.
    pub rev: String,
}

/// `<root>/.sc-incoming/<id>.part`, or `None` when `id` is not a plain name.
pub fn part_dir(root: &Path, id: &str) -> Option<PathBuf> {
    let plain = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| root.join(INCOMING).join(format!("{id}{PART_SUFFIX}")))
}

/// The files of a project that are copied (G.5 "Files sent"): every regular file except
/// `thumbs/**` and any path with a segment that starts with a dot (`.lock` among them), as
/// `/`-separated relative paths, sorted.
pub fn project_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let rd = std::fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
        for e in rd {
            let e = e.map_err(|e| format!("read {}: {e}", dir.display()))?;
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') || (rel.is_empty() && name == "thumbs") {
                continue;
            }
            let path = e.path();
            let child = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                walk(&path, &child, out)?;
            } else if meta.is_file() {
                out.push((child, path));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// The G.5 `rev` of a project folder: the lowercase hex SHA-256 of the lines
/// `path\0bytes\0sha256\n`, sorted by path.
pub fn rev(dir: &Path) -> Result<String, String> {
    let mut lines = Vec::new();
    for (rel, path) in project_files(dir)? {
        let bytes = std::fs::metadata(&path)
            .map_err(|e| format!("read {}: {e}", path.display()))?
            .len();
        let sha = sc_core::sha::sha256_file(&path).map_err(|e| e.to_string())?;
        lines.extend_from_slice(format!("{rel}\0{bytes}\0{sha}\n").as_bytes());
    }
    Ok(sc_core::sha::sha256_bytes(&lines))
}

/// Total size of [`project_files`].
pub fn project_bytes(dir: &Path) -> Result<u64, String> {
    Ok(project_files(dir)?
        .iter()
        .filter_map(|(_, p)| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum())
}

/// The wall-clock time at the start of an RFC 3339 `created_at` (`YYYY-MM-DDTHH:MM:SS…`), which
/// is what a recording's folder name shows; `None` when it does not parse.
fn created_local(created_at: &str) -> Option<LocalDateTime> {
    let b = created_at.as_bytes();
    let shape = b.len() >= 19
        && b[4] == b'-'
        && b[7] == b'-'
        && (b[10] == b'T' || b[10] == b' ')
        && b[13] == b':'
        && b[16] == b':';
    if !shape {
        return None;
    }
    let n = |r: std::ops::Range<usize>| created_at.get(r)?.parse::<u32>().ok();
    let t = LocalDateTime {
        y: i32::try_from(n(0..4)?).ok()?,
        mo: u8::try_from(n(5..7)?).ok()?,
        d: u8::try_from(n(8..10)?).ok()?,
        h: u8::try_from(n(11..13)?).ok()?,
        mi: u8::try_from(n(14..16)?).ok()?,
        s: u8::try_from(n(17..19)?).ok()?,
        offset_min: 0,
    };
    let valid =
        (1..=12).contains(&t.mo) && (1..=31).contains(&t.d) && t.h < 24 && t.mi < 60 && t.s < 61;
    valid.then_some(t)
}

/// One entry per Library project that is the project `key` (its `id`, or its
/// `imported_from.project_id`, is `key`): the `rev` it was imported at, `None` when unknown.
fn already(root: &Path, key: &str) -> Vec<Option<String>> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n != INCOMING))
        .filter(|p| sc_core::folder::is_project_dir(p))
        .filter_map(|p| ProjectV1::load(&p).ok())
        .filter_map(|p| {
            let from = p.extra.get("imported_from");
            let from_id = from
                .and_then(|f| f.get("project_id"))
                .and_then(|v| v.as_str());
            let from_rev = from.and_then(|f| f.get("rev")).and_then(|v| v.as_str());
            if from_id == Some(key) {
                Some(from_rev.map(str::to_owned))
            } else if p.id == key {
                Some(None)
            } else {
                None
            }
        })
        .collect()
}

/// [`land`]'s duplicate keys for every Library project, read once: `imported_from.project_id`
/// with its `rev`, and the project's own `id` (no `rev`) when that differs.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn library_copies(root: &Path) -> std::collections::HashMap<String, Vec<Option<String>>> {
    let mut out: std::collections::HashMap<String, Vec<Option<String>>> =
        std::collections::HashMap::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return out;
    };
    for p in rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n != INCOMING))
        .filter(|p| sc_core::folder::is_project_dir(p))
        .filter_map(|p| ProjectV1::load(&p).ok())
    {
        let from = p.extra.get("imported_from");
        let from_id = from
            .and_then(|f| f.get("project_id"))
            .and_then(|v| v.as_str());
        let from_rev = from.and_then(|f| f.get("rev")).and_then(|v| v.as_str());
        if let Some(id) = from_id {
            out.entry(id.to_owned())
                .or_default()
                .push(from_rev.map(str::to_owned));
        }
        if from_id != Some(p.id.as_str()) {
            out.entry(p.id.clone()).or_default().push(None);
        }
    }
    out
}

/// `"same"` when [`land`] would answer [`ALREADY_HERE`], `"other"` when it would land a new copy.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn on_mac(
    copies: &std::collections::HashMap<String, Vec<Option<String>>>,
    id: &str,
    rev: Option<&str>,
) -> Option<&'static str> {
    let here = copies.get(id)?;
    if rev.is_some_and(|r| here.iter().any(|h| h.as_deref() == Some(r))) {
        Some("same")
    } else {
        Some("other")
    }
}

/// Lands the project in `part` into the Library at `root`. It must load and have every track
/// file. When the Library already holds the project (same `id` or `imported_from.project_id`)
/// at the same `rev` the answer is [`ALREADY_HERE`]; at another or an unknown `rev` the copy
/// gets a fresh `id`. Writes `imported_from{device_id, project_id, rev}`, then renames `part`
/// into `root` under a name made the way [`sc_core::folder::create_project_dir`] makes one, and
/// returns that folder. On an error `part` stays where it is.
pub fn land(part: &Path, root: &Path, from: &Origin) -> Result<PathBuf, String> {
    let mut p = ProjectV1::load(part).map_err(|e| format!("This recording can't be read: {e}"))?;
    let missing = p.missing_files(part);
    if !missing.is_empty() {
        return Err(format!(
            "This recording is missing files: {}",
            missing.join(", ")
        ));
    }
    let key = p.id.clone();
    let here = already(root, &key);
    if here.iter().any(|r| r.as_deref() == Some(from.rev.as_str())) {
        return Err(ALREADY_HERE.into());
    }
    if !here.is_empty() {
        p.id = sc_core::ids::new_id();
    }
    p.extra.insert(
        "imported_from".into(),
        json!({ "device_id": from.device_id, "project_id": key, "rev": from.rev }),
    );
    match std::fs::remove_file(part.join(MANIFEST)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("remove {}: {e}", part.join(MANIFEST).display())),
    }
    p.save(part).map_err(|e| e.to_string())?;
    let t = created_local(&p.created_at).unwrap_or_else(LocalDateTime::now);
    for _ in 0..8 {
        let dir =
            sc_core::folder::create_project_dir(root, &t, &p.title).map_err(|e| e.to_string())?;
        std::fs::remove_dir(&dir).map_err(|e| format!("clear {}: {e}", dir.display()))?;
        match std::fs::rename(part, &dir) {
            Ok(()) => {
                sc_core::fsio::fsync_dir(root).map_err(|e| e.to_string())?;
                return Ok(dir);
            }
            Err(_) if dir.exists() => continue,
            Err(e) => return Err(format!("move into the Library: {e}")),
        }
    }
    Err("no free folder name in the Library".into())
}

/// The newest modification time of `dir` and everything inside it.
fn newest_change(dir: &Path) -> Option<SystemTime> {
    let mut newest = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        let t = if meta.is_dir() {
            newest_change(&e.path())
        } else {
            meta.modified().ok()
        };
        newest = newest.max(t);
    }
    newest
}

/// Deletes the `.part` folders in `<root>/.sc-incoming` that nothing has changed for
/// [`STALE_AFTER`]; returns how many.
pub fn sweep(root: &Path) -> usize {
    sweep_older_than(root, STALE_AFTER)
}

fn sweep_older_than(root: &Path, age: Duration) -> usize {
    let Ok(rd) = std::fs::read_dir(root.join(INCOMING)) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0;
    for e in rd.flatten() {
        let path = e.path();
        let part = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(PART_SUFFIX))
            && e.file_type().is_ok_and(|t| t.is_dir());
        if !part {
            continue;
        }
        let idle = newest_change(&path)
            .and_then(|t| now.duration_since(t).ok())
            .unwrap_or(Duration::ZERO);
        if idle < age {
            continue;
        }
        match std::fs::remove_dir_all(&path) {
            Ok(()) => {
                tracing::info!(path = %path.display(), "swept stale incoming project");
                removed += 1;
            }
            Err(e) => tracing::warn!(path = %path.display(), "sweep incoming: {e}"),
        }
    }
    removed
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// Deletes the entries of `dir` (files or folders) that nothing has changed for `age`; returns
/// how many.
pub fn sweep_entries(dir: &Path, age: Duration) -> usize {
    let now = SystemTime::now();
    let mut removed = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let idle = newest_change(&path)
            .and_then(|t| now.duration_since(t).ok())
            .unwrap_or(Duration::ZERO);
        if idle < age {
            continue;
        }
        let gone = if e.file_type().is_ok_and(|t| t.is_dir()) {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match gone {
            Ok(()) => {
                tracing::info!(path = %path.display(), "swept stale link staging");
                removed += 1;
            }
            Err(e) => tracing::warn!(path = %path.display(), "sweep link staging: {e}"),
        }
    }
    removed
}

/// "Add from folder…": copies the project folder `src` into `.sc-incoming/<id>.part/` in the
/// Library at `root`, then [`land`]s it. The `.part` folder is deleted when anything fails.
pub fn import_folder(src: &Path, root: &Path) -> Result<PathBuf, String> {
    if !sc_core::folder::is_project_dir(src) {
        return Err("Choose a recording folder: its name ends in .sc.".into());
    }
    let inside = match (std::fs::canonicalize(src), std::fs::canonicalize(root)) {
        (Ok(s), Ok(r)) => s.starts_with(r),
        _ => false,
    };
    if inside {
        return Err("This recording is already in the Library.".into());
    }
    let p = ProjectV1::load(src).map_err(|e| format!("This recording can't be read: {e}"))?;
    let part = part_dir(root, &p.id).ok_or("This recording's id is not valid.")?;
    if part.exists() {
        std::fs::remove_dir_all(&part).map_err(|e| format!("clear {}: {e}", part.display()))?;
    }
    let landed = copy_files(src, &part).and_then(|()| {
        let rev = rev(&part)?;
        land(
            &part,
            root,
            &Origin {
                device_id: None,
                rev,
            },
        )
    });
    if landed.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    landed
}

fn copy_files(src: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("create {}: {e}", to.display()))?;
    for (rel, from) in project_files(src)? {
        let dest = rel.split('/').fold(to.to_path_buf(), |p, s| p.join(s));
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        std::fs::copy(&from, &dest).map_err(|e| format!("copy {rel}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_core::project::{ProjectState, TrackKind};
    use serde_json::Value;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            let d = std::env::temp_dir().join(format!("sc-import-{}", sc_core::ids::new_id()));
            std::fs::create_dir_all(&d).expect("scratch");
            Scratch(d)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const CREATED: &str = "2026-11-30T09:05:07-08:00";

    fn project(dir: &Path, id: &str, track_bytes: &[u8]) {
        std::fs::create_dir_all(dir.join("tracks")).expect("tracks");
        let mut p = ProjectV1::new_recording(
            id.into(),
            "From the phone".into(),
            CREATED.into(),
            "0.1.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        p.state = ProjectState::Finalized;
        p.recording.tracks.push(
            serde_json::from_value(json!({
                "id": "screen-000", "kind": TrackKind::Screen, "file": "tracks/screen-000.mov",
                "container": "mov_fragmented", "codec": "hevc", "first_sample_offset_ns": 0,
                "duration_ns": 2_000_000_000_i64, "fragment_interval_s": 1.0,
                "health": { "frames": 60, "dropped": 0, "writer_not_ready": 0, "gaps": [] }
            }))
            .expect("track"),
        );
        p.save(dir).expect("save");
        std::fs::write(dir.join("tracks/screen-000.mov"), track_bytes).expect("track file");
    }

    fn staged(root: &Path, id: &str, track_bytes: &[u8]) -> PathBuf {
        let part = part_dir(root, id).expect("plain id");
        project(&part, id, track_bytes);
        part
    }

    fn origin(rev: &str) -> Origin {
        Origin {
            device_id: Some("phone-1".into()),
            rev: rev.into(),
        }
    }

    #[test]
    fn land_renames_the_part_folder_into_the_library() {
        let root = Scratch::new();
        let part = staged(&root.0, "p1", b"frames");
        std::fs::write(part.join(MANIFEST), b"{}").expect("manifest");
        #[cfg(unix)]
        let ino = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(part.join("tracks/screen-000.mov"))
                .expect("meta")
                .ino()
        };
        let dir = land(&part, &root.0, &origin("r1")).expect("landed");
        assert_eq!(
            dir,
            root.0.join("2026-11-30 09.05.07 From the phone.sc"),
            "named like create_project_dir, from the recording's own time"
        );
        assert!(!part.exists(), "the part folder is gone");
        assert!(!dir.join(MANIFEST).exists());
        assert_eq!(
            std::fs::read(dir.join("tracks/screen-000.mov")).expect("track"),
            b"frames"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let after = std::fs::metadata(dir.join("tracks/screen-000.mov")).expect("meta");
            assert_eq!(
                after.ino(),
                ino,
                "moved by a rename on the same volume, not copied"
            );
        }
        let p = ProjectV1::load(&dir).expect("loads");
        assert_eq!(p.id, "p1");
        assert_eq!(
            p.extra.get("imported_from"),
            Some(&json!({ "device_id": "phone-1", "project_id": "p1", "rev": "r1" }))
        );
        let listed = crate::library::list(&root.0);
        assert_eq!(listed.len(), 1, "the Library lists the landed project only");
        assert_eq!(listed[0].dir, dir);
    }

    #[test]
    fn land_refuses_a_project_with_a_missing_track() {
        let root = Scratch::new();
        let part = staged(&root.0, "p2", b"frames");
        std::fs::remove_file(part.join("tracks/screen-000.mov")).expect("remove");
        let err = land(&part, &root.0, &origin("r1")).expect_err("missing track");
        assert_eq!(
            err,
            "This recording is missing files: tracks/screen-000.mov"
        );
        assert!(part.is_dir(), "the part folder is left for a retry");
        assert!(crate::library::list(&root.0).is_empty());
    }

    #[test]
    fn a_duplicate_id_is_already_here_or_lands_as_a_fresh_copy() {
        let root = Scratch::new();
        let first =
            land(&staged(&root.0, "p3", b"take one"), &root.0, &origin("r1")).expect("first copy");

        let again = staged(&root.0, "p3", b"take one");
        assert_eq!(
            land(&again, &root.0, &origin("r1")).expect_err("same rev"),
            ALREADY_HERE
        );
        assert!(again.is_dir());
        std::fs::remove_dir_all(&again).expect("clear");

        let edited = staged(&root.0, "p3", b"take two");
        let second = land(&edited, &root.0, &origin("r2")).expect("new rev lands");
        assert_ne!(second, first, "never overwrites");
        assert_eq!(
            second,
            root.0.join("2026-11-30 09.05.07 From the phone 2.sc")
        );
        let a = ProjectV1::load(&first).expect("first");
        let b = ProjectV1::load(&second).expect("second");
        assert_eq!(a.id, "p3");
        assert_ne!(b.id, "p3", "the copy gets a fresh id");
        assert_eq!(b.extra["imported_from"]["project_id"], "p3");
        assert_eq!(b.extra["imported_from"]["rev"], "r2");
        assert_eq!(
            std::fs::read(first.join("tracks/screen-000.mov")).expect("first track"),
            b"take one",
            "never merges"
        );

        let third = staged(&root.0, "p3", b"take two");
        assert_eq!(
            land(&third, &root.0, &origin("r2")).expect_err("the fresh copy counts"),
            ALREADY_HERE
        );
    }

    #[test]
    fn on_mac_agrees_with_land() {
        let root = Scratch::new();
        project(&root.0.join("2026-11-30 09.05.07 Mine.sc"), "own", b"mine");
        land(&staged(&root.0, "p5", b"take"), &root.0, &origin("r1")).expect("lands");
        land(&staged(&root.0, "own", b"mine"), &root.0, &origin("r9")).expect("copy of own");
        let copies = library_copies(&root.0);
        assert_eq!(on_mac(&copies, "p5", Some("r1")), Some("same"));
        assert_eq!(on_mac(&copies, "p5", Some("r2")), Some("other"));
        assert_eq!(on_mac(&copies, "p5", None), Some("other"));
        assert_eq!(on_mac(&copies, "own", Some("r9")), Some("same"));
        assert_eq!(on_mac(&copies, "own", Some("r1")), Some("other"));
        assert_eq!(on_mac(&copies, "elsewhere", Some("r1")), None);
        let again = staged(&root.0, "p5", b"take");
        assert_eq!(
            land(&again, &root.0, &origin("r1")),
            Err(ALREADY_HERE.into())
        );
    }

    #[test]
    fn a_library_project_with_the_same_id_and_no_rev_gets_a_copy() {
        let root = Scratch::new();
        let own = root.0.join("2026-11-30 09.05.07 Mine.sc");
        project(&own, "p4", b"mine");
        let dir = land(&staged(&root.0, "p4", b"mine"), &root.0, &origin("r1")).expect("lands");
        assert_ne!(ProjectV1::load(&dir).expect("copy").id, "p4");
        assert_eq!(ProjectV1::load(&own).expect("own").id, "p4");
    }

    #[test]
    fn import_folder_copies_the_project_files_and_lands_them() {
        let root = Scratch::new();
        let outside = Scratch::new();
        let src = outside.0.join("2026-11-30 09.05.07 From the phone.sc");
        project(&src, "p5", b"frames");
        std::fs::write(src.join(".lock"), b"123 x").expect("lock");
        std::fs::create_dir_all(src.join("thumbs")).expect("thumbs");
        std::fs::write(src.join("thumbs/poster-v1.png"), b"png").expect("poster");

        let files: Vec<String> = project_files(&src)
            .expect("files")
            .into_iter()
            .map(|f| f.0)
            .collect();
        assert_eq!(files, ["project.json", "tracks/screen-000.mov"]);

        let dir = import_folder(&src, &root.0).expect("imported");
        assert!(dir.join("tracks/screen-000.mov").is_file());
        assert!(!dir.join(".lock").exists());
        assert!(!dir.join("thumbs").exists());
        assert!(
            src.join("tracks/screen-000.mov").is_file(),
            "the source stays"
        );
        let p = ProjectV1::load(&dir).expect("landed");
        assert_eq!(p.extra["imported_from"]["device_id"], Value::Null);
        assert_eq!(p.extra["imported_from"]["rev"], rev(&src).expect("rev"));
        assert!(
            std::fs::read_dir(root.0.join(INCOMING))
                .expect("incoming")
                .next()
                .is_none()
        );

        assert_eq!(
            import_folder(&src, &root.0).expect_err("twice"),
            ALREADY_HERE
        );
        assert!(!part_dir(&root.0, "p5").expect("part").exists());
        assert_eq!(
            import_folder(&dir, &root.0).expect_err("from the Library itself"),
            "This recording is already in the Library."
        );
        assert!(
            import_folder(&outside.0, &root.0).is_err(),
            "not a .sc folder"
        );
    }

    #[test]
    fn rev_follows_the_g5_lines() {
        let s = Scratch::new();
        project(&s.0, "p6", b"abc");
        let json = std::fs::read(s.0.join("project.json")).expect("json");
        let lines = format!(
            "project.json\0{}\0{}\ntracks/screen-000.mov\03\0{}\n",
            json.len(),
            sc_core::sha::sha256_bytes(&json),
            sc_core::sha::sha256_bytes(b"abc"),
        );
        assert_eq!(
            rev(&s.0).expect("rev"),
            sc_core::sha::sha256_bytes(lines.as_bytes())
        );
    }

    #[test]
    fn sweep_deletes_only_stale_part_folders() {
        let root = Scratch::new();
        let part = staged(&root.0, "p7", b"x");
        std::fs::write(root.0.join(INCOMING).join("note.part"), b"a file").expect("file");
        std::fs::create_dir_all(root.0.join(INCOMING).join("other")).expect("other");
        assert_eq!(sweep(&root.0), 0, "fresh folders stay");
        assert!(part.is_dir());
        assert_eq!(sweep_older_than(&root.0, Duration::ZERO), 1);
        assert!(!part.exists());
        assert!(root.0.join(INCOMING).join("note.part").is_file());
        assert!(root.0.join(INCOMING).join("other").is_dir());
        assert_eq!(sweep(&Scratch::new().0), 0, "no .sc-incoming");
    }

    #[test]
    fn sweep_entries_deletes_what_nothing_changed_for_the_age() {
        let root = Scratch::new();
        let dir = root.0.join("link-staging");
        std::fs::create_dir_all(dir.join("token/data/tracks")).expect("staging");
        std::fs::write(dir.join("token/data/tracks/screen.mov"), b"part").expect("file");
        std::fs::write(dir.join("loose"), b"x").expect("file");
        assert_eq!(sweep_entries(&dir, STALE_AFTER), 0, "fresh entries stay");
        assert!(dir.join("token/data/tracks/screen.mov").is_file());
        assert_eq!(sweep_entries(&dir, Duration::ZERO), 2);
        assert!(dir.is_dir(), "the staging folder itself stays");
        assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 0);
        assert_eq!(sweep_entries(&root.0.join("none"), Duration::ZERO), 0);
    }

    #[test]
    fn created_at_gives_the_folder_time() {
        let t = created_local(CREATED).expect("parses");
        assert_eq!((t.y, t.mo, t.d, t.h, t.mi, t.s), (2026, 11, 30, 9, 5, 7));
        assert!(created_local("yesterday").is_none());
        assert!(created_local("2026-13-30T09:05:07Z").is_none());
    }
}
