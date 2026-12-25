//! Projects copied between a person's own devices through their iCloud (ADR-101). It is an
//! outbox, not sync: a copy is put in, any of their devices adds it to its Library with
//! [`crate::landing::land`], and nothing is ever edited in place.
//!
//! One copy is a plain folder, so the system can move and fetch its files one by one:
//! `Outbox/<project id>-<rev>/files/<path>` and `item.json`, which lists every file with its size
//! and SHA-256. Files arrive on another device in any order; one without
//! `item.json` is not shown, and a copy is added only when every file matches the list. The
//! device that adds a copy deletes it from iCloud, whose space is the person's.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::edited::{Copies, Edit, Other};
use crate::landing::{INCOMING, Landed, Origin, land, project_files, rev_of};
use crate::project::{Extra, ProjectState, ProjectV1};

pub const OUTBOX: &str = "Outbox";
pub const ITEM: &str = "item.json";
const FILES: &str = "files";
const VERSION: u32 = 1;

/// A device deletes the copies it put in after this long.
pub const KEPT_S: i64 = 30 * 24 * 60 * 60;

pub const OFF: &str = "iCloud Drive isn't available. Sign in to iCloud and turn on iCloud Drive in the system settings.";
pub const CANCELLED: &str = "Cancelled";
const GONE: &str = "This copy was removed from iCloud.";
const NEWER: &str =
    "This copy was made by a newer simple-capture. Update simple-capture to add it.";

/// Where the content of one file of the synced folder is, each from 0 to 1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileState {
    /// On this device; 1 only when the file can be read without waiting.
    pub here: f64,
    /// In iCloud.
    pub sent: f64,
    pub problem: Option<String>,
}

impl FileState {
    pub fn is_here(&self) -> bool {
        self.here >= 1.0
    }
}

/// The synced folder: iCloud's (`sc_av_apple::icloud`), or a plain one in tests.
pub trait Drive: Send + Sync {
    /// The folder's root; `None` while iCloud Drive is off.
    fn documents(&self) -> Option<PathBuf>;
    fn state(&self, file: &Path) -> FileState;
    /// Asks for a file's content; it arrives later.
    fn download(&self, file: &Path) -> Result<(), String>;
    /// Runs `f`, which moves or deletes `path`, while nothing else reads or writes it.
    fn alone(&self, path: &Path, f: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String>;
}

/// A plain folder in place of iCloud, for tests and development.
#[derive(Debug, Clone)]
pub struct Folder(pub PathBuf);

impl Drive for Folder {
    fn documents(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }

    fn state(&self, file: &Path) -> FileState {
        let here = if file.is_file() { 1.0 } else { 0.0 };
        FileState {
            here,
            sent: here,
            problem: None,
        }
    }

    fn download(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }

