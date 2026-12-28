//! Atomic file writes (ARCHITECTURE §6 Rules).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::project::ProjectV1;
use crate::{Error, Result};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Temp file in the same folder, fsync, rename over `path`, fsync the folder. A reader (or a
/// crash) sees either the old file or the new one, never a mix.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path.file_name().ok_or_else(|| {
        Error::Invalid(format!("atomic_write: no file name in {}", path.display()))
    })?;
    let dir = parent_dir(path);
    let tmp = dir.join(format!(
        ".{}.tmp-{}-{}",
        name.to_string_lossy(),
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = write_synced(&tmp, bytes).and_then(|()| {
        fs::rename(&tmp, path).map_err(|e| Error::io_at(e, "rename temp file over", path))
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    fsync_dir(&dir)
}

/// Makes a rename or create inside `dir` durable. On Windows this is a no-op beyond checking that
/// `dir` exists (directory handles cannot be flushed there; NTFS journals the rename).
pub fn fsync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(dir)
            .and_then(|f| f.sync_all())
            .map_err(|e| Error::io_at(e, "fsync folder", dir))
    }
    #[cfg(not(unix))]
    {
        fs::metadata(dir)
            .map(|_| ())
            .map_err(|e| Error::io_at(e, "fsync folder", dir))
    }
}

fn write_synced(tmp: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
        .map_err(|e| Error::io_at(e, "create temp file", tmp))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| Error::io_at(e, "write temp file", tmp))
}

/// Moves `from` to `to`, also to another volume, where only a whole copy gets the name.
pub fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    fs::copy(from, &part)
        .and_then(|_| fs::rename(&part, to))
        .inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })?;
    let _ = fs::remove_file(from);
    Ok(())
}

pub(crate) fn same_content(a: &Path, b: &Path) -> bool {
    use std::io::{BufRead, BufReader};
    let open = |p: &Path| {
        let f = File::open(p).ok()?;
        Some((
            f.metadata().ok()?.len(),
            BufReader::with_capacity(1 << 20, f),
        ))
    };
    let (Some((la, mut a)), Some((lb, mut b))) = (open(a), open(b)) else {
        return false;
    };
    if la != lb {
        return false;
    }
    loop {
        let (Ok(x), Ok(y)) = (a.fill_buf(), b.fill_buf()) else {
            return false;
        };
        let n = x.len().min(y.len());
        if n == 0 {
            return x.len() == y.len();
        }
        if x[..n] != y[..n] {
            return false;
        }
        a.consume(n);
        b.consume(n);
    }
}

/// Files going into a project. Until [`Placed::save`] has saved the project with them, each
/// is also still where it came from when the disk can link files, and dropping this takes them out
/// again, so neither an error nor a crash loses one.
#[derive(Debug, Default)]
pub(crate) struct Placed(Vec<(PathBuf, PathBuf)>);

impl Placed {
    pub fn add(&mut self, from: &Path, to: &Path) -> Result<()> {
        if fs::hard_link(from, to).is_err() && fs::rename(from, to).is_err() {
            fs::copy(from, to).map_err(|e| {
                let _ = fs::remove_file(to);
                Error::io_at(e, "copy", from)
            })?;
        }
        self.0.push((from.to_path_buf(), to.to_path_buf()));
        Ok(())
    }

    pub fn and(&mut self, mut more: Placed) {
        self.0.append(&mut more.0);
    }

    /// Saves `p`, which lists these files, and lets go of where they came from. When that fails,
    /// the project and the files are as they were.
    pub fn save(mut self, p: &ProjectV1, dir: &Path) -> Result<()> {
        save_or_restore(p, dir)?;
        for (from, _) in self.0.drain(..) {
            let _ = fs::remove_file(from);
        }
        Ok(())
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        for (from, to) in self.0.iter().rev() {
            let _ = if from.exists() {
                fs::remove_file(to)
            } else {
                fs::rename(to, from)
            };
        }
    }
}

const PARTIAL: &str = ".copying";

/// Removes what a crash left of copies into `dir`.
pub(crate) fn clear_partial(dir: &Path) {
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') && name.ends_with(PARTIAL) {
            let _ = fs::remove_file(f.path());
        }
    }
}

/// Copies going into a project from files that stay where they are. Until [`Copied::save`] has saved
/// the project with them, dropping this takes them out again.
#[derive(Debug, Default)]
pub(crate) struct Copied {
    added: Vec<PathBuf>,
    /// Files with new contents, and the old.
    replaced: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl Copied {
    /// A file already at `to` must be the same as `from`; it stays whatever happens. A crash
    /// leaves no more than a hidden part of a copy, for [`clear_partial`].
    pub fn add(&mut self, from: &Path, to: &Path) -> Result<()> {
        if to.exists() {
            return Ok(());
        }
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        let part = to.with_file_name(format!(".{name}{PARTIAL}"));
        fs::copy(from, &part)
            .and_then(|_| fs::rename(&part, to))
            .map_err(|e| {
                let _ = fs::remove_file(&part);
                Error::io_at(e, "copy", from)
            })?;
        self.made(to.to_path_buf());
        Ok(())
    }

    /// `path` is a new file that goes with these.
    pub fn made(&mut self, path: PathBuf) {
        self.added.push(path);
    }

    pub fn replace(&mut self, path: &Path, bytes: &[u8]) -> Result<()> {
        let old = fs::read(path).ok();
        atomic_write(path, bytes)?;
        self.replaced.push((path.to_path_buf(), old));
        Ok(())
    }

    /// Saves `p`, which lists these files. When that fails, the project is as it was.
    pub fn save(mut self, p: &ProjectV1, dir: &Path) -> Result<()> {
        save_or_restore(p, dir)?;
        self.added.clear();
        self.replaced.clear();
        Ok(())
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        for path in &self.added {
            let _ = fs::remove_file(path);
        }
        for (path, old) in &self.replaced {
            let _ = match old {
                Some(b) => atomic_write(path, b),
                None => fs::remove_file(path).map_err(Error::from),
            };
        }
    }
}

fn save_or_restore(p: &ProjectV1, dir: &Path) -> Result<()> {
    let path = dir.join(ProjectV1::FILE_NAME);
    let before = fs::read(&path);
    p.save(dir).inspect_err(|_| {
        if let Ok(b) = before {
            let _ = atomic_write(&path, &b);
        }
    })
}

pub(crate) fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}
