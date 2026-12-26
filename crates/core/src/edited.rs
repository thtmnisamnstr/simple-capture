//! When a project was last changed, so that two devices holding the same project can say whose copy
//! is newer (ADR-114).
//!
//! `project.json` holds `edited: {at, of}`: Unix milliseconds, and a digest of what was saved then.
//! A version that doesn't know the field keeps it as it was while the project changes, and the
//! digest shows that. [`ProjectV1::save`] writes it; [`ProjectV1::load`] leaves it out of `extra`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::landing::{IMPORTED_FROM, came_from};
use crate::project::{ProjectState, ProjectV1};

pub const KEY: &str = "edited";
/// In `imported_from`: the time of the last change in the copy that arrived.
pub const COPIED_AT: &str = "edited_at";
/// A change to these is not an edit: they say which project it is, how it was exported last and
/// where it came from.
const ASIDE: [&str; 4] = ["id", "export_presets", IMPORTED_FROM, KEY];

/// What one device tells another about its copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// Unix milliseconds of the last change.
    pub at: i64,
    /// `at` of the copy this one was made from, when it was copied from another device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<i64>,
}

/// The other copy, next to the one here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Other {
    Same,
    Newer,
    Older,
    /// Each has changes the other lacks.
    Both,
}

fn write_sorted(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for k in keys {
                out.push_str(&Value::from(k.as_str()).to_string());
                out.push(':');
                write_sorted(&m[k], out);
                out.push(',');
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for v in a {
                write_sorted(v, out);
                out.push(',');
            }
            out.push(']');
        }
        v => out.push_str(&v.to_string()),
    }
}

fn digest(p: &ProjectV1) -> Option<String> {
    let mut v = serde_json::to_value(p).ok()?;
    let m = v.as_object_mut()?;
    for k in ASIDE {
        m.remove(k);
    }
    let mut text = String::new();
    write_sorted(&v, &mut text);
    Some(crate::sha::sha256_bytes(text.as_bytes())[..16].to_owned())
}

/// What `project.json` holds now.
struct Saved {
    bytes: Vec<u8>,
    p: ProjectV1,
    of: String,
    at: Option<i64>,
}

impl Saved {
    fn edit(&self) -> Option<Edit> {
        let from = self.p.extra.get(IMPORTED_FROM);
        Some(Edit {
            at: self.at?,
            base: from.and_then(|f| f[COPIED_AT].as_i64()),
        })
    }
}