    fn alone(&self, _: &Path, f: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
        f()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemFile {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

/// `item.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub v: u32,
    pub project_id: String,
    pub title: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ns: Option<i64>,
    /// The [`crate::landing::rev`] of the files.
    pub rev: String,
    pub device_id: String,
    pub device_name: String,
    /// Unix seconds.
    pub copied_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<Edit>,
    pub files: Vec<ItemFile>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Item {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    /// Another device wrote the list, so nothing in it may point outside the copy.
    fn check(&self) -> Result<(), String> {
        if self.v > VERSION {
            return Err(NEWER.into());
        }
        let bad = |what: &str| Err(format!("This copy can't be read ({what})."));
        if !plain(&self.project_id) {
            return bad("project id");
        }
        let mut seen = std::collections::HashSet::new();
        for f in &self.files {
            if !relative(&f.path) || !seen.insert(f.path.to_lowercase()) {
                return bad("file name");
            }
        }
        if !self.files.iter().any(|f| f.path == ProjectV1::FILE_NAME) {
            return bad("no project file");
        }
        Ok(())
    }
}

/// Which device puts copies in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// One copy, as the apps list it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Its folder in the outbox, which names it for [`take`] and [`remove`].
    pub name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ns: Option<i64>,
    pub device_name: String,
    /// This device put it in.
    pub mine: bool,
    pub copied_at: i64,
    pub bytes: u64,
    /// How much of it is on this device.
    pub here_bytes: u64,
    /// How much of it is in iCloud; less than `bytes` while it is being uploaded.
    pub sent_bytes: u64,
    /// The Library has this copy, or the project it was made from.
    pub in_library: bool,
    /// This copy next to the Library's, where that can be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<Other>,
    /// Why it can't be added, or can't be uploaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Whether [`take`] can add it.
    pub usable: bool,
}

/// Bytes done and in all; false stops the work with [`CANCELLED`].
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn part(bytes: u64, fraction: f64) -> u64 {
    if fraction >= 1.0 {
        bytes
    } else {
        (bytes as f64 * fraction.max(0.0)) as u64
    }
}

fn relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', '\0', ':'])
        && !path.split('/').any(|p| p.is_empty() || p.starts_with('.'))
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

fn outbox(drive: &dyn Drive) -> Result<PathBuf, String> {
    Ok(drive.documents().ok_or(OFF)?.join(OUTBOX))
}

fn file_in(dir: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(dir.join(FILES), |dir, part| dir.join(part))
}

/// `item.json` of a copy; `None` while it is not on this device, and asks for it then.
fn read_item(drive: &dyn Drive, dir: &Path) -> Option<Result<Item, String>> {
    let file = dir.join(ITEM);
    if !drive.state(&file).is_here() {
        let _ = drive.download(&file);
        return None;
    }
    let read = match std::fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => Err(e.to_string()),
        Ok(b) => serde_json::from_slice::<Item>(&b).map_err(|e| e.to_string()),
    };
    Some(read.map_err(|e| format!("This copy can't be read: {e}")))
}

fn copies(outbox: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(outbox)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(plain))
        .collect();
    out.sort();
    out
}

fn in_library(root: &Path) -> Vec<(String, Option<String>, Option<String>)> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| crate::folder::is_project_dir(p))
        .filter_map(|p| ProjectV1::load(&p).ok())
        .map(|p| {
            let from = p.extra.get(crate::landing::IMPORTED_FROM);
            let text = |k: &str| {
                from.and_then(|f| f.get(k))
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            };
            let (project, rev) = (text("project_id"), text("rev"));
            (p.id, project, rev)
        })
        .collect()
}

/// Every copy whose list has arrived, newest first.
pub fn list(drive: &dyn Drive, device: &Device, library: &Path) -> Result<Vec<Entry>, String> {
    let dirs = copies(&outbox(drive)?);
    let (have, edits) = if dirs.is_empty() {
        (Vec::new(), None)
    } else {
        (in_library(library), Some(Copies::of(library)))
    };
    let mut out = Vec::new();
    for dir in dirs {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        let item = match read_item(drive, &dir) {
            None => continue,
            Some(Ok(item)) => item,
            Some(Err(problem)) => {
                out.push(Entry {
                    title: name.clone(),
                    name,
                    created_at: None,
                    duration_ns: None,
                    device_name: String::new(),
                    mine: false,
                    copied_at: 0,
                    bytes: 0,
                    here_bytes: 0,
                    sent_bytes: 0,
                    in_library: false,
                    other: None,
                    problem: Some(problem),
                    usable: false,
                });
                continue;
            }
        };
        let bad = item.check().err();
        let mine = item.device_id == device.id;
        let (mut here_bytes, mut sent_bytes, mut problem) = (0, 0, None);
        if bad.is_none() {
            for f in &item.files {
                let s = drive.state(&file_in(&dir, &f.path));
                here_bytes += part(f.bytes, s.here);
                sent_bytes += part(f.bytes, if s.is_here() { s.sent } else { 1.0 });
                problem = problem.or(s.problem);
            }
        }
        let in_library = have.iter().any(|(id, from, rev)| {
            (mine && *id == item.project_id)
                || (from.as_deref() == Some(&item.project_id) && rev.as_deref() == Some(&item.rev))
        });
        out.push(Entry {
            name,
            title: item.title.clone(),
            created_at: Some(item.created_at.clone()),
            duration_ns: item.duration_ns,
            device_name: item.device_name.clone(),
            mine,
            copied_at: item.copied_at,
            bytes: item.bytes(),
            here_bytes,
            sent_bytes,
            in_library,
            other: item
                .edited
                .and_then(|e| edits.as_ref()?.compare(&item.project_id, e)),
            usable: bad.is_none(),
            problem: bad.or(problem),
        });
    }
    out.sort_by(|a, b| b.copied_at.cmp(&a.copied_at).then(a.name.cmp(&b.name)));
    Ok(out)
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn at(what: &str, p: &Path, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::StorageFull {
        return "There is not enough free space on this device.".into();
    }
    format!("{what} {}: {e}", p.display())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| at("create", dir, &e))?;
    }
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| at("copy", from, &e))
}

