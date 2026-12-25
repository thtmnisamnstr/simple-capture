//! Landing a project copied from another device into a Library (IOS_PLAN G.5 "Landing on the
//! Mac", ADR-084). The Mac and the phone both call [`land`], so a project that goes back and forth
//! is recognised the same way on each. [`land`] never overwrites or merges; [`land_back`] replaces a
//! project that is unchanged since the copy was made, after moving it to the Trash.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::folder::LocalDateTime;
use crate::project::{ProjectState, ProjectV1};

/// The folder inside a Library where copies wait until they land; listings skip it.
pub const INCOMING: &str = ".sc-incoming";

/// The bookkeeping file a device-link pull keeps inside a staged folder; deleted before landing.
pub const MANIFEST: &str = ".manifest.json";

pub const IMPORTED_FROM: &str = "imported_from";

/// Where a landed project came from, written to its project.json as `imported_from`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The sending device's id; `None` when no device sent it (a folder or a document).
    pub device_id: Option<String>,
    /// The G.5 [`rev`] of the files as they arrived.
    pub rev: String,
}

/// What [`land`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    /// The project folder in the Library: the new one, or the copy that was already there.
    pub dir: PathBuf,
    /// The Library already had this copy: nothing was added and the staged folder is left
    /// where it was for the caller to delete.
    pub already: bool,
    /// The `id` of the project at `dir`.
    pub id: String,
    /// The copy got a fresh `id` because the Library has another project with its `id`.
    pub fresh_id: bool,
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
    let mut files = Vec::new();
    for (rel, path) in project_files(dir)? {
        let bytes = std::fs::metadata(&path)
            .map_err(|e| format!("read {}: {e}", path.display()))?
            .len();
        let sha = crate::sha::sha256_file(&path).map_err(|e| e.to_string())?;
        files.push((rel, bytes, sha));
    }
    Ok(rev_of(
        files.iter().map(|(r, b, s)| (r.as_str(), *b, s.as_str())),
    ))
}

/// [`rev`] from paths, sizes and SHA-256 that are known already, sorted by path.
pub fn rev_of<'a>(files: impl Iterator<Item = (&'a str, u64, &'a str)>) -> String {
    let mut lines = Vec::new();
    for (rel, bytes, sha) in files {
        lines.extend_from_slice(format!("{rel}\0{bytes}\0{sha}\n").as_bytes());
    }
    crate::sha::sha256_bytes(&lines)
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

/// A Library project whose `id` or `imported_from.project_id` is the incoming `id`; `rev` is its
/// `imported_from.rev` when that `project_id` matched.
struct Candidate {
    dir: PathBuf,
    project: ProjectV1,
    rev: Option<String>,
}

