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

pub const ACTIONS: [&str; 18] = [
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
                if std::fs::rename(src, &to).is_err() {
                    std::fs::copy(src, &to).map_err(|e| format!("save {name}: {e}"))?;
                    let _ = std::fs::remove_file(src);
                }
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

#[cfg(target_os = "macos")]
pub use mac::{Link, LinkConfig};

#[cfg(target_os = "macos")]
mod mac {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
    use std::sync::{Arc, Mutex, Weak};
    use std::time::{Duration, Instant};

    use sc_helpers::JsonLines;
    use serde_json::{Value, json};

    use crate::core::{Reply, lock};
    use crate::import;

    /// G.5 step 6.
    const RESUME_FOR: Duration = Duration::from_secs(10 * 60);
    /// A paused copy is tried again this long after it paused or was last tried, while its
    /// device is listed as online (ADR-082).
    const RETRY_AFTER: Duration = Duration::from_secs(3);
    /// `list` fetches posters after its own 30 s request.
    const ANSWER_WITHIN: Duration = Duration::from_secs(120);
    const DOWNLOADS_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

    type Emit = Box<dyn Fn(&str, Value) + Send + Sync>;
    type Remote = Box<dyn Fn(&Value) -> Value + Send + Sync>;
    type RemoteState = Box<dyn Fn() -> Value + Send + Sync>;
    type MakeHelper = Box<dyn Fn() -> Result<Command, String> + Send + Sync>;
    type FreeBytes = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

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
    }

    struct Pause {
        /// When the copy first paused; kept across tries, so [`RESUME_FOR`] counts from here.
        since: Instant,
        /// When it paused or was last tried.
        tried: Instant,
        seen_offline: bool,
    }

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
            }
        }

        fn op_name(&self) -> &'static str {
            match self.op {
                Op::Pull { .. } => "pull",
                Op::PullExport { .. } => "pull_export",
                Op::Push { .. } => "push",
            }
        }

        fn json(&self) -> Value {
            let (id, kind) = match &self.op {
                Op::Pull { project, .. } => (project.clone(), None),
                Op::PullExport { export, .. } => (export.clone(), None),
                Op::Push { kind, path, .. } => (path.to_string_lossy().into_owned(), Some(*kind)),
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
    }

    pub struct Link {
        cfg: LinkConfig,
        me: Weak<Link>,
        state: Mutex<State>,
        /// Held while a recorder state is worked out and sent, so states go out in order.
        pushing: Mutex<()>,
        /// Wakes the thread that pushes the recorder's state; started by the first poke.
        poke: Mutex<Option<Sender<()>>>,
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
            Op::Push {
                staged: Some(dir), ..
            } => remove_dir(dir),
            _ => {}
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
            Self::send(st, json!({ "cmd": "browse_start" }))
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
            st.remote_peer = false;
            st.waiters.clear();
        }

        fn maybe_stop(st: &mut State) {
            if !st.open && st.transfer.is_none() && !(st.keep && st.share) {
                Self::stop_helper(st);
            }
        }

        pub fn open(&self) -> Reply {
            let mut st = lock(&self.state);
            st.open = true;
            if st.helper.is_none() {
                sweep(&self.exports_dir(), DOWNLOADS_KEPT);
                if st.transfer.is_none() {
                    sweep(&self.outbox_dir(), Duration::ZERO);
                }
            }
            self.ensure_helper(&mut st)?;
            if st.share {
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
                self.serve_start(&mut st)?;
            } else {
                if st.helper.is_some() {
                    Self::send(&st, json!({ "cmd": "serve_stop" }))?;
                }
                st.serving = None;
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
            st.transfer = Some(t);
            st.result = None;
            self.changed(st);
            Ok(Value::Null)
        }

        pub fn pull(&self, device: &str, project: &str) -> Reply {
            self.pull_as(device, project, None)
        }

        /// A pull titled `title` when the device's listing has not given one (Handoff).
        pub fn pull_as(&self, device: &str, project: &str, title: Option<&str>) -> Reply {
            let mut st = lock(&self.state);
            Self::idle(&st)?;
            let root = &self.cfg.library;
            let part = import::part_dir(root, project).ok_or("not a project id")?;
            let item = Self::listed(&st.projects, device, project);
            if item.as_ref().is_some_and(|i| i["on_mac"] == "same") {
                return Err(import::ALREADY_HERE.into());
            }
            self.fits(root, item.as_ref().and_then(|i| i["bytes"].as_u64()))?;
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
            let mut st = lock(&self.state);
            Self::idle(&st)?;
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
            let r = std::fs::create_dir_all(&staged_dir)
                .and_then(|()| std::fs::copy(src, &staged))
                .map_err(|e| format!("copy {name}: {e}"))
                .and_then(|_| {
                    self.begin(&mut st, Transfer::new(op, device, name.clone(), command))
                });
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
                        let r = st.result.clone().unwrap_or(Value::Null);
                        if r["op"] != "pull" || r["id"] != project {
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
            let paused = st.transfer.as_ref().is_some_and(|t| t.paused.is_some());
            if paused {
                if let Some(t) = st.transfer.take() {
                    clean_up(&t, true);
                    st.result = Some(t.failed("canceled", &json!("canceled"), true));
                }
                Self::maybe_stop(&mut st);
                self.changed(&st);
            } else if st.transfer.is_some() {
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
            if std::fs::rename(&file, &to).is_err() {
                std::fs::copy(&file, &to).map_err(|e| format!("save {name}: {e}"))?;
                let _ = std::fs::remove_file(&file);
            }
            if downloaded && let Some(dir) = file.parent() {
                remove_dir(dir);
            }
            if in_library {
                (self.cfg.emit)("library-changed", json!({}));
            }
            Ok(json!({ "path": to }))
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
                    self.changed(&st);
                }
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
                    self.changed(&st);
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
                    let (reply, result) = self.received(&v);
                    let mut st = lock(&self.state);
                    if st.epoch != epoch {
                        return;
                    }
                    let _ = Self::send(&st, reply);
                    st.result = Some(result);
                    self.changed(&st);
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
                    self.listing(&mut st, &ev, &v);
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
                    let Some(t) = st.transfer.take() else {
                        return;
                    };
                    drop(st);
                    let result = self.done(&t, &v);
                    let mut st = lock(&self.state);
                    st.result = Some(result);
                    Self::maybe_stop(&mut st);
                    self.changed(&st);
                }
                "pull_failed" | "push_failed" => {
                    let code = v["code"].as_str().unwrap_or("internal").to_owned();
                    if let Some(t) = st.transfer.as_mut()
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
                    let Some(t) = st.transfer.take() else {
                        return;
                    };
                    let resumable = v["resumable"].as_bool().unwrap_or(false);
                    clean_up(&t, resumable && matches!(t.op, Op::Pull { .. }));
                    st.result = Some(t.failed(&code, &v["message"], resumable));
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
                        rev: import::rev(&staged).unwrap_or_default(),
                    };
                    if let Ok(p) = sc_core::project::ProjectV1::load(&staged) {
                        result["title"] = json!(p.title);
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

        fn listing(&self, st: &mut State, ev: &str, v: &Value) {
            let device = v["device"].as_str().unwrap_or("").to_owned();
            let mut items = v[ev].as_array().cloned().unwrap_or_default();
            if ev == "projects" {
                let copies = import::library_copies(&self.cfg.library);
                for i in &mut items {
                    let id = i["id"].as_str().unwrap_or("");
                    i["on_mac"] = json!(import::on_mac(&copies, id, i["rev"].as_str()));
                }
            }
            let answer = json!({ "device": device, "items": items, "error": v.get("error") });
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
            let expired = st
                .transfer
                .as_ref()
                .and_then(|t| t.paused.as_ref())
                .is_some_and(|p| p.since.elapsed() >= RESUME_FOR);
            if expired && let Some(t) = st.transfer.take() {
                clean_up(&t, true);
                let message = json!("open simple-capture on your iPhone or iPad");
                st.result = Some(t.failed("background", &message, true));
                Self::maybe_stop(&mut st);
                self.changed(&st);
                return;
            }
            let paused = st.transfer.as_ref().is_some_and(|t| t.paused.is_some());
            Self::resume_if_back(&mut st);
            if paused && st.transfer.as_ref().is_some_and(|t| t.paused.is_none()) {
                self.changed(&st);
            }
        }

        fn on_exit(&self, epoch: u64) {
            let mut st = lock(&self.state);
            if st.epoch != epoch {
                return;
            }
            tracing::warn!("link helper exited");
            Self::stop_helper(&mut st);
            if let Some(t) = st.transfer.take() {
                clean_up(&t, true);
                st.result = Some(t.failed("internal", &json!("the link helper stopped"), true));
            }
            self.changed(&st);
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
                        self.platform.desktop().choose_video(Box::new(move |p| {
                            let _ = tx.send(p);
                        }));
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

    fn p(action: &str, args: Value) -> Result<Request, String> {
        parse(action, &args)
    }

    const DEV: &str = "f1c7a5e00000400080000000000000a1";

    #[test]
    fn every_action_parses_its_arguments() {
        assert_eq!(p("link_open", json!({})), Ok(Request::Open));
        assert_eq!(p("link_status", json!({})), Ok(Request::Status));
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
                "window": "library", "x": 1, "y": 2 });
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

    fn phone_project(dir: &Path, id: &str) {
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
        // key the way pairing would) copies from it and sends to it.
        std::fs::write(library.join("Shared.mp4"), bytes(200_000, 5)).expect("shared video");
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
}
