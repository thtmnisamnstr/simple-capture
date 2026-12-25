//! When a project was last changed, so that two devices holding the same project can say whose copy
//! is newer (ADR-114).
//!
//! `project.json` holds `edited: {at, of}`: Unix milliseconds, and a digest of what was saved then.
//! A version that doesn't know the field keeps it as it was while the project changes, and the
//! digest shows that. [`ProjectV1::save`] writes it; [`ProjectV1::load`] leaves it out of `extra`.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::landing::IMPORTED_FROM;
use crate::project::ProjectV1;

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

/// The digest of the project in `dir`, and when it was changed, if that is known.
fn on_disk(dir: &Path) -> Option<(String, Option<i64>)> {
    let bytes = std::fs::read(dir.join(ProjectV1::FILE_NAME)).ok()?;
    let p: ProjectV1 = serde_json::from_slice(&bytes).ok()?;
    let of = digest(&p)?;
    let at = p
        .extra
        .get(KEY)
        .filter(|e| e["of"].as_str() == Some(&of))
        .and_then(|e| e["at"].as_i64());
    Some((of, at))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The `edited` to save with `p` in `dir`: as it was while nothing changed.
pub(crate) fn stamp(p: &ProjectV1, dir: &Path) -> Option<Value> {
    let of = digest(p)?;
    let at = match on_disk(dir) {
        Some((before, at)) if before == of => at?,
        // A clock set back must not make a change older than what it changed.
        Some((_, Some(at))) => now().max(at + 1),
        _ => now(),
    };
    Some(json!({ "at": at, "of": of }))
}

/// The [`Edit`] of the project in `dir`; `None` when it was last saved by a version that doesn't
/// say.
pub fn read(dir: &Path) -> Option<Edit> {
    let at = on_disk(dir)?.1?;
    let base = ProjectV1::load(dir)
        .ok()?
        .extra
        .get(IMPORTED_FROM)
        .and_then(|f| f.get(COPIED_AT))
        .and_then(Value::as_i64);
    Some(Edit { at, base })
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
    if changed(here) && (changed(there) || apart) {
        Other::Both
    } else if there.at > here.at {
        Other::Newer
    } else {
        Other::Older
    }
}

/// The Library's copies of projects, read once: the id each goes by on the device it came from,
/// its own id, and its [`Edit`].
pub struct Copies(Vec<(Option<String>, String, Edit)>);

impl Copies {
    pub fn of(library: &Path) -> Copies {
        Copies(
            std::fs::read_dir(library)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.file_name().is_some_and(|n| n != crate::landing::INCOMING))
                .filter(|p| crate::folder::is_project_dir(p))
                .filter_map(|dir| {
                    let p = ProjectV1::load(&dir).ok()?;
                    let from = p
                        .extra
                        .get(IMPORTED_FROM)
                        .and_then(|f| f["project_id"].as_str())
                        .map(str::to_owned);
                    Some((from, p.id, read(&dir)?))
                })
                .collect(),
        )
    }

    /// Another device's copy of `project`, next to the one here that is nearest to it: the same
    /// one if there is one, else the one changed last. `None` when that can't be told.
    pub fn compare(&self, project: &str, there: Edit) -> Option<Other> {
        self.0
            .iter()
            .filter(|(from, id, _)| from.as_deref() == Some(project) || id == project)
            .map(|(_, _, here)| *here)
            .max_by_key(|here| (here.at == there.at, here.at))
            .map(|here| compare(here, there))
    }
}

#[cfg(test)]
mod tests;
