//! Projects copied into the Library from elsewhere (IOS_PLAN D5.2 and G.5 "Landing on the Mac"):
//! the files wait in `<Library>/.sc-incoming/<id>.part/` until they check out, then the folder
//! is moved into the Library with one rename. Nothing is ever overwritten or merged.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sc_core::project::ProjectV1;

use crate::library::INCOMING;

pub use sc_core::landing::{Origin, project_files, rev};

pub const PART_SUFFIX: &str = ".part";

/// A `.part` folder untouched for this long is left over from an abandoned copy.
pub const STALE_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What [`land`] answers when the same copy of the project is already in the Library.
pub const ALREADY_HERE: &str = "Already on this Mac";

/// `<root>/.sc-incoming/<id>.part`, or `None` when `id` is not a plain name.
pub fn part_dir(root: &Path, id: &str) -> Option<PathBuf> {
    let plain = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| root.join(INCOMING).join(format!("{id}{PART_SUFFIX}")))
}

/// Total size of [`project_files`].
pub fn project_bytes(dir: &Path) -> Result<u64, String> {
    Ok(project_files(dir)?
        .iter()
        .filter_map(|(_, p)| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum())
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

/// `"same"` when [`land`] would answer [`ALREADY_HERE`] by `rev`, `"other"` when it would land a
/// new copy or find the same content under another `rev` (ADR-084).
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

/// Lands the project in `part` into the Library at `root` with [`sc_core::landing::land`] (ADR-084)
/// and returns its folder, or [`ALREADY_HERE`] when the Library already has that copy. On an
/// error, [`ALREADY_HERE`] included, `part` stays where it is.
pub fn land(part: &Path, root: &Path, from: &Origin) -> Result<PathBuf, String> {
    let landed = sc_core::landing::land(part, root, from)?;
    if landed.already {
        return Err(ALREADY_HERE.into());
    }
    Ok(landed.dir)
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
    use serde_json::{Value, json};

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
    fn on_mac_agrees_with_land() {
        let root = Scratch::new();
        project(&root.0.join("2026-11-30 09.05.07 Mine.sc"), "own", b"mine");
        land(&staged(&root.0, "p5", b"take"), &root.0, &origin("r1")).expect("lands");
        land(
            &staged(&root.0, "own", b"mine, edited"),
            &root.0,
            &origin("r9"),
        )
        .expect("copy of own");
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
}