fn staging(library: &Path, name: &str) -> Scratch {
    Scratch(library.join(INCOMING).join(format!("{name}.part")))
}

/// Copies `project`, a folder of the Library at `library`, into iCloud. Answers the copy's name; a
/// copy of the same content that is there already is left alone. Older copies of the project from
/// this device are deleted.
pub fn put(
    drive: &dyn Drive,
    project: &Path,
    library: &Path,
    device: &Device,
    now: i64,
    progress: Progress<'_>,
) -> Result<String, String> {
    let outbox = outbox(drive)?;
    let stage = staging(library, &format!("cloud-{}", crate::ids::new_id()));
    let files = project_files(project)?;
    for (rel, path) in &files {
        if !relative(rel) {
            return Err(format!(
                "“{rel}” has a name that can't be copied to iCloud."
            ));
        }
        if !progress(0, 0) {
            return Err(CANCELLED.into());
        }
        copy_file(path, &file_in(&stage.0, rel))?;
    }
    let staged = stage.0.join(FILES);
    let p = ProjectV1::load(&staged).map_err(|e| format!("This recording can't be read: {e}"))?;
    if p.state == ProjectState::Recording {
        return Err("This recording is still in progress.".into());
    }
    if !plain(&p.id) {
        return Err("This recording's id is not valid.".into());
    }
    let missing = p.missing_files(&staged);
    if !missing.is_empty() {
        return Err(format!(
            "This recording is missing files: {}",
            missing.join(", ")
        ));
    }
    let staged_files = project_files(&staged)?;
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let total: u64 = staged_files.iter().map(|(_, p)| size(p)).sum();
    let mut done = 0;
    let mut listed = Vec::new();
    for (path, file) in &staged_files {
        let sha256 = crate::sha::sha256_file_with(file, &mut |n| {
            done += n;
            progress(done, total)
        })
        .map_err(|e| e.to_string())?
        .ok_or(CANCELLED)?;
        listed.push(ItemFile {
            path: path.clone(),
            bytes: size(file),
            sha256,
        });
    }
    let rev = rev_of(
        listed
            .iter()
            .map(|f| (f.path.as_str(), f.bytes, f.sha256.as_str())),
    );
    let name = format!("{}-{}", p.id, &rev[..12]);
    let dir = outbox.join(&name);
    if matches!(read_item(drive, &dir), Some(Ok(there)) if there.rev == rev) {
        return Ok(name);
    }
    let item = Item {
        v: VERSION,
        project_id: p.id.clone(),
        title: p.title.clone(),
        created_at: p.created_at.clone(),
        duration_ns: p.duration_ns(),
        rev,
        device_id: device.id.clone(),
        device_name: device.name.clone(),
        copied_at: now,
        edited: crate::edited::read(&staged),
        files: listed,
        extra: Extra::new(),
    };
    let json = serde_json::to_vec_pretty(&item).map_err(|e| e.to_string())?;
    crate::fsio::atomic_write(&stage.0.join(ITEM), &json).map_err(|e| e.to_string())?;
    drive.alone(&dir, &mut || {
        std::fs::create_dir_all(&outbox).map_err(|e| at("create", &outbox, &e))?;
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| at("replace", &dir, &e))?;
        }
        match std::fs::rename(&stage.0, &dir) {
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
            moved => return moved.map_err(|e| at("move", &dir, &e)),
        }
        let copied = item
            .files
            .iter()
            .try_for_each(|f| copy_file(&file_in(&stage.0, &f.path), &file_in(&dir, &f.path)))
            .and_then(|()| copy_file(&stage.0.join(ITEM), &dir.join(ITEM)));
        if copied.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        copied
    })?;
    for old in copies(&outbox) {
        let superseded = old != dir
            && matches!(read_item(drive, &old), Some(Ok(o))
                if o.project_id == item.project_id && o.device_id == device.id);
        if superseded {
            delete(drive, &old)?;
        }
    }
    Ok(name)
}

