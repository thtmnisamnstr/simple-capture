//! Earlier versions of a project (ADR-115): copies of its `project.json` in `.versions`, which no
//! device is sent. An edit never removes a recorded or added file, so a version needs no more.

use std::path::Path;

use serde::Serialize;

use crate::edit::Doc;
use crate::project::{ProjectState, ProjectV1};

pub const DIR: &str = ".versions";
const MAX: usize = 30;
/// Edits closer together than this are one version.
const APART_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    pub name: String,
    /// Unix milliseconds of the last change in it.
    pub at: i64,
    pub duration_ns: i64,
}

/// The kept versions' times, oldest first.
fn times(dir: &Path) -> Vec<i64> {
    let mut out: Vec<i64> = std::fs::read_dir(dir.join(DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json")?.parse().ok())
        .collect();
    out.sort_unstable();
    out
}

fn file(dir: &Path, at: i64) -> std::path::PathBuf {
    dir.join(DIR).join(format!("{at}.json"))
}

/// Keeps `json`, last changed `at`, before a change made `now` takes its place: the first of all,
/// one that stood for a while, and one now and then while the edits go on.
pub(crate) fn keep(dir: &Path, json: &[u8], at: i64, now: i64) {
    let kept = times(dir);
    let due = match kept.last() {
        None => true,
        Some(last) => at > *last && (now - at >= APART_MS || at - last >= APART_MS),
    };
    if due {
        let _ = add(dir, json, at, &kept);
    }
}

/// Keeps what is saved now, before something else takes its place at once.
pub fn keep_saved(dir: &Path) -> Result<(), String> {
    let kept = times(dir);
    match crate::edited::saved(dir) {
        Some((json, at)) if !kept.contains(&at) => add(dir, &json, at, &kept),
        _ => Ok(()),
    }
}

fn add(dir: &Path, json: &[u8], at: i64, kept: &[i64]) -> Result<(), String> {
    let failed = |e: &dyn std::fmt::Display| format!("This version could not be kept: {e}");
    std::fs::create_dir_all(dir.join(DIR)).map_err(|e| failed(&e))?;
    crate::fsio::atomic_write(&file(dir, at), json).map_err(|e| failed(&e))?;
    if kept.len() >= MAX {
        // The first is the recording as it was made.
        for old in &kept[1..=kept.len() + 1 - MAX] {
            let _ = std::fs::remove_file(file(dir, *old));
        }
    }
    Ok(())
}

fn read(dir: &Path, at: i64) -> Option<ProjectV1> {
    let p: ProjectV1 = serde_json::from_slice(&std::fs::read(file(dir, at)).ok()?).ok()?;
    (p.state != ProjectState::Recording).then_some(p)
}

/// The earlier versions of the project in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<Version> {
    times(dir)
        .into_iter()
        .rev()
        .filter_map(|at| {
            Some(Version {
                name: at.to_string(),
                at,
                duration_ns: crate::takes::timeline_doc(&read(dir, at)?).duration(),
            })
        })
        .collect()
}

/// What the editor shows for a version of `project`, which has to have all its tracks.
pub fn doc(dir: &Path, project: &ProjectV1, name: &str) -> Result<Doc, String> {
    let old = name
        .parse()
        .ok()
        .and_then(|at| read(dir, at))
        .ok_or("This version can't be read.")?;
    let tracks = |p: &ProjectV1| -> std::collections::HashSet<String> {
        let all = p.recording.tracks.iter().chain(&p.sound_tracks);
        all.map(|t| t.id.clone()).collect()
    };
    if !tracks(&old).is_subset(&tracks(project)) {
        return Err("This version uses recordings that are no longer in the project.".into());
    }
    Ok(crate::takes::timeline_doc(&old))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../tests/data/architecture_example.json");

    struct Tmp(std::path::PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            let p = std::env::temp_dir().join(format!("sc-versions-{}", crate::ids::new_id()));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_edit_keeps_what_was_there_and_a_run_of_edits_is_one_version() {
        let t = Tmp::new();
        let mut p: ProjectV1 = serde_json::from_str(EXAMPLE).unwrap();
        p.save(&t.0).unwrap();
        assert!(list(&t.0).is_empty(), "nothing before the first save");
        p.save(&t.0).unwrap();
        assert!(list(&t.0).is_empty(), "nothing changed");
        let first = crate::takes::timeline_doc(&p);
        for title in ["one", "two"] {
            p.title = title.into();
            p.edl.clips.truncate(1);
            p.save(&t.0).unwrap();
        }
        let kept = list(&t.0);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].duration_ns, first.duration());
        assert_eq!(doc(&t.0, &p, &kept[0].name), Ok(first));
        assert!(doc(&t.0, &p, "../project").is_err());
        keep_saved(&t.0).unwrap();
        keep_saved(&t.0).unwrap();
        assert_eq!(list(&t.0).len(), 2, "what is there now, once");
        p.recording.tracks.clear();
        assert!(doc(&t.0, &p, &kept[0].name).is_err());
        assert!(
            crate::landing::project_files(&t.0)
                .unwrap()
                .iter()
                .all(|(f, _)| !f.contains(DIR)),
            "versions stay on this device"
        );
    }

    #[test]
    fn a_recording_in_progress_leaves_no_versions() {
        let t = Tmp::new();
        let mut p: ProjectV1 = serde_json::from_str(EXAMPLE).unwrap();
        p.state = ProjectState::Recording;
        p.save(&t.0).unwrap();
        p.state = ProjectState::Finalized;
        p.save(&t.0).unwrap();
        assert!(list(&t.0).is_empty());
    }

    #[test]
    fn versions_are_kept_apart_and_only_so_many() {
        let t = Tmp::new();
        let min = 60_000;
        keep(&t.0, b"{}", 0, min);
        keep(&t.0, b"{}", 5 * min, 6 * min);
        assert_eq!(times(&t.0), [0], "too soon");
        keep(&t.0, b"{}", 6 * min, 20 * min);
        assert_eq!(times(&t.0), [0, 6 * min], "it stood for a while");
        keep(&t.0, b"{}", 16 * min, 17 * min);
        assert_eq!(times(&t.0).len(), 3, "editing goes on");
        for i in 2..60 {
            keep(&t.0, b"{}", i * 20 * min, i * 20 * min);
        }
        let kept = times(&t.0);
        assert_eq!(kept.len(), MAX);
        assert_eq!((kept[0], kept[MAX - 1]), (0, 59 * 20 * min));
    }
}