fn candidates(root: &Path, key: &str) -> Vec<Candidate> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<Candidate> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n != INCOMING))
        .filter(|p| crate::folder::is_project_dir(p))
        .filter_map(|dir| ProjectV1::load(&dir).ok().map(|p| (dir, p)))
        .filter_map(|(dir, project)| {
            let from = project.extra.get(IMPORTED_FROM);
            let from_id = from
                .and_then(|f| f.get("project_id"))
                .and_then(|v| v.as_str());
            let rev = from
                .and_then(|f| f.get("rev"))
                .and_then(|v| v.as_str())
                .map(str::to_owned);
            if from_id == Some(key) {
                Some(Candidate { dir, project, rev })
            } else if project.id == key {
                Some(Candidate {
                    dir,
                    project,
                    rev: None,
                })
            } else {
                None
            }
        })
        .collect();
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let mut ba = vec![0u8; 64 * 1024];
    let mut bb = vec![0u8; 64 * 1024];
    loop {
        let (Ok(na), Ok(nb)) = (read_full(&mut fa, &mut ba), read_full(&mut fb, &mut bb)) else {
            return false;
        };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

/// The same files with the same bytes, and `project.json` equal once `imported_from` is set
/// aside on both.
fn same_content(a: &Path, pa: &ProjectV1, b: &Path, pb: &ProjectV1) -> bool {
    let strip = |p: &ProjectV1| {
        let mut p = p.clone();
        p.extra.remove(IMPORTED_FROM);
        p
    };
    if strip(pa) != strip(pb) {
        return false;
    }
    let (Ok(fa), Ok(fb)) = (project_files(a), project_files(b)) else {
        return false;
    };
    if fa.len() != fb.len() || fa.iter().zip(&fb).any(|((ra, _), (rb, _))| ra != rb) {
        return false;
    }
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    let others = || {
        fa.iter()
            .zip(&fb)
            .filter(|((rel, _), _)| rel != ProjectV1::FILE_NAME)
    };
    others().all(|((_, xa), (_, xb))| size(xa).is_some() && size(xa) == size(xb))
        && others().all(|((_, xa), (_, xb))| same_bytes(xa, xb))
}

/// Lands the project in `staged` (a folder on the same volume as `root`, every file already
/// verified) into the Library at `root`. It must load and have every track file.
///
/// The Library already has it (`already`, nothing added, `staged` left in place) when a project
/// there has the same `id` or `imported_from.project_id` and was imported at the same `rev`, or
/// has the same `id` and the same content apart from `imported_from` (a copy that went to another
/// device and came back unchanged). Any other project with that `id` or
/// `imported_from.project_id` makes the copy get a fresh `id`.
///
/// Writes `imported_from{device_id, project_id, rev}` (`project_id` is the `id` it arrived
/// with), deletes [`MANIFEST`], then renames `staged` into `root` under a name made the way
/// [`crate::folder::create_project_dir`] makes one (the recording's `created_at` and title, then
/// `" 2"`, `" 3"`, … when taken). On an error `staged` stays where it is.
pub fn land(staged: &Path, root: &Path, from: &Origin) -> Result<Landed, String> {
    let mut p =
        ProjectV1::load(staged).map_err(|e| format!("This recording can't be read: {e}"))?;
    let missing = p.missing_files(staged);
    if !missing.is_empty() {
        return Err(format!(
            "This recording is missing files: {}",
            missing.join(", ")
        ));
    }
    let key = p.id.clone();
    let here = candidates(root, &key);
    let twin = here
        .iter()
        .find(|c| c.rev.as_deref() == Some(from.rev.as_str()))
        .or_else(|| {
            here.iter()
                .find(|c| c.project.id == key && same_content(staged, &p, &c.dir, &c.project))
        });
    if let Some(t) = twin {
        return Ok(Landed {
            dir: t.dir.clone(),
            already: true,
            id: t.project.id.clone(),
            fresh_id: false,
        });
    }
    let fresh_id = !here.is_empty();
    if fresh_id {
        p.id = crate::ids::new_id();
    }
    p.extra.insert(
        IMPORTED_FROM.into(),
        json!({ "device_id": from.device_id, "project_id": key, "rev": from.rev }),
    );
    if let Some(e) = crate::edited::read(staged) {
        p.extra[IMPORTED_FROM][crate::edited::COPIED_AT] = json!(e.at);
    }
    match std::fs::remove_file(staged.join(MANIFEST)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("remove {}: {e}", staged.join(MANIFEST).display())),
    }
    p.save(staged).map_err(|e| e.to_string())?;
    let dir = place(staged, root, &p)?;
    Ok(Landed {
        dir,
        already: false,
        id: p.id,
        fresh_id,
    })
}

/// Renames `staged` into `root` under a free name made from the recording's `created_at` and title.
pub(crate) fn place(staged: &Path, root: &Path, p: &ProjectV1) -> Result<PathBuf, String> {
    let t = created_local(&p.created_at).unwrap_or_else(LocalDateTime::now);
    for _ in 0..8 {
        let dir =
            crate::folder::create_project_dir(root, &t, &p.title).map_err(|e| e.to_string())?;
        std::fs::remove_dir(&dir).map_err(|e| format!("clear {}: {e}", dir.display()))?;
        match std::fs::rename(staged, &dir) {
            Ok(()) => {
                crate::fsio::fsync_dir(root).map_err(|e| e.to_string())?;
                return Ok(dir);
            }
            Err(_) if dir.exists() => continue,
            Err(e) => return Err(format!("move into the Library: {e}")),
        }
    }
    Err("no free folder name in the Library".into())
}

/// Why [`land_back`] added a copy instead of replacing the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The original changed after the copy was made.
    Changed,
    /// The Library no longer has the original.
    Gone,
}

impl Kept {
    /// The value of `put_commit_ok.kept`.
    pub fn as_str(self) -> &'static str {
        match self {
            Kept::Changed => "changed",
            Kept::Gone => "gone",
        }
    }
}

/// What [`land_back`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentBack {
    /// The original was replaced, or already had this content (`already`). `rev` is the
    /// project's [`rev`] now, which the sender records so it can send back again.
    Replaced {
        dir: PathBuf,
        already: bool,
        rev: String,
    },
    /// The original was left alone and the project landed as [`land`] lands one.
    Copied { landed: Landed, why: Kept },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendBackError {
    /// The original is being edited, exported or recorded: nothing changed, and the same call
    /// works once it is free.
    InUse,
    Failed(String),
}

impl From<String> for SendBackError {
    fn from(e: String) -> Self {
        SendBackError::Failed(e)
    }
}

/// Path, size and modification time of every file, and the bytes of `project.json`: equal before
/// and after reading a project means nothing changed it meanwhile.
type Stamp = (Vec<(String, u64, Option<std::time::SystemTime>)>, Vec<u8>);

