//! The recordings in the projects folder, newest first (SPEC Library and safety).

use std::path::{Path, PathBuf};

use crate::project::{ProjectState, ProjectV1};
use serde::Serialize;

/// The folder inside the Library where copied-in projects are staged before they land.
pub use crate::landing::INCOMING;

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub dir: PathBuf,
    pub title: String,
    pub created_at: String,
    pub state: ProjectState,
    pub duration_ns: Option<i64>,
    pub edited_ns: i64,
    pub bytes: u64,
    pub has_camera: bool,
    /// Its main picture comes from a camera.
    pub camera_main: bool,
    pub has_sound: bool,
    pub modified_s: u64,
    /// What the crash recovery dropped and noted, for recovered and damaged recordings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery: Option<serde_json::Value>,
    /// Why the folder's project.json can't be read (damaged, or made by a newer version). Such a
    /// folder is still listed so it can be shown in the file manager or moved to the Trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<String>,
    /// What one device adds to its listing (the phone's `on_mac`, say), written at the top level
    /// of the summary. Empty here, so nothing else changes.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub fn folder_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            match e.metadata() {
                Ok(m) if m.is_dir() => stack.push(e.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

fn modified_s(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

pub fn summarize(dir: &Path) -> Option<ProjectSummary> {
    ProjectV1::load(dir).ok().map(|p| summary_of(dir, &p))
}

fn summary_of(dir: &Path, p: &ProjectV1) -> ProjectSummary {
    ProjectSummary {
        dir: dir.to_path_buf(),
        title: p.title.clone(),
        created_at: p.created_at.clone(),
        state: p.state,
        duration_ns: p.duration_ns(),
        edited_ns: crate::takes::timeline_doc(p).duration(),
        bytes: folder_bytes(dir),
        has_camera: p
            .recording
            .tracks
            .iter()
            .any(|t| t.kind == crate::project::TrackKind::Camera),
        camera_main: p
            .recording
            .screen
            .segments
            .iter()
            .any(|s| matches!(s.source, crate::project::SourceDescriptor::Camera { .. })),
        has_sound: p
            .recording
            .tracks
            .iter()
            .chain(&p.sound_tracks)
            .any(|t| t.kind.is_audio()),
        modified_s: modified_s(&dir.join(ProjectV1::FILE_NAME)),
        recovery: p.recording.extra.get("recovery").cloned(),
        unreadable: None,
        extra: serde_json::Map::new(),
    }
}

/// Why `dir`'s project.json can't be loaded, in words for the Library.
fn unreadable_reason(dir: &Path, err: &crate::Error) -> String {
    let newer = std::fs::read(dir.join(ProjectV1::FILE_NAME))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("schema_version").and_then(serde_json::Value::as_u64))
        .is_some_and(|v| v > u64::from(ProjectV1::SCHEMA_VERSION));
    if newer {
        "This recording was made by a newer version of simple-capture.".into()
    } else if !dir.join(ProjectV1::FILE_NAME).is_file() {
        "This recording has no project.json.".into()
    } else {
        format!("This recording can't be read: {err}")
    }
}

/// A Library entry for a project folder that does not load: named after its folder, dated by
/// its last change, with nothing to open.
fn unreadable(dir: &Path, err: &crate::Error) -> ProjectSummary {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let modified = modified_s(dir);
    let when = crate::folder::LocalDateTime::from_unix(i64::try_from(modified).unwrap_or(0), 0);
    ProjectSummary {
        dir: dir.to_path_buf(),
        title: name
            .strip_suffix(crate::folder::PROJECT_SUFFIX)
            .unwrap_or(name)
            .to_string(),
        created_at: crate::folder::rfc3339(&when),
        state: ProjectState::Damaged,
        duration_ns: None,
        edited_ns: 0,
        bytes: folder_bytes(dir),
        has_camera: false,
        camera_main: false,
        has_sound: false,
        modified_s: modified,
        recovery: None,
        unreadable: Some(unreadable_reason(dir, err)),
        extra: serde_json::Map::new(),
    }
}

/// Every project folder directly inside `root`, newest first, including folders whose project
/// does not load (marked `unreadable`). The `.sc-incoming` staging folder is never listed.
pub fn list(root: &Path) -> Vec<ProjectSummary> {
    scan(root).0
}

/// [`list`], and whether two of the projects have one `id`: then
/// [`crate::landing::separate_ids`] has something to do.
pub fn scan(root: &Path) -> (Vec<ProjectSummary>, bool) {
    let mut ids = std::collections::HashSet::new();
    let mut shared = false;
    let mut out: Vec<ProjectSummary> = crate::folder::projects(root)
        .map(|dir| match ProjectV1::load(&dir) {
            Ok(p) => {
                let s = summary_of(&dir, &p);
                shared |= !ids.insert(p.id);
                s
            }
            Err(e) => unreadable(&dir, &e),
        })
        .collect();
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.dir.cmp(&a.dir)));
    (out, shared)
}

