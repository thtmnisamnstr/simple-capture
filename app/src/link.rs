//! The device link in the Mac app (docs/IOS_PLAN.md D6.2, G.5, G.6, ADR-074, ADR-075, ADR-076):
//! the `link_*` app actions drive `sc-companion link`, which is spawned by `link_open` and never
//! at launch unless "Keep sharing while simple-capture is open" is on, which it is by default
//! (ADR-081), because its first browse can show the Local Network prompt. This Mac copies with
//! every paired iPhone, iPad and Mac, and serves its own Library to them while the sheet is open
//! and "Let Other Devices Copy with This Mac" is on, or all the time with "Keep sharing". Other
//! OSes answer every action with `{"available": false}`.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::commands::{arg, opt_arg};

pub const ACTIONS: [&str; 20] = [
    "link_open",
    "link_close",
    "link_pair_begin",
    "link_pair_cancel",
    "link_projects",
    "link_pull",
    "link_cancel",
    "link_forget",
    "link_exports",
    "link_pull_export",
    "link_push",
    "link_save_export",
    "link_serve",
    "link_pair_enter",
    "link_keep",
    "link_share_code",
    "link_status",
    "link_remote",
    "link_captures",
    "link_capture_reload",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Open,
    Close,
    PairBegin,
    PairCancel,
    Projects {
        device: String,
    },
    Exports {
        device: String,
    },
    Pull {
        device: String,
        project: String,
    },
    PullExport {
        device: String,
        export: String,
    },
    PushProject {
        device: String,
        name: String,
    },
    PushVideo {
        device: String,
        path: Option<PathBuf>,
    },
    SaveExport {
        path: PathBuf,
        folder: Option<PathBuf>,
    },
    Cancel,
    Forget {
        device: String,
    },
    Serve {
        on: bool,
    },
    PairEnter {
        code: String,
    },
    Keep {
        on: bool,
    },
    /// "Send Code with AirDrop…": the share menu for the shown code as a `.scpair` file.
    ShareCode {
        at: Value,
    },
    /// Whether this Mac shares, without starting anything (the recorder's first-run note).
    Status,
    /// "Let paired devices control recording" (ADR-085): remembered, on by default.
    Remote {
        on: bool,
    },
    /// The phones chosen as the camera or microphone (ADR-086) and the recordings' captures;
    /// keeps a capture link open to each chosen phone.
    Captures,
    /// The editor's "Reload": saves, adds the phones' copied recordings, reopens.
    CaptureReload {
        project_dir: PathBuf,
    },
}

pub fn unavailable() -> Value {
    json!({ "available": false })
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn stub_reply(action: &str, _args: &Value) -> crate::core::Reply {
    if ACTIONS.contains(&action) {
        Ok(unavailable())
    } else {
        Err(format!("unknown app action {action:?}"))
    }
}

fn device(args: &Value) -> Result<String, String> {
    let d: String = arg(args, "device")?;
    let ok = !d.is_empty()
        && d.len() <= 128
        && d.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then_some(d)
        .ok_or_else(|| "argument \"device\": not a device id".into())
}

fn absolute(args: &Value, name: &str) -> Result<Option<PathBuf>, String> {
    let p: Option<String> = opt_arg(args, name)?;
    match p.map(PathBuf::from) {
        Some(p) if !p.is_absolute() => Err(format!("argument {name:?}: not an absolute path")),
        p => Ok(p),
    }
}

pub fn parse(action: &str, args: &Value) -> Result<Request, String> {
    Ok(match action {
        "link_open" => Request::Open,
        "link_status" => Request::Status,
        "link_close" => Request::Close,
        "link_pair_begin" => Request::PairBegin,
        "link_pair_cancel" => Request::PairCancel,
        "link_cancel" => Request::Cancel,
        "link_projects" => Request::Projects {
            device: device(args)?,
        },
        "link_exports" => Request::Exports {
            device: device(args)?,
        },
        "link_forget" => Request::Forget {
            device: device(args)?,
        },
        "link_pull" => {
            let project: String = arg(args, "project")?;
            if crate::import::part_dir(Path::new(""), &project).is_none() {
                return Err("argument \"project\": not a project id".into());
            }
            Request::Pull {
                device: device(args)?,
                project,
            }
        }
        "link_pull_export" => {
            let export: String = arg(args, "export")?;
            let ok = !export.is_empty()
                && export.len() <= 255
                && !export.starts_with('.')
                && !export.contains(['/', '\\', '\0']);
            if !ok {
                return Err("argument \"export\": not an export name".into());
            }
            Request::PullExport {
                device: device(args)?,
                export,
            }
        }
        "link_push" => match arg::<String>(args, "kind")?.as_str() {
            "project" => Request::PushProject {
                device: device(args)?,
                name: arg(args, "name")?,
            },
            "export" => Request::PushVideo {
                device: device(args)?,
                path: absolute(args, "path")?,
            },
            other => {
                return Err(format!(
                    "argument \"kind\": {other:?} is not project or export"
                ));
            }
        },
        "link_save_export" => Request::SaveExport {
            path: absolute(args, "path")?.ok_or("missing argument \"path\"")?,
            folder: absolute(args, "folder")?,
        },
        "link_serve" => Request::Serve {
            on: arg(args, "on")?,
        },
        "link_keep" => Request::Keep {
            on: arg(args, "on")?,
        },
        "link_remote" => Request::Remote {
            on: arg(args, "on")?,
        },
        "link_captures" => Request::Captures,
        "link_capture_reload" => Request::CaptureReload {
            project_dir: absolute(args, "project_dir")?
                .ok_or("missing argument \"project_dir\"")?,
        },
        "link_share_code" => {
            crate::document::share_args(args)?;
            Request::ShareCode { at: args.clone() }
        }
        "link_pair_enter" => {
            let code: String = arg(args, "code")?;
            let ok =
                !code.trim().is_empty() && code.len() <= 600 && !code.chars().any(char::is_control);
            if !ok {
                return Err("argument \"code\": not a pairing code".into());
            }
            Request::PairEnter { code }
        }
        other => return Err(format!("unknown app action {other:?}")),
    })
}

/// G.5 Keys: `peers.json` and `mac_id` live here, read and written only by the helper.
pub fn state_dir(data: &Path) -> PathBuf {
    data.join("link")
}

pub fn cache_dir(data: &Path) -> PathBuf {
    data.join("link-cache")
}

/// Where pushes from other devices are staged while this Mac serves (ADR-076): inside the
/// Library's `.sc-incoming`, so landing a project is one rename and the Library listing skips it.
pub fn push_staging(library: &Path) -> PathBuf {
    library.join(crate::library::INCOMING).join("link-staging")
}

/// Pushes that never finished (ADR-082): what other devices left in `link-staging` and the
/// `.part` folders of copies that never landed, once nothing has changed them for
/// [`crate::import::STALE_AFTER`]. Runs when sharing starts. Returns how many were deleted.
pub fn sweep_staging(library: &Path) -> usize {
    crate::import::sweep_entries(&push_staging(library), crate::import::STALE_AFTER)
        + crate::import::sweep(library)
}

/// The poster `list` fetched for a phone project, served as `sc://linkposter/<device>/<id>.jpg`.
pub fn poster_file(data: &Path, device: &str, id: &str) -> Option<PathBuf> {
    let plain = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    (plain(device) && plain(id)).then(|| {
        cache_dir(data)
            .join("posters")
            .join(device)
            .join(format!("{id}.jpg"))
    })
}

/// `name` in `folder`, or `<stem> 2.<ext>`, `<stem> 3.<ext>` … when taken: never overwrites.
pub fn free_name(folder: &Path, name: &str) -> PathBuf {
    let first = folder.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| folder.join(format!("{stem} {n}{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Moves the video `src` into `folder` under its own name, or `<stem> 2.<ext>` and so on when
/// taken; a file there with identical content means it is already there, and `src` is deleted
/// (ADR-078). Never overwrites. Returns where it is and whether it was already there.
pub fn land_video(src: &Path, folder: &Path) -> Result<(PathBuf, bool), String> {
    let name = file_name(src);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    let size = std::fs::metadata(src)
        .map_err(|e| format!("read {name}: {e}"))?
        .len();
    let mut sha: Option<String> = None;
    std::fs::create_dir_all(folder).map_err(|e| format!("create {}: {e}", folder.display()))?;
    for n in 1..10_000 {
        let to = if n == 1 {
            folder.join(&name)
        } else {
            folder.join(format!("{stem} {n}{ext}"))
        };
        match std::fs::symlink_metadata(&to) {
            Ok(m) => {
                if m.is_file() && m.len() == size {
                    if sha.is_none() {
                        sha = Some(sc_core::sha::sha256_file(src).map_err(|e| e.to_string())?);
                    }
                    if sc_core::sha::sha256_file(&to).ok() == sha {
                        let _ = std::fs::remove_file(src);
                        return Ok((to, true));
                    }
                }
            }
            Err(_) => {
                sc_core::fsio::move_file(src, &to).map_err(|e| format!("save {name}: {e}"))?;
                return Ok((to, false));
            }
        }
    }
    Err(format!("no free name for {name}"))
}

fn read_prefs(prefs: &Path) -> Value {
    std::fs::read(prefs)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// Sets one choice in `link-prefs.json`, keeping the others.
fn save_pref(prefs: &Path, key: &str, on: bool) -> Result<(), String> {
    if let Some(dir) = prefs.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut v = read_prefs(prefs);
    v[key] = json!(on);
    std::fs::write(prefs, v.to_string()).map_err(|e| e.to_string())
}

/// The "Keep sharing while simple-capture is open" choice (ADR-078): on unless the person turned
/// it off (the owner's default, ADR-081), also when the file is missing or unreadable.
pub fn load_keep(prefs: &Path) -> bool {
    read_prefs(prefs)["keep_sharing"].as_bool().unwrap_or(true)
}

pub fn save_keep(prefs: &Path, on: bool) -> Result<(), String> {
    save_pref(prefs, "keep_sharing", on)
}

/// "Let paired devices control recording" (ADR-085): on unless the person turned it off.
pub fn load_remote(prefs: &Path) -> bool {
    read_prefs(prefs)["remote_control"]
        .as_bool()
        .unwrap_or(true)
}

pub fn save_remote(prefs: &Path, on: bool) -> Result<(), String> {
    save_pref(prefs, "remote_control", on)
}

pub fn prefs_file(data: &Path) -> PathBuf {
    data.join("link-prefs.json")
}

pub fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What Your Devices calls an item another device copies with this Mac (ADR-091). `dir` is
/// `receiving` (a push: `name` is the folder or file name it sent) or `sending` (a copy from this
/// Mac: `name` is the project id, or the video's file name).
pub fn served_title(library: &Path, dir: &str, kind: &str, name: &str) -> String {
    if kind != "project" {
        return name.to_owned();
    }
    if dir == "sending" {
        let found = std::fs::read_dir(library)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| sc_core::folder::is_project_dir(p))
            .find_map(|p| {
                let project = sc_core::project::ProjectV1::load(&p).ok()?;
                (project.id == name).then(|| {
                    Some(project.title.trim().to_owned())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| folder_title(&file_name(&p)))
                })
            });
        return found.unwrap_or_else(|| name.to_owned());
    }
    folder_title(name)
}

/// A project folder's name as people read it: `2026-12-01 09.30.00 Walk.sc` reads "Walk" (the
/// phone app's rule), any other folder loses only `.sc`.
fn folder_title(folder: &str) -> String {
    let stem = folder.strip_suffix(".sc").unwrap_or(folder);
    let b = stem.as_bytes();
    let dated = b.len() > 20
        && b[..20].iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 | 19 => *c == b' ',
            13 | 16 => *c == b'.',
            _ => c.is_ascii_digit(),
        });
    if dated {
        stem[20..].to_owned()
    } else {
        stem.to_owned()
    }
}

#[cfg(target_os = "macos")]
pub use mac::{CaptureEvent, CaptureSpec, Link, LinkConfig, PendingCapture};

/// `<project>/.sync/<device>.jsonl`, where a phone's capture keeps its commands and clock
/// samples (ADR-086); nil for a device id that is not a plain name.
#[cfg(target_os = "macos")]
pub fn sync_file(project_dir: &Path, device: &str) -> Option<PathBuf> {
    let plain = !device.is_empty()
        && device.len() <= 128
        && device
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| project_dir.join(".sync").join(format!("{device}.jsonl")))
}

#[cfg(target_os = "macos")]
pub fn append_line(file: &Path, line: &Value) -> Result<(), String> {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .map_err(|e| format!("open {}: {e}", file.display()))?;
    writeln!(f, "{line}").map_err(|e| format!("write {}: {e}", file.display()))
}

/// Every clock sample in a sync file; lines that do not read are skipped.
#[cfg(target_os = "macos")]
pub fn read_samples(file: &Path) -> Vec<sc_core::clocksync::SyncSample> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| serde_json::from_value::<Vec<_>>(v.get("samples")?.clone()).ok())
        .flatten()
        .collect()
}

/// A capture session id: 16 lowercase hex digits.
#[cfg(target_os = "macos")]
pub fn capture_session_id() -> String {
    sc_core::ids::new_id().replace('-', "")[..16].to_owned()
}