fn stamp(dir: &Path) -> Result<Stamp, String> {
    let mut files = Vec::new();
    for (rel, path) in project_files(dir)? {
        let meta = std::fs::metadata(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        files.push((rel, meta.len(), meta.modified().ok()));
    }
    let json = dir.join(ProjectV1::FILE_NAME);
    let bytes = std::fs::read(&json).map_err(|e| format!("read {}: {e}", json.display()))?;
    Ok((files, bytes))
}

/// What [`land_back`] found the original to be.
enum Original {
    Same { dir: PathBuf, rev: String },
    Unchanged { found: Box<Candidate>, stamp: Stamp },
    Changed,
    Gone,
}

/// Reads the originals of `staged`; `None` when one changed while it was being read.
fn original(staged: &Path, root: &Path, p: &ProjectV1, base: &str) -> Option<Original> {
    let originals: Vec<Candidate> = candidates(root, &p.id)
        .into_iter()
        .filter(|c| c.project.id == p.id)
        .collect();
    if originals.is_empty() {
        return Some(Original::Gone);
    }
    for found in originals {
        let before = stamp(&found.dir).ok()?;
        let mut read = serde_json::from_slice::<ProjectV1>(&before.1).ok()?;
        read.extra.remove(crate::edited::KEY);
        if read != found.project {
            return None;
        }
        let same = same_content(staged, p, &found.dir, &found.project);
        let rev = rev(&found.dir).ok()?;
        if stamp(&found.dir).ok()? != before {
            return None;
        }
        if same {
            return Some(Original::Same {
                dir: found.dir,
                rev,
            });
        }
        if rev == base {
            return Some(Original::Unchanged {
                found: Box::new(found),
                stamp: before,
            });
        }
    }
    Some(Original::Changed)
}

/// How often [`land_back`] reads an original again that changes while it is being read.
const READS: usize = 3;

/// Lands an edited copy in place of the project it was copied from (ADR-096). The original is the
/// Library project whose `id` is the copy's `imported_from.project_id`. It is replaced only while
/// its [`rev`] is still the copy's `imported_from.rev`; a changed or missing original leaves the
/// copy to [`land`].
///
/// `retire` moves the original out of the Library, somewhere the owner can get it back from (the
/// Trash, or Recently Deleted). The replacement keeps the original's `id`, its own `imported_from`
/// and, when the title is the same, its folder name.
///
/// `alone` runs its argument while no project can be opened or exported: the last look at the
/// original and the swap happen inside it, so an edit saved while the files were being read is
/// never replaced. Everything slow, and everything that needs disk space, comes before it.
pub fn land_back(
    staged: &Path,
    root: &Path,
    from: &Origin,
    in_use: impl Fn(&Path) -> bool,
    retire: impl FnOnce(&Path) -> Result<(), String>,
    alone: impl Fn(&mut dyn FnMut()),
) -> Result<SentBack, SendBackError> {
    let mut p =
        ProjectV1::load(staged).map_err(|e| format!("This recording can't be read: {e}"))?;
    let missing = p.missing_files(staged);
    if !missing.is_empty() {
        return Err(format!("This recording is missing files: {}", missing.join(", ")).into());
    }
    let copied = |why| {
        let landed = land(staged, root, from)?;
        Ok(SentBack::Copied { landed, why })
    };
    let origin = |k: &str| {
        let v = p.extra.get(IMPORTED_FROM)?.get(k)?.as_str()?;
        Some(v.to_owned())
    };
    let (Some(key), Some(base)) = (origin("project_id"), origin("rev")) else {
        return copied(Kept::Gone);
    };
    p.id = key;
    let json = staged.join(ProjectV1::FILE_NAME);
    let arrived = std::fs::read(&json).map_err(|e| format!("read {}: {e}", json.display()))?;
    let mut retire = Some(retire);
    for _ in 0..READS {
        let (found, before) = match original(staged, root, &p, &base) {
            None => continue,
            Some(Original::Gone) => return copied(Kept::Gone),
            Some(Original::Changed) => return copied(Kept::Changed),
            Some(Original::Same { dir, rev }) => {
                return Ok(SentBack::Replaced {
                    dir,
                    already: true,
                    rev,
                });
            }
            Some(Original::Unchanged { found, stamp }) => (found, stamp),
        };
        if found.project.state == ProjectState::Recording || in_use(&found.dir) {
            return Err(SendBackError::InUse);
        }
        let mut new = p.clone();
        match found.project.extra.get(IMPORTED_FROM) {
            Some(v) => new.extra.insert(IMPORTED_FROM.into(), v.clone()),
            None => new.extra.remove(IMPORTED_FROM),
        };
        new.save(staged).map_err(|e| e.to_string())?;
        let mut out = None;
        match rev(staged) {
            Ok(rev) => alone(&mut || {
                out = Some(if in_use(&found.dir) {
                    Err(SendBackError::InUse)
                } else if stamp(&found.dir).ok().as_ref() != Some(&before) {
                    Ok(None)
                } else {
                    let retire = retire.take().expect("one swap");
                    swap(staged, root, &found, &new, retire).map(|dir| {
                        Some(SentBack::Replaced {
                            dir,
                            already: false,
                            rev: rev.clone(),
                        })
                    })
                });
            }),
            Err(e) => out = Some(Err(e.into())),
        }
        match out {
            Some(Ok(Some(done))) => return Ok(done),
            other => {
                // As it arrived, so a retry sends nothing again.
                if staged.is_dir() {
                    crate::fsio::atomic_write(&json, &arrived).map_err(|e| e.to_string())?;
                }
                if let Some(Err(e)) = other {
                    return Err(e);
                }
            }
        }
    }
    Err(SendBackError::InUse)
}

fn swap(
    staged: &Path,
    root: &Path,
    original: &Candidate,
    new: &ProjectV1,
    retire: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, SendBackError> {
    // A camera take not added yet belongs to the project, not to the version that goes away.
    let (theirs, ours) = (
        original.dir.join(crate::takes::TAKES_DIR),
        staged.join(crate::takes::TAKES_DIR),
    );
    let carried = std::fs::rename(&theirs, &ours).is_ok();
    crate::versions::carry(&original.dir, staged);
    let retired = retire(&original.dir);
    if original.dir.exists() {
        if carried {
            let _ = std::fs::rename(&ours, &theirs);
        }
        let _ = std::fs::remove_dir_all(staged.join(crate::versions::DIR));
    }
    retired?;
    if original.dir.exists() {
        return Err("The original could not be moved out of the Library."
            .to_string()
            .into());
    }
    if new.title == original.project.title && std::fs::rename(staged, &original.dir).is_ok() {
        // The project is in place: a failed sync must not be answered with an error.
        let _ = crate::fsio::fsync_dir(root);
        return Ok(original.dir.clone());
    }
    place(staged, root, new).map_err(|e| {
        SendBackError::Failed(format!(
            "The new version could not be moved into the Library ({e}). The original is with your \
             deleted projects; put it back from there."
        ))
    })
}

/// Gives each Library project an `id` of its own again: putting a replaced original back from the
/// Trash, or duplicating a folder in the file manager, leaves two with one `id`, and a device
/// that asks for that `id` could get either. The one changed last keeps it. A project `in_use`
/// is left for the next time.
pub fn separate_ids(root: &Path, in_use: impl Fn(&Path) -> bool) -> usize {
    let mut by_id: std::collections::BTreeMap<String, Vec<(PathBuf, ProjectV1)>> =
        std::collections::BTreeMap::new();
    for dir in std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n != INCOMING))
        .filter(|p| crate::folder::is_project_dir(p))
    {
        if let Ok(p) = ProjectV1::load(&dir) {
            by_id.entry(p.id.clone()).or_default().push((dir, p));
        }
    }
    let mut changed = 0;
    for mut same in by_id.into_values().filter(|v| v.len() > 1) {
        same.sort_by_cached_key(|(dir, _)| {
            let at = std::fs::metadata(dir.join(ProjectV1::FILE_NAME)).and_then(|m| m.modified());
            (std::cmp::Reverse(at.ok()), dir.clone())
        });
        for (dir, mut p) in same.into_iter().skip(1) {
            if p.state == ProjectState::Recording || in_use(&dir) {
                continue;
            }
            p.id = crate::ids::new_id();
            if p.save(&dir).is_ok() {
                changed += 1;
            }
        }
    }
    changed
}

/// After [`land_back`] replaced the original, the copy in `dir` is based on the original's new
/// `rev`, so it can be sent back again. `edited_at` is when the version that was sent was last
/// changed ([`crate::edited`]). Does nothing to a project that was not copied from `project_id`.
pub fn based_on(p: &mut ProjectV1, project_id: &str, rev: &str, edited_at: Option<i64>) -> bool {
    let Some(from) = p
        .extra
        .get_mut(IMPORTED_FROM)
        .and_then(|v| v.as_object_mut())
        .filter(|f| f.get("project_id").and_then(|v| v.as_str()) == Some(project_id))
    else {
        return false;
    };
    from.insert("rev".into(), json!(rev));
    match edited_at {
        Some(at) => from.insert(crate::edited::COPIED_AT.into(), json!(at)),
        None => from.remove(crate::edited::COPIED_AT),
    };
    true
}

#[cfg(test)]
mod tests;