/// The newest project that can be edited (readable and not still recording).
pub fn latest_editable(root: &Path) -> Option<PathBuf> {
    crate::folder::projects(root)
        .filter_map(|dir| Some((ProjectV1::load(&dir).ok()?, dir)))
        .filter(|(p, _)| p.state != ProjectState::Recording)
        .max_by(|(a, x), (b, y)| a.created_at.cmp(&b.created_at).then(x.cmp(y)))
        .map(|(_, dir)| dir)
}

/// Copies the project in `dir` into the Library at `root` under an id of its own. A camera take
/// that was not added yet and the earlier versions stay with the original.
pub fn duplicate(root: &Path, dir: &Path) -> Result<PathBuf, String> {
    let mut p = ProjectV1::load(dir).map_err(|e| format!("This recording can't be read: {e}"))?;
    if p.state == ProjectState::Recording {
        return Err("This recording is still in progress.".into());
    }
    let id = crate::ids::new_id();
    let stage = root.join(INCOMING).join(format!("copy-{id}.part"));
    let copied = copy_project(dir, &stage).and_then(|()| {
        p.id = id;
        p.title = duplicate_title(&p.title);
        p.extra.remove(crate::landing::IMPORTED_FROM);
        p.save(&stage).map_err(|e| e.to_string())?;
        crate::landing::place(&stage, root, &p)
    });
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    copied
}

fn duplicate_title(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        "Copy".into()
    } else {
        format!("{title} copy")
    }
}

fn copy_project(from: &Path, to: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::StorageFull => "There is not enough free space for a copy.".into(),
        _ => format!("This recording could not be copied: {e}"),
    };
    std::fs::create_dir_all(to).map_err(failed)?;
    for e in std::fs::read_dir(from).map_err(failed)? {
        let e = e.map_err(failed)?;
        let name = e.file_name();
        if name.to_str().is_none_or(|n| n.starts_with('.')) || name == ProjectV1::FILE_NAME {
            continue;
        }
        let kind = e.file_type().map_err(failed)?;
        if kind.is_dir() {
            copy_project(&e.path(), &to.join(&name))?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), to.join(&name)).map_err(failed)?;
        }
    }
    Ok(())
}