fn delete(drive: &dyn Drive, dir: &Path) -> Result<(), String> {
    drive.alone(dir, &mut || match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(at("delete", dir, &e)),
        _ => Ok(()),
    })
}

fn named(drive: &dyn Drive, name: &str) -> Result<PathBuf, String> {
    if !plain(name) {
        return Err("no such copy in iCloud".into());
    }
    Ok(outbox(drive)?.join(name))
}

/// Deletes a copy from iCloud, for all devices. Libraries keep what they added.
pub fn remove(drive: &dyn Drive, name: &str) -> Result<(), String> {
    delete(drive, &named(drive, name)?)
}

/// Deletes the copies this device put in more than [`KEPT_S`] ago; returns how many.
pub fn expire(drive: &dyn Drive, device: &Device, now: i64) -> usize {
    let Ok(outbox) = outbox(drive) else { return 0 };
    copies(&outbox)
        .into_iter()
        .filter(|dir| {
            matches!(read_item(drive, dir), Some(Ok(i))
                if i.device_id == device.id && now - i.copied_at > KEPT_S)
        })
        .filter(|dir| delete(drive, dir).is_ok())
        .count()
}

const LOOK_EVERY: Duration = Duration::from_millis(400);
/// iCloud may drop a request; asking again for a file on its way changes nothing.
const ASK_AGAIN_AFTER: u32 = 75;

/// Adds a copy to the Library at `library`: asks iCloud for the files that are not here, waits
/// for them, checks each against the list, lands the project and deletes the copy. `stop` ends
/// the wait.
pub fn take(
    drive: &dyn Drive,
    name: &str,
    library: &Path,
    stop: &AtomicBool,
    progress: Progress<'_>,
) -> Result<Landed, String> {
    let dir = named(drive, name)?;
    let item = read_item(drive, &dir).ok_or(GONE)??;
    item.check()?;
    let total = item.bytes();
    let mut looks = 0;
    loop {
        let (mut here, mut waiting) = (0, false);
        for f in &item.files {
            let file = file_in(&dir, &f.path);
            let s = drive.state(&file);
            here += part(f.bytes, s.here);
            if s.is_here() {
                continue;
            }
            if let Some(problem) = s.problem {
                return Err(problem);
            }
            waiting = true;
            if looks % ASK_AGAIN_AFTER == 0 {
                drive.download(&file)?;
            }
        }
        if stop.load(Ordering::Relaxed) || !progress(here, total) {
            return Err(CANCELLED.into());
        }
        if !waiting {
            break;
        }
        if !dir.is_dir() {
            return Err(GONE.into());
        }
        looks += 1;
        std::thread::sleep(LOOK_EVERY);
    }
    let stage = staging(library, &format!("cloud-{}", crate::ids::new_id()));
    for f in &item.files {
        let to = f.path.split('/').fold(stage.0.clone(), |d, p| d.join(p));
        copy_file(&file_in(&dir, &f.path), &to)?;
        let sha = crate::sha::sha256_file_with(&to, &mut |_| !stop.load(Ordering::Relaxed))
            .map_err(|e| e.to_string())?
            .ok_or(CANCELLED)?;
        if sha != f.sha256 {
            return Err(format!(
                "“{}” did not arrive whole. Copy it to iCloud again.",
                item.title
            ));
        }
    }
    let landed = land(
        &stage.0,
        library,
        &Origin {
            device_id: Some(item.device_id.clone()),
            rev: item.rev.clone(),
        },
    )?;
    // What stays behind is only space: the list shows it as added, with Remove.
    let _ = delete(drive, &dir);
    Ok(landed)
}

/// What a copy to or from iCloud came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// `put` or `take`.
    pub op: String,
    pub title: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
    /// The Library had this copy already.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub already: bool,
    /// The project folder a `take` added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A copy under way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub op: String,
    pub title: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