fn on_disk(dir: &Path) -> Option<Saved> {
    let bytes = std::fs::read(dir.join(ProjectV1::FILE_NAME)).ok()?;
    let p: ProjectV1 = serde_json::from_slice(&bytes).ok()?;
    let of = digest(&p)?;
    let at = p
        .extra
        .get(KEY)
        .filter(|e| e["of"].as_str() == Some(&of))
        .and_then(|e| e["at"].as_i64());
    Some(Saved { bytes, p, of, at })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn modified(dir: &Path) -> Option<i64> {
    let at = std::fs::metadata(dir.join(ProjectV1::FILE_NAME))
        .and_then(|m| m.modified())
        .ok()?;
    let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// The bytes of `project.json` and when it was last changed, by its file when it doesn't say.
pub(crate) fn saved(dir: &Path) -> Option<(Vec<u8>, i64)> {
    let s = on_disk(dir)?;
    let at = s.at.or_else(|| modified(dir))?;
    Some((s.bytes, at))
}

/// The `edited` to save with `p` in `dir`: as it was while nothing changed. A change first keeps
/// what it replaces as an earlier version.
pub(crate) fn stamp(p: &ProjectV1, dir: &Path) -> Option<Value> {
    let of = digest(p)?;
    let at = match on_disk(dir) {
        Some(before) if before.of == of => before.at?,
        Some(before) => {
            // A clock set back must not make a change older than what it changed.
            let at = before.at.map_or(now(), |at| now().max(at + 1));
            if before.p.state != ProjectState::Recording
                && let Some(was) = before.at.or_else(|| modified(dir))
            {
                crate::versions::keep(dir, &before.bytes, was, at);
            }
            at
        }
        None => now(),
    };
    Some(json!({ "at": at, "of": of }))
}

/// The [`Edit`] of the project in `dir`; `None` when it was last saved by a version that doesn't
/// say.
pub fn read(dir: &Path) -> Option<Edit> {
    on_disk(dir)?.edit()
}

pub fn compare(here: Edit, there: Edit) -> Other {
    if here.at == there.at {
        return Other::Same;
    }
    if there.base == Some(here.at) {
        return Other::Newer;
    }
    if here.base == Some(there.at) {
        return Other::Older;
    }
    let changed = |e: Edit| {
        here.base
            .or(there.base)
            .is_some_and(|b| e.at != e.base.unwrap_or(b))
    };
    let apart = here.base.is_some() && there.base.is_some() && here.base != there.base;
    // `there` was already as it is when `here` was copied from a later one.
    let behind = apart && here.base > Some(there.at);
    // `here` was copied after `there` was changed, and doesn't come from that change.
    let missed = behind && changed(there);
    if changed(here) && (changed(there) || apart && !behind) || missed {
        Other::Both
    } else if there.at > here.at {
        Other::Newer
    } else {
        Other::Older
    }
}

/// One project in the Library.
#[derive(Debug, Clone)]
pub struct Copy {
    pub dir: PathBuf,
    pub id: String,
    /// The project it was copied from on another device, and the `rev` it had.
    pub from: Option<String>,
    pub rev: Option<String>,
    pub edit: Option<Edit>,
}

impl Copy {
    fn read(dir: &Path) -> Option<Copy> {
        ProjectV1::load(dir).ok()?;
        let saved = on_disk(dir)?;
        let text = |k| came_from(&saved.p, k).map(str::to_owned);
        Some(Copy {
            dir: dir.to_path_buf(),
            from: text("project_id"),
            rev: text("rev"),
            edit: saved.edit(),
            id: saved.p.id,
        })
    }
}

type Stamp = (u64, Option<SystemTime>, u64);

fn stamp_of(dir: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(dir.join(ProjectV1::FILE_NAME)).ok()?;
    #[cfg(unix)]
    let file = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let file = 0;
    Some((m.len(), m.modified().ok(), file))
}

/// What [`Copies::of`] read last time: reading a project means hashing it, and lists that ask are
/// refreshed every few seconds.
static READ: Mutex<BTreeMap<PathBuf, (Stamp, Option<Copy>)>> = Mutex::new(BTreeMap::new());

/// Every project in the Library, by folder name.
pub struct Copies(pub Vec<Copy>);

impl Copies {
    pub fn of(library: &Path) -> Copies {
        let mut read = READ.lock().unwrap_or_else(|p| p.into_inner());
        let mut now = BTreeMap::new();
        for dir in crate::folder::projects(library) {
            let Some(stamp) = stamp_of(&dir) else {
                continue;
            };
            let copy = match read.remove(&dir) {
                Some((s, copy)) if s == stamp => copy,
                _ => Copy::read(&dir),
            };
            now.insert(dir, (stamp, copy));
        }
        read.retain(|dir, _| dir.parent() != Some(library));
        let copies = now.values().filter_map(|(_, c)| c.clone()).collect();
        read.extend(now);
        Copies(copies)
    }

    pub fn nearest(
        &self,
        project: &str,
        there: Option<Edit>,
        folder: Option<&str>,
    ) -> Option<&Copy> {
        self.0
            .iter()
            .filter(|c| c.id == project || c.from.as_deref() == Some(project))
            .min_by_key(|c| {
                let near = match (there, c.edit) {
                    (Some(there), Some(here)) if here.at == there.at => 0,
                    (Some(there), Some(here)) if here.base == Some(there.at) => 1,
                    _ => 2,
                };
                let name = c.dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
                let named = folder == Some(name);
                (near, c.id != project, !named, std::cmp::Reverse(name))
            })
    }

    /// Another device's copy of `project`, next to the one here that is nearest to it: the same
    /// one if there is one, else the one changed last. `None` when that can't be told.
    pub fn compare(&self, project: &str, there: Edit) -> Option<Other> {
        self.0
            .iter()
            .filter(|c| c.from.as_deref() == Some(project) || c.id == project)
            .filter_map(|c| c.edit)
            .max_by_key(|here| (here.at == there.at, here.at))
            .map(|here| compare(here, there))
    }
}

#[cfg(test)]
mod tests;