/// `name` names a project folder directly inside `root` (no separators, drive prefixes or `..`).
pub fn project_in(root: &Path, name: &str) -> Option<PathBuf> {
    let ok = !name.is_empty()
        && !name.contains(['/', '\\', '\0'])
        && !(cfg!(windows) && name.contains(':'))
        && name != ".."
        && name != ".";
    if !ok {
        return None;
    }
    let dir = root.join(name);
    (dir.parent() == Some(root) && crate::folder::is_project_dir(&dir)).then_some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let d = std::env::temp_dir().join(format!("sc-library-{}", crate::ids::new_id()));
        std::fs::create_dir_all(&d).expect("scratch");
        d
    }

    fn project(root: &Path, name: &str, created_at: &str) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).expect("dir");
        let mut p = ProjectV1::new_recording(
            crate::ids::new_id(),
            "Fine".into(),
            created_at.into(),
            "0.1.0".into(),
            crate::time::ClockKind::MachHost,
        );
        p.state = ProjectState::Finalized;
        p.save(&dir).expect("save");
        dir
    }

    #[test]
    fn a_scan_tells_that_two_projects_have_one_id() {
        let root = scratch();
        let one = project(&root, "2026-12-01 10.00.00 One.sc", "2026-12-01T10:00:00Z");
        project(&root, "2026-12-01 11.00.00 Two.sc", "2026-12-01T11:00:00Z");
        let (all, shared) = scan(&root);
        assert_eq!((all.len(), shared), (2, false));
        let copy = root.join("2026-12-01 10.00.00 One copy.sc");
        std::fs::create_dir_all(&copy).expect("dir");
        let file = ProjectV1::FILE_NAME;
        std::fs::copy(one.join(file), copy.join(file)).expect("copy");
        assert!(scan(&root).1);
        assert_eq!(crate::landing::separate_ids(&root, |_| false), 1);
        assert!(!scan(&root).1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_duplicate_is_a_project_of_its_own() {
        let root = scratch();
        let dir = project(
            &root,
            "2026-12-01 10.00.00 Fine.sc",
            "2026-12-01T10:00:00+00:00",
        );
        std::fs::create_dir_all(dir.join("tracks")).expect("tracks");
        std::fs::write(dir.join("tracks/screen-000.mov"), b"frames").expect("track");
        std::fs::create_dir_all(dir.join(crate::takes::TAKES_DIR)).expect("take");
        let mut p = ProjectV1::load(&dir).expect("load");
        p.extra.insert(
            crate::landing::IMPORTED_FROM.into(),
            serde_json::json!({ "project_id": "phone", "rev": "r" }),
        );
        p.save(&dir).expect("save");

        let copy = duplicate(&root, &dir).expect("copy");
        assert_eq!(
            copy.file_name().and_then(|n| n.to_str()),
            Some("2026-12-01 10.00.00 Fine copy.sc")
        );
        let c = ProjectV1::load(&copy).expect("load copy");
        assert_eq!((c.title.as_str(), c.id != p.id), ("Fine copy", true));
        assert!(!c.extra.contains_key(crate::landing::IMPORTED_FROM));
        assert_eq!(
            std::fs::read(copy.join("tracks/screen-000.mov")).expect("track"),
            b"frames"
        );
        assert!(!copy.join(crate::takes::TAKES_DIR).exists());
        assert!(!copy.join(crate::versions::DIR).exists());
        assert_eq!(ProjectV1::load(&dir).expect("original"), p);
        assert_eq!(list(&root).len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn folders_that_do_not_load_stay_listed_as_unreadable() {
        let root = scratch();
        let ok = project(
            &root,
            "2026-12-01 10.00.00 Fine.sc",
            "2026-12-01T10:00:00+00:00",
        );
        let newer = root.join("2026-12-02 09.00.00 Newer.sc");
        std::fs::create_dir_all(&newer).expect("newer");
        std::fs::write(
            newer.join(ProjectV1::FILE_NAME),
            br#"{"schema_version": 2, "id": "x"}"#,
        )
        .expect("newer json");
        let broken = root.join("Broken.sc");
        std::fs::create_dir_all(&broken).expect("broken");
        std::fs::write(broken.join(ProjectV1::FILE_NAME), b"{ not json").expect("broken json");
        std::fs::create_dir_all(root.join(INCOMING).join("abc.part")).expect("incoming");
        std::fs::write(root.join(INCOMING).join(ProjectV1::FILE_NAME), b"{}").expect("decoy");

        let items = list(&root);
        assert_eq!(items.len(), 3, "{items:?}");
        let by = |d: &Path| items.iter().find(|i| i.dir == d).expect("listed");
        assert_eq!(by(&ok).unreadable, None);
        assert_eq!(
            by(&newer).unreadable.as_deref(),
            Some("This recording was made by a newer version of simple-capture.")
        );
        assert_eq!(by(&newer).title, "2026-12-02 09.00.00 Newer");
        let b = by(&broken);
        assert!(
            b.unreadable
                .as_deref()
                .is_some_and(|w| w.starts_with("This recording can't be read")),
            "{b:?}"
        );
        assert_eq!(b.title, "Broken");
        assert!(b.bytes > 0);
        let json = serde_json::to_value(b).expect("json");
        assert!(json["unreadable"].is_string());
        assert!(
            serde_json::to_value(by(&ok))
                .expect("json")
                .get("unreadable")
                .is_none()
        );
        assert_eq!(latest_editable(&root), Some(ok));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_summary_lists_the_project_and_a_device_marker_sits_at_the_top_level() {
        let root = scratch();
        let dir = project(
            &root,
            "2026-12-01 10.00.00 Fine.sc",
            "2026-12-01T10:00:00+00:00",
        );
        let mut s = summarize(&dir).expect("summary");
        assert_eq!(s.title, "Fine");
        assert_eq!(s.state, ProjectState::Finalized);
        assert!(!s.has_camera);
        assert!(s.bytes > 0);
        assert!(s.modified_s > 0);
        let v = serde_json::to_value(&s).expect("json");
        for absent in ["on_mac", "extra", "unreadable", "recovery"] {
            assert!(v.get(absent).is_none(), "{absent}: {v}");
        }
        s.extra.insert("on_mac".into(), serde_json::json!(true));
        let v = serde_json::to_value(&s).expect("json");
        assert_eq!(v["on_mac"], true);
        assert_eq!(v["title"], "Fine");
        assert!(summarize(&root.join("Missing.sc")).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_in_takes_only_a_project_folder_name_directly_inside() {
        let root = scratch();
        let dir = project(&root, "A.sc", "2026-12-01T10:00:00+00:00");
        std::fs::create_dir_all(root.join("Plain")).expect("plain");
        assert_eq!(project_in(&root, "A.sc"), Some(dir));
        for bad in ["", ".", "..", "../A.sc", "x/A.sc", "Plain", "Missing.sc"] {
            assert_eq!(project_in(&root, bad), None, "{bad:?}");
        }
        assert!(list(&root.join("missing")).is_empty());
        assert_eq!(latest_editable(&root.join("missing")), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