/// What the apps' iCloud screens show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// iCloud Drive is on for this app.
    pub ready: bool,
    pub items: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<Running>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Outcome>,
}

#[derive(Default)]
struct Work {
    running: Option<(Running, Arc<AtomicBool>)>,
    last: Option<Outcome>,
}

type Done = Box<dyn Fn(&Outcome) + Send + Sync>;

/// Runs one copy at a time on a thread of its own, for the Mac and the phone app.
pub struct Cloud {
    drive: Arc<dyn Drive>,
    device: Device,
    /// Hears of every finished copy.
    done: Done,
    work: Mutex<Work>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Cloud {
    pub fn new(drive: Arc<dyn Drive>, device: Device, done: Done) -> Arc<Cloud> {
        Arc::new(Cloud {
            drive,
            device,
            done,
            work: Mutex::default(),
        })
    }

    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the synced folder and the Library, so never on a UI thread.
    pub fn status(&self, library: &Path) -> Status {
        let items = list(&*self.drive, &self.device, library);
        let work = self.work();
        Status {
            ready: items.is_ok(),
            items: items.unwrap_or_default(),
            running: work.running.as_ref().map(|(r, _)| r.clone()),
            last: work.last.clone(),
        }
    }

    pub fn expire(&self) -> usize {
        expire(&*self.drive, &self.device, now())
    }

    pub fn put(self: &Arc<Self>, project: PathBuf, library: PathBuf) -> Result<(), String> {
        let title = ProjectV1::load(&project)
            .map_err(|e| format!("This recording can't be read: {e}"))?
            .title;
        let me = self.clone();
        self.start("put", title, move |stop, progress| {
            put(
                &*me.drive,
                &project,
                &library,
                &me.device,
                now(),
                &mut |done, total| progress(done, total) && !stop.load(Ordering::Relaxed),
            )
            .map(|_| None)
        })
    }

    pub fn take(self: &Arc<Self>, name: &str, library: PathBuf) -> Result<(), String> {
        let dir = named(&*self.drive, name)?;
        let title = read_item(&*self.drive, &dir).ok_or(GONE)??.title;
        let (me, name) = (self.clone(), name.to_owned());
        self.start("take", title, move |stop, progress| {
            take(&*me.drive, &name, &library, stop, progress).map(Some)
        })
    }

    pub fn cancel(&self) {
        if let Some((_, stop)) = &self.work().running {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        remove(&*self.drive, name)
    }

    fn start(
        self: &Arc<Self>,
        op: &str,
        title: String,
        copy: impl FnOnce(&AtomicBool, Progress<'_>) -> Result<Option<Landed>, String> + Send + 'static,
    ) -> Result<(), String> {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut work = self.work();
            if let Some((r, _)) = &work.running {
                return Err(format!("“{}” is still being copied.", r.title));
            }
            work.last = None;
            work.running = Some((
                Running {
                    op: op.into(),
                    title: title.clone(),
                    done_bytes: 0,
                    total_bytes: 0,
                },
                stop.clone(),
            ));
        }
        let (me, op) = (self.clone(), op.to_owned());
        let spawned = std::thread::Builder::new()
            .name("icloud".into())
            .spawn(move || {
                let copied = copy(&stop, &mut |done, total| {
                    if let Some((r, _)) = &mut me.work().running {
                        (r.done_bytes, r.total_bytes) = (done, total);
                    }
                    true
                });
                let mut out = Outcome {
                    op,
                    title,
                    ok: copied.is_ok(),
                    cancelled: false,
                    already: false,
                    dir: None,
                    error: None,
                };
                match copied {
                    Ok(Some(landed)) => {
                        out.already = landed.already;
                        out.dir = Some(landed.dir);
                    }
                    Ok(None) => {}
                    Err(e) if e == CANCELLED => out.cancelled = true,
                    Err(e) => out.error = Some(e),
                }
                {
                    let mut work = me.work();
                    work.running = None;
                    work.last = Some(out.clone());
                }
                (me.done)(&out);
            });
        spawned.map(|_| ()).map_err(|e| {
            self.work().running = None;
            e.to_string()
        })
    }
}

#[cfg(test)]
mod tests;