/// Whether `s` may name a capture's folder: a project another device sent chooses it freely.
#[cfg(target_os = "macos")]
pub fn is_capture_session(s: &str) -> bool {
    (8..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(target_os = "macos")]
fn copied_whole(part: &Path) -> bool {
    use sc_core::remote_capture::{CAPTURE_FILE, CaptureManifest};
    let state = std::fs::read(part.join(sc_core::landing::MANIFEST))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .unwrap_or(Value::Null);
    let has = |file: &str| {
        let verified = state["verified"].as_array();
        verified.is_some_and(|v| v.iter().any(|f| f == file)) && part.join(file).is_file()
    };
    has(CAPTURE_FILE)
        && CaptureManifest::load(part).is_ok_and(|m| m.tracks.iter().all(|t| has(&t.file)))
}

#[cfg(target_os = "macos")]
mod mac {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
    use std::sync::{Arc, Mutex, Weak};
    use std::time::{Duration, Instant};

    use sc_core::clocksync::{ClockFit, SyncSample};
    use sc_helpers::JsonLines;
    use serde_json::{Value, json};

    use crate::core::{Reply, lock};
    use crate::import;

    /// G.5 step 6.
    const RESUME_FOR: Duration = Duration::from_secs(10 * 60);
    /// A paused copy is tried again this long after it paused or was last tried, while its
    /// device is listed as online (ADR-082).
    const RETRY_AFTER: Duration = Duration::from_secs(3);
    const ASK_AGAIN_AFTER: Duration = Duration::from_secs(15);
    /// A helper that dies this many times in a row is not started again by itself.
    const RESTARTS: u32 = 5;
    /// Exits further apart than this are not in a row.
    const RESTARTS_FORGOTTEN: Duration = Duration::from_secs(10 * 60);
    /// `list` fetches posters after its own 30 s request.
    const ANSWER_WITHIN: Duration = Duration::from_secs(120);
    const DOWNLOADS_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

    type Emit = Box<dyn Fn(&str, Value) + Send + Sync>;
    type Remote = Box<dyn Fn(&Value) -> Value + Send + Sync>;
    type RemoteState = Box<dyn Fn() -> Value + Send + Sync>;
    type MakeHelper = Box<dyn Fn() -> Result<Command, String> + Send + Sync>;
    type FreeBytes = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;
    type Merge =
        Box<dyn Fn(&Path, &Path, Option<&ClockFit>) -> Result<Value, String> + Send + Sync>;
    type Editing = Box<dyn Fn(&Path) -> bool + Send + Sync>;
    type Trash = Box<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;
    type Alone = Box<dyn Fn(&mut dyn FnMut()) + Send + Sync>;

    pub struct LinkConfig {
        pub library: PathBuf,
        pub state_dir: PathBuf,
        pub cache_dir: PathBuf,
        /// The helper with its environment; `link --state-dir … --cache-dir …` is added.
        pub helper: MakeHelper,
        pub emit: Emit,
        pub free_bytes: FreeBytes,
        /// Where "Keep sharing while simple-capture is open" is remembered.
        pub prefs: PathBuf,
        /// Runs a paired phone's `remote` event and returns its `remote_done` fields (ADR-085).
        pub remote: Remote,
        /// The recorder's state as a paired phone shows it.
        pub remote_state: RemoteState,
        /// Adds a copied capture folder to its project with the final clock fit (ADR-086,
        /// `sc_core::remote_capture::merge_capture`); returns its report.
        pub merge: Merge,
        /// The editor has this project open, so a merge waits for its Reload.
        pub editing: Editing,
        /// The project is open in the editor or being exported, so nothing may take its place.
        pub in_use: Editing,
        /// Moves a project folder to the Trash.
        pub trash: Trash,
        /// Runs its argument while no project can be opened or exported.
        pub alone: Alone,
    }

    /// What the Mac's recorder did, for the phones recording with it (ADR-086), after the start
    /// (`Link::capture_started`). Times are host times, such as the instants `Session::pause`
    /// and `resume` return.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CaptureEvent {
        Pause(i64),
        Resume(i64),
        Stop(i64),
        Cancel,
    }

    /// A phone asked to record for the next recording.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct CaptureSpec {
        pub device: String,
        pub name: String,
        pub model: String,
        /// 16 lowercase hex digits; the phone serves the result as `cap-<session>`.
        pub session: String,
        /// The phone is the recording's microphone (otherwise its sound is a muted backup).
        pub mic: bool,
        /// `front` or `back` when the phone is the recording's camera.
        pub camera: Option<String>,
    }

    /// A capture a Library project still waits for (found at launch), with when its recording
    /// stopped.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PendingCapture {
        pub spec: CaptureSpec,
        pub project_dir: PathBuf,
        pub stop_ns: Option<i64>,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Stage {
        /// `cap_arm` sent; the start waits for the phone's answer.
        Arming,
        Armed,
        Recording,
        /// `cap_stop` sent.
        Stopping,
        /// The phone's files are complete; the copy waits for its turn (or to be tried again).
        Stopped {
            project: String,
            total: u64,
        },
        Pulling,
        Merging,
        /// Copied, waiting for the editor to let go of the project (its Reload banner).
        Pulled,
        Merged,
        Failed(String),
        Cancelled,
    }

    impl Stage {
        fn name(&self) -> &'static str {
            match self {
                Stage::Arming => "arming",
                Stage::Armed => "armed",
                Stage::Recording => "recording",
                Stage::Stopping => "stopping",
                Stage::Stopped { .. } => "stopped",
                Stage::Pulling => "pulling",
                Stage::Merging => "merging",
                Stage::Pulled => "pulled",
                Stage::Merged => "merged",
                Stage::Failed(_) => "failed",
                Stage::Cancelled => "cancelled",
            }
        }

        /// The phone still records or has files to send.
        fn open(&self) -> bool {
            !matches!(self, Stage::Merged | Stage::Failed(_) | Stage::Cancelled)
        }
    }

    /// One phone recording for one Mac recording: the commands sent (replayed when the phone
    /// comes back), the clock samples, and where its files are.
    struct Capture {
        spec: CaptureSpec,
        project_dir: Option<PathBuf>,
        log: Vec<Value>,
        samples: Vec<SyncSample>,
        fit: Option<ClockFit>,
        stage: Stage,
        /// The phone was unreachable since its first command: replay the log when it is back.
        lost: bool,
        ended: Option<String>,
        /// The phone said it is recording: refusing the arm or start again, sent once more after a
        /// lost connection, changes nothing.
        began: bool,
        /// A copy that failed in a way that may pass: when to try again, and since when it fails.
        retry_at: Option<Instant>,
        failing_since: Option<Instant>,
        done_bytes: u64,
    }

    impl Capture {
        fn new(spec: CaptureSpec) -> Capture {
            Capture {
                spec,
                project_dir: None,
                log: Vec::new(),
                samples: Vec::new(),
                fit: None,
                stage: Stage::Arming,
                lost: false,
                ended: None,
                began: false,
                retry_at: None,
                failing_since: None,
                done_bytes: 0,
            }
        }

        fn json(&self, phone: Option<&Value>) -> Value {
            let (total, error) = match &self.stage {
                Stage::Stopped { total, .. } => (Some(*total), None),
                Stage::Failed(e) => (None, Some(e.clone())),
                _ => (None, None),
            };
            json!({
                "device": self.spec.device,
                "name": self.spec.name,
                "session": self.spec.session,
                "mic": self.spec.mic,
                "camera": self.spec.camera,
                "project_dir": self.project_dir,
                "stage": self.stage.name(),
                "connected": phone.is_some_and(|p| p["connected"] == true),
                "phone": phone.cloned().unwrap_or(Value::Null),
                "ended": self.ended,
                "error": error,
                "done_bytes": self.done_bytes,
                "total_bytes": total,
            })
        }

        /// `<project>/.sync/<device>.jsonl`: every command and burst, one per line, so a merge
        /// after a crash still has the clock samples.
        fn sync_file(&self) -> Option<PathBuf> {
            let dir = self.project_dir.as_ref()?;
            crate::link::sync_file(dir, &self.spec.device)
        }

        fn persist(&self, line: &Value) {
            let Some(file) = self.sync_file() else {
                return;
            };
            if let Err(e) = crate::link::append_line(&file, line) {
                tracing::warn!("capture: {e}");
            }
        }

        fn part(&self) -> Option<PathBuf> {
            Some(
                self.project_dir
                    .as_ref()?
                    .join(".sync")
                    .join(format!("cap-{}.part", self.spec.session)),
            )
        }
    }

    enum Cmd {
        Send(Value),
        Close,
    }

    #[derive(Debug, Clone)]
    enum Op {
        Pull {
            project: String,
            part: PathBuf,
        },
        PullExport {
            export: String,
            dir: PathBuf,
        },
        Push {
            kind: &'static str,
            path: PathBuf,
            staged: Option<PathBuf>,
        },
        /// A phone's capture folder, copied into its Mac project's `.sync` (ADR-086).
        PullCapture {
            project: String,
            part: PathBuf,
            session: String,
        },
    }

    #[derive(Clone)]
    struct Pause {
        /// When the copy first paused; kept across tries, so [`RESUME_FOR`] counts from here.
        since: Instant,
        /// When it paused or was last tried.
        tried: Instant,
        seen_offline: bool,
    }

    #[derive(Clone)]
    struct Transfer {
        op: Op,
        device: String,
        title: String,
        command: Value,
        done_bytes: u64,
        total_bytes: u64,
        paused: Option<Pause>,
        /// A paused copy being tried again: when it first paused and the bytes done then. A
        /// `background` or `offline` failure pauses it again from that time; progress past those
        /// bytes forgets it.
        retry: Option<(Instant, u64)>,
        /// Copied: only [`Link::land`] may end it now, not the helper.
        landing: bool,
    }

    impl Transfer {
        fn new(op: Op, device: &str, title: String, command: Value) -> Transfer {
            Transfer {
                op,
                device: device.to_owned(),
                title,
                command,
                done_bytes: 0,
                total_bytes: 0,
                paused: None,
                retry: None,
                landing: false,
            }
        }

        fn op_name(&self) -> &'static str {
            match self.op {
                Op::Pull { .. } => "pull",
                Op::PullExport { .. } => "pull_export",
                Op::Push { .. } => "push",
                Op::PullCapture { .. } => "pull_capture",
            }
        }

        fn json(&self) -> Value {
            let (id, kind) = match &self.op {
                Op::Pull { project, .. } => (project.clone(), None),
                Op::PullExport { export, .. } => (export.clone(), None),
                Op::Push { kind, path, .. } => (path.to_string_lossy().into_owned(), Some(*kind)),
                Op::PullCapture { project, .. } => (project.clone(), None),
            };
            json!({
                "op": self.op_name(),
                "device": self.device,
                "id": id,
                "kind": kind,
                "title": self.title,
                "done_bytes": self.done_bytes,
                "total_bytes": self.total_bytes,
                "paused": self.paused.is_some(),
            })
        }

        fn failed(&self, code: &str, message: &Value, resumable: bool) -> Value {
            json!({
                "op": self.op_name(),
                "ok": false,
                "id": self.json()["id"],
                "device": self.device,
                "title": self.title,
                "code": code,
                "message": message,
                "resumable": resumable,
            })
        }
    }

    /// What [`Link::land`] puts in its place, on its own thread: checking and moving big files
    /// takes a while, and the helper's lines have to go on meanwhile.
    enum Landing {
        Copied(Box<Transfer>, Value),
        Received(u64, Value),
        Capture(String),
    }

    struct Waiter {
        ev: &'static str,
        device: String,
        tx: Sender<Value>,
    }

    #[derive(Default)]
    struct State {
        open: bool,
        epoch: u64,
        helper: Option<Sender<Cmd>>,
        browse: Option<String>,
        devices: Vec<Value>,
        pairing: Option<Value>,
        pair_error: Option<String>,
        projects: BTreeMap<String, Value>,
        exports: BTreeMap<String, Value>,
        transfer: Option<Transfer>,
        result: Option<Value>,
        last_pull: Option<Value>,
        staging: usize,
        /// The last pushes taken: where each was staged, its `received_done` and its result. A
        /// sender that gave up waiting commits the same one again.
        taken: Vec<(Value, Value, Value)>,
        waiters: Vec<Waiter>,
        /// "Let other devices copy with this Mac" (off until turned on; kept until the app quits).
        share: bool,
        /// What the helper reported while serving: `{port, peer}`.
        serving: Option<Value>,
        serve_error: Option<String>,
        /// "Keep sharing while simple-capture is open" (ADR-078): remembered, on by default
        /// (ADR-081).
        keep: bool,
        /// The helper has listed the paired devices since it started.
        listed: bool,
        /// The shown code as a `.scpair` file holds it, and this Mac's name: never in a snapshot.
        pair_file: Option<(String, String)>,
        /// "Let paired devices control recording" (ADR-085): remembered, on by default.
        remote: bool,
        /// A paired phone follows the recorder now (the bar's Remote chip).
        remote_peer: bool,
        /// The recorder state pushed last, and its number.
        remote_seq: i64,
        remote_last: Option<Value>,
        /// Phones recording for this Mac (ADR-086), the current recording's and those still
        /// to copy, oldest first.
        captures: Vec<Capture>,
        /// Each opened phone's last `cap_state`.
        phones: BTreeMap<String, Value>,
        /// Devices asked for their captures since the helper started.
        pending_asked: BTreeSet<String>,
        /// When to ask again a device that could not answer.
        ask_again: Option<Instant>,
        /// Phones whose camera the Preview window shows (ADR-088): the helper asks them for a
        /// picture. Kept across helper restarts and sent again.
        preview_want: BTreeSet<String>,
        /// Each phone's newest preview picture, in memory only, and whether it is still coming.
        pictures: BTreeMap<String, crate::phone_cam::PhonePicture>,
        /// Why a phone has no picture now (`not_ready`, `unsupported`, `offline`).
        picture_none: BTreeMap<String, String>,
        /// What other devices copy with this Mac's server now (ADR-091), by the helper's id:
        /// `{id, dir, kind, title, device, from, done_bytes, total_bytes}`.
        served: BTreeMap<String, Value>,
        /// How often the helper died in a row, and when it last did.
        exits: u32,
        last_exit: Option<Instant>,
    }

    pub struct Link {
        cfg: LinkConfig,
        me: Weak<Link>,
        state: Mutex<State>,
        /// Held while a recorder state is worked out and sent, so states go out in order.
        pushing: Mutex<()>,
        /// Wakes the thread that pushes the recorder's state; started by the first poke.
        poke: Mutex<Option<Sender<()>>>,
        lander: Mutex<Option<Sender<Landing>>>,
        /// One landing at a time: each looks at the Library before it changes it. Taken before
        /// `opening` (`LinkConfig::alone`) and `state`.
        landing: Mutex<()>,
    }

    fn remove_dir(dir: &Path) {
        if let Err(e) = std::fs::remove_dir_all(dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(dir = %dir.display(), "link: remove: {e}");
        }
    }

    fn sweep(dir: &Path, age: Duration) {
        let now = std::time::SystemTime::now();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|d| d >= age);
            if old {
                remove_dir(&e.path());
            }
        }
    }

    /// A transfer that ended: a pull that cannot resume loses its `.part` folder, a failed
    /// export pull its download folder, a pushed video its cache copy.
    fn clean_up(t: &Transfer, keep: bool) {
        match &t.op {
            Op::Pull { part, .. } if !keep => remove_dir(part),
            Op::PullExport { dir, .. } if !keep => remove_dir(dir),
            Op::PullCapture { part, .. } if !keep => remove_dir(part),
            Op::Push {
                staged: Some(dir), ..
            } => remove_dir(dir),
            _ => {}
        }
    }

    fn canceled() -> Value {
        json!({ "code": "canceled", "message": "canceled", "resumable": true })
    }

    /// Removes what a copy wrote to `part` after its project had moved and the copy with it, to
    /// `now`: the helper makes the folders it needs.
    fn remove_stray(part: &Path, now: &Path) {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        // A new name can be the old one in other letters, which the disk takes for the same.
        if id(part).is_none_or(|i| Some(i) == id(now)) {
            return;
        }
        remove_dir(part);
        for parent in part.ancestors().skip(1).take(2) {
            if std::fs::remove_dir(parent).is_err() {
                break;
            }
        }
    }

    impl Link {
        pub fn new(cfg: LinkConfig) -> Arc<Link> {
            let keep = crate::link::load_keep(&cfg.prefs);
            let remote = crate::link::load_remote(&cfg.prefs);
            Arc::new_cyclic(|me| Link {
                cfg,
                me: me.clone(),
                state: Mutex::new(State {
                    keep,
                    remote,
                    ..State::default()
                }),
                pushing: Mutex::new(()),
                poke: Mutex::new(None),
                lander: Mutex::new(None),
                landing: Mutex::new(()),
            })
        }

        fn snapshot(st: &State) -> Value {
            json!({
                "available": true,
                "running": st.helper.is_some(),
                "browse": st.browse,
                "devices": st.devices,
                "pairing": st.pairing,
                "pair_error": st.pair_error,
                "projects": st.projects,
                "exports": st.exports,
                "transfer": st.transfer.as_ref().map(Transfer::json),
                "result": st.result,
                "sharing": {
                    "on": st.share,
                    "active": st.serving.is_some(),
                    "port": st.serving.as_ref().map(|s| s["port"].clone()),
                    "peer": st.serving.as_ref().map(|s| s["peer"].clone()),
                    "error": st.serve_error,
                    "keep": st.keep,
                    "remote": st.remote,
                    "remote_connected": st.remote_peer,
                    "transfers": st.served.values().cloned().collect::<Vec<_>>(),
                },
            })
        }

        fn changed(&self, st: &State) {
            (self.cfg.emit)("link-changed", Self::snapshot(st));
        }

        #[cfg(test)]
        pub fn state(&self) -> Value {
            Self::snapshot(&lock(&self.state))
        }

        fn exports_dir(&self) -> PathBuf {
            self.cfg.cache_dir.join("exports")
        }

        fn outbox_dir(&self) -> PathBuf {
            self.cfg.cache_dir.join("outbox")
        }

        fn ensure_helper(&self, st: &mut State) -> Result<(), String> {
            if st.helper.is_some() {
                return Ok(());
            }
            let mut cmd = (self.cfg.helper)()?;
            cmd.arg("link")
                .arg("--state-dir")
                .arg(&self.cfg.state_dir)
                .arg("--cache-dir")
                .arg(&self.cfg.cache_dir);
            let helper = JsonLines::spawn_command(cmd).map_err(|e| {
                tracing::warn!("link helper: {e}");
                "The iPhone and iPad link could not start.".to_string()
            })?;
            st.epoch += 1;
            let (tx, rx) = mpsc::channel();
            let me = self.me.clone();
            let epoch = st.epoch;
            std::thread::Builder::new()
                .name("link".into())
                .spawn(move || pump(me, epoch, helper, rx))
                .map_err(|e| e.to_string())?;
            st.helper = Some(tx);
            st.browse = Some("starting".into());
            Self::send(st, json!({ "cmd": "browse_start" }))?;
            for device in &st.preview_want {
                Self::send(
                    st,
                    json!({ "cmd": "cap_preview", "device": device, "on": true }),
                )?;
            }
            Ok(())
        }

        fn send(st: &State, v: Value) -> Result<(), String> {
            st.helper
                .as_ref()
                .ok_or("The iPhone and iPad link is not running.")?
                .send(Cmd::Send(v))
                .map_err(|_| "The iPhone and iPad link stopped.".to_string())
        }

        fn stop_helper(st: &mut State) {
            if let Some(tx) = st.helper.take() {
                let _ = tx.send(Cmd::Close);
            }
            st.epoch += 1;
            st.browse = None;
            st.devices.clear();
            st.listed = false;
            st.pairing = None;
            st.serving = None;
            st.served.clear();
            st.remote_peer = false;
            st.waiters.clear();
            st.phones.clear();
            st.pending_asked.clear();
            st.ask_again = None;
            st.picture_none.clear();
        }

        fn maybe_stop(st: &mut State) {
            let capturing = st.captures.iter().any(|c| c.stage.open());
            if !st.open && st.transfer.is_none() && !(st.keep && st.share) && !capturing {
                Self::stop_helper(st);
            }
        }

        pub fn open(&self) -> Reply {
            let mut st = lock(&self.state);
            st.open = true;
            if st.helper.is_none() {
                sweep(&self.exports_dir(), DOWNLOADS_KEPT);
                if st.transfer.is_none() && st.staging == 0 {
                    sweep(&self.outbox_dir(), Duration::ZERO);
                }
            }
            self.ensure_helper(&mut st)?;
            if st.share && st.serving.is_none() {
                self.serve_start(&mut st)?;
            }
            Ok(Self::snapshot(&st))
        }

        fn serve_start(&self, st: &mut State) -> Result<(), String> {
            let library = &self.cfg.library;
            let staging = crate::link::push_staging(library);
            if st.serving.is_none() {
                crate::link::sweep_staging(library);
            }
            std::fs::create_dir_all(&staging)
                .map_err(|e| format!("create {}: {e}", staging.display()))?;
            st.serve_error = None;
            Self::send(
                st,
                json!({ "cmd": "serve_start", "library_root": library, "exports_dir": library,
                    "staging_dir": staging }),
            )?;
            Self::send(st, json!({ "cmd": "remote_enable", "on": st.remote }))?;
            if let Some(state) = &st.remote_last {
                Self::send(
                    st,
                    json!({ "cmd": "remote_state", "seq": st.remote_seq, "state": state }),
                )?;
            }
            Ok(())
        }

        /// "Let paired devices control recording": remembered; tells the helper at once.
        pub fn remote_enable(&self, on: bool) -> Reply {
            crate::link::save_remote(&self.cfg.prefs, on)?;
            let mut st = lock(&self.state);
            st.remote = on;
            if !on {
                st.remote_peer = false;
            }
            if st.helper.is_some() {
                Self::send(&st, json!({ "cmd": "remote_enable", "on": on }))?;
            }
            self.changed(&st);
            Ok(Value::Null)
        }

        /// The recorder's state changed: the pusher thread sends the new one soon.
        pub fn remote_poke(&self) {
            let mut poke = lock(&self.poke);
            if poke.as_ref().is_some_and(|tx| tx.send(()).is_ok()) {
                return;
            }
            let (tx, rx) = mpsc::channel::<()>();
            let me = self.me.clone();
            let started = std::thread::Builder::new()
                .name("remote-state".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        while rx.try_recv().is_ok() {}
                        let Some(link) = me.upgrade() else {
                            return;
                        };
                        link.push_remote_now();
                    }
                });
            match started {
                Ok(_) => {
                    let _ = tx.send(());
                    *poke = Some(tx);
                }
                Err(e) => tracing::warn!("remote state thread: {e}"),
            }
        }

        /// Works out the recorder's state and sends it with the next number (also to a helper
        /// that starts later).
        fn push_remote_now(&self) {
            let _order = lock(&self.pushing);
            let state = (self.cfg.remote_state)();
            let mut st = lock(&self.state);
            if st.remote_last.as_ref() == Some(&state) {
                return;
            }
            st.remote_seq += 1;
            if st.helper.is_some() {
                let _ = Self::send(
                    &st,
                    json!({ "cmd": "remote_state", "seq": st.remote_seq, "state": state }),
                );
            }
            st.remote_last = Some(state);
        }

        /// A paired phone's action or sources request: answered on its own thread, after the
        /// recorder's new state, so the phone's reply carries it.
        fn remote(&self, epoch: u64, v: Value) {
            let Some(id) = v["id"].as_str().map(str::to_owned) else {
                return;
            };
            if !lock(&self.state).remote {
                let st = lock(&self.state);
                let _ = Self::send(
                    &st,
                    json!({ "cmd": "remote_done", "id": id, "ok": false, "code": "forbidden",
                        "message": "remote control is off on this Mac" }),
                );
                return;
            }
            let me = self.me.clone();
            let spawned = std::thread::Builder::new()
                .name("remote".into())
                .spawn(move || {
                    let Some(link) = me.upgrade() else {
                        return;
                    };
                    let mut done = (link.cfg.remote)(&v);
                    link.push_remote_now();
                    done["cmd"] = json!("remote_done");
                    done["id"] = json!(id);
                    let st = lock(&link.state);
                    if st.epoch == epoch {
                        let _ = Self::send(&st, done);
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!("remote: {e}");
            }
        }

        /// The switch: serving starts now (the sheet is open) and stops with the sheet, unless
        /// "Keep sharing" is on. Turning it off also turns "Keep sharing" off.
        pub fn serve(&self, on: bool) -> Reply {
            let mut st = lock(&self.state);
            st.share = on;
            if !on && st.keep {
                st.keep = false;
                if let Err(e) = crate::link::save_keep(&self.cfg.prefs, false) {
                    tracing::warn!("link prefs: {e}");
                }
            }
            if on {
                self.ensure_helper(&mut st)?;
                if st.serving.is_none() {
                    self.serve_start(&mut st)?;
                }
            } else {
                if st.helper.is_some() {
                    Self::send(&st, json!({ "cmd": "serve_stop" }))?;
                }
                st.serving = None;
                st.served.clear();
                st.serve_error = None;
            }
            self.changed(&st);
            Ok(Value::Null)
        }

        /// "Keep sharing while simple-capture is open": remembered; turning it on also turns
        /// sharing on now. On by default, so the app serves from launch unless it was turned off
        /// (ADR-081).
        pub fn keep(&self, on: bool) -> Reply {
            crate::link::save_keep(&self.cfg.prefs, on)?;
            let mut st = lock(&self.state);
            st.keep = on;
            if on && !st.share {
                st.share = true;
                self.ensure_helper(&mut st)?;
                self.serve_start(&mut st)?;
            }
            if !on && !st.open && st.transfer.is_none() {
                Self::stop_helper(&mut st);
            }
            self.changed(&st);
            Ok(Value::Null)
        }

        /// At launch: serve unless the person turned "Keep sharing" off.
        pub fn autostart(&self) -> Result<bool, String> {
            let mut st = lock(&self.state);
            if !st.keep {
                return Ok(false);
            }
            st.share = true;
            self.ensure_helper(&mut st)?;
            self.serve_start(&mut st)?;
            Ok(true)
        }

        /// The shown code's `.scpair` text and this Mac's name, for "Send Code with AirDrop…".
        pub fn pair_file(&self) -> Option<(String, String)> {
            let st = lock(&self.state);
            st.pairing.as_ref().filter(|p| p["mode"] == "show")?;
            st.pair_file.clone()
        }

        pub fn close(&self) -> Reply {
            let mut st = lock(&self.state);
            st.open = false;
            if st.pairing.take().is_some() {
                let _ = Self::send(&st, json!({ "cmd": "pair_cancel" }));
            }
            st.pair_file = None;
            let keep = st.keep && st.share;
            if !keep && (st.serving.take().is_some() || st.share) {
                let _ = Self::send(&st, json!({ "cmd": "serve_stop" }));
            }
            Self::maybe_stop(&mut st);
            self.changed(&st);
            Ok(Value::Null)
        }

        pub fn pair_begin(&self) -> Reply {
            let mut st = lock(&self.state);
            self.ensure_helper(&mut st)?;
            st.pair_error = None;
            Self::send(&st, json!({ "cmd": "pair_begin" }))?;
            Ok(Value::Null)
        }

        /// "Enter a code": this Mac listens for the device showing it. The code is not logged.
        pub fn pair_enter(&self, code: &str) -> Reply {
            let mut st = lock(&self.state);
            self.ensure_helper(&mut st)?;
            st.pair_error = None;
            Self::send(&st, json!({ "cmd": "pair_enter", "code": code }))?;
            Ok(Value::Null)
        }

        pub fn pair_cancel(&self) -> Reply {
            let mut st = lock(&self.state);
            if st.helper.is_some() {
                Self::send(&st, json!({ "cmd": "pair_cancel" }))?;
            }
            st.pairing = None;
            self.changed(&st);
            Ok(Value::Null)
        }

        pub fn forget(&self, device: &str) -> Reply {
            let mut st = lock(&self.state);
            self.ensure_helper(&mut st)?;
            st.projects.remove(device);
            st.exports.remove(device);
            Self::send(&st, json!({ "cmd": "forget", "device": device }))?;
            Ok(Value::Null)
        }

        fn ask(&self, ev: &'static str, device: &str) -> Reply {
            let rx = {
                let mut st = lock(&self.state);
                self.ensure_helper(&mut st)?;
                let (tx, rx) = mpsc::channel();
                st.waiters.push(Waiter {
                    ev,
                    device: device.to_owned(),
                    tx,
                });
                let cmd = if ev == "projects" { "list" } else { "exports" };
                Self::send(&st, json!({ "cmd": cmd, "device": device }))?;
                rx
            };
            rx.recv_timeout(ANSWER_WITHIN).map_err(|e| match e {
                RecvTimeoutError::Timeout => "The device did not answer.".to_string(),
                RecvTimeoutError::Disconnected => "The iPhone and iPad link stopped.".to_string(),
            })
        }

        pub fn projects(&self, device: &str) -> Reply {
            self.ask("projects", device)
        }

        pub fn exports(&self, device: &str) -> Reply {
            self.ask("exports", device)
        }

        fn listed(list: &BTreeMap<String, Value>, device: &str, id: &str) -> Option<Value> {
            list.get(device)?["items"]
                .as_array()?
                .iter()
                .find(|i| i["id"] == id)
                .cloned()
        }

        /// G.5 step 1: `total_bytes × 1.1` must fit.
        fn fits(&self, folder: &Path, bytes: Option<u64>) -> Result<(), String> {
            if let (Some(need), Some(free)) = (bytes, (self.cfg.free_bytes)(folder))
                && need.saturating_add(need / 10) > free
            {
                return Err("There isn't enough free space for this copy.".into());
            }
            Ok(())
        }

        fn idle(st: &State) -> Result<(), String> {
            if st.transfer.is_some() {
                return Err("Another copy is running. Wait for it or cancel it first.".into());
            }
            Ok(())
        }

        fn begin(&self, st: &mut State, t: Transfer) -> Reply {
            self.ensure_helper(st)?;
            Self::send(st, t.command.clone())?;
            if matches!(t.op, Op::Pull { .. }) {
                st.last_pull = None;
            }
            st.transfer = Some(t);
            st.result = None;
            self.changed(st);
            Ok(Value::Null)
        }

        fn ended(st: &mut State, t: &Transfer, result: Value) {
            if matches!(t.op, Op::Pull { .. }) {
                st.last_pull = Some(result.clone());
            }
            st.result = Some(result);
        }

        pub fn pull(&self, device: &str, project: &str) -> Reply {
            let listed = Self::listed(&lock(&self.state).projects, device, project);
            if listed.is_some_and(|i| i["on_mac"] == "same") {
                return Err(import::ALREADY_HERE.into());
            }
            self.pull_as(device, project, None)
        }

        /// A pull titled `title` when the device's listing has not given one (Handoff). The
        /// project may have changed there since it was listed, so this always asks for it.
        pub fn pull_as(&self, device: &str, project: &str, title: Option<&str>) -> Reply {
            let mut st = lock(&self.state);
            Self::idle(&st)?;
            let root = &self.cfg.library;
            let part = import::part_dir(root, project).ok_or("not a project id")?;
            let item = Self::listed(&st.projects, device, project);
            let left = item.as_ref().and_then(|i| i["bytes"].as_u64()).map(|all| {
                // A copy that stopped goes on from what it has.
                all.saturating_sub(sc_core::library::folder_bytes(&part))
            });
            self.fits(root, left)?;
            import::sweep(root);
            if let Some(incoming) = part.parent() {
                std::fs::create_dir_all(incoming)
                    .map_err(|e| format!("create {}: {e}", incoming.display()))?;
            }
            let title = item
                .as_ref()
                .and_then(|i| i["title"].as_str())
                .or(title)
                .unwrap_or(project)
                .to_owned();
            let command =
                json!({ "cmd": "pull", "device": device, "project": project, "dest": part });
            let op = Op::Pull {
                project: project.to_owned(),
                part,
            };
            self.begin(&mut st, Transfer::new(op, device, title, command))
        }

        pub fn pull_export(&self, device: &str, export: &str) -> Reply {
            let mut st = lock(&self.state);
            Self::idle(&st)?;
            let item = Self::listed(&st.exports, device, export);
            let dir = self.exports_dir().join(sc_core::ids::new_id());
            std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
            let command =
                json!({ "cmd": "pull_export", "device": device, "export": export, "dest": dir });
            let op = Op::PullExport {
                export: export.to_owned(),
                dir: dir.clone(),
            };
            let r = self
                .fits(&dir, item.as_ref().and_then(|i| i["bytes"].as_u64()))
                .and_then(|()| {
                    self.begin(
                        &mut st,
                        Transfer::new(op, device, export.to_owned(), command),
                    )
                });
            if r.is_err() {
                remove_dir(&dir);
            }
            r
        }

        pub fn push_project(&self, device: &str, dir: &Path) -> Reply {
            let mut st = lock(&self.state);
            Self::idle(&st)?;
            let title = sc_core::project::ProjectV1::load(dir)
                .map(|p| p.title)
                .unwrap_or_else(|_| crate::link::file_name(dir));
            let command =
                json!({ "cmd": "push", "device": device, "path": dir, "kind": "project" });
            let op = Op::Push {
                kind: "project",
                path: dir.to_path_buf(),
                staged: None,
            };
            self.begin(&mut st, Transfer::new(op, device, title, command))
        }

        /// The video is cloned into the cache first: the helper inherits the app's sandbox,
        /// which reaches ~/Movies and the container but not a file granted at run time
        /// (sandbox.rs).
        pub fn push_video(&self, device: &str, src: &Path) -> Reply {
            let name = src
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("This file has no usable name.")?
                .to_owned();
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
            if !matches!(ext.as_deref(), Some("mp4" | "mov" | "m4v" | "gif")) {
                return Err("Choose an MP4, MOV, M4V or GIF video.".into());
            }
            let staged_dir = self.outbox_dir().join(sc_core::ids::new_id());
            let staged = staged_dir.join(&name);
            let command =
                json!({ "cmd": "push", "device": device, "path": staged, "kind": "export" });
            let op = Op::Push {
                kind: "export",
                path: staged.clone(),
                staged: Some(staged_dir.clone()),
            };
            {
                let mut st = lock(&self.state);
                Self::idle(&st)?;
                st.staging += 1;
            }
            let r = std::fs::create_dir_all(&staged_dir)
                .and_then(|()| std::fs::copy(src, &staged))
                .map_err(|e| format!("copy {name}: {e}"))
                .and_then(|_| {
                    let mut st = lock(&self.state);
                    Self::idle(&st)?;
                    self.begin(&mut st, Transfer::new(op, device, name.clone(), command))
                });
            lock(&self.state).staging -= 1;
            if r.is_err() {
                remove_dir(&staged_dir);
            }
            r
        }

        /// Whether this Mac shares now and keeps sharing, without starting the helper.
        pub fn status(&self) -> Value {
            let st = lock(&self.state);
            json!({ "available": true, "on": st.share, "keep": st.keep,
                "active": st.serving.is_some(), "browse": st.browse, "remote": st.remote,
                "remote_connected": st.remote_peer })
        }

        /// Handoff (ADR-081): whether `device` is paired with this Mac, as the helper lists it.
        /// Starts the helper if needed and waits up to `wait` for the list and for the device to
        /// come online (a paired device that stays offline still counts as paired).
        pub fn paired(&self, device: &str, wait: Duration) -> Result<bool, String> {
            self.ensure_helper(&mut lock(&self.state))?;
            let deadline = Instant::now() + wait;
            loop {
                {
                    let st = lock(&self.state);
                    let late = Instant::now() >= deadline;
                    if st.helper.is_none() {
                        return Err("The iPhone and iPad link stopped.".into());
                    }
                    if st.listed {
                        match st.devices.iter().find(|d| d["id"] == device) {
                            None => return Ok(false),
                            Some(d) if d["online"] == true || late => return Ok(true),
                            Some(_) => {}
                        }
                    } else if late {
                        return Err("The device link did not answer.".into());
                    }
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        /// Waits for the pull of `project` to end: the landed folder, or the failure's code and
        /// why it did not land.
        pub fn wait_pull(&self, project: &str) -> Result<PathBuf, (String, String)> {
            let stopped = || ("internal".to_owned(), "The copy stopped.".to_owned());
            loop {
                {
                    let st = lock(&self.state);
                    let running = st.transfer.as_ref().is_some_and(
                        |t| matches!(&t.op, Op::Pull { project: p, .. } if p == project),
                    );
                    if !running {
                        let r = st.last_pull.clone().unwrap_or(Value::Null);
                        if r["id"] != project {
                            return Err(stopped());
                        }
                        if r["ok"] == true {
                            return r["dir"].as_str().map(PathBuf::from).ok_or_else(stopped);
                        }
                        let code = r["code"].as_str().unwrap_or("internal");
                        let message = r["message"].as_str().unwrap_or("The copy stopped.");
                        return Err((code.to_owned(), message.to_owned()));
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }

        pub fn cancel(&self) -> Reply {
            let mut st = lock(&self.state);
            if let Some(t) = st.transfer.take_if(|t| t.paused.is_some()) {
                if matches!(t.op, Op::PullCapture { .. }) {
                    drop(st);
                    self.capture_copied(&t, false, &canceled());
                    st = lock(&self.state);
                } else {
                    clean_up(&t, true);
                    let result = t.failed("canceled", &json!("canceled"), true);
                    Self::ended(&mut st, &t, result);
                }
                Self::maybe_stop(&mut st);
                self.changed(&st);
            } else if st.transfer.as_ref().is_some_and(|t| !t.landing) {
                Self::send(&st, json!({ "cmd": "cancel" }))?;
            }
            Ok(Value::Null)
        }

        pub fn save_export(&self, file: &Path, folder: &Path) -> Reply {
            let gone = || "This video is no longer there.".to_string();
            let file = std::fs::canonicalize(file).map_err(|_| gone())?;
            let downloads = std::fs::canonicalize(self.exports_dir()).ok();
            let library = std::fs::canonicalize(&self.cfg.library).ok();
            let downloaded =
                downloads.is_some() && file.parent().and_then(Path::parent) == downloads.as_deref();
            let in_library = library.is_some() && file.parent() == library.as_deref();
            if !(downloaded || in_library) || !file.is_file() {
                return Err("not a video another device sent".into());
            }
            if !folder.is_dir() {
                return Err(format!("{} is not a folder", folder.display()));
            }
            let name = crate::link::file_name(&file);
            let to = crate::link::free_name(folder, &name);
            sc_core::fsio::move_file(&file, &to).map_err(|e| format!("save {name}: {e}"))?;
            if downloaded && let Some(dir) = file.parent() {
                remove_dir(dir);
            }
            if in_library {
                (self.cfg.emit)("library-changed", json!({}));
            }
            Ok(json!({ "path": to }))
        }

        // MARK: Phones recording for this Mac (ADR-086)

        fn captures_json(st: &State) -> Value {
            json!({
                "available": true,
                "captures": st.captures.iter().map(|c| c.json(st.phones.get(&c.spec.device)))
                    .collect::<Vec<_>>(),
                "phones": st.phones,
                "devices": st.devices.iter().map(|d| json!({ "id": d["id"], "name": d["name"],
                    "online": d["online"], "capture": d["capture"] })).collect::<Vec<_>>(),
            })
        }

        fn captures_changed(&self, st: &State) {
            (self.cfg.emit)("capture-changed", Self::captures_json(st));
        }

        /// The phones' last capture states and this recording's captures.
        pub fn captures(&self) -> Value {
            Self::captures_json(&lock(&self.state))
        }

        /// A paired device's name and model, as the helper lists it.
        pub fn device_info(&self, device: &str) -> Option<(String, String)> {
            let st = lock(&self.state);
            let d = st.devices.iter().find(|d| d["id"] == device)?;
            Some((
                d["name"].as_str().unwrap_or("iPhone").to_owned(),
                d["model"].as_str().unwrap_or("").to_owned(),
            ))
        }

        /// Keeps a capture link to `device` open, so its state is known before Record.
        pub fn capture_open(&self, device: &str) -> Reply {
            let mut st = lock(&self.state);
            self.ensure_helper(&mut st)?;
            Self::send(&st, json!({ "cmd": "cap_open", "device": device }))?;
            Ok(Value::Null)
        }

        /// Remembered while the helper is not running, and sent again when it starts (ADR-088).
        pub fn capture_preview(&self, device: &str, on: bool) {
            let mut st = lock(&self.state);
            let changed = if on {
                st.preview_want.insert(device.to_owned())
            } else {
                st.preview_want.remove(device)
            };
            if changed && st.helper.is_some() {
                let _ = Self::send(
                    &st,
                    json!({ "cmd": "cap_preview", "device": device, "on": on }),
                );
            }
        }

        /// What the Preview window shows for `device`'s camera: its newest picture, whether it is
        /// still coming, and whether the phone is lost.
        pub fn phone_view(&self, device: &str) -> crate::phone_cam::PhoneView {
            let st = lock(&self.state);
            let none = st.picture_none.get(device).map(String::as_str);
            let away = st
                .phones
                .get(device)
                .is_some_and(|p| p["connected"] == false);
            let picture = st.pictures.get(device).cloned();
            let live = none.is_none()
                && !away
                && picture
                    .as_ref()
                    .is_some_and(|p| p.at.elapsed() < crate::phone_cam::STALE_AFTER);
            crate::phone_cam::PhoneView {
                name: st
                    .devices
                    .iter()
                    .find(|d| d["id"] == device)
                    .and_then(|d| d["name"].as_str())
                    .unwrap_or("iPhone")
                    .to_owned(),
                picture,
                live,
                lost: away || none == Some("offline"),
            }
        }

        fn on_preview_event(st: &mut State, ev: &str, v: &Value) {
            let Some(device) = v["device"].as_str().map(str::to_owned) else {
                return;
            };
            if ev == "cap_preview_none" {
                let reason = v["reason"].as_str().unwrap_or("not_ready").to_owned();
                st.picture_none.insert(device, reason);
                return;
            }
            let (Some(seq), Some(jpeg)) = (v["seq"].as_i64(), v["jpeg"].as_str()) else {
                return;
            };
            let Some(bytes) = crate::document::base64url(jpeg)
                .filter(|b| b.len() <= crate::phone_cam::MAX_JPEG_BYTES)
            else {
                tracing::debug!("camera preview: a picture that does not read");
                return;
            };
            st.picture_none.remove(&device);
            st.pictures.insert(
                device,
                crate::phone_cam::PhonePicture {
                    seq,
                    jpeg: Arc::new(bytes),
                    mirrored: v["mirrored"] == true,
                    at: Instant::now(),
                },
            );
        }

        /// Closes the capture link to `device` unless a capture still needs it.
        pub fn capture_close(&self, device: &str) {
            let mut st = lock(&self.state);
            if st
                .captures
                .iter()
                .any(|c| c.spec.device == device && c.stage.open())
            {
                return;
            }
            st.phones.remove(device);
            if st.helper.is_some() {
                let _ = Self::send(&st, json!({ "cmd": "cap_close", "device": device }));
            }
        }

        /// Before Record: waits up to `wait` for `device` to be reachable and in "Record for this
        /// Mac" offering the roles asked for. Returns its state, or the sentence to show.
        pub fn capture_ready(
            &self,
            device: &str,
            name: &str,
            mic: bool,
            camera: bool,
            wait: Duration,
        ) -> Result<Value, String> {
            self.capture_open(device)?;
            let role = match (mic, camera) {
                (true, true) => "Camera and Mic for Mac",
                (false, true) => "Camera for Mac",
                _ => "Mic for Mac",
            };
            let deadline = Instant::now() + wait;
            loop {
                {
                    let st = lock(&self.state);
                    if let Some(p) = st.phones.get(device)
                        && p["connected"] == true
                        && p["ready"] == true
                        && (!mic || p["mic"] == true)
                        && (!camera || p["camera"].is_string())
                        && !matches!(
                            p["state"].as_str(),
                            Some("armed" | "recording" | "paused" | "finishing")
                        )
                    {
                        return Ok(p.clone());
                    }
                }
                if Instant::now() >= deadline {
                    return Err(format!("Open simple-capture on {name} and choose {role}."));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        /// Asks the phone to get ready (during the countdown); its first clock burst follows.
        pub fn capture_arm(&self, spec: CaptureSpec) -> Reply {
            let mut st = lock(&self.state);
            self.ensure_helper(&mut st)?;
            st.captures.retain(|c| {
                c.project_dir.is_some() || (c.stage.open() && c.spec.device != spec.device)
            });
            let mut c = Capture::new(spec);
            Self::send(&st, json!({ "cmd": "cap_open", "device": c.spec.device }))?;
            let arm = json!({ "cmd": "cap_arm", "session": c.spec.session, "mic": c.spec.mic,
                "camera": c.spec.camera });
            Self::cap_send(&st, &mut c, arm)?;
            st.captures.push(c);
            self.captures_changed(&st);
            Ok(Value::Null)
        }

        /// Waits until every phone armed for the coming recording has answered: an error names
        /// the first that refused or did not answer.
        pub fn capture_wait_armed(&self, wait: Duration) -> Result<(), String> {
            let deadline = Instant::now() + wait;
            loop {
                {
                    let st = lock(&self.state);
                    let coming = st.captures.iter().filter(|c| c.project_dir.is_none());
                    let mut waiting = None;
                    for c in coming {
                        match &c.stage {
                            Stage::Failed(e) => return Err(e.clone()),
                            Stage::Arming => waiting = Some(c.spec.name.clone()),
                            _ => {}
                        }
                    }
                    let Some(name) = waiting else {
                        return Ok(());
                    };
                    if Instant::now() >= deadline {
                        return Err(format!(
                            "{name} did not answer. Check that simple-capture is open on it."
                        ));
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// The coming recording started: its folder and recording time 0.
        pub fn capture_started(&self, project_dir: &Path, start_ns: i64) {
            let mut st = lock(&self.state);
            let st = &mut *st;
            for c in st
                .captures
                .iter_mut()
                .filter(|c| c.project_dir.is_none() && c.stage.open())
            {
                c.project_dir = Some(project_dir.to_path_buf());
                for line in &c.log {
                    c.persist(line);
                }
                if !c.samples.is_empty() {
                    c.persist(&json!({ "samples": c.samples }));
                }
                c.stage = Stage::Recording;
                let start = json!({ "cmd": "cap_start", "session": c.spec.session,
                    "start_mac_ns": start_ns });
                if let Err(e) = Self::cap_send_helper(st.helper.as_ref(), c, start) {
                    tracing::warn!("capture start: {e}");
                }
            }
            self.captures_changed(st);
        }

        /// Pause, resume, stop or cancel, for every phone recording now.
        pub fn capture_event(&self, ev: CaptureEvent) {
            let mut st = lock(&self.state);
            let st = &mut *st;
            let mut any = false;
            for c in st.captures.iter_mut() {
                let live = matches!(c.stage, Stage::Arming | Stage::Armed | Stage::Recording);
                if !live {
                    continue;
                }
                any = true;
                let s = c.spec.session.clone();
                let cmd = match ev {
                    CaptureEvent::Pause(at) => {
                        json!({ "cmd": "cap_pause", "session": s, "at_mac_ns": at })
                    }
                    CaptureEvent::Resume(at) => {
                        json!({ "cmd": "cap_resume", "session": s, "at_mac_ns": at })
                    }
                    CaptureEvent::Stop(at) => {
                        c.stage = Stage::Stopping;
                        json!({ "cmd": "cap_stop", "session": s, "at_mac_ns": at })
                    }
                    CaptureEvent::Cancel => {
                        c.stage = Stage::Cancelled;
                        json!({ "cmd": "cap_cancel", "session": s })
                    }
                };
                if let Err(e) = Self::cap_send_helper(st.helper.as_ref(), c, cmd) {
                    tracing::warn!("capture {ev:?}: {e}");
                }
            }
            if any {
                self.captures_changed(st);
            }
        }

        /// The phones of the recording in `project_dir` that have not landed yet.
        pub fn captures_waiting(&self, project_dir: &Path) -> Vec<Value> {
            let st = lock(&self.state);
            st.captures
                .iter()
                .filter(|c| c.project_dir.as_deref() == Some(project_dir) && c.stage.open())
                .map(|c| c.json(st.phones.get(&c.spec.device)))
                .collect()
        }

        /// Merges what was copied for `project_dir` while the editor had it open, now that the
        /// editor has let go of it for its Reload.
        pub fn capture_merge_now(&self, project_dir: &Path) {
            let ready: Vec<String> = {
                let st = lock(&self.state);
                st.captures
                    .iter()
                    .filter(|c| {
                        c.project_dir.as_deref() == Some(project_dir)
                            && matches!(c.stage, Stage::Pulled | Stage::Merging)
                    })
                    .map(|c| c.spec.session.clone())
                    .collect()
            };
            for session in ready {
                self.merge(&session);
            }
        }

        pub fn captures_let_go(&self) {
            let waiting: Vec<(String, PathBuf)> = lock(&self.state)
                .captures
                .iter()
                .filter(|c| c.stage == Stage::Pulled)
                .filter_map(|c| Some((c.spec.session.clone(), c.project_dir.clone()?)))
                .collect();
            for (session, dir) in waiting {
                if (self.cfg.editing)(&dir) {
                    continue;
                }
                if let Some(c) = lock(&self.state)
                    .captures
                    .iter_mut()
                    .find(|c| c.spec.session == session && c.stage == Stage::Pulled)
                {
                    c.stage = Stage::Merging;
                }
                self.land_later(Landing::Capture(session));
            }
        }

        pub fn project_moved(&self, from: &Path, to: &Path) {
            let mut st = lock(&self.state);
            let mut pulling = false;
            for c in &mut st.captures {
                if c.project_dir.as_deref() == Some(from) {
                    c.project_dir = Some(to.to_path_buf());
                    pulling |= c.stage == Stage::Pulling;
                }
            }
            if !pulling {
                return;
            }
            // It writes to the old folder; canceled, it is tried again and goes on in the new one.
            if let Some(t) = st.transfer.take_if(|t| t.paused.is_some()) {
                drop(st);
                self.capture_copied(&t, false, &canceled());
                self.changed(&lock(&self.state));
            } else {
                let _ = Self::send(&st, json!({ "cmd": "cancel" }));
            }
        }

        /// Captures Library projects still wait for (the launch scan).
        pub fn capture_pending(&self, pending: Vec<PendingCapture>) {
            let found = pending.into_iter().map(|p| {
                let mut c = Capture::new(p.spec);
                c.project_dir = Some(p.project_dir);
                let whole = c.part().is_some_and(|p| crate::link::copied_whole(&p));
                c.stage = if whole {
                    Stage::Merging
                } else {
                    Stage::Stopping
                };
                (c, p.stop_ns)
            });
            let mut found: Vec<(Capture, Option<i64>)> = found.collect();
            let mut st = lock(&self.state);
            if found.iter().any(|(c, _)| c.stage == Stage::Stopping)
                && let Err(e) = self.ensure_helper(&mut st)
            {
                tracing::warn!("captures to collect: {e}");
                found.retain(|(c, _)| c.stage == Stage::Merging);
            }
            let mut whole = Vec::new();
            for (mut c, stop_ns) in found {
                if st.captures.iter().any(|x| x.spec.session == c.spec.session) {
                    continue;
                }
                if c.stage == Stage::Merging {
                    whole.push(c.spec.session.clone());
                }
                c.samples = c
                    .sync_file()
                    .map(|f| crate::link::read_samples(&f))
                    .unwrap_or_default();
                c.fit = sc_core::clocksync::fit(&c.samples);
                c.log = vec![json!({ "pending": true, "stop_ns": stop_ns })];
                st.captures.push(c);
            }
            Self::ask_pending(&mut st);
            drop(st);
            for session in whole {
                self.land_later(Landing::Capture(session));
            }
        }

        /// A device with captures found by the launch scan is online: ask for its list once.
        fn ask_pending(st: &mut State) {
            let online: Vec<String> = st
                .devices
                .iter()
                .filter(|d| d["online"] == true)
                .filter_map(|d| d["id"].as_str().map(str::to_owned))
                .collect();
            let want: BTreeSet<String> = st
                .captures
                .iter()
                .filter(|c| c.log.first().is_some_and(|l| l["pending"] == true))
                .filter(|c| c.stage == Stage::Stopping)
                .map(|c| c.spec.device.clone())
                .filter(|d| online.contains(d) && !st.pending_asked.contains(d))
                .collect();
            for d in want {
                if Self::send(st, json!({ "cmd": "cap_list", "device": d })).is_ok() {
                    st.pending_asked.insert(d);
                }
            }
        }

        fn cap_send(st: &State, c: &mut Capture, cmd: Value) -> Result<(), String> {
            Self::cap_send_helper(st.helper.as_ref(), c, cmd)
        }

        /// Sends a capture command for `c` and adds it to its log and sync file, except a clock
        /// fit: only the latest one matters, and the samples it came from are kept instead.
        fn cap_send_helper(
            helper: Option<&Sender<Cmd>>,
            c: &mut Capture,
            mut cmd: Value,
        ) -> Result<(), String> {
            if cmd["cmd"] != "cap_sync" {
                c.log.push(cmd.clone());
                c.persist(&cmd);
            }
            cmd["device"] = json!(c.spec.device);
            helper
                .ok_or("The iPhone and iPad link is not running.")?
                .send(Cmd::Send(cmd))
                .map_err(|_| "The iPhone and iPad link stopped.".to_string())
        }

        fn fit_cmd(c: &Capture) -> Option<Value> {
            let f = c.fit.as_ref()?;
            Some(json!({ "cmd": "cap_sync", "session": c.spec.session,
                "anchor_mac_ns": f.anchor_mac_ns, "offset_ns": f.offset_ns,
                "skew_ppm": f.skew_ppm(), "rtt_ns": f.rtt_ns }))
        }

        /// The phone is back after being unreachable: everything it was told again, in order,
        /// with the latest clock fit right after the arm.
        fn replay(st: &State, c: &Capture) {
            for line in &c.log {
                if line.get("cmd").is_none() {
                    continue;
                }
                let mut cmd = line.clone();
                cmd["device"] = json!(c.spec.device);
                let _ = Self::send(st, cmd);
                if line["cmd"] == "cap_arm"
                    && let Some(mut f) = Self::fit_cmd(c)
                {
                    f["device"] = json!(c.spec.device);
                    let _ = Self::send(st, f);
                }
            }
        }

        fn capture_index(st: &State, device: &str, session: Option<&str>) -> Option<usize> {
            st.captures.iter().rposition(|c| {
                c.spec.device == device && session.is_none_or(|s| c.spec.session == s)
            })
        }

        fn on_capture_event(&self, st: &mut State, ev: &str, v: &Value) {
            let device = v["device"].as_str().unwrap_or("").to_owned();
            let session = v["session"].as_str();
            match ev {
                "cap_state" => {
                    let connected = v["connected"] == true;
                    let was = st
                        .phones
                        .get(&device)
                        .is_some_and(|p| p["connected"] == true);
                    st.phones.insert(device.clone(), v.clone());
                    let mut replay = Vec::new();
                    for (i, c) in st.captures.iter_mut().enumerate() {
                        if c.spec.device != device || !c.stage.open() {
                            continue;
                        }
                        if !connected {
                            c.lost |= was || !c.log.is_empty();
                            continue;
                        }
                        if c.lost && !was {
                            c.lost = false;
                            replay.push(i);
                        }
                        let ours = v["session"].as_str() == Some(c.spec.session.as_str());
                        let phone = v["state"].as_str().unwrap_or("");
                        if c.stage == Stage::Arming
                            && ours
                            && matches!(phone, "armed" | "recording" | "paused")
                        {
                            c.stage = Stage::Armed;
                        }
                        c.began |= ours && matches!(phone, "recording" | "paused");
                        if ours && let Some(e) = v["ended"].as_str() {
                            c.began = true;
                            c.ended = Some(e.to_owned());
                        }
                    }
                    for i in replay {
                        let c = &st.captures[i];
                        if matches!(
                            c.stage,
                            Stage::Pulled | Stage::Merging | Stage::Pulling | Stage::Stopped { .. }
                        ) {
                            continue;
                        }
                        Self::replay(st, c);
                    }
                }
                "cap_samples" => {
                    let Some(i) = Self::capture_index(st, &device, session) else {
                        return;
                    };
                    let got: Vec<SyncSample> =
                        serde_json::from_value(v["samples"].clone()).unwrap_or_default();
                    if got.is_empty() {
                        return;
                    }
                    let helper = st.helper.clone();
                    let c = &mut st.captures[i];
                    c.persist(&json!({ "samples": got }));
                    c.samples.extend(got);
                    c.fit = sc_core::clocksync::fit(&c.samples);
                    if c.stage.open()
                        && let Some(mut f) = Self::fit_cmd(c)
                        && let Some(h) = helper
                    {
                        f["device"] = json!(device);
                        let _ = h.send(Cmd::Send(f));
                    }
                    return;
                }
                "cap_stopped" => {
                    let Some(i) = Self::capture_index(st, &device, session) else {
                        return;
                    };
                    let c = &mut st.captures[i];
                    if !matches!(c.stage, Stage::Stopping | Stage::Recording | Stage::Armed) {
                        return;
                    }
                    c.ended = v["ended"].as_str().map(str::to_owned);
                    c.stage = Stage::Stopped {
                        project: v["project"].as_str().unwrap_or("").to_owned(),
                        total: v["total_bytes"].as_u64().unwrap_or(0),
                    };
                    c.retry_at = Some(Instant::now());
                    self.next_capture_pull(st);
                }
                "cap_failed" => {
                    let Some(i) = Self::capture_index(st, &device, session) else {
                        return;
                    };
                    let c = &mut st.captures[i];
                    let message = v["message"].as_str().unwrap_or("").to_owned();
                    tracing::warn!(op = %v["op"], code = %v["code"], "capture refused: {message}");
                    let refused = match v["code"].as_str().unwrap_or("") {
                        "busy" => format!("{} is recording for another Mac.", c.spec.name),
                        "no_space" => format!("{} is out of space.", c.spec.name),
                        _ => format!("{} could not record: {message}", c.spec.name),
                    };
                    let ends = match v["op"].as_str() {
                        Some("cap_arm" | "cap_start") => !c.began,
                        op => op == Some("cap_stop"),
                    };
                    if ends {
                        c.stage = Stage::Failed(refused);
                    }
                }
                "cap_list" if v["error"].is_object() => {
                    let never = ["unknown_type", "forbidden", "unpaired"];
                    if !never.iter().any(|c| v["error"]["code"] == *c) {
                        st.pending_asked.remove(&device);
                        st.ask_again = Some(Instant::now() + ASK_AGAIN_AFTER);
                    }
                    return;
                }
                "cap_list" => {
                    let listed = v["captures"].as_array().cloned().unwrap_or_default();
                    let helper = st.helper.clone();
                    for c in st.captures.iter_mut().filter(|c| {
                        c.spec.device == device
                            && c.stage == Stage::Stopping
                            && c.log.first().is_some_and(|l| l["pending"] == true)
                    }) {
                        let Some(found) = listed
                            .iter()
                            .find(|x| x["session"] == c.spec.session.as_str())
                        else {
                            c.stage = Stage::Failed(format!("{} lost its recording.", c.spec.name));
                            continue;
                        };
                        match found["state"].as_str().unwrap_or("") {
                            "finished" => {
                                c.stage = Stage::Stopped {
                                    project: found["project"].as_str().unwrap_or("").to_owned(),
                                    total: found["bytes"].as_u64().unwrap_or(0),
                                };
                                c.retry_at = Some(Instant::now());
                            }
                            "failed" => {
                                c.stage =
                                    Stage::Failed(format!("{} lost its recording.", c.spec.name));
                            }
                            _ => {
                                let at = c.log[0]["stop_ns"].as_i64();
                                if let (Some(at), Some(h)) = (at, helper.as_ref()) {
                                    let _ = h.send(Cmd::Send(
                                        json!({ "cmd": "cap_open", "device": device }),
                                    ));
                                    let _ = h.send(Cmd::Send(
                                        json!({ "cmd": "cap_stop", "device": device,
                                        "session": c.spec.session, "at_mac_ns": at }),
                                    ));
                                }
                            }
                        }
                    }
                    self.next_capture_pull(st);
                }
                _ => return,
            }
            self.captures_changed(st);
        }

        /// Starts the next phone copy whose turn it is, when no other copy runs.
        fn next_capture_pull(&self, st: &mut State) {
            if st.transfer.is_some() || st.helper.is_none() {
                return;
            }
            let now = Instant::now();
            let online: BTreeSet<String> = st
                .devices
                .iter()
                .filter(|x| x["online"] == true)
                .filter_map(|x| x["id"].as_str().map(str::to_owned))
                .collect();
            let Some(i) = st.captures.iter().position(|c| {
                matches!(c.stage, Stage::Stopped { .. })
                    && c.retry_at.is_some_and(|t| t <= now)
                    && (c.failing_since.is_none() || online.contains(&c.spec.device))
            }) else {
                return;
            };
            let c = &mut st.captures[i];
            let (Stage::Stopped { project, total }, Some(part)) = (c.stage.clone(), c.part())
            else {
                return;
            };
            if let Some(parent) = part.parent()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                c.stage = Stage::Failed(format!("create {}: {e}", parent.display()));
                return;
            }
            c.stage = Stage::Pulling;
            c.retry_at = None;
            let command = json!({ "cmd": "pull", "device": c.spec.device, "project": project,
                "dest": part });
            let mut t = Transfer::new(
                Op::PullCapture {
                    project: project.clone(),
                    part,
                    session: c.spec.session.clone(),
                },
                &c.spec.device,
                format!("{}’s recording", c.spec.name),
                command.clone(),
            );
            t.total_bytes = total;
            if Self::send(st, command).is_ok() {
                st.transfer = Some(t);
                st.result = None;
                self.changed(st);
            } else if let Some(c) = st.captures.get_mut(i) {
                c.stage = Stage::Stopped { project, total };
                c.retry_at = Some(now + RETRY_AFTER);
            }
        }

        /// A phone copy ended: merge it (unless the editor has the project open), or try again
        /// while the phone may come back.
        fn capture_copied(&self, t: &Transfer, ok: bool, v: &Value) {
            let Op::PullCapture {
                session,
                project,
                part,
            } = &t.op
            else {
                return;
            };
            {
                let mut st = lock(&self.state);
                let Some(c) = st.captures.iter_mut().find(|c| &c.spec.session == session) else {
                    return;
                };
                let again = canceled();
                let (mut ok, mut v) = (ok, v);
                if let Some(now) = c.part().filter(|now| now != part) {
                    remove_stray(part, &now);
                    if ok && !crate::link::copied_whole(&now) {
                        (ok, v) = (false, &again);
                    }
                }
                if !ok {
                    let code = v["code"].as_str().unwrap_or("internal");
                    let resumable = v["resumable"].as_bool().unwrap_or(false);
                    let since = *c.failing_since.get_or_insert_with(Instant::now);
                    if resumable && since.elapsed() < RESUME_FOR {
                        c.stage = Stage::Stopped {
                            project: project.clone(),
                            total: t.total_bytes,
                        };
                        c.retry_at = Some(Instant::now() + RETRY_AFTER);
                    } else {
                        c.stage = Stage::Failed(format!(
                            "{}’s recording could not be copied ({code}).",
                            c.spec.name
                        ));
                    }
                    self.captures_changed(&st);
                    return;
                }
                c.failing_since = None;
                c.stage = Stage::Merging;
            }
            self.land_later(Landing::Capture(session.clone()));
        }

        /// Merges a copied capture into its project, unless the editor has that open.
        fn merge(&self, session: &str) {
            let _one = lock(&self.landing);
            let copied = |st: &State| {
                let c = st.captures.iter().find(|c| c.spec.session == session)?;
                let copied = matches!(c.stage, Stage::Merging | Stage::Pulled);
                copied.then_some((
                    c.project_dir.clone()?,
                    c.part()?,
                    c.fit,
                    c.spec.name.clone(),
                ))
            };
            let (mut found, mut merged) = (None, None);
            // While nothing can open the project: an editor that read it just before the merge
            // would save it without the phone's tracks.
            (self.cfg.alone)(&mut || {
                found = copied(&lock(&self.state));
                if let Some((dir, part, fit, _)) = &found
                    && !(self.cfg.editing)(dir)
                {
                    merged = Some((self.cfg.merge)(dir, part, fit.as_ref()));
                }
            });
            let Some((dir, part, _, name)) = found else {
                return;
            };
            let mut st = lock(&self.state);
            let c = st.captures.iter_mut().find(|c| c.spec.session == session);
            let Some(r) = merged else {
                if let Some(c) = c {
                    c.stage = Stage::Pulled;
                }
                (self.cfg.emit)("capture-ready", json!({ "project_dir": dir, "name": name }));
                self.captures_changed(&st);
                return;
            };
            if let Some(c) = c {
                match &r {
                    Ok(_) => {
                        remove_dir(&part);
                        c.stage = Stage::Merged;
                    }
                    Err(e) => {
                        tracing::warn!(dir = %dir.display(), "capture merge: {e}");
                        c.stage =
                            Stage::Failed(format!("{name}’s recording could not be added: {e}"));
                    }
                }
            }
            (self.cfg.emit)(
                "capture-merged",
                json!({ "project_dir": dir, "name": name, "ok": r.is_ok(),
                    "report": r.as_ref().ok(), "error": r.as_ref().err() }),
            );
            if r.is_ok() {
                (self.cfg.emit)("library-changed", json!({}));
            }
            self.captures_changed(&st);
        }

        fn land_later(&self, l: Landing) {
            let mut lander = lock(&self.lander);
            let l = match lander.as_ref() {
                Some(tx) => match tx.send(l) {
                    Ok(()) => return,
                    Err(back) => back.0,
                },
                None => l,
            };
            let (tx, rx) = mpsc::channel::<Landing>();
            let me = self.me.clone();
            let started = std::thread::Builder::new()
                .name("link-land".into())
                .spawn(move || {
                    while let Ok(l) = rx.recv() {
                        let Some(link) = me.upgrade() else {
                            return;
                        };
                        link.land(l);
                    }
                });
            match started {
                Ok(_) => {
                    let _ = tx.send(l);
                    *lander = Some(tx);
                }
                Err(e) => {
                    tracing::warn!("link landing thread: {e}");
                    drop(lander);
                    self.land(l);
                }
            }
        }

        fn land(&self, l: Landing) {
            match l {
                Landing::Copied(t, v) => {
                    let result = {
                        let _one = lock(&self.landing);
                        self.done(&t, &v)
                    };
                    let mut st = lock(&self.state);
                    st.transfer = None;
                    Self::ended(&mut st, &t, result);
                    self.next_capture_pull(&mut st);
                    Self::maybe_stop(&mut st);
                    self.changed(&st);
                }
                Landing::Received(epoch, v) => {
                    let (reply, result) = {
                        let _one = lock(&self.landing);
                        // The sender has lost its connection; what it sent stays staged for its
                        // next try.
                        if lock(&self.state).epoch != epoch {
                            return;
                        }
                        self.take(&v)
                    };
                    let mut st = lock(&self.state);
                    if st.epoch == epoch {
                        let _ = Self::send(&st, reply);
                    }
                    st.result = Some(result);
                    self.changed(&st);
                }
                Landing::Capture(session) => {
                    self.merge(&session);
                    let mut st = lock(&self.state);
                    Self::maybe_stop(&mut st);
                    self.changed(&st);
                }
            }
        }

        fn take(&self, v: &Value) -> (Value, Value) {
            let staged = &v["staged"];
            let there = staged.as_str().is_some_and(|p| Path::new(p).exists());
            if !there {
                let st = lock(&self.state);
                if let Some((_, reply, result)) = st.taken.iter().rfind(|t| &t.0 == staged) {
                    let mut reply = reply.clone();
                    reply["id"] = v["id"].clone();
                    return (reply, result.clone());
                }
            }
            let (reply, result) = self.received(v);
            if result["ok"] == true {
                let mut st = lock(&self.state);
                if st.taken.len() >= 8 {
                    st.taken.remove(0);
                }
                st.taken
                    .push((staged.clone(), reply.clone(), result.clone()));
            }
            (reply, result)
        }

        fn on_event(&self, epoch: u64, v: Value) {
            let ev = v["ev"].as_str().unwrap_or("").to_owned();
            let mut st = lock(&self.state);
            if st.epoch != epoch {
                return;
            }
            match ev.as_str() {
                "state" => {
                    st.browse = v["browse"].as_str().map(str::to_owned);
                    self.changed(&st);
                }
                "devices" => {
                    st.devices = v["devices"].as_array().cloned().unwrap_or_default();
                    st.listed = true;
                    Self::resume_if_back(&mut st);
                    Self::ask_pending(&mut st);
                    self.next_capture_pull(&mut st);
                    self.changed(&st);
                }
                "cap_state" | "cap_samples" | "cap_stopped" | "cap_failed" | "cap_list" => {
                    self.on_capture_event(&mut st, &ev, &v);
                }
                "cap_preview" | "cap_preview_none" => Self::on_preview_event(&mut st, &ev, &v),
                "pair_code" => {
                    st.pairing = Some(
                        json!({ "mode": "show", "code": v["code"], "expires_s": v["expires_s"] }),
                    );
                    st.pair_file = v["text"].as_str().map(|t| {
                        (
                            t.to_owned(),
                            v["name"].as_str().unwrap_or("simple-capture").to_owned(),
                        )
                    });
                    st.pair_error = None;
                    self.changed(&st);
                }
                "pair_waiting" => {
                    st.pairing = Some(json!({ "mode": "enter", "name": v["name"],
                        "expires_s": v["expires_s"] }));
                    st.pair_error = None;
                    self.changed(&st);
                }
                "serving" => {
                    st.serving = (v["on"] == true && st.share)
                        .then(|| json!({ "port": v["port"], "peer": null }));
                    if st.serving.is_none() {
                        st.served.clear();
                    }
                    self.changed(&st);
                }
                "serve_progress" => {
                    let Some(id) = v["id"].as_str().filter(|s| !s.is_empty()) else {
                        return;
                    };
                    let fresh = !st.served.contains_key(id);
                    if fresh {
                        let dir = v["dir"].as_str().unwrap_or("receiving");
                        let kind = v["kind"].as_str().unwrap_or("project");
                        let title = crate::link::served_title(
                            &self.cfg.library,
                            dir,
                            kind,
                            v["name"].as_str().unwrap_or(""),
                        );
                        st.served.insert(
                            id.to_owned(),
                            json!({ "id": id, "dir": dir, "kind": kind, "title": title,
                                "device": v["device"], "from": v["device_name"] }),
                        );
                    }
                    let Some(t) = st.served.get_mut(id) else {
                        return;
                    };
                    t["done_bytes"] = v["done_bytes"].clone();
                    t["total_bytes"] = v["total_bytes"].clone();
                    let mut p = t.clone();
                    p["bps"] = v["bps"].clone();
                    (self.cfg.emit)("link-serve-progress", p);
                    if fresh {
                        self.changed(&st);
                    }
                }
                "serve_ended" => {
                    if let Some(id) = v["id"].as_str()
                        && st.served.remove(id).is_some()
                    {
                        self.changed(&st);
                    }
                }
                "serve_failed" => {
                    st.serving = None;
                    st.share = false;
                    tracing::warn!("link serving: {}", v["code"]);
                    st.serve_error = Some("Other devices can’t reach this Mac right now.".into());
                    self.changed(&st);
                }
                "peer" => {
                    if let Some(s) = st.serving.as_mut() {
                        s["peer"] = if v["state"] == "connected" {
                            json!({ "device": v["device"], "name": v["name"], "model": v["model"],
                                "role": v["role"] })
                        } else {
                            Value::Null
                        };
                    }
                    self.changed(&st);
                }
                "remote" => {
                    drop(st);
                    self.remote(epoch, v);
                }
                "remote_peer" => {
                    st.remote_peer = v["connected"] == true && st.remote;
                    (self.cfg.emit)("remote-peer", json!({ "connected": st.remote_peer }));
                    self.changed(&st);
                }
                "received" => {
                    drop(st);
                    self.land_later(Landing::Received(epoch, v));
                }
                "paired" => {
                    st.pairing = None;
                    st.pair_error = None;
                    self.changed(&st);
                }
                "pair_failed" => {
                    st.pairing = None;
                    let code = v["code"].as_str().unwrap_or("internal");
                    st.pair_error = (code != "canceled").then(|| code.to_owned());
                    self.changed(&st);
                }
                "projects" | "exports" => {
                    drop(st);
                    let answer = self.listing(&ev, &v);
                    let mut st = lock(&self.state);
                    if st.epoch != epoch {
                        return;
                    }
                    Self::answer(&mut st, &ev, answer);
                    self.changed(&st);
                }
                "progress" => {
                    if let Some(t) = st.transfer.as_mut() {
                        t.done_bytes = v["done_bytes"].as_u64().unwrap_or(t.done_bytes);
                        if t.retry.is_some_and(|(_, at)| t.done_bytes > at) {
                            t.retry = None;
                        }
                        t.total_bytes = v["total_bytes"].as_u64().unwrap_or(t.total_bytes);
                        let mut p = t.json();
                        p["bps"] = v["bps"].clone();
                        (self.cfg.emit)("link-progress", p);
                    }
                }
                "pull_done" | "push_done" => {
                    let capture = |t: &mut Transfer| matches!(t.op, Op::PullCapture { .. });
                    if let Some(t) = st.transfer.take_if(capture) {
                        drop(st);
                        self.capture_copied(&t, true, &v);
                        let mut st = lock(&self.state);
                        self.next_capture_pull(&mut st);
                        self.changed(&st);
                        return;
                    }
                    let Some(t) = st.transfer.as_mut().filter(|t| !t.landing) else {
                        return;
                    };
                    t.landing = true;
                    t.paused = None;
                    let t = Box::new(t.clone());
                    drop(st);
                    self.land_later(Landing::Copied(t, v));
                }
                "pull_failed" | "push_failed" => {
                    let code = v["code"].as_str().unwrap_or("internal").to_owned();
                    if let Some(t) = st.transfer.as_mut()
                        && !t.landing
                        && (code == "background" || (code == "offline" && t.retry.is_some()))
                    {
                        let now = Instant::now();
                        t.paused = Some(Pause {
                            since: t.retry.take().map_or(now, |(since, _)| since),
                            tried: now,
                            seen_offline: false,
                        });
                        self.changed(&st);
                        return;
                    }
                    let Some(t) = st.transfer.take_if(|t| !t.landing) else {
                        return;
                    };
                    let resumable = v["resumable"].as_bool().unwrap_or(false);
                    if matches!(t.op, Op::PullCapture { .. }) {
                        drop(st);
                        self.capture_copied(&t, false, &v);
                        let mut st = lock(&self.state);
                        Self::maybe_stop(&mut st);
                        self.changed(&st);
                        return;
                    }
                    clean_up(&t, resumable && matches!(t.op, Op::Pull { .. }));
                    let result = t.failed(&code, &v["message"], resumable);
                    Self::ended(&mut st, &t, result);
                    Self::maybe_stop(&mut st);
                    self.changed(&st);
                }
                _ => {}
            }
        }

        /// Another device pushed something to this Mac (ADR-076): a project lands in the Library
        /// with [`import::land`] as a pulled one does, a video goes to the downloads with a Save…
        /// button as a fetched one does. Returns the helper's `received_done` and the sheet's
        /// result.
        fn received(&self, v: &Value) -> (Value, Value) {
            let id = v["id"].clone();
            let kind = v["kind"].as_str().unwrap_or("");
            let name = v["name"].as_str().unwrap_or("").to_owned();
            let staged = PathBuf::from(v["staged"].as_str().unwrap_or(""));
            let device = v["device"].as_str().map(str::to_owned);
            let mut result = json!({ "op": "receive", "ok": true, "kind": kind, "device": device,
                "from": v["device_name"], "title": name });
            let staging = crate::link::push_staging(&self.cfg.library);
            if !staged.starts_with(&staging) || name.is_empty() {
                result["ok"] = json!(false);
                result["message"] = json!("not a staged push");
                return (
                    json!({ "cmd": "received_done", "id": id, "code": "bad_request",
                        "message": "not a staged push" }),
                    result,
                );
            }
            let failed = |result: &mut Value, code: &str, message: &str| {
                result["ok"] = json!(false);
                result["code"] = json!(code);
                result["message"] = json!(message);
                json!({ "cmd": "received_done", "id": id, "code": code, "message": message })
            };
            match kind {
                "project" => {
                    let origin = import::Origin {
                        device_id: device,
                        rev: match v["rev"].as_str() {
                            Some(rev) => rev.to_owned(),
                            None => import::rev(&staged).unwrap_or_default(),
                        },
                    };
                    if let Ok(p) = sc_core::project::ProjectV1::load(&staged) {
                        result["title"] = json!(p.title);
                    }
                    if v["replaces"].is_string() {
                        return self.sent_back(&id, &staged, &origin, result);
                    }
                    match import::land(&staged, &self.cfg.library, &origin) {
                        Ok(dir) => {
                            (self.cfg.emit)("library-changed", json!({}));
                            let landed = crate::link::file_name(&dir);
                            result["dir"] = json!(dir);
                            (
                                json!({ "cmd": "received_done", "id": id, "name": landed,
                                    "already": false }),
                                result,
                            )
                        }
                        Err(e) if e == import::ALREADY_HERE => {
                            result["already"] = json!(true);
                            (
                                json!({ "cmd": "received_done", "id": id, "name": name,
                                    "already": true }),
                                result,
                            )
                        }
                        Err(e) => {
                            tracing::warn!("link: land a received project: {e}");
                            let reply = failed(&mut result, "bad_request", &e);
                            (reply, result)
                        }
                    }
                }
                "export" => match crate::link::land_video(&staged, &self.cfg.library) {
                    Ok((to, already)) => {
                        (self.cfg.emit)("library-changed", json!({}));
                        let landed = crate::link::file_name(&to);
                        result["path"] = json!(to);
                        result["name"] = json!(landed);
                        result["already"] = json!(already);
                        (
                            json!({ "cmd": "received_done", "id": id, "name": landed,
                                "already": already }),
                            result,
                        )
                    }
                    Err(e) => {
                        let reply = failed(&mut result, "io", &e);
                        (reply, result)
                    }
                },
                _ => {
                    let reply = failed(&mut result, "bad_request", "unknown kind");
                    (reply, result)
                }
            }
        }

        /// [`sc_core::landing::land_back`] for a push that names its original (ADR-096).
        fn sent_back(
            &self,
            id: &Value,
            staged: &Path,
            origin: &import::Origin,
            mut result: Value,
        ) -> (Value, Value) {
            use sc_core::landing::{SendBackError, SentBack};
            let done = |dir: &Path, already: bool| {
                json!({ "cmd": "received_done", "id": id, "name": crate::link::file_name(dir),
                    "already": already })
            };
            match sc_core::landing::land_back(
                staged,
                &self.cfg.library,
                origin,
                |d| (self.cfg.in_use)(d),
                |d| (self.cfg.trash)(d),
                |f| (self.cfg.alone)(f),
            ) {
                Ok(SentBack::Replaced { dir, already, rev }) => {
                    (self.cfg.emit)("library-changed", json!({}));
                    result["dir"] = json!(dir);
                    result["already"] = json!(already);
                    result["replaced"] = json!(true);
                    let mut reply = done(&dir, already);
                    reply["replaced"] = json!(true);
                    reply["rev"] = json!(rev);
                    (reply, result)
                }
                Ok(SentBack::Copied { landed, why }) => {
                    (self.cfg.emit)("library-changed", json!({}));
                    result["dir"] = json!(landed.dir);
                    result["already"] = json!(landed.already);
                    result["kept"] = json!(why.as_str());
                    let mut reply = done(&landed.dir, landed.already);
                    reply["kept"] = json!(why.as_str());
                    (reply, result)
                }
                Err(e) => {
                    let (code, message) = match e {
                        SendBackError::InUse => (
                            "not_ready",
                            "It is open or being exported on this Mac.".to_owned(),
                        ),
                        SendBackError::Failed(e) => ("io", e),
                    };
                    tracing::warn!("link: land a project sent back: {message}");
                    result["ok"] = json!(false);
                    result["code"] = json!(code);
                    result["message"] = json!(message);
                    (
                        json!({ "cmd": "received_done", "id": id, "code": code,
                            "message": message }),
                        result,
                    )
                }
            }
        }

        fn listing(&self, ev: &str, v: &Value) -> Value {
            let mut items = v[ev].as_array().cloned().unwrap_or_default();
            if ev == "projects" {
                let copies = sc_core::edited::Copies::of(&self.cfg.library);
                for i in &mut items {
                    let id = i["id"].as_str().unwrap_or("");
                    let on_mac = import::on_mac(&copies, id, i["rev"].as_str());
                    let other = serde_json::from_value(i["edited"].clone())
                        .ok()
                        .and_then(|e| copies.compare(id, e));
                    i["on_mac"] = json!(on_mac);
                    i["other"] = json!(other);
                }
            }
            json!({ "device": v["device"].as_str().unwrap_or(""), "items": items,
                "error": v.get("error") })
        }

        fn answer(st: &mut State, ev: &str, answer: Value) {
            let device = answer["device"].as_str().unwrap_or("").to_owned();
            let list = if ev == "projects" {
                &mut st.projects
            } else {
                &mut st.exports
            };
            list.insert(device.clone(), answer.clone());
            st.waiters.retain(|w| {
                let mine = w.ev == ev && w.device == device;
                if mine {
                    let _ = w.tx.send(answer.clone());
                }
                !mine
            });
        }

        fn done(&self, t: &Transfer, v: &Value) -> Value {
            let mut r = json!({ "op": t.op_name(), "id": t.json()["id"], "device": t.device,
                "title": t.title, "ok": true });
            match &t.op {
                Op::Pull { part, .. } => {
                    let origin = import::Origin {
                        device_id: Some(t.device.clone()),
                        rev: v["rev"].as_str().unwrap_or("").to_owned(),
                    };
                    match import::land(part, &self.cfg.library, &origin) {
                        Ok(dir) => {
                            (self.cfg.emit)("library-changed", json!({}));
                            r["dir"] = json!(dir);
                        }
                        Err(e) if e == import::ALREADY_HERE => {
                            remove_dir(part);
                            r["ok"] = json!(false);
                            r["already"] = json!(true);
                            r["message"] = json!(e);
                        }
                        Err(e) => {
                            tracing::warn!(part = %part.display(), "link: land: {e}");
                            r = t.failed("land", &json!(e), false);
                        }
                    }
                }
                Op::PullExport { dir, .. } => {
                    let fetched = PathBuf::from(v["path"].as_str().unwrap_or(""));
                    match crate::link::land_video(&fetched, &self.cfg.library) {
                        Ok((to, already)) => {
                            remove_dir(dir);
                            (self.cfg.emit)("library-changed", json!({}));
                            r["path"] = json!(to);
                            r["name"] = json!(crate::link::file_name(&to));
                            r["already"] = json!(already);
                        }
                        Err(e) => {
                            tracing::warn!("link: a fetched video stays in the downloads: {e}");
                            r["path"] = v["path"].clone();
                            r["name"] = json!(crate::link::file_name(&fetched));
                        }
                    }
                }
                Op::PullCapture { .. } => {}
                Op::Push { kind, .. } => {
                    clean_up(t, true);
                    r["kind"] = json!(kind);
                    r["name"] = v["name"].clone();
                    r["already"] = json!(v["already"].as_bool().unwrap_or(false));
                }
            }
            r
        }

        /// G.5 step 6: the copy goes on once the paused phone has left the network and is back,
        /// or (ADR-082) once it has been paused [`RETRY_AFTER`] while its phone is listed online:
        /// Bonjour does not always report a phone gone while its app is in the background.
        fn resume_if_back(st: &mut State) {
            let Some(t) = st.transfer.as_ref() else {
                return;
            };
            let Some(p) = t.paused.as_ref() else {
                return;
            };
            let online = st
                .devices
                .iter()
                .find(|d| d["id"] == t.device.as_str())
                .is_some_and(|d| d["online"] == true);
            let seen_offline = p.seen_offline || !online;
            let due = seen_offline || p.tried.elapsed() >= RETRY_AFTER;
            let command = t.command.clone();
            let resume = online && due && Self::send(st, command).is_ok();
            if let Some(t) = st.transfer.as_mut() {
                if resume {
                    if let Some(p) = t.paused.take() {
                        t.retry = Some((p.since, t.done_bytes));
                    }
                } else if let Some(p) = t.paused.as_mut() {
                    p.seen_offline = seen_offline;
                }
            }
        }

        fn tick(&self, epoch: u64) {
            let mut st = lock(&self.state);
            if st.epoch != epoch {
                return;
            }
            if st.ask_again.take_if(|t| *t <= Instant::now()).is_some() {
                Self::ask_pending(&mut st);
            }
            let expired = st
                .transfer
                .as_ref()
                .and_then(|t| t.paused.as_ref())
                .is_some_and(|p| p.since.elapsed() >= RESUME_FOR);
            if expired
                && let Some(t) = st
                    .transfer
                    .take_if(|t| matches!(t.op, Op::PullCapture { .. }))
            {
                drop(st);
                let gone = json!({ "code": "background", "resumable": false });
                self.capture_copied(&t, false, &gone);
                return;
            }
            if expired && let Some(t) = st.transfer.take() {
                clean_up(&t, true);
                let message = json!("open simple-capture on your iPhone or iPad");
                let result = t.failed("background", &message, true);
                Self::ended(&mut st, &t, result);
                Self::maybe_stop(&mut st);
                self.changed(&st);
                return;
            }
            let paused = st.transfer.as_ref().is_some_and(|t| t.paused.is_some());
            Self::resume_if_back(&mut st);
            if paused && st.transfer.as_ref().is_some_and(|t| t.paused.is_none()) {
                self.changed(&st);
            }
            self.next_capture_pull(&mut st);
        }

        fn on_exit(&self, epoch: u64) {
            let mut st = lock(&self.state);
            if st.epoch != epoch {
                return;
            }
            tracing::warn!("link helper exited");
            Self::stop_helper(&mut st);
            if let Some(t) = st
                .transfer
                .take_if(|t| matches!(t.op, Op::PullCapture { .. }))
            {
                drop(st);
                let gone = json!({ "code": "internal", "resumable": true });
                self.capture_copied(&t, false, &gone);
                st = lock(&self.state);
            }
            if let Some(t) = st.transfer.take_if(|t| !t.landing) {
                clean_up(&t, true);
                let result = t.failed("internal", &json!("the link helper stopped"), true);
                Self::ended(&mut st, &t, result);
            }
            self.restart_later(&mut st);
            self.changed(&st);
        }

        /// The helper died while something needs it: starts it again after 1, 2, 4… seconds, and
        /// gives up when it dies more than [`RESTARTS`] times in a row.
        fn restart_later(&self, st: &mut State) {
            if st
                .last_exit
                .is_none_or(|t| t.elapsed() >= RESTARTS_FORGOTTEN)
            {
                st.exits = 0;
            }
            st.last_exit = Some(Instant::now());
            st.exits += 1;
            for c in st.captures.iter_mut().filter(|c| c.stage.open()) {
                c.lost |= !c.log.is_empty();
            }
            if st.exits > RESTARTS {
                tracing::warn!("link helper: it keeps stopping; not started again");
                return;
            }
            let wait = Duration::from_secs(1 << (st.exits - 1));
            let (me, epoch) = (self.me.clone(), st.epoch);
            let started = std::thread::Builder::new()
                .name("link-restart".into())
                .spawn(move || {
                    std::thread::sleep(wait);
                    if let Some(link) = me.upgrade() {
                        link.restart(epoch);
                    }
                });
            if let Err(e) = started {
                tracing::warn!("link restart thread: {e}");
            }
        }

        fn restart(&self, epoch: u64) {
            let mut st = lock(&self.state);
            let st = &mut *st;
            let capturing: BTreeSet<String> = st
                .captures
                .iter()
                .filter(|c| c.stage.open())
                .map(|c| c.spec.device.clone())
                .collect();
            if st.helper.is_none() {
                if st.epoch != epoch || !(st.share || st.open || !capturing.is_empty()) {
                    return;
                }
                if let Err(e) = self.ensure_helper(st) {
                    tracing::warn!("link helper: {e}");
                    return;
                }
            }
            if st.share
                && st.serving.is_none()
                && let Err(e) = self.serve_start(st)
            {
                tracing::warn!("link serving: {e}");
            }
            for device in capturing {
                let _ = Self::send(st, json!({ "cmd": "cap_open", "device": device }));
            }
            self.changed(st);
        }
    }

    fn pump(me: Weak<Link>, epoch: u64, mut helper: JsonLines, cmds: Receiver<Cmd>) {
        loop {
            loop {
                match cmds.try_recv() {
                    Ok(Cmd::Send(v)) => {
                        if let Err(e) = helper.send(&v) {
                            tracing::warn!("link helper: {e}");
                        }
                    }
                    Ok(Cmd::Close) | Err(TryRecvError::Disconnected) => {
                        let _ = helper.close(Duration::from_secs(1));
                        return;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            let got = helper.recv_timeout(Duration::from_millis(50));
            let Some(link) = me.upgrade() else {
                return;
            };
            match got {
                Ok(v) => link.on_event(epoch, v),
                Err(RecvTimeoutError::Timeout) => link.tick(epoch),
                Err(RecvTimeoutError::Disconnected) => {
                    link.on_exit(epoch);
                    return;
                }
            }
        }
    }

    /// ADR-086: a phone recording for this Mac, against a fake helper.
    #[cfg(test)]
    mod capture_lines {
        use super::*;

        struct Lib(PathBuf);
        impl Drop for Lib {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        const DEV: &str = "0123abcd00000000000000000000beef";
        const SESSION: &str = "5f1c2a9e0b7d4c31";
        type Seen = Arc<Mutex<Vec<(String, Value)>>>;
        type Merged = Arc<Mutex<Vec<(PathBuf, PathBuf, Option<ClockFit>)>>>;

        struct T {
            link: Arc<Link>,
            rx: Receiver<Cmd>,
            seen: Seen,
            merged: Merged,
            editing: Arc<std::sync::atomic::AtomicBool>,
            lib: Lib,
        }

        fn link() -> T {
            let lib =
                Lib(std::env::temp_dir().join(format!("sc-capture-{}", sc_core::ids::new_id())));
            let seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let merged: Merged = Arc::new(Mutex::new(Vec::new()));
            let editing = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (seen_in, merged_in, editing_in) = (seen.clone(), merged.clone(), editing.clone());
            let in_use_in = editing.clone();
            let alone = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let alone_in = alone.clone();
            let bin = lib.0.join("Trash");
            let link = Link::new(LinkConfig {
                library: lib.0.join("Library"),
                state_dir: lib.0.join("state"),
                cache_dir: lib.0.join("cache"),
                helper: Box::new(|| Err("no helper in this test".into())),
                emit: Box::new(move |ev, v| lock(&seen_in).push((ev.to_owned(), v))),
                free_bytes: Box::new(|_| None),
                prefs: lib.0.join("prefs.json"),
                remote: Box::new(|_| json!({ "ok": true, "pending": false })),
                remote_state: Box::new(|| json!({ "phase": "idle" })),
                merge: Box::new(move |dir, part, fit| {
                    if !alone_in.load(std::sync::atomic::Ordering::SeqCst) {
                        return Err("the editor could open it now".into());
                    }
                    lock(&merged_in).push((dir.to_path_buf(), part.to_path_buf(), fit.copied()));
                    Ok(json!({ "tracks": [], "warnings": [] }))
                }),
                editing: Box::new(move |_| editing_in.load(std::sync::atomic::Ordering::SeqCst)),
                in_use: Box::new(move |_| in_use_in.load(std::sync::atomic::Ordering::SeqCst)),
                trash: Box::new(move |d| {
                    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
                    std::fs::rename(d, bin.join(d.file_name().expect("name")))
                        .map_err(|e| e.to_string())
                }),
                alone: Box::new(move |f| {
                    alone.store(true, std::sync::atomic::Ordering::SeqCst);
                    f();
                    alone.store(false, std::sync::atomic::Ordering::SeqCst);
                }),
            });
            let (tx, rx) = mpsc::channel();
            {
                let mut st = lock(&link.state);
                st.helper = Some(tx);
                st.devices = vec![
                    json!({ "id": DEV, "name": "Ada’s iPhone", "model": "iPhone18,1",
                    "online": true }),
                ];
            }
            T {
                link,
                rx,
                seen,
                merged,
                editing,
                lib,
            }
        }

        /// ADR-096: a project this Mac gave to a phone comes back edited.
        #[test]
        fn a_project_sent_back_replaces_its_original_and_the_original_goes_to_the_trash() {
            use sc_core::project::ProjectV1;
            let t = link();
            let library = t.lib.0.join("Library");
            let original = library.join("Talk.sc");
            crate::link::loopback::phone_project(&original, "p1");
            let base = crate::import::rev(&original).expect("rev");
            let staged =
                crate::link::push_staging(&library).join("0123456789abcdef0123456789abcdef/data");
            let edited = |title: &str| {
                crate::link::loopback::phone_project(&staged, "p1");
                let _ = std::fs::remove_dir_all(staged.join("thumbs"));
                let mut p = ProjectV1::load(&staged).expect("load");
                p.title = title.into();
                p.extra.insert(
                    "imported_from".into(),
                    json!({ "device_id": "mac", "project_id": "p1", "rev": base }),
                );
                p.save(&staged).expect("save");
            };
            let ev = json!({ "ev": "received", "id": "r1", "kind": "project", "name": "Talk.sc",
                "staged": staged, "device": DEV, "device_name": "Ada’s iPhone", "replaces": "p1" });

            edited("Phone edit");
            t.editing.store(true, std::sync::atomic::Ordering::SeqCst);
            let (reply, result) = t.link.received(&ev);
            assert_eq!(reply["code"], "not_ready", "{reply}");
            assert_eq!(result["ok"], false);
            assert!(original.is_dir() && staged.is_dir());

            t.editing.store(false, std::sync::atomic::Ordering::SeqCst);
            let (reply, result) = t.link.received(&ev);
            assert_eq!(reply["replaced"], true, "{reply}");
            assert_eq!(result["replaced"], true);
            assert_eq!(result["title"], "Phone edit");
            let dir = PathBuf::from(result["dir"].as_str().expect("dir"));
            assert_eq!(reply["rev"], crate::import::rev(&dir).expect("rev"));
            assert_eq!(ProjectV1::load(&dir).expect("load").title, "Phone edit");
            assert!(!original.exists());
            let old = ProjectV1::load(&t.lib.0.join("Trash/Talk.sc")).expect("in the Trash");
            assert_eq!(old.title, "Phone take");
            assert!(lock(&t.seen).iter().any(|(e, _)| e == "library-changed"));

            edited("A second phone's edit");
            let (reply, result) = t.link.received(&ev);
            assert_eq!(reply["kept"], "changed", "{reply}");
            assert_eq!(result["kept"], "changed");
            assert!(dir.is_dir(), "the project here is left alone");
        }

        fn wait_for(what: &str, ok: impl Fn() -> bool) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !ok() {
                assert!(Instant::now() < deadline, "waiting for {what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn landed(t: &T) {
            wait_for("the landing", || {
                let st = lock(&t.link.state);
                !st.transfer.as_ref().is_some_and(|t| t.landing)
                    && st.captures.iter().all(|c| c.stage != Stage::Merging)
            });
        }

        fn listed(t: &T, rev: Value) -> Value {
            t.link.on_event(
                0,
                json!({ "ev": "projects", "device": DEV,
                    "projects": [{ "id": "p1", "title": "Talk", "bytes": 10, "rev": rev }] }),
            );
            t.link.state()["projects"][DEV]["items"][0]["on_mac"].clone()
        }

        #[test]
        fn a_copy_handoff_asks_for_is_made_whatever_was_listed() {
            let t = link();
            let dir = t.lib.0.join("Library/Talk.sc");
            crate::link::loopback::phone_project(&dir, "copy");
            let mut p = sc_core::project::ProjectV1::load(&dir).expect("load");
            p.extra.insert(
                "imported_from".into(),
                json!({ "device_id": DEV, "project_id": "p1", "rev": "r1" }),
            );
            p.save(&dir).expect("save");
            assert_eq!(listed(&t, Value::Null), "other", "not hashed there yet");
            assert_eq!(listed(&t, json!("r1")), "same", "listed again");
            assert_eq!(
                t.link.pull(DEV, "p1"),
                Err(crate::import::ALREADY_HERE.into())
            );
            assert!(sent(&t.rx).is_empty());
            t.link.pull_as(DEV, "p1", Some("Talk")).expect("handoff");
            assert_eq!(names(&sent(&t.rx)), ["pull"]);
        }

        #[test]
        fn a_landing_holds_up_nothing_and_its_result_reaches_who_waits() {
            let t = link();
            let rec = t.lib.0.join("Library/rec.sc");
            recording(&t, &rec, 1_000);
            t.link.capture_event(CaptureEvent::Stop(9_000));
            t.link.pull_as(DEV, "p1", Some("Talk")).expect("pull");
            let part = crate::import::part_dir(&t.lib.0.join("Library"), "p1").expect("part");
            crate::link::loopback::phone_project(&part, "p1");
            sent(&t.rx);

            let slow = lock(&t.link.landing);
            let done = json!({ "ev": "pull_done", "project": "p1", "rev": "r1", "dest": part });
            t.link.on_event(0, done.clone());
            t.link.on_event(0, done);
            t.link.on_event(
                0,
                json!({ "ev": "cap_stopped", "device": DEV, "session": SESSION,
                    "project": format!("cap-{SESSION}"), "total_bytes": 1, "ended": "stopped" }),
            );
            assert_eq!(t.link.state()["transfer"]["op"], "pull", "still going");
            assert!(t.link.push_project(DEV, &rec).is_err(), "one at a time");
            t.link.cancel().expect("cancel");
            assert!(sent(&t.rx).is_empty(), "nothing left to cancel");
            let link = t.link.clone();
            let waiting = std::thread::spawn(move || link.wait_pull("p1"));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!waiting.is_finished(), "the copy has not landed");

            drop(slow);
            let dir = waiting.join().expect("thread").expect("landed");
            assert!(dir.join("project.json").is_file());
            assert_eq!(names(&sent(&t.rx)), ["pull"], "then the phone's recording");
            assert_eq!(t.link.state()["transfer"]["op"], "pull_capture");
        }

        #[test]
        fn a_copy_still_lands_when_the_helper_dies_meanwhile() {
            let t = link();
            t.link.pull_as(DEV, "p1", Some("Talk")).expect("pull");
            let part = crate::import::part_dir(&t.lib.0.join("Library"), "p1").expect("part");
            crate::link::loopback::phone_project(&part, "p1");
            let slow = lock(&t.link.landing);
            t.link.on_event(
                0,
                json!({ "ev": "pull_done", "project": "p1", "rev": "r1" }),
            );
            t.link.on_exit(0);
            drop(slow);
            landed(&t);
            assert!(t.link.wait_pull("p1").is_ok());
        }

        #[test]
        fn a_push_is_taken_off_the_helpers_thread_and_answered_again_when_asked_again() {
            let t = link();
            let library = t.lib.0.join("Library");
            let staged =
                crate::link::push_staging(&library).join("0123456789abcdef0123456789abcdef/data");
            crate::link::loopback::phone_project(&staged, "p1");
            let push = |id: &str| {
                t.link.on_event(
                    0,
                    json!({ "ev": "received", "id": id, "kind": "project", "name": "Talk.sc",
                        "staged": staged, "device": DEV, "device_name": "Ada’s iPhone",
                        "rev": "checked by the helper" }),
                );
            };
            let slow = lock(&t.link.landing);
            push("r1");
            push("r2");
            assert!(sent(&t.rx).is_empty());
            drop(slow);
            let replies = std::cell::RefCell::new(Vec::new());
            wait_for("both answers", || {
                let mut r = replies.borrow_mut();
                r.extend(sent(&t.rx));
                r.len() == 2
            });
            let replies = replies.into_inner();
            assert_eq!(
                (&replies[0]["id"], &replies[1]["id"]),
                (&json!("r1"), &json!("r2"))
            );
            for r in &replies {
                assert!(r["code"].is_null(), "{r}");
                assert_eq!(r["name"], replies[0]["name"]);
            }
            let dir = library.join(replies[0]["name"].as_str().expect("name"));
            let p = sc_core::project::ProjectV1::load(&dir).expect("landed");
            assert_eq!(
                p.extra["imported_from"]["rev"], "checked by the helper",
                "not hashed again"
            );
            assert_eq!(crate::library::list(&library).len(), 1);
        }

        fn copied_while_editing(t: &T, dir: &Path) {
            recording(t, dir, 1_000);
            t.link.capture_event(CaptureEvent::Stop(9_000));
            t.link.on_event(
                0,
                json!({ "ev": "cap_stopped", "device": DEV, "session": SESSION,
                    "project": format!("cap-{SESSION}"), "total_bytes": 1, "ended": "stopped" }),
            );
            t.editing.store(true, std::sync::atomic::Ordering::SeqCst);
            t.link.on_event(
                0,
                json!({ "ev": "pull_done", "project": format!("cap-{SESSION}") }),
            );
            landed(t);
            assert_eq!(t.link.captures_waiting(dir)[0]["stage"], "pulled");
        }

        #[test]
        fn closing_the_editor_merges_what_waited_for_it() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            copied_while_editing(&t, &dir);
            t.link.captures_let_go();
            landed(&t);
            assert!(lock(&t.merged).is_empty(), "still open");
            let renamed = t.lib.0.join("Library/Renamed.sc");
            t.link.project_moved(&dir, &renamed);
            t.editing.store(false, std::sync::atomic::Ordering::SeqCst);
            t.link.captures_let_go();
            landed(&t);
            let merged = lock(&t.merged).clone();
            assert_eq!(merged.len(), 1);
            assert_eq!(merged[0].0, renamed);
            assert!(merged[0].1.starts_with(&renamed));
            assert!(t.link.captures_waiting(&renamed).is_empty());
        }

        #[test]
        fn a_project_that_moves_takes_its_running_copy_along() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            recording(&t, &dir, 1_000);
            t.link.capture_event(CaptureEvent::Stop(9_000));
            t.link.on_event(
                0,
                json!({ "ev": "cap_stopped", "device": DEV, "session": SESSION,
                    "project": format!("cap-{SESSION}"), "total_bytes": 1, "ended": "stopped" }),
            );
            sent(&t.rx);
            let renamed = t.lib.0.join("Library/Renamed.sc");
            t.link.project_moved(&dir, &renamed);
            assert_eq!(names(&sent(&t.rx)), ["cancel"]);
            t.link.on_event(
                0,
                json!({ "ev": "pull_failed", "project": format!("cap-{SESSION}"),
                    "code": "canceled", "message": "canceled", "resumable": true }),
            );
            if let Some(c) = lock(&t.link.state).captures.first_mut() {
                c.retry_at = Some(Instant::now());
            }
            t.link.tick(0);
            let again = sent(&t.rx);
            let part = renamed.join(format!(".sync/cap-{SESSION}.part"));
            assert_eq!(again[0]["dest"], json!(part), "{again:?}");
        }

        fn copying(t: &T, dir: &Path) {
            recording(t, dir, 1_000);
            t.link.capture_event(CaptureEvent::Stop(9_000));
            t.link.on_event(
                0,
                json!({ "ev": "cap_stopped", "device": DEV, "session": SESSION,
                    "project": format!("cap-{SESSION}"), "total_bytes": 1, "ended": "stopped" }),
            );
            assert_eq!(sent(&t.rx).last().expect("pull")["cmd"], "pull");
        }

        fn phone_sleeps(t: &T) {
            t.link.on_event(
                0,
                json!({ "ev": "pull_failed", "project": format!("cap-{SESSION}"),
                    "code": "background", "message": "x", "resumable": true }),
            );
            assert!(t.link.state()["transfer"].is_object(), "it waits");
        }

        fn next_try(t: &T) -> Vec<Value> {
            if let Some(c) = lock(&t.link.state).captures.first_mut() {
                c.retry_at = Some(Instant::now());
            }
            t.link.tick(0);
            sent(&t.rx)
        }

        #[test]
        fn a_project_that_moves_while_its_copy_waits_for_the_phone_takes_it_along() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            copying(&t, &dir);
            phone_sleeps(&t);
            let renamed = t.lib.0.join("Library/Renamed.sc");
            t.link.project_moved(&dir, &renamed);
            assert!(t.link.state()["transfer"].is_null());
            assert_eq!(t.link.captures_waiting(&renamed)[0]["stage"], "stopped");
            let again = next_try(&t);
            let part = renamed.join(format!(".sync/cap-{SESSION}.part"));
            assert_eq!(again[0]["dest"], json!(part), "{again:?}");
        }

        #[test]
        fn a_canceled_copy_that_waited_for_the_phone_is_tried_again() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            copying(&t, &dir);
            phone_sleeps(&t);
            t.link.cancel().expect("cancel");
            assert!(t.link.state()["transfer"].is_null());
            assert_eq!(names(&next_try(&t)), ["pull"]);
        }

        #[test]
        fn a_copy_that_ends_in_the_old_folder_goes_on_in_the_new_one() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            let part = |dir: &Path| dir.join(format!(".sync/cap-{SESSION}.part"));
            copying(&t, &dir);
            let renamed = t.lib.0.join("Library/Renamed.sc");
            std::fs::rename(&dir, &renamed).expect("rename");
            t.link.project_moved(&dir, &renamed);
            std::fs::create_dir_all(part(&dir)).expect("made again by the helper");
            std::fs::write(part(&dir).join("capture.json"), "{}").expect("write");
            let done = json!({ "ev": "pull_done", "project": format!("cap-{SESSION}") });
            t.link.on_event(0, done);
            landed(&t);
            assert!(lock(&t.merged).is_empty(), "part of it is missing");
            assert!(!dir.exists(), "no folder without a project stays");
            sent(&t.rx);
            assert_eq!(next_try(&t)[0]["dest"], json!(part(&renamed)));
        }

        #[test]
        fn a_new_name_in_other_letters_keeps_what_was_copied() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            let part = dir.join(format!(".sync/cap-{SESSION}.part"));
            copying(&t, &dir);
            phone_sleeps(&t);
            std::fs::create_dir_all(&part).expect("part");
            std::fs::write(part.join("mic.m4a"), "sound").expect("write");
            let renamed = t.lib.0.join("Library/Rec.sc");
            std::fs::rename(&dir, &renamed).expect("rename");
            t.link.project_moved(&dir, &renamed);
            let kept = renamed.join(format!(".sync/cap-{SESSION}.part/mic.m4a"));
            assert!(kept.is_file());
        }

        #[test]
        fn a_recording_copied_before_a_restart_is_merged_without_its_phone() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            let part = dir.join(format!(".sync/cap-{SESSION}.part"));
            std::fs::create_dir_all(part.join("tracks")).expect("part");
            std::fs::write(part.join("tracks/mic.m4a"), b"sound").expect("track");
            let capture = json!({ "v": 1, "session": SESSION, "mac_device_id": "",
                "start_mac_ns": 0, "device": { "name": "", "model": "", "id": DEV },
                "tracks": [{ "kind": "mic", "file": "tracks/mic.m4a", "codec": "aac",
                    "first_sample_rec_ns": 0, "duration_ns": 5,
                    "health": { "frames": 1, "dropped": 0 } }],
                "ended": "stopped" });
            std::fs::write(part.join("capture.json"), capture.to_string()).expect("capture");
            let verified = |files: Value| {
                let state = json!({ "v": 1, "rev": "r", "verified": files });
                std::fs::write(part.join(".manifest.json"), state.to_string()).expect("state");
            };
            let pending = || {
                vec![PendingCapture {
                    spec: spec(false),
                    project_dir: dir.clone(),
                    stop_ns: Some(9_000),
                }]
            };

            verified(json!(["capture.json"]));
            t.link.capture_pending(pending());
            assert_eq!(
                names(&sent(&t.rx)),
                ["cap_list"],
                "the sound may be cut short"
            );
            lock(&t.link.state).captures.clear();

            verified(json!(["capture.json", "tracks/mic.m4a"]));
            lock(&t.link.state).helper = None;
            t.link.capture_pending(pending());
            landed(&t);
            let merged = lock(&t.merged).clone();
            assert_eq!(merged.len(), 1, "no helper needed");
            assert_eq!((&merged[0].0, &merged[0].1), (&dir, &part));
        }

        #[test]
        fn opening_the_sheet_keeps_a_video_being_copied_to_the_outbox() {
            let t = link();
            let staged = t.link.outbox_dir().join("a-video");
            std::fs::create_dir_all(&staged).expect("staged");
            {
                let mut st = lock(&t.link.state);
                st.helper = None;
                st.staging = 1;
            }
            assert!(t.link.open().is_err(), "no helper in this test");
            assert!(staged.is_dir());
            lock(&t.link.state).staging = 0;
            let _ = t.link.open();
            assert!(!staged.exists(), "left over from an earlier launch");
        }

        fn sent(rx: &Receiver<Cmd>) -> Vec<Value> {
            let mut out = Vec::new();
            while let Ok(c) = rx.try_recv() {
                if let Cmd::Send(v) = c {
                    out.push(v);
                }
            }
            out
        }

        fn names(v: &[Value]) -> Vec<String> {
            v.iter()
                .map(|c| c["cmd"].as_str().unwrap_or("").to_owned())
                .collect()
        }

        fn spec(camera: bool) -> CaptureSpec {
            CaptureSpec {
                device: DEV.into(),
                name: "Ada’s iPhone".into(),
                model: "iPhone18,1".into(),
                session: SESSION.into(),
                mic: !camera,
                camera: camera.then(|| "front".into()),
            }
        }

        fn state(t: &T, v: Value) {
            let mut v = v;
            v["ev"] = json!("cap_state");
            v["device"] = json!(DEV);
            t.link.on_event(0, v);
        }

        /// The phone 5 s ahead of the Mac, 1 ms each way.
        fn samples(at: i64, n: i64) -> Value {
            json!((0..n)
                .map(|i| {
                    let t1 = at + i * 20_000_000;
                    json!({ "t1": t1, "t2": t1 + 5_001_000_000_i64, "t3": t1 + 5_001_100_000_i64,
                        "t4": t1 + 2_100_000 })
                })
                .collect::<Vec<_>>())
        }

        /// Armed, answered and started at `start` in `dir`.
        fn recording(t: &T, dir: &Path, start: i64) {
            t.link.capture_arm(spec(false)).expect("arm");
            state(
                t,
                json!({ "connected": true, "ready": true, "state": "armed",
                "session": SESSION, "mic": true, "camera": null }),
            );
            t.link
                .capture_wait_armed(Duration::from_secs(1))
                .expect("armed");
            t.link.capture_started(dir, start);
        }

        #[test]
        fn arming_waits_for_the_phone_and_samples_become_a_cap_sync() {
            let t = link();
            t.link.capture_arm(spec(true)).expect("arm");
            let cmds = sent(&t.rx);
            assert_eq!(names(&cmds), ["cap_open", "cap_arm"]);
            assert_eq!(
                cmds[1],
                json!({ "cmd": "cap_arm", "device": DEV, "session": SESSION, "mic": false,
                    "camera": "front" })
            );
            assert!(
                t.link
                    .capture_wait_armed(Duration::from_millis(50))
                    .is_err(),
                "no answer yet"
            );
            state(
                &t,
                json!({ "connected": true, "ready": true, "state": "armed",
                "session": SESSION, "mic": true, "camera": "front" }),
            );
            assert_eq!(t.link.capture_wait_armed(Duration::from_millis(50)), Ok(()));

            t.link.on_event(
                0,
                json!({ "ev": "cap_samples", "device": DEV, "session": SESSION,
                    "samples": samples(1_000_000_000, 8) }),
            );
            let sync = sent(&t.rx);
            assert_eq!(names(&sync), ["cap_sync"], "{sync:?}");
            let offset = sync[0]["offset_ns"].as_i64().expect("offset");
            assert!((offset - 5_000_000_000).abs() < 1_000_000, "{offset}");
            assert_eq!(sync[0]["session"], SESSION);
            assert_eq!(sync[0]["device"], DEV);
            assert_eq!(sync[0]["skew_ppm"], 0.0, "one burst: no skew");
            assert!(sync[0]["rtt_ns"].as_i64().is_some_and(|r| r > 0));
        }

        #[test]
        fn a_refused_arm_refuses_the_start_with_its_reason() {
            let t = link();
            t.link.capture_arm(spec(true)).expect("arm");
            t.link.on_event(
                0,
                json!({ "ev": "cap_failed", "device": DEV, "op": "cap_arm", "session": SESSION,
                    "code": "no_space", "message": "not enough free space on the phone" }),
            );
            assert_eq!(
                t.link.capture_wait_armed(Duration::from_millis(50)),
                Err("Ada’s iPhone is out of space.".into())
            );
        }

        #[test]
        fn the_recorders_instants_reach_the_phone_and_its_sync_file() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            recording(&t, &dir, 1_000);
            t.link.capture_event(CaptureEvent::Pause(20_000));
            t.link.capture_event(CaptureEvent::Resume(25_000));
            let cmds = sent(&t.rx);
            assert_eq!(
                names(&cmds),
                [
                    "cap_open",
                    "cap_arm",
                    "cap_start",
                    "cap_pause",
                    "cap_resume"
                ]
            );
            assert_eq!(cmds[2]["start_mac_ns"], 1_000);
            assert_eq!(cmds[3]["at_mac_ns"], 20_000);
            assert_eq!(cmds[4]["at_mac_ns"], 25_000);
            t.link.on_event(
                0,
                json!({ "ev": "cap_samples", "device": DEV, "session": SESSION,
                    "samples": samples(30_000, 3) }),
            );
            let file = crate::link::sync_file(&dir, DEV).expect("sync file");
            let lines: Vec<Value> = std::fs::read_to_string(&file)
                .expect("sync file written")
                .lines()
                .map(|l| serde_json::from_str(l).expect("json line"))
                .collect();
            assert_eq!(
                lines
                    .iter()
                    .filter_map(|l| l["cmd"].as_str())
                    .collect::<Vec<_>>(),
                ["cap_arm", "cap_start", "cap_pause", "cap_resume"]
            );
            assert_eq!(crate::link::read_samples(&file).len(), 3);
        }

        #[test]
        fn a_phone_that_comes_back_hears_everything_again() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            recording(&t, &dir, 1_000);
            t.link.on_event(
                0,
                json!({ "ev": "cap_samples", "device": DEV, "session": SESSION,
                    "samples": samples(2_000, 8) }),
            );
            t.link.capture_event(CaptureEvent::Pause(20_000));
            sent(&t.rx);
            state(&t, json!({ "connected": false }));
            assert!(sent(&t.rx).is_empty(), "nothing while it is away");
            t.link.capture_event(CaptureEvent::Resume(25_000));
            state(
                &t,
                json!({ "connected": true, "ready": true, "state": "paused",
                "session": SESSION }),
            );
            let replay = sent(&t.rx);
            assert_eq!(
                names(&replay),
                [
                    "cap_resume",
                    "cap_arm",
                    "cap_sync",
                    "cap_start",
                    "cap_pause",
                    "cap_resume"
                ],
                "{replay:?}"
            );
            assert_eq!(replay[4]["at_mac_ns"], 20_000);
            state(
                &t,
                json!({ "connected": true, "ready": true, "state": "recording",
                "session": SESSION }),
            );
            assert!(sent(&t.rx).is_empty(), "only after it was away");
        }

        #[test]
        fn a_stopped_phone_is_copied_into_the_project_and_merged() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            recording(&t, &dir, 1_000);
            t.link.on_event(
                0,
                json!({ "ev": "cap_samples", "device": DEV, "session": SESSION,
                    "samples": samples(2_000, 8) }),
            );
            t.link.capture_event(CaptureEvent::Stop(90_000));
            let stop = sent(&t.rx);
            assert_eq!(stop.last().expect("stop")["cmd"], "cap_stop");
            assert_eq!(stop.last().expect("stop")["at_mac_ns"], 90_000);
            assert_eq!(t.link.captures_waiting(&dir).len(), 1);

            t.link.on_event(
                0,
                json!({ "ev": "cap_stopped", "device": DEV, "session": SESSION,
                    "project": format!("cap-{SESSION}"), "total_bytes": 1234, "ended": "stopped" }),
            );
            let pull = sent(&t.rx);
            let part = dir.join(format!(".sync/cap-{SESSION}.part"));
            assert_eq!(
                pull,
                vec![
                    json!({ "cmd": "pull", "device": DEV, "project": format!("cap-{SESSION}"),
                    "dest": part })
                ]
            );
            assert_eq!(t.link.state()["transfer"]["op"], "pull_capture");
            t.link.on_event(
                0,
                json!({ "ev": "pull_done", "project": format!("cap-{SESSION}"), "rev": "r",
                    "dest": part }),
            );
            landed(&t);
            let merged = lock(&t.merged).clone();
            assert_eq!(merged.len(), 1);
            assert_eq!((&merged[0].0, &merged[0].1), (&dir, &part));
            let fit = merged[0].2.expect("the fit from the samples");
            assert!((fit.offset_ns - 5_000_000_000).abs() < 1_000_000);
            assert!(t.link.captures_waiting(&dir).is_empty());
            assert!(t.link.state()["transfer"].is_null());
            assert!(
                t.link.state()["result"].is_null(),
                "not a copy of the sheet's"
            );
            let seen = lock(&t.seen).clone();
            let done = seen
                .iter()
                .find(|(ev, _)| ev == "capture-merged")
                .expect("capture-merged");
            assert_eq!(done.1["ok"], true);
            assert_eq!(done.1["name"], "Ada’s iPhone");
        }

        #[test]
        fn an_open_editor_waits_for_its_reload() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            recording(&t, &dir, 1_000);
            t.link.capture_event(CaptureEvent::Stop(9_000));
            t.link.on_event(
                0,
                json!({ "ev": "cap_stopped", "device": DEV, "session": SESSION,
                    "project": format!("cap-{SESSION}"), "total_bytes": 1, "ended": "stopped" }),
            );
            t.editing.store(true, std::sync::atomic::Ordering::SeqCst);
            t.link.on_event(
                0,
                json!({ "ev": "pull_done", "project": format!("cap-{SESSION}") }),
            );
            landed(&t);
            assert!(lock(&t.merged).is_empty());
            assert_eq!(t.link.captures_waiting(&dir)[0]["stage"], "pulled");
            assert!(
                lock(&t.seen)
                    .iter()
                    .any(|(ev, v)| ev == "capture-ready" && v["project_dir"] == json!(dir))
            );
            t.link.capture_merge_now(&dir);
            assert!(lock(&t.merged).is_empty(), "the editor still has it");
            t.editing.store(false, std::sync::atomic::Ordering::SeqCst);
            t.link.capture_merge_now(&dir);
            assert_eq!(lock(&t.merged).len(), 1);
            assert!(t.link.captures_waiting(&dir).is_empty());
        }

        #[test]
        fn a_copy_that_fails_while_the_phone_is_away_is_tried_again() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            recording(&t, &dir, 1_000);
            t.link.capture_event(CaptureEvent::Stop(9_000));
            t.link.on_event(
                0,
                json!({ "ev": "cap_stopped", "device": DEV, "session": SESSION,
                    "project": format!("cap-{SESSION}"), "total_bytes": 1, "ended": "stopped" }),
            );
            sent(&t.rx);
            t.link.on_event(
                0,
                json!({ "ev": "pull_failed", "project": format!("cap-{SESSION}"),
                    "code": "offline", "message": "x", "resumable": true }),
            );
            assert_eq!(t.link.captures_waiting(&dir)[0]["stage"], "stopped");
            assert!(t.link.state()["transfer"].is_null());
            if let Some(c) = lock(&t.link.state).captures.first_mut() {
                c.retry_at = Some(Instant::now());
            }
            t.link.tick(0);
            assert_eq!(names(&sent(&t.rx)), ["pull"]);
        }

        #[test]
        fn a_reconnect_after_the_phone_ended_its_take_still_collects_it() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            recording(&t, &dir, 1_000);
            state(
                &t,
                json!({ "connected": true, "ready": true, "state": "finished",
                "session": SESSION, "ended": "interrupted" }),
            );
            state(&t, json!({ "connected": false }));
            state(&t, json!({ "connected": true, "state": "idle" }));
            sent(&t.rx);
            for op in ["cap_arm", "cap_start"] {
                t.link.on_event(
                    0,
                    json!({ "ev": "cap_failed", "device": DEV, "op": op, "session": SESSION,
                        "code": "not_ready", "message": "open the camera" }),
                );
            }
            t.link.capture_event(CaptureEvent::Stop(9_000));
            assert_eq!(names(&sent(&t.rx)), ["cap_stop"]);
        }

        #[test]
        fn a_device_that_could_not_list_its_captures_is_asked_again() {
            let t = link();
            let pending = PendingCapture {
                spec: spec(false),
                project_dir: t.lib.0.join("Library/rec.sc"),
                stop_ns: Some(9_000),
            };
            t.link.capture_pending(vec![pending]);
            assert_eq!(names(&sent(&t.rx)), ["cap_list"]);
            let answer = |error: Value| {
                t.link.on_event(
                    0,
                    json!({ "ev": "cap_list", "device": DEV, "captures": [], "error": error }),
                );
            };
            answer(json!({ "code": "offline", "message": "no answer" }));
            t.link.tick(0);
            assert!(sent(&t.rx).is_empty(), "not at once");
            lock(&t.link.state).ask_again = Some(Instant::now());
            t.link.tick(0);
            assert_eq!(names(&sent(&t.rx)), ["cap_list"]);
            answer(Value::Null);
            let left = t.link.captures()["captures"].clone();
            assert_eq!(left[0]["stage"], "failed", "it has none: {left}");
        }

        #[test]
        fn a_capture_found_at_launch_is_listed_copied_or_stopped() {
            let t = link();
            let dir = t.lib.0.join("Library/rec.sc");
            let mut other = spec(false);
            other.session = "0000000000000001".into();
            t.link.capture_pending(vec![
                PendingCapture {
                    spec: spec(false),
                    project_dir: dir.clone(),
                    stop_ns: Some(9_000),
                },
                PendingCapture {
                    spec: other,
                    project_dir: dir.clone(),
                    stop_ns: Some(9_000),
                },
            ]);
            assert_eq!(
                sent(&t.rx),
                vec![json!({ "cmd": "cap_list", "device": DEV })],
                "asked once for the device"
            );
            t.link.on_event(
                0,
                json!({ "ev": "cap_list", "device": DEV, "captures": [
                    { "session": SESSION, "project": format!("cap-{SESSION}"), "state": "finished",
                      "bytes": 10, "merged": false },
                    { "session": "0000000000000001", "project": "cap-0000000000000001",
                      "state": "recording", "bytes": 0, "merged": false },
                ] }),
            );
            let cmds = sent(&t.rx);
            assert_eq!(names(&cmds), ["cap_open", "cap_stop", "pull"], "{cmds:?}");
            assert_eq!(cmds[1]["at_mac_ns"], 9_000);
            assert_eq!(cmds[1]["session"], "0000000000000001");
            assert_eq!(cmds[2]["project"], format!("cap-{SESSION}"));
        }

        /// ADR-088: the Preview window asks the helper for a phone's pictures only while it
        /// shows that phone's camera, once per change.
        #[test]
        fn the_preview_asks_for_pictures_only_while_shown() {
            let t = link();
            t.link.capture_preview(DEV, true);
            t.link.capture_preview(DEV, true);
            let cmds = sent(&t.rx);
            assert_eq!(
                cmds,
                vec![json!({ "cmd": "cap_preview", "device": DEV, "on": true })]
            );
            t.link.capture_preview(DEV, false);
            t.link.capture_preview(DEV, false);
            let cmds = sent(&t.rx);
            assert_eq!(
                cmds,
                vec![json!({ "cmd": "cap_preview", "device": DEV, "on": false })]
            );

            t.link.capture_preview(DEV, true);
            let _ = sent(&t.rx);
            let mut st = lock(&t.link.state);
            Link::stop_helper(&mut st);
            assert!(st.preview_want.contains(DEV), "kept for the next helper");
        }

        /// ADR-088: pictures from the helper are kept in memory and shown while they keep coming;
        /// `cap_preview_none` and a lost phone bring the placeholder back.
        #[test]
        fn pictures_reach_the_preview_and_a_lost_phone_shows_the_placeholder() {
            let t = link();
            let none = t.link.phone_view(DEV);
            assert_eq!(none.name, "Ada’s iPhone");
            assert!(none.picture.is_none() && !none.live && !none.lost);

            let jpeg = include_bytes!("fixtures/phone_preview.jpg");
            let b64 = b64(jpeg);
            t.link.on_event(
                0,
                json!({ "ev": "cap_preview", "device": DEV, "seq": 7, "jpeg": b64,
                    "width": 64, "height": 32, "mirrored": true }),
            );
            let v = t.link.phone_view(DEV);
            let p = v.picture.clone().expect("a picture");
            assert_eq!((p.seq, p.mirrored), (7, true));
            assert_eq!(p.jpeg.as_slice(), jpeg.as_slice());
            assert!(v.live && !v.lost);
            assert!(
                lock(&t.seen).iter().all(|(ev, _)| ev != "cap_preview"),
                "pictures are not sent to the pages"
            );

            t.link.on_event(
                0,
                json!({ "ev": "cap_preview_none", "device": DEV, "reason": "not_ready" }),
            );
            let v = t.link.phone_view(DEV);
            assert!(!v.live && !v.lost);
            assert_eq!(
                v.picture.map(|p| p.seq),
                Some(7),
                "the last picture is kept"
            );

            t.link.on_event(
                0,
                json!({ "ev": "cap_preview", "device": DEV, "seq": 8, "jpeg": b64,
                    "width": 64, "height": 32 }),
            );
            assert!(t.link.phone_view(DEV).live);
            state(&t, json!({ "connected": false }));
            let v = t.link.phone_view(DEV);
            assert!(!v.live && v.lost, "the phone is away");

            t.link.on_event(
                0,
                json!({ "ev": "cap_preview", "device": DEV, "seq": 9, "jpeg": "not base64!" }),
            );
            assert_eq!(t.link.phone_view(DEV).picture.map(|p| p.seq), Some(8));
        }

        fn b64(bytes: &[u8]) -> String {
            const A: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for c in bytes.chunks(3) {
                let n = (u32::from(c[0]) << 16)
                    | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
                    | u32::from(*c.get(2).unwrap_or(&0));
                for i in 0..4 {
                    if i <= c.len() {
                        out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                    } else {
                        out.push('=');
                    }
                }
            }
            out
        }
    }

    /// ADR-085: the helper's `remote` lines come back as `remote_done`, after the new state.
    #[cfg(test)]
    mod remote_lines {
        use super::*;

        struct Lib(PathBuf);
        impl Drop for Lib {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        type Asked = Arc<Mutex<Vec<Value>>>;

        fn link() -> (Arc<Link>, Receiver<Cmd>, Asked, Lib) {
            let lib =
                Lib(std::env::temp_dir().join(format!("sc-remote-{}", sc_core::ids::new_id())));
            let asked = Arc::new(Mutex::new(Vec::new()));
            let log = asked.clone();
            let pushes = Arc::new(std::sync::atomic::AtomicI64::new(0));
            let link = Link::new(LinkConfig {
                library: lib.0.join("Library"),
                state_dir: lib.0.join("state"),
                cache_dir: lib.0.join("cache"),
                helper: Box::new(|| Err("no helper in this test".into())),
                emit: Box::new(|_, _| {}),
                free_bytes: Box::new(|_| None),
                prefs: lib.0.join("prefs.json"),
                remote: Box::new(move |v| {
                    lock(&log).push(v.clone());
                    if v["action"] == "pause" {
                        json!({ "ok": true, "pending": false })
                    } else {
                        json!({ "ok": false, "code": "changed", "message": "the recorder is idle now" })
                    }
                }),
                remote_state: Box::new(move || {
                    let n = pushes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    json!({ "phase": if n == 0 { "recording" } else { "paused" } })
                }),
                merge: Box::new(|_, _, _| Err("no merge in this test".into())),
                editing: Box::new(|_| false),
                in_use: Box::new(|_| false),
                trash: Box::new(|_| Err("no Trash in this test".into())),
                alone: Box::new(|f| f()),
            });
            let (tx, rx) = mpsc::channel();
            lock(&link.state).helper = Some(tx);
            (link, rx, asked, lib)
        }

        fn next(rx: &Receiver<Cmd>) -> Value {
            loop {
                match rx.recv_timeout(Duration::from_secs(5)) {
                    Ok(Cmd::Send(v)) => return v,
                    Ok(Cmd::Close) => continue,
                    Err(e) => panic!("no command: {e}"),
                }
            }
        }

        #[test]
        fn a_remote_line_is_answered_with_remote_done_after_the_new_state() {
            let (link, rx, asked, _lib) = link();
            link.remote_poke();
            assert_eq!(
                next(&rx),
                json!({ "cmd": "remote_state", "seq": 1, "state": { "phase": "recording" } })
            );
            link.on_event(
                0,
                json!({ "ev": "remote", "id": "r1", "action": "pause", "expect": "recording",
                    "device": "0123abcd", "device_name": "Ada’s iPhone" }),
            );
            assert_eq!(
                next(&rx),
                json!({ "cmd": "remote_state", "seq": 2, "state": { "phase": "paused" } }),
                "the state the action made goes first"
            );
            assert_eq!(
                next(&rx),
                json!({ "cmd": "remote_done", "id": "r1", "ok": true, "pending": false })
            );
            link.on_event(0, json!({ "ev": "remote", "id": "r2", "action": "record" }));
            assert_eq!(
                next(&rx),
                json!({ "cmd": "remote_done", "id": "r2", "ok": false, "code": "changed",
                    "message": "the recorder is idle now" }),
                "an unchanged state is not sent again"
            );
            let asked = lock(&asked).clone();
            assert_eq!(asked.len(), 2);
            assert_eq!(asked[0]["device"], "0123abcd");
            assert_eq!(asked[0]["expect"], "recording");
        }

        #[test]
        fn remote_control_off_is_forbidden_remembered_and_hides_the_chip() {
            let (link, rx, asked, lib) = link();
            crate::link::save_keep(&lib.0.join("prefs.json"), false).expect("keep");
            link.on_event(0, json!({ "ev": "remote_peer", "connected": true }));
            assert_eq!(link.state()["sharing"]["remote_connected"], true);
            assert_eq!(link.status()["remote_connected"], true);
            link.remote_enable(false).expect("off");
            assert_eq!(next(&rx), json!({ "cmd": "remote_enable", "on": false }));
            assert_eq!(link.state()["sharing"]["remote"], false);
            assert_eq!(link.state()["sharing"]["remote_connected"], false);
            link.on_event(0, json!({ "ev": "remote", "id": "r9", "action": "pause" }));
            assert_eq!(
                next(&rx),
                json!({ "cmd": "remote_done", "id": "r9", "ok": false, "code": "forbidden",
                    "message": "remote control is off on this Mac" })
            );
            assert!(lock(&asked).is_empty(), "the recorder is not asked");
            let prefs = lib.0.join("prefs.json");
            assert!(!crate::link::load_remote(&prefs), "remembered");
            assert!(!crate::link::load_keep(&prefs), "the other choice is kept");
            assert!(
                crate::link::load_remote(&lib.0.join("missing.json")),
                "on by default"
            );
        }
    }

    /// ADR-091: what other devices copy with this Mac shows in Your Devices with its bytes.
    #[cfg(test)]
    mod served {
        use super::*;

        struct Lib(PathBuf);
        impl Drop for Lib {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        type Seen = Arc<Mutex<Vec<(String, Value)>>>;

        fn link() -> (Arc<Link>, Seen, Lib) {
            let lib =
                Lib(std::env::temp_dir().join(format!("sc-served-{}", sc_core::ids::new_id())));
            let seen: Seen = Arc::default();
            let into = seen.clone();
            let link = Link::new(LinkConfig {
                library: lib.0.join("Library"),
                state_dir: lib.0.join("state"),
                cache_dir: lib.0.join("cache"),
                helper: Box::new(|| Err("no helper in this test".into())),
                emit: Box::new(move |ev, v| lock(&into).push((ev.to_owned(), v))),
                free_bytes: Box::new(|_| None),
                prefs: lib.0.join("prefs.json"),
                remote: Box::new(|_| json!({ "ok": true, "pending": false })),
                remote_state: Box::new(|| json!({ "phase": "idle" })),
                merge: Box::new(|_, _, _| Err("no merge in this test".into())),
                editing: Box::new(|_| false),
                in_use: Box::new(|_| false),
                trash: Box::new(|_| Err("no Trash in this test".into())),
                alone: Box::new(|f| f()),
            });
            let (tx, _rx) = mpsc::channel();
            let mut st = lock(&link.state);
            st.helper = Some(tx);
            st.share = true;
            drop(st);
            link.on_event(0, json!({ "ev": "serving", "on": true, "port": 4000 }));
            (link, seen, lib)
        }

        /// Opening the sheet must not restart a server other devices are copying with.
        #[test]
        fn opening_the_sheet_leaves_a_running_server_alone() {
            let (link, _, _lib) = link();
            let (tx, rx) = mpsc::channel();
            lock(&link.state).helper = Some(tx);
            let starts = || {
                rx.try_iter()
                    .filter(|c| matches!(c, Cmd::Send(v) if v["cmd"] == "serve_start"))
                    .count()
            };
            link.open().expect("open");
            assert_eq!(starts(), 0);
            link.on_event(0, json!({ "ev": "serving", "on": false }));
            link.open().expect("open again");
            assert_eq!(starts(), 1);
        }

        #[test]
        fn a_helper_that_dies_is_started_again_a_few_times() {
            let lib =
                Lib(std::env::temp_dir().join(format!("sc-restart-{}", sc_core::ids::new_id())));
            let runs = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let counted = runs.clone();
            let link = Link::new(LinkConfig {
                library: lib.0.join("Library"),
                state_dir: lib.0.join("state"),
                cache_dir: lib.0.join("cache"),
                helper: Box::new(move || {
                    counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(Command::new("/usr/bin/true"))
                }),
                emit: Box::new(|_, _| {}),
                free_bytes: Box::new(|_| None),
                prefs: lib.0.join("prefs.json"),
                remote: Box::new(|_| json!({ "ok": true, "pending": false })),
                remote_state: Box::new(|| json!({ "phase": "idle" })),
                merge: Box::new(|_, _, _| Err("no merge in this test".into())),
                editing: Box::new(|_| false),
                in_use: Box::new(|_| false),
                trash: Box::new(|_| Err("no Trash in this test".into())),
                alone: Box::new(|f| f()),
            });
            link.autostart().expect("autostart");
            let until = Instant::now() + Duration::from_secs(10);
            while runs.load(std::sync::atomic::Ordering::SeqCst) < 2 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 2);
            let mut st = lock(&link.state);
            st.exits = RESTARTS;
            st.last_exit = Some(Instant::now());
            let epoch = st.epoch;
            link.restart_later(&mut st);
            assert_eq!((st.exits, st.epoch), (RESTARTS + 1, epoch), "gave up");
        }

        fn named(seen: &Seen, ev: &str) -> Vec<Value> {
            lock(seen)
                .iter()
                .filter(|(e, _)| e == ev)
                .map(|(_, v)| v.clone())
                .collect()
        }

        #[test]
        fn a_push_from_another_device_shows_its_bytes_and_pace_until_it_ends() {
            let (link, seen, _lib) = link();
            let progress = |done: u64, bps: u64| {
                json!({ "ev": "serve_progress", "id": "push:0123", "dir": "receiving",
                    "kind": "project", "name": "2026-12-01 09.30.00 Walk.sc",
                    "device": "0123abcd", "device_name": "Ada’s iPhone",
                    "done_bytes": done, "total_bytes": 1000, "bps": bps })
            };
            link.on_event(0, progress(0, 0));
            let t = &link.state()["sharing"]["transfers"];
            assert_eq!(t.as_array().map(Vec::len), Some(1));
            assert_eq!(t[0]["title"], "Walk");
            assert_eq!(t[0]["from"], "Ada’s iPhone");
            assert_eq!(t[0]["dir"], "receiving");
            let changes = named(&seen, "link-changed").len();

            link.on_event(0, progress(400, 2000));
            let p = named(&seen, "link-serve-progress");
            assert_eq!(p.len(), 2);
            assert_eq!(p[1]["done_bytes"], 400);
            assert_eq!(p[1]["total_bytes"], 1000);
            assert_eq!(p[1]["bps"], 2000);
            assert_eq!(p[1]["title"], "Walk");
            assert_eq!(
                named(&seen, "link-changed").len(),
                changes,
                "bytes go out on their own event"
            );
            assert_eq!(link.state()["sharing"]["transfers"][0]["done_bytes"], 400);

            link.on_event(
                0,
                json!({ "ev": "serve_ended", "id": "push:0123", "completed": true }),
            );
            assert_eq!(link.state()["sharing"]["transfers"], json!([]));
            assert_eq!(named(&seen, "link-changed").len(), changes + 1);
        }

        #[test]
        fn a_copy_from_this_mac_is_named_by_its_library_title_and_stopping_clears_it() {
            let (link, _seen, lib) = link();
            let dir = lib.0.join("Library/2026-12-03 10.00.00 Mac take.sc");
            let p = sc_core::project::ProjectV1::new_recording(
                "mac1".into(),
                "Mac take".into(),
                "2026-12-03T10:00:00Z".into(),
                "0.1.0".into(),
                sc_core::time::ClockKind::MachHost,
            );
            std::fs::create_dir_all(&dir).expect("dir");
            p.save(&dir).expect("project");
            link.on_event(
                0,
                json!({ "ev": "serve_progress", "id": "project:mac1", "dir": "sending",
                    "kind": "project", "name": "mac1", "done_bytes": 5, "total_bytes": 10,
                    "bps": 0 }),
            );
            link.on_event(
                0,
                json!({ "ev": "serve_progress", "id": "export:Demo.mp4", "dir": "sending",
                    "kind": "export", "name": "Demo.mp4", "done_bytes": 0, "total_bytes": 10,
                    "bps": 0 }),
            );
            let t = link.state()["sharing"]["transfers"].clone();
            let titles: Vec<&str> = t
                .as_array()
                .expect("list")
                .iter()
                .filter_map(|x| x["title"].as_str())
                .collect();
            assert_eq!(titles, ["Demo.mp4", "Mac take"]);
            link.on_event(0, json!({ "ev": "serving", "on": false }));
            assert_eq!(link.state()["sharing"]["transfers"], json!([]));
        }
    }

    /// ADR-082: a paused copy is tried again while its device is listed online.
    #[cfg(test)]
    mod paused {
        use super::*;

        struct Lib(PathBuf);
        impl Drop for Lib {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        const DEV: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90";

        fn link() -> (Arc<Link>, Receiver<Cmd>, Lib) {
            let lib =
                Lib(std::env::temp_dir().join(format!("sc-paused-{}", sc_core::ids::new_id())));
            let link = Link::new(LinkConfig {
                library: lib.0.join("Library"),
                state_dir: lib.0.join("state"),
                cache_dir: lib.0.join("cache"),
                helper: Box::new(|| Err("no helper in this test".into())),
                emit: Box::new(|_, _| {}),
                free_bytes: Box::new(|_| None),
                prefs: lib.0.join("prefs.json"),
                remote: Box::new(|_| json!({ "ok": true, "pending": false })),
                remote_state: Box::new(|| json!({ "phase": "idle" })),
                merge: Box::new(|_, _, _| Err("no merge in this test".into())),
                editing: Box::new(|_| false),
                in_use: Box::new(|_| false),
                trash: Box::new(|_| Err("no Trash in this test".into())),
                alone: Box::new(|f| f()),
            });
            let (tx, rx) = mpsc::channel();
            lock(&link.state).helper = Some(tx);
            (link, rx, lib)
        }

        fn sent(rx: &Receiver<Cmd>) -> Vec<Value> {
            let mut out = Vec::new();
            while let Ok(c) = rx.try_recv() {
                if let Cmd::Send(v) = c {
                    out.push(v);
                }
            }
            out
        }

        fn online(link: &Link, on: bool) {
            link.on_event(
                0,
                json!({ "ev": "devices", "devices": [{ "id": DEV, "online": on }] }),
            );
        }

        fn failed(link: &Link, code: &str) {
            link.on_event(
                0,
                json!({ "ev": "pull_failed", "project": "p1", "code": code,
                "message": "x", "resumable": true }),
            );
        }

        /// Moves the pause back in time, as if `tried` and `since` were that long ago.
        fn age(link: &Link, tried: Duration, since: Duration) {
            let mut st = lock(&link.state);
            let p = st
                .transfer
                .as_mut()
                .and_then(|t| t.paused.as_mut())
                .expect("paused");
            p.tried = Instant::now() - tried;
            p.since = Instant::now() - since;
        }

        fn paused(link: &Link) -> bool {
            link.state()["transfer"]["paused"] == true
        }

        #[test]
        fn a_paused_copy_is_tried_again_while_its_device_stays_online() {
            let (link, rx, _lib) = link();
            online(&link, true);
            link.pull_as(DEV, "p1", Some("Take")).expect("pull");
            assert_eq!(sent(&rx).len(), 1);

            failed(&link, "background");
            assert!(paused(&link));
            link.tick(0);
            assert!(sent(&rx).is_empty(), "not before three seconds");

            age(&link, RETRY_AFTER, Duration::from_secs(60));
            link.tick(0);
            let again = sent(&rx);
            assert_eq!(
                again.len(),
                1,
                "tried again without the device leaving the network"
            );
            assert_eq!(again[0]["cmd"], "pull");
            assert_eq!(again[0]["project"], "p1");
            assert!(!paused(&link));

            failed(&link, "offline");
            assert!(
                paused(&link),
                "an offline failure of the retry stays paused"
            );
            let since = lock(&link.state)
                .transfer
                .as_ref()
                .and_then(|t| t.paused.as_ref())
                .map(|p| p.since);
            assert!(
                since.is_some_and(|s| s.elapsed() >= Duration::from_secs(60)),
                "still counted from the first pause"
            );

            age(&link, RETRY_AFTER, Duration::from_secs(60));
            online(&link, false);
            link.tick(0);
            assert!(sent(&rx).is_empty(), "never while the device is offline");
            online(&link, true);
            assert_eq!(sent(&rx).len(), 1, "back on the network: at once");

            failed(&link, "background");
            assert!(paused(&link));
            age(&link, RETRY_AFTER, RESUME_FOR);
            link.tick(0);
            let st = link.state();
            assert!(
                st["transfer"].is_null(),
                "ten minutes after it first paused it ends"
            );
            assert_eq!(st["result"]["code"], "background");
        }

        #[test]
        fn progress_after_a_retry_starts_a_new_pause_later() {
            let (link, rx, _lib) = link();
            online(&link, true);
            link.pull_as(DEV, "p1", None).expect("pull");
            failed(&link, "background");
            age(&link, RETRY_AFTER, Duration::from_secs(120));
            link.tick(0);
            assert_eq!(sent(&rx).len(), 2);
            link.on_event(
                0,
                json!({ "ev": "progress", "project": "p1", "done_bytes": 10, "total_bytes": 100 }),
            );
            failed(&link, "offline");
            let st = link.state();
            assert!(
                st["transfer"].is_null(),
                "a copy that moved again and then went offline fails"
            );
            assert_eq!(st["result"]["code"], "offline");
        }
    }
}

impl crate::core::Core {
    pub fn link_action(
        self: &std::sync::Arc<Self>,
        action: &str,
        args: &Value,
    ) -> crate::core::Reply {
        #[cfg(not(target_os = "macos"))]
        return stub_reply(action, args);
        #[cfg(target_os = "macos")]
        self.link_request(parse(action, args)?)
    }

    /// At launch: serves unless the person turned "Keep sharing while simple-capture is open"
    /// off (on by default, ADR-081); then nothing touches the network.
    #[cfg(target_os = "macos")]
    pub fn link_autostart(self: &std::sync::Arc<Self>) {
        self.capture_scan();
        if !load_keep(&prefs_file(&self.data_dir)) {
            return;
        }
        match self.link().autostart() {
            Ok(_) => self.link().remote_poke(),
            Err(e) => tracing::warn!("keep sharing: {e}"),
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn link(self: &std::sync::Arc<Self>) -> &std::sync::Arc<Link> {
        self.link.get_or_init(|| {
            let emit_to = std::sync::Arc::downgrade(self);
            let disk = std::sync::Arc::downgrade(self);
            Link::new(LinkConfig {
                library: self.projects_dir(),
                state_dir: state_dir(&self.data_dir),
                cache_dir: cache_dir(&self.data_dir),
                helper: Box::new(|| {
                    sc_helpers::locate(sc_helpers::HelperKind::Companion)
                        .map(std::process::Command::new)
                        .map_err(|e| {
                            tracing::warn!("sc-companion: {e}");
                            "The iPhone and iPad link helper is missing.".to_string()
                        })
                }),
                emit: Box::new(move |ev, payload| {
                    if let Some(core) = emit_to.upgrade() {
                        core.emit(ev, payload);
                    }
                }),
                free_bytes: Box::new(move |p| {
                    disk.upgrade()
                        .and_then(|core| core.platform.free_disk_bytes(p).ok())
                }),
                prefs: prefs_file(&self.data_dir),
                remote: {
                    let core = std::sync::Arc::downgrade(self);
                    Box::new(move |v| match core.upgrade() {
                        Some(c) => crate::remote::answer(&c, v, crate::remote::ANSWER_WITHIN),
                        None => json!({ "ok": false, "code": "internal",
                            "message": "simple-capture is quitting" }),
                    })
                },
                remote_state: {
                    let core = std::sync::Arc::downgrade(self);
                    Box::new(move || core.upgrade().map_or(Value::Null, |c| c.remote_snapshot()))
                },
                merge: {
                    let core = std::sync::Arc::downgrade(self);
                    Box::new(move |dir, part, fit| match core.upgrade() {
                        Some(c) => c.capture_merge(dir, part, fit),
                        None => Err("simple-capture is quitting".into()),
                    })
                },
                editing: {
                    let core = std::sync::Arc::downgrade(self);
                    Box::new(move |dir| core.upgrade().is_some_and(|c| c.editing(dir)))
                },
                in_use: {
                    let core = std::sync::Arc::downgrade(self);
                    Box::new(move |dir| {
                        core.upgrade()
                            .is_some_and(|c| c.editing(dir) || c.exporting(dir))
                    })
                },
                trash: {
                    let core = std::sync::Arc::downgrade(self);
                    Box::new(move |dir| {
                        let core = core.upgrade().ok_or("simple-capture is quitting")?;
                        core.platform
                            .desktop()
                            .trash(dir)
                            .map_err(|e| e.to_string())
                    })
                },
                alone: {
                    let core = std::sync::Arc::downgrade(self);
                    Box::new(move |f| {
                        let core = core.upgrade();
                        let _alone = core.as_ref().map(|c| crate::core::lock(&c.opening));
                        f();
                    })
                },
            })
        })
    }

    #[cfg(target_os = "macos")]
    fn link_request(self: &std::sync::Arc<Self>, req: Request) -> crate::core::Reply {
        let link = self.link();
        if matches!(
            req,
            Request::Open | Request::Serve { on: true } | Request::Keep { on: true }
        ) {
            link.remote_poke();
        }
        match req {
            Request::Open => link.open(),
            Request::Status => Ok(link.status()),
            Request::Close => link.close(),
            Request::PairBegin => link.pair_begin(),
            Request::PairCancel => link.pair_cancel(),
            Request::PairEnter { code } => link.pair_enter(&code),
            Request::Serve { on } => link.serve(on),
            Request::Keep { on } => link.keep(on),
            Request::Remote { on } => link.remote_enable(on),
            Request::Captures => {
                for (device, _, _) in crate::capture::phones(&self.current_settings()) {
                    link.capture_open(&device)?;
                }
                self.phone_preview_follow();
                Ok(link.captures())
            }
            Request::CaptureReload { project_dir } => self.editor_reopen(&project_dir, || {
                link.capture_merge_now(&project_dir);
            }),
            Request::ShareCode { at } => {
                let (text, name) = link
                    .pair_file()
                    .ok_or("Show a code first; it has expired.")?;
                let file =
                    crate::document::write_pair_file(&cache_dir(&self.data_dir), &name, &text)?;
                self.share_path(&file, &at)
            }
            Request::Cancel => link.cancel(),
            Request::Projects { device } => link.projects(&device),
            Request::Exports { device } => link.exports(&device),
            Request::Forget { device } => link.forget(&device),
            Request::Pull { device, project } => link.pull(&device, &project),
            Request::PullExport { device, export } => link.pull_export(&device, &export),
            Request::PushProject { device, name } => {
                let dir = self.library_dir(&json!({ "name": name }))?;
                link.push_project(&device, &dir)
            }
            Request::PushVideo { device, path } => {
                let path = match path {
                    Some(p) => p,
                    None => {
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.platform.desktop().choose_file(
                            "Videos",
                            &["mp4", "mov", "m4v", "gif"],
                            Box::new(move |p| {
                                let _ = tx.send(p);
                            }),
                        );
                        match rx
                            .recv()
                            .map_err(|_| "the file chooser went away".to_string())?
                        {
                            Some(p) => p,
                            None => return Ok(Value::Null),
                        }
                    }
                };
                link.push_video(&device, &path)?;
                Ok(json!({ "path": path }))
            }
            Request::SaveExport { path, folder } => {
                let folder = match folder {
                    Some(f) => {
                        let _ = crate::sandbox::reach_export_folder(&self.data_dir, &f);
                        f
                    }
                    None => match self.export_action("choose_folder", &json!({}))? {
                        Value::String(f) => PathBuf::from(f),
                        _ => return Ok(Value::Null),
                    },
                };
                link.save_export(&path, &folder)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn served_items_read_as_people_name_them() {
        let none = std::env::temp_dir().join(format!("sc-none-{}", sc_core::ids::new_id()));
        assert_eq!(
            served_title(&none, "receiving", "project", "2026-12-01 09.30.00 Walk.sc"),
            "Walk"
        );
        assert_eq!(
            served_title(&none, "receiving", "project", "Take 2.sc"),
            "Take 2"
        );
        assert_eq!(
            served_title(&none, "receiving", "export", "Clip.mov"),
            "Clip.mov"
        );
        assert_eq!(
            served_title(&none, "sending", "project", "unknown-id"),
            "unknown-id",
            "a project this Mac cannot find keeps its id"
        );
    }

    fn p(action: &str, args: Value) -> Result<Request, String> {
        parse(action, &args)
    }

    const DEV: &str = "f1c7a5e00000400080000000000000a1";

    #[test]
    fn every_action_parses_its_arguments() {
        assert_eq!(p("link_open", json!({})), Ok(Request::Open));
        assert_eq!(p("link_status", json!({})), Ok(Request::Status));
        assert_eq!(p("link_captures", json!({})), Ok(Request::Captures));
        let project_dir = std::env::temp_dir().join("a.sc");
        assert_eq!(
            p("link_capture_reload", json!({ "project_dir": project_dir })),
            Ok(Request::CaptureReload { project_dir })
        );
        assert_eq!(
            p("link_projects", json!({ "device": DEV })),
            Ok(Request::Projects { device: DEV.into() })
        );
        assert_eq!(
            p(
                "link_pull",
                json!({ "device": DEV, "project": "0f6a2c1e-5b7d" })
            ),
            Ok(Request::Pull {
                device: DEV.into(),
                project: "0f6a2c1e-5b7d".into()
            })
        );
        assert_eq!(
            p(
                "link_pull_export",
                json!({ "device": DEV, "export": "Demo 2.mp4" })
            ),
            Ok(Request::PullExport {
                device: DEV.into(),
                export: "Demo 2.mp4".into()
            })
        );
        assert_eq!(
            p(
                "link_push",
                json!({ "device": DEV, "kind": "project", "name": "a.sc" })
            ),
            Ok(Request::PushProject {
                device: DEV.into(),
                name: "a.sc".into()
            })
        );
        assert_eq!(
            p("link_push", json!({ "device": DEV, "kind": "export" })),
            Ok(Request::PushVideo {
                device: DEV.into(),
                path: None
            })
        );
        let abs = std::env::temp_dir().join("clip.mov");
        assert_eq!(
            p(
                "link_push",
                json!({ "device": DEV, "kind": "export", "path": abs })
            ),
            Ok(Request::PushVideo {
                device: DEV.into(),
                path: Some(abs.clone())
            })
        );
        assert_eq!(
            p("link_save_export", json!({ "path": abs })),
            Ok(Request::SaveExport {
                path: abs,
                folder: None
            })
        );
        assert_eq!(
            p("link_forget", json!({ "device": DEV })),
            Ok(Request::Forget { device: DEV.into() })
        );
        assert_eq!(
            p("link_serve", json!({ "on": true })),
            Ok(Request::Serve { on: true })
        );
        assert_eq!(
            p("link_pair_enter", json!({ "code": "7kq4m x2d9p" })),
            Ok(Request::PairEnter {
                code: "7kq4m x2d9p".into()
            })
        );
        for a in ACTIONS {
            let full = json!({ "device": DEV, "project": "p", "export": "e.mp4", "kind": "export",
                "path": std::env::temp_dir().join("x.mp4"), "on": true, "code": "7KQ4M-X2D9P",
                "window": "library", "x": 1, "y": 2,
                "project_dir": std::env::temp_dir().join("x.sc") });
            assert!(parse(a, &full).is_ok(), "{a}");
        }
    }

    #[test]
    fn bad_arguments_are_refused() {
        let refused = |a: &str, args: Value| p(a, args).expect_err(a);
        assert!(refused("link_projects", json!({})).contains("missing argument"));
        assert!(refused("link_projects", json!({ "device": "../x" })).contains("not a device id"));
        assert!(refused("link_projects", json!({ "device": "" })).contains("not a device id"));
        assert!(
            refused("link_pull", json!({ "device": DEV, "project": "a/b" })).contains("project id")
        );
        assert!(
            refused("link_pull", json!({ "device": DEV, "project": "" })).contains("project id")
        );
        for e in ["", ".hidden.mp4", "a/b.mp4", "a\\b.mp4", "..", "x\0.mp4"] {
            assert!(
                refused("link_pull_export", json!({ "device": DEV, "export": e }))
                    .contains("export name"),
                "{e:?}"
            );
        }
        assert!(refused("link_push", json!({ "device": DEV, "kind": "folder" })).contains("kind"));
        assert!(
            refused("link_push", json!({ "device": DEV, "kind": "project" })).contains("\"name\"")
        );
        assert!(
            refused(
                "link_push",
                json!({ "device": DEV, "kind": "export", "path": "rel/clip.mov" })
            )
            .contains("absolute")
        );
        assert!(refused("link_save_export", json!({})).contains("\"path\""));
        assert!(refused("link_save_export", json!({ "path": "x.mp4" })).contains("absolute"));
        assert!(refused("link_serve", json!({})).contains("\"on\""));
        assert!(refused("link_serve", json!({ "on": "yes" })).contains("on"));
        for c in ["", "   ", "ab\ncd", &"x".repeat(601)] {
            assert!(
                refused("link_pair_enter", json!({ "code": c })).contains("pairing code"),
                "{c:?}"
            );
        }
        assert!(refused("link_bogus", json!({})).contains("unknown app action"));
        assert!(refused("link_capture_reload", json!({})).contains("project_dir"));
        assert!(
            refused("link_capture_reload", json!({ "project_dir": "rel.sc" })).contains("absolute")
        );
    }

    /// ADR-082: when sharing starts, pushes other devices left in `link-staging` and `.part`
    /// folders of copies that never landed go once a week has passed without a change.
    #[cfg(unix)]
    #[test]
    fn stale_link_staging_is_swept_and_fresh_staging_stays() {
        use std::time::{Duration, SystemTime};
        let lib = std::env::temp_dir().join(format!("sc-sweep-{}", sc_core::ids::new_id()));
        let staging = push_staging(&lib);
        let incoming = lib.join(crate::library::INCOMING);
        let age = |p: &Path, days: u64| {
            let t = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
            std::fs::File::open(p)
                .and_then(|f| f.set_modified(t))
                .expect("set mtime");
        };
        for (dir, days) in [
            (staging.join("old"), 8),
            (staging.join("new"), 6),
            (incoming.join("p1.part"), 8),
        ] {
            std::fs::create_dir_all(dir.join("data")).expect("dir");
            std::fs::write(dir.join("data/f"), b"x").expect("file");
            age(&dir.join("data/f"), days);
            age(&dir.join("data"), days);
            age(&dir, days);
        }
        assert_eq!(sweep_staging(&lib), 2);
        assert!(!staging.join("old").exists());
        assert!(
            staging.join("new/data/f").is_file(),
            "six days is not stale"
        );
        assert!(!incoming.join("p1.part").exists());
        assert!(staging.is_dir());
        let _ = std::fs::remove_dir_all(&lib);
    }

    #[test]
    fn posters_and_names_stay_inside_their_folders() {
        let data = Path::new("/data");
        assert_eq!(
            poster_file(data, DEV, "p-1_x"),
            Some(PathBuf::from(format!(
                "/data/link-cache/posters/{DEV}/p-1_x.jpg"
            )))
        );
        assert_eq!(poster_file(data, "..", "p"), None);
        assert_eq!(poster_file(data, DEV, "../p"), None);
        assert_eq!(poster_file(data, DEV, ""), None);
        let dir = std::env::temp_dir().join(format!("sc-link-names-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(&dir).expect("dir");
        assert_eq!(free_name(&dir, "Demo.mp4"), dir.join("Demo.mp4"));
        std::fs::write(dir.join("Demo.mp4"), b"1").expect("write");
        std::fs::write(dir.join("Demo 2.mp4"), b"2").expect("write");
        assert_eq!(free_name(&dir, "Demo.mp4"), dir.join("Demo 3.mp4"));
        std::fs::write(dir.join("noext"), b"1").expect("write");
        assert_eq!(free_name(&dir, "noext"), dir.join("noext 2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn videos_land_under_free_names_and_identical_ones_are_already_there() {
        let dir = std::env::temp_dir().join(format!("sc-land-{}", sc_core::ids::new_id()));
        let inbox = dir.join("in");
        let lib = dir.join("Library");
        std::fs::create_dir_all(&inbox).expect("dir");
        let put = |name: &str, body: &[u8]| {
            let p = inbox.join(name);
            std::fs::write(&p, body).expect("write");
            p
        };
        let (a, already) = land_video(&put("Clip.mov", b"one"), &lib).expect("land");
        assert_eq!((a.clone(), already), (lib.join("Clip.mov"), false));
        let src = put("Clip.mov", b"one");
        assert_eq!(land_video(&src, &lib), Ok((lib.join("Clip.mov"), true)));
        assert!(!src.exists(), "the duplicate is dropped");
        assert_eq!(
            land_video(&put("Clip.mov", b"two"), &lib),
            Ok((lib.join("Clip 2.mov"), false))
        );
        assert_eq!(
            land_video(&put("Clip.mov", b"two"), &lib),
            Ok((lib.join("Clip 2.mov"), true))
        );
        assert_eq!(std::fs::read(lib.join("Clip.mov")).expect("kept"), b"one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keep_sharing_is_on_until_turned_off_and_remembered() {
        let dir = std::env::temp_dir().join(format!("sc-prefs-{}", sc_core::ids::new_id()));
        let prefs = prefs_file(&dir);
        assert!(load_keep(&prefs), "on when never chosen (ADR-081)");
        save_keep(&prefs, false).expect("save");
        assert!(
            !load_keep(&prefs),
            "a person who turned it off keeps it off"
        );
        save_keep(&prefs, true).expect("save");
        assert!(load_keep(&prefs));
        std::fs::write(&prefs, b"not json").expect("junk");
        assert!(load_keep(&prefs), "the default when unreadable");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_ui_and_the_app_agree_on_the_link_actions() {
        let ui = include_str!("../../ui/src/lib/appinfo.ts");
        for a in ACTIONS {
            assert!(
                ui.contains(&format!("'{a}'")),
                "appinfo.ts does not call {a}"
            );
        }
    }

    #[test]
    fn the_stub_answers_unavailable_whatever_the_arguments() {
        for a in ACTIONS {
            assert_eq!(
                stub_reply(a, &json!({ "device": "../bad" })),
                Ok(unavailable()),
                "{a}"
            );
            assert_eq!(
                stub_reply(a, &Value::Null),
                Ok(json!({ "available": false })),
                "{a}"
            );
        }
        assert!(stub_reply("link_bogus", &json!({})).is_err());
    }
}

/// IOS_PLAN D6.2 check: the D4.3 run of the built helper against `sc-link-fixture` over
/// loopback (`SC_LINK_ENDPOINT`, `SC_LINK_KEY`: no Bonjour, no Local Network prompt), driven
/// through [`Link`] so that a pull lands in a temporary Library with `import::land`.
#[cfg(all(test, target_os = "macos"))]
mod loopback {
    use std::io::{BufRead, BufReader};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use sc_core::project::{ProjectState, ProjectV1, TrackKind};
    use serde_json::{Value, json};

    use super::{Link, LinkConfig};

    const KEY_HEX: &str = "4f1c2a7e9b3d5c6f0e8a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f6a";
    const WAIT: Duration = Duration::from_secs(60);

    struct Fixture(Child);

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn bytes(n: usize, seed: u64) -> Vec<u8> {
        let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    pub(super) fn phone_project(dir: &Path, id: &str) {
        std::fs::create_dir_all(dir.join("tracks")).expect("tracks");
        let mut p = ProjectV1::new_recording(
            id.into(),
            "Phone take".into(),
            "2026-12-03T10:00:00-08:00".into(),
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
        std::fs::write(dir.join("tracks/screen-000.mov"), bytes(700_000, 1)).expect("track");
        std::fs::create_dir_all(dir.join("thumbs")).expect("thumbs");
        std::fs::write(dir.join("thumbs/poster.jpg"), bytes(3_000, 2)).expect("poster");
    }

    fn next(
        rx: &Receiver<(String, Value)>,
        what: &str,
        ok: impl Fn(&str, &Value) -> bool,
    ) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let (ev, v) = rx
                .recv_timeout(left)
                .unwrap_or_else(|e| panic!("waiting for {what}: {e:?}"));
            if ok(&ev, &v) {
                return v;
            }
        }
    }

    fn result(rx: &Receiver<(String, Value)>, op: &str) -> Value {
        next(rx, op, |ev, v| {
            ev == "link-changed" && v["result"]["op"] == op
        })["result"]
            .clone()
    }

    #[test]
    fn pulls_land_in_the_library_and_videos_and_projects_go_both_ways() {
        let Ok(companion) = sc_helpers::locate(sc_helpers::HelperKind::Companion) else {
            eprintln!(
                "skipped: sc-companion is not built; run swift build -c release --arch arm64 \
                 --package-path apple/SimpleCaptureKit"
            );
            return;
        };
        let fixture_bin = companion.with_file_name("sc-link-fixture");
        if !fixture_bin.is_file() {
            eprintln!("skipped: {} is not built", fixture_bin.display());
            return;
        }
        let dir = std::env::temp_dir().join(format!("sc-app-link-{}", sc_core::ids::new_id()));
        let phone = dir.join("phone");
        let phone_exports = dir.join("phone-exports");
        let library = dir.join("Library");
        let saved = dir.join("Saved");
        for d in [&phone, &phone_exports, &library, &saved] {
            std::fs::create_dir_all(d).expect("scratch");
        }
        let id = "0f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b";
        phone_project(&phone.join("Phone take.sc"), id);
        std::fs::write(phone_exports.join("Demo.mp4"), bytes(500_000, 3)).expect("export");

        let mut fx = Command::new(&fixture_bin)
            .arg("--serve")
            .arg(&phone)
            .arg("--exports")
            .arg(&phone_exports)
            .args(["--port", "0", "--key", KEY_HEX, "--max-chunk", "65536"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start sc-link-fixture");
        let mut line = String::new();
        BufReader::new(fx.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("port line");
        let _fixture = Fixture(fx);
        let port: u16 = line
            .trim()
            .strip_prefix("port=")
            .and_then(|p| p.parse().ok())
            .unwrap_or_else(|| panic!("fixture printed {line:?}"));

        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let names = Arc::new(Mutex::new(Vec::new()));
        let names_in = names.clone();
        let helper = companion.clone();
        let link: Arc<Link> = Link::new(LinkConfig {
            library: library.clone(),
            state_dir: dir.join("state"),
            cache_dir: dir.join("cache"),
            helper: Box::new(move || {
                let mut c = Command::new(&helper);
                c.env("SC_LINK_ENDPOINT", format!("127.0.0.1:{port}"))
                    .env("SC_LINK_KEY", KEY_HEX);
                Ok(c)
            }),
            emit: Box::new(move |ev, v| {
                crate::core::lock(&names_in).push(ev.to_owned());
                let _ = crate::core::lock(&tx).send((ev.to_owned(), v));
            }),
            free_bytes: Box::new(|_| None),
            prefs: dir.join("link-prefs.json"),
            remote: Box::new(|_| json!({ "ok": true, "pending": false })),
            remote_state: Box::new(|| json!({ "phase": "idle" })),
            merge: Box::new(|_, _, _| Err("no merge in this test".into())),
            editing: Box::new(|_| false),
            in_use: Box::new(|_| false),
            trash: Box::new(|_| Err("no Trash in this test".into())),
            alone: Box::new(|f| f()),
        });

        let status = link.status();
        assert_eq!(
            (&status["keep"], &status["on"]),
            (&json!(true), &json!(false)),
            "kept by default (ADR-081); nothing started"
        );
        assert!(!dir.join("state").exists(), "status starts no helper");
        let opened = link.open().expect("open");
        assert_eq!(opened["available"], true);
        assert_eq!(opened["running"], true);
        let devices = next(&rx, "devices", |ev, v| {
            ev == "link-changed" && v["devices"].as_array().is_some_and(|d| !d.is_empty())
        });
        let device = devices["devices"][0]["id"]
            .as_str()
            .expect("device id")
            .to_owned();
        assert_eq!(devices["devices"][0]["online"], true);

        // Handoff (ADR-081) asks whether the sender is paired before copying.
        assert_eq!(link.paired(&device, Duration::from_secs(5)), Ok(true));
        assert_eq!(
            link.paired("0123456789abcdef0123456789abcdef", Duration::from_secs(5)),
            Ok(false)
        );

        // Phone to Mac: a project lands in the Library.
        let projects = link.projects(&device).expect("projects");
        assert!(projects["error"].is_null(), "{projects}");
        assert_eq!(projects["items"][0]["id"], id);
        assert_eq!(projects["items"][0]["on_mac"], Value::Null);
        let poster = super::poster_file(&dir.join("x"), &device, id).expect("poster name");
        let poster = dir.join("cache").join(
            poster
                .strip_prefix(dir.join("x/link-cache"))
                .expect("in cache"),
        );
        assert_eq!(std::fs::read(poster).expect("poster"), bytes(3_000, 2));

        link.pull(&device, id).expect("pull");
        assert_eq!(link.state()["transfer"]["op"], "pull");
        assert!(
            link.pull(&device, id)
                .expect_err("one at a time")
                .contains("Another copy")
        );
        next(&rx, "library-changed", |ev, _| ev == "library-changed");
        let pulled = result(&rx, "pull");
        assert_eq!(pulled["ok"], true, "{pulled}");
        assert_eq!(pulled["id"], id, "a result names what it copied");
        assert_eq!(
            link.wait_pull(id).map(|d| json!(d)),
            Ok(pulled["dir"].clone())
        );
        let landed = PathBuf::from(pulled["dir"].as_str().expect("dir"));
        assert_eq!(landed.parent(), Some(library.as_path()));
        assert_eq!(
            landed.file_name().and_then(|n| n.to_str()),
            Some("2026-12-03 10.00.00 Phone take.sc")
        );
        let p = ProjectV1::load(&landed).expect("landed project loads");
        assert_eq!(p.id, id);
        assert_eq!(p.extra["imported_from"]["device_id"], device.as_str());
        assert_eq!(p.extra["imported_from"]["project_id"], id);
        assert_eq!(
            std::fs::read(landed.join("tracks/screen-000.mov")).expect("track"),
            bytes(700_000, 1)
        );
        assert!(
            !landed.join("thumbs/poster.jpg").exists(),
            "thumbs stay on the phone"
        );
        assert!(!landed.join(".manifest.json").exists());
        let listed = crate::library::list(&library);
        assert_eq!(
            listed.len(),
            1,
            "the Library lists the landed project and not .sc-incoming"
        );
        assert!(link.state()["transfer"].is_null());

        let again = link.projects(&device).expect("projects again");
        assert_eq!(again["items"][0]["on_mac"], "same");
        assert_eq!(
            link.pull(&device, id),
            Err(crate::import::ALREADY_HERE.into())
        );

        // Phone to Mac: an exported video lands in the Library folder (ADR-078); the same
        // video again is already there; Save… moves it out, twice under free names.
        let exports = link.exports(&device).expect("exports");
        assert_eq!(exports["items"][0]["id"], "Demo.mp4");
        link.pull_export(&device, "Demo.mp4").expect("pull export");
        let got = result(&rx, "pull_export");
        assert_eq!(got["ok"], true, "{got}");
        assert_eq!(got["already"], false);
        assert_eq!(got["path"], json!(library.join("Demo.mp4")));
        assert_eq!(
            std::fs::read(library.join("Demo.mp4")).expect("in the Library folder"),
            bytes(500_000, 3)
        );
        link.pull_export(&device, "Demo.mp4")
            .expect("pull export again");
        let again = result(&rx, "pull_export");
        assert_eq!(again["already"], true, "{again}");
        assert!(!library.join("Demo 2.mp4").exists(), "no duplicate");
        assert!(
            std::fs::read_dir(dir.join("cache/exports"))
                .map(|d| d.count())
                .unwrap_or(0)
                == 0,
            "nothing left in the downloads"
        );
        assert!(
            link.save_export(&phone_exports.join("Demo.mp4"), &saved)
                .is_err(),
            "only videos another device sent"
        );
        for want in ["Demo.mp4", "Demo 2.mp4"] {
            if !library.join("Demo.mp4").exists() {
                link.pull_export(&device, "Demo.mp4").expect("pull export");
                result(&rx, "pull_export");
            }
            let file = library.join("Demo.mp4");
            let to = link.save_export(&file, &saved).expect("save");
            assert_eq!(to["path"], json!(saved.join(want)));
            assert_eq!(
                std::fs::read(saved.join(want)).expect("saved"),
                bytes(500_000, 3)
            );
            assert!(!file.exists());
        }

        // Mac to phone: a video, then the landed project.
        let clip = dir.join("Clip.mov");
        std::fs::write(&clip, bytes(300_000, 4)).expect("clip");
        assert!(link.push_video(&device, &dir.join("notes.txt")).is_err());
        link.push_video(&device, &clip).expect("push video");
        let sent = result(&rx, "push");
        assert_eq!(sent["ok"], true, "{sent}");
        assert_eq!(sent["name"], "Clip.mov");
        assert_eq!(sent["already"], false);
        assert_eq!(
            std::fs::read(phone_exports.join("Clip.mov")).expect("on phone"),
            bytes(300_000, 4)
        );
        assert_eq!(
            std::fs::read_dir(dir.join("cache/outbox"))
                .map(|d| d.count())
                .unwrap_or(0),
            0,
            "the cache copy is gone"
        );
        link.push_video(&device, &clip).expect("push again");
        let again = result(&rx, "push");
        assert_eq!(again["already"], true, "{again}");

        link.push_project(&device, &landed).expect("push project");
        let sent = result(&rx, "push");
        assert_eq!(sent["ok"], true, "{sent}");
        assert_eq!(sent["kind"], "project");
        let on_phone = phone.join(sent["name"].as_str().expect("name"));
        assert_eq!(
            std::fs::read(on_phone.join("tracks/screen-000.mov")).expect("pushed track"),
            bytes(700_000, 1)
        );

        // ADR-076: this Mac shares its Library; another Mac (a second helper, given this Mac's
        // key the way pairing would) copies from it and sends to it. ADR-091: only a device
        // paired the old way holds that key, and the Mac takes it only while one is paired.
        std::fs::write(library.join("Shared.mp4"), bytes(200_000, 5)).expect("shared video");
        std::fs::write(
            dir.join("state/peers.json"),
            json!({ "v": 1, "peers": [{ "device_id": "89abcdef00112233445566778899aabb",
                "device_name": "Other Mac", "model": "Mac14,2", "role": "mac",
                "key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=" }] })
            .to_string(),
        )
        .expect("a device paired the old way");
        link.serve(true).expect("serve");
        let sharing = next(&rx, "sharing", |ev, v| {
            ev == "link-changed" && v["sharing"]["active"] == true
        });
        assert_eq!(sharing["sharing"]["on"], true);
        let port = sharing["sharing"]["port"].as_u64().expect("port");
        let mac_key = std::fs::read(dir.join("state/link_key")).expect("this Mac's key");
        assert_eq!(mac_key.len(), 32);
        let mac_key_hex: String = mac_key.iter().map(|b| format!("{b:02x}")).collect();
        let mut c = Command::new(&companion);
        c.arg("link")
            .arg("--state-dir")
            .arg(dir.join("other-state"))
            .arg("--cache-dir")
            .arg(dir.join("other-cache"))
            .env("SC_LINK_ENDPOINT", format!("127.0.0.1:{port}"))
            .env("SC_LINK_KEY", &mac_key_hex);
        let mut other = sc_helpers::JsonLines::spawn_command(c).expect("second helper");
        let wait = |other: &sc_helpers::JsonLines, ev: &str| -> Value {
            let deadline = Instant::now() + WAIT;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let v = other
                    .recv_timeout(left)
                    .unwrap_or_else(|e| panic!("second helper, waiting for {ev}: {e:?}"));
                if v["ev"] == ev {
                    return v;
                }
            }
        };
        other.send(&json!({ "cmd": "browse_start" })).expect("send");
        let found = wait(&other, "devices");
        let mac = found["devices"][0]["id"]
            .as_str()
            .expect("this Mac")
            .to_owned();
        assert_eq!(found["devices"][0]["role"], "mac", "{found}");
        assert!(
            mac.starts_with(
                std::fs::read_to_string(dir.join("state/mac_id"))
                    .expect("mac_id")
                    .trim()
            )
        );
        next(&rx, "peer", |ev, v| {
            ev == "link-changed" && v["sharing"]["peer"]["role"] == "mac"
        });

        other
            .send(&json!({ "cmd": "list", "device": mac }))
            .expect("send");
        let listed = wait(&other, "projects");
        assert!(listed["error"].is_null(), "{listed}");
        assert_eq!(listed["projects"][0]["id"], id, "the Library project");
        other
            .send(&json!({ "cmd": "exports", "device": mac }))
            .expect("send");
        let videos = wait(&other, "exports");
        assert_eq!(videos["exports"], json!([videos["exports"][0]]), "{videos}");
        assert_eq!(videos["exports"][0]["id"], "Shared.mp4");
        let downloads = dir.join("other-downloads");
        other
            .send(
                &json!({ "cmd": "pull_export", "device": mac, "export": "Shared.mp4",
                "dest": downloads }),
            )
            .expect("send");
        let fetched = wait(&other, "pull_done");
        assert_eq!(
            std::fs::read(fetched["path"].as_str().expect("path")).expect("fetched"),
            bytes(200_000, 5)
        );

        let second_id = "7a1b2c3d-4e5f-4a6b-8c7d-9e8f7a6b5c4d";
        let theirs = dir.join("Their take.sc");
        phone_project(&theirs, second_id);
        other
            .send(&json!({ "cmd": "push", "device": mac, "path": theirs, "kind": "project" }))
            .expect("send");
        let got = next(&rx, "receive", |ev, v| {
            ev == "link-changed" && v["result"]["op"] == "receive"
        })["result"]
            .clone();
        assert_eq!(got["ok"], true, "{got}");
        assert_eq!(got["kind"], "project");
        let arrived = PathBuf::from(got["dir"].as_str().expect("dir"));
        assert_eq!(arrived.parent(), Some(library.as_path()));
        let p = ProjectV1::load(&arrived).expect("received project loads");
        assert_eq!(p.id, second_id);
        let other_id = std::fs::read_to_string(dir.join("other-state/device_id")).expect("id");
        assert_eq!(p.extra["imported_from"]["device_id"], other_id.trim());
        assert_eq!(
            std::fs::read(arrived.join("tracks/screen-000.mov")).expect("track"),
            bytes(700_000, 1)
        );
        let pushed = wait(&other, "push_done");
        assert_eq!(pushed["already"], false, "{pushed}");
        assert_eq!(pushed["name"], json!(crate::link::file_name(&arrived)));

        other
            .send(&json!({ "cmd": "push", "device": mac, "path": clip, "kind": "export" }))
            .expect("send");
        let got = next(&rx, "receive video", |ev, v| {
            ev == "link-changed"
                && v["result"]["op"] == "receive"
                && v["result"]["kind"] == "export"
        })["result"]
            .clone();
        assert_eq!(got["ok"], true, "{got}");
        let video = PathBuf::from(got["path"].as_str().expect("path"));
        assert_eq!(
            video,
            library.join("Clip.mov"),
            "received videos land in the Library folder"
        );
        assert_eq!(got["already"], false);
        assert_eq!(std::fs::read(&video).expect("video"), bytes(300_000, 4));
        wait(&other, "push_done");
        let _ = other.close(Duration::from_secs(1));
        assert!(
            std::fs::read_dir(super::push_staging(&library))
                .map(|d| d.count())
                .unwrap_or(0)
                == 0,
            "nothing is left in staging"
        );
        link.serve(false).expect("stop sharing");
        assert_eq!(link.state()["sharing"]["active"], false);

        let seen: Vec<(String, Value)> = rx.try_iter().collect();
        let all =
            serde_json::to_string(&seen.iter().map(|s| &s.1).collect::<Vec<_>>()).expect("json");
        assert!(!all.contains(KEY_HEX), "the link key reached an event");
        assert!(
            !all.contains(&mac_key_hex),
            "this Mac's key reached an event"
        );
        assert!(
            crate::core::lock(&names)
                .iter()
                .any(|n| n == "link-progress")
        );

        // ADR-078: "Keep sharing while simple-capture is open" outlives the sheet, is
        // remembered, and stops everything when turned off with the sheet closed.
        assert_eq!(
            link.state()["sharing"]["keep"],
            false,
            "turning the switch off stopped keeping it"
        );
        assert!(!super::load_keep(&dir.join("link-prefs.json")));
        link.keep(true).expect("keep sharing");
        assert!(super::load_keep(&dir.join("link-prefs.json")));
        next(&rx, "kept sharing", |ev, v| {
            ev == "link-changed" && v["sharing"]["active"] == true && v["sharing"]["keep"] == true
        });
        link.close().expect("close the sheet");
        let kept = link.state();
        assert_eq!(kept["running"], true, "{kept}");
        assert_eq!(kept["sharing"]["active"], true, "{kept}");
        link.keep(false).expect("stop keeping");
        assert!(!super::load_keep(&dir.join("link-prefs.json")));
        assert_eq!(link.state()["running"], false);

        link.close().expect("close");
        let closed = link.state();
        assert_eq!(closed["running"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ADR-086: the helper's capture link against `sc-link-fixture --capture` (a canned phone):
    /// ready, armed, started, paused, resumed and stopped by the recorder's instants, then
    /// copied into the recording's `.sync` and merged into it.
    #[test]
    fn a_phone_records_for_a_recording_and_lands_in_it() {
        use sc_core::project::Extra;
        use sc_core::remote_capture::{RemoteCapture, RemoteCaptureState};

        use super::{CaptureEvent, CaptureSpec};

        let Ok(companion) = sc_helpers::locate(sc_helpers::HelperKind::Companion) else {
            eprintln!("skipped: sc-companion is not built");
            return;
        };
        let fixture_bin = companion.with_file_name("sc-link-fixture");
        if !fixture_bin.is_file() {
            eprintln!("skipped: {} is not built", fixture_bin.display());
            return;
        }
        const PHONE: &str = "f1c7a5e00000400080000000000000a1";
        const SESSION: &str = "00000000000000c1";
        const START: i64 = 1_000_000_000_000;
        let dir = std::env::temp_dir().join(format!("sc-app-capture-{}", sc_core::ids::new_id()));
        let phone = dir.join("phone");
        let template = dir.join("template");
        let library = dir.join("Library");
        for d in [&phone, &template.join("tracks"), &library] {
            std::fs::create_dir_all(d).expect("scratch");
        }
        std::fs::write(template.join("tracks/camera.mov"), bytes(400_000, 7)).expect("camera");
        std::fs::write(template.join("tracks/mic.m4a"), bytes(50_000, 8)).expect("mic");
        let manifest = json!({ "v": 1, "session": "x", "mac_device_id": "", "start_mac_ns": 0,
            "pauses_mac": [], "device": { "name": "", "model": "", "id": "" },
            "tracks": [
                { "kind": "camera", "file": "tracks/camera.mov", "codec": "hevc",
                  "first_sample_rec_ns": 12_000_000, "duration_ns": 5_000_000_000_i64,
                  "video": { "width": 1920, "height": 1080, "fps": 30 },
                  "health": { "frames": 150, "dropped": 0 } },
                { "kind": "mic", "file": "tracks/mic.m4a", "codec": "aac",
                  "first_sample_rec_ns": 3_000_000, "duration_ns": 5_000_000_000_i64,
                  "audio": { "sample_rate": 48000, "channels": 1 },
                  "health": { "frames": 230, "dropped": 0 } }],
            "applied": [{ "at_phone_ns": START, "at_mac_ns": START, "slope": 1.0 }],
            "ended": "stopped" });
        std::fs::write(template.join("capture.json"), manifest.to_string()).expect("manifest");

        let project_dir = library.join("2026-12-04 10.00.00 Walkthrough.sc");
        std::fs::create_dir_all(project_dir.join("tracks")).expect("project");
        let mut p = ProjectV1::new_recording(
            "rec-1".into(),
            "Walkthrough".into(),
            "2026-12-04T10:00:00-08:00".into(),
            "0.1.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        p.state = ProjectState::Finalized;
        p.recording.start_host_ns = START;
        p.recording.stop_host_ns = Some(START + 5_000_000_000);
        p.recording.remote_captures = vec![RemoteCapture {
            device_id: PHONE.into(),
            device_name: "sc-link-fixture".into(),
            model: "fixture".into(),
            session: SESSION.into(),
            mic: true,
            camera: true,
            lens: Some("front".into()),
            state: RemoteCaptureState::Pending,
            tracks: Vec::new(),
            ended: None,
            sync: None,
            extra: Extra::new(),
        }];
        p.save(&project_dir).expect("save");

        let mut fx = Command::new(&fixture_bin)
            .arg("--serve")
            .arg(&phone)
            .arg("--capture")
            .arg(&template)
            .args(["--port", "0", "--key", KEY_HEX])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start sc-link-fixture");
        let mut line = String::new();
        BufReader::new(fx.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("port line");
        let _fixture = Fixture(fx);
        let port: u16 = line
            .trim()
            .strip_prefix("port=")
            .and_then(|p| p.parse().ok())
            .unwrap_or_else(|| panic!("fixture printed {line:?}"));

        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let helper = companion.clone();
        let link: Arc<Link> = Link::new(LinkConfig {
            library: library.clone(),
            state_dir: dir.join("state"),
            cache_dir: dir.join("cache"),
            helper: Box::new(move || {
                let mut c = Command::new(&helper);
                c.env("SC_LINK_ENDPOINT", format!("127.0.0.1:{port}"))
                    .env("SC_LINK_KEY", KEY_HEX);
                Ok(c)
            }),
            emit: Box::new(move |ev, v| {
                let _ = crate::core::lock(&tx).send((ev.to_owned(), v));
            }),
            free_bytes: Box::new(|_| None),
            prefs: dir.join("link-prefs.json"),
            remote: Box::new(|_| json!({ "ok": true, "pending": false })),
            remote_state: Box::new(|| json!({ "phase": "idle" })),
            merge: Box::new(|dir, part, fit| {
                sc_core::remote_capture::merge_capture(dir, part, fit, &|_, _| Ok(0))
                    .map(|r| json!({ "tracks": r.tracks.len(), "warnings": r.warnings }))
                    .map_err(|e| e.to_string())
            }),
            editing: Box::new(|_| false),
            in_use: Box::new(|_| false),
            trash: Box::new(|_| Err("no Trash in this test".into())),
            alone: Box::new(|f| f()),
        });

        let ready = link
            .capture_ready(PHONE, "sc-link-fixture", true, true, WAIT)
            .expect("the phone is ready");
        assert_eq!(ready["camera"], "front");
        assert_eq!(ready["mic"], true);
        link.capture_arm(CaptureSpec {
            device: PHONE.into(),
            name: "sc-link-fixture".into(),
            model: "fixture".into(),
            session: SESSION.into(),
            mic: true,
            camera: Some("front".into()),
        })
        .expect("arm");
        link.capture_wait_armed(WAIT).expect("armed");

        link.capture_preview(PHONE, true);
        let deadline = std::time::Instant::now() + WAIT;
        let mut seqs = Vec::new();
        while seqs.len() < 2 && std::time::Instant::now() < deadline {
            let v = link.phone_view(PHONE);
            if let Some(p) = v.picture.filter(|_| v.live)
                && seqs.last() != Some(&p.seq)
            {
                assert_eq!(&p.jpeg[..2], &[0xff, 0xd8], "a JPEG");
                seqs.push(p.seq);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(seqs.len(), 2, "two pictures from the phone");
        assert!(seqs[1] > seqs[0], "{seqs:?}");
        link.capture_preview(PHONE, false);

        link.capture_started(&project_dir, START);
        link.capture_event(CaptureEvent::Pause(START + 1_000_000_000));
        link.capture_event(CaptureEvent::Resume(START + 2_000_000_000));
        link.capture_event(CaptureEvent::Stop(START + 5_000_000_000));
        let merged = next(&rx, "capture-merged", |ev, _| ev == "capture-merged");
        assert_eq!(merged["ok"], true, "{merged}");
        assert_eq!(merged["report"]["tracks"], 2);

        let p = ProjectV1::load(&project_dir).expect("merged project");
        let r = &p.recording.remote_captures[0];
        assert_eq!(r.state, RemoteCaptureState::Merged);
        assert_eq!(r.ended.as_deref(), Some("stopped"));
        let sync = r.sync.as_ref().expect("the fit used");
        assert!(sync.bursts >= 1, "{sync:?}");
        assert!(sync.offset_ns.abs() < 50_000_000, "one machine: {sync:?}");
        let camera = p
            .recording
            .tracks
            .iter()
            .find(|t| t.id == "camera")
            .expect("camera track");
        assert_eq!(
            std::fs::read(project_dir.join(&camera.file)).expect("camera file"),
            bytes(400_000, 7)
        );
        let mic = p
            .recording
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Mic)
            .expect("mic track");
        assert!(!p.audio_mix[&mic.id].muted, "the phone is the microphone");
        let lines = std::fs::read_to_string(project_dir.join(format!(".sync/{PHONE}.jsonl")))
            .expect("sync file");
        assert!(lines.contains("\"cap_pause\""), "{lines}");
        assert!(lines.contains("\"samples\""), "{lines}");
        assert!(
            !project_dir
                .join(format!(".sync/cap-{SESSION}.part"))
                .exists(),
            "the copy is gone once merged"
        );
        let on_phone = phone.join(format!(".sc-captures/{SESSION}/capture.json"));
        let m: Value =
            serde_json::from_slice(&std::fs::read(on_phone).expect("phone capture")).expect("json");
        assert_eq!(
            m["pauses_mac"],
            json!([[START + 1_000_000_000, START + 2_000_000_000]])
        );
        assert_eq!(m["stop_mac_ns"], START + 5_000_000_000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
