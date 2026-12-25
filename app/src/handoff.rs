//! Handoff with the iPhone and iPad apps (ADR-081): the editor's project is advertised as an
//! `NSUserActivity` of type [`ACTIVITY_TYPE`]; a continued one opens the Library's copy, or
//! copies the project from a paired sender over the device link, or says how to pair.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};

use sc_core::edited::{Edit, Other};
use sc_core::project::ProjectV1;

#[cfg(not(target_os = "macos"))]
use crate::core::Core;

/// Also declared in `NSUserActivityTypes` (app/macos/Info.bundle.plist).
pub const ACTIVITY_TYPE: &str = "com.simplecapture.project";

pub const KEY_PROJECT_ID: &str = "project_id";
pub const KEY_FOLDER: &str = "folder";
pub const KEY_TITLE: &str = "title";
pub const KEY_DEVICE_ID: &str = "device_id";
pub const KEY_DEVICE_NAME: &str = "device_name";
/// ADR-114: [`Edit`] as decimal text; versions before 0.2 neither send nor read them.
pub const KEY_EDITED_AT: &str = "edited_at";
pub const KEY_EDITED_BASE: &str = "edited_base";

const TEXT_MAX: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub project_id: String,
    pub folder: Option<String>,
    pub title: String,
    pub device_id: String,
    pub device_name: String,
    pub edited: Option<Edit>,
}

fn plain_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn link_device_id(s: &str) -> bool {
    (8..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn folder_name(s: &str) -> bool {
    s.len() <= 255
        && s.len() > 3
        && s.ends_with(".sc")
        && !s.starts_with('.')
        && !s.contains(['/', '\\', ':', '\0'])
}

fn readable_text(s: &str) -> String {
    let cleaned: String = s.chars().filter(|c| !c.is_control()).collect();
    let mut out = cleaned.trim().to_owned();
    if out.len() > TEXT_MAX {
        let mut end = TEXT_MAX;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}

fn folder_title(folder: Option<&str>) -> Option<String> {
    folder.map(|f| f.trim_end_matches(".sc").to_owned())
}

impl Activity {
    pub fn for_project(
        dir: &Path,
        project: &ProjectV1,
        device_id: &str,
        device_name: &str,
    ) -> Option<Activity> {
        if !plain_id(&project.id) || !link_device_id(device_id) {
            return None;
        }
        let folder = dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| folder_name(n))
            .map(str::to_owned);
        let title = Some(readable_text(&project.title))
            .filter(|t| !t.is_empty())
            .or_else(|| folder_title(folder.as_deref()))
            .unwrap_or_default();
        Some(Activity {
            project_id: project.id.clone(),
            folder,
            title,
            device_id: device_id.to_owned(),
            device_name: readable_text(device_name),
            edited: sc_core::edited::read(dir),
        })
    }

    pub fn user_info(&self) -> Vec<(&'static str, String)> {
        let mut v = vec![(KEY_PROJECT_ID, self.project_id.clone())];
        if let Some(f) = &self.folder {
            v.push((KEY_FOLDER, f.clone()));
        }
        v.extend([
            (KEY_TITLE, self.title.clone()),
            (KEY_DEVICE_ID, self.device_id.clone()),
            (KEY_DEVICE_NAME, self.device_name.clone()),
        ]);
        if let Some(e) = self.edited {
            v.push((KEY_EDITED_AT, e.at.to_string()));
            v.extend(e.base.map(|b| (KEY_EDITED_BASE, b.to_string())));
        }
        v
    }

    /// `project_id` and `device_id` must be valid; the other keys fall back to safe values and
    /// unknown keys are ignored.
    pub fn from_user_info(info: &[(String, String)]) -> Result<Activity, String> {
        let get = |k: &str| {
            info.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        let project_id = get(KEY_PROJECT_ID)
            .filter(|s| plain_id(s))
            .ok_or("This project can't be continued here: it has no usable project id.")?;
        let device_id = get(KEY_DEVICE_ID).filter(|s| link_device_id(s)).ok_or(
            "This project can't be continued here: the other device didn't say which it is.",
        )?;
        let folder = get(KEY_FOLDER)
            .filter(|s| folder_name(s))
            .map(str::to_owned);
        let title = get(KEY_TITLE)
            .map(readable_text)
            .filter(|t| !t.is_empty())
            .or_else(|| folder_title(folder.as_deref()))
            .unwrap_or_else(|| "this project".to_owned());
        let device_name = get(KEY_DEVICE_NAME)
            .map(readable_text)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "the other device".to_owned());
        let number = |k| get(k).and_then(|v| v.parse::<i64>().ok());
        Ok(Activity {
            edited: number(KEY_EDITED_AT).map(|at| Edit {
                at,
                base: number(KEY_EDITED_BASE),
            }),
            project_id: project_id.to_owned(),
            folder,
            title,
            device_id: device_id.to_owned(),
            device_name,
        })
    }
}

/// The other device's copy of the project open in the editor, when it has changes this one lacks.
#[derive(Debug, Clone)]
pub struct Offer {
    pub dir: PathBuf,
    pub act: Activity,
    pub other: Other,
}

impl Offer {
    pub fn text(&self) -> String {
        let name = &self.act.device_name;
        if self.other == Other::Both {
            format!("This project was changed here and on {name}.")
        } else {
            format!("This project was changed later on {name}.")
        }
    }
}

pub fn not_paired_message(device_name: &str) -> String {
    format!("Pair {device_name} in Your Devices to continue its projects here.")
}

/// ADR-082: the sender is not sharing, or cannot be reached.
pub fn unreachable_message(device_name: &str) -> String {
    format!("Open simple-capture on {device_name} and turn on Your Devices, then try again.")
}

/// Why a Handoff copy did not land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullError {
    /// The sender is not on the network, not sharing, or stayed in the background.
    Unreachable,
    Failed(String),
}

/// A failed copy's code (`pull_failed`) and message as a [`PullError`].
pub fn pull_error(code: &str, message: String) -> PullError {
    match code {
        "offline" | "background" => PullError::Unreachable,
        _ => PullError::Failed(message),
    }
}

type Preference = (u8, u8, bool, std::cmp::Reverse<String>);

/// The copy with the same last change, else one made from it; else the project with this
/// `project_id`, else a copy made from it (`imported_from.project_id`); among equals the folder with the advertised name, else the newest folder name.
pub fn find_local(library: &Path, act: &Activity) -> Option<PathBuf> {
    let rd = std::fs::read_dir(library).ok()?;
    let mut best: Option<(Preference, PathBuf)> = None;
    for dir in rd.flatten().map(|e| e.path()) {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        if name == crate::library::INCOMING || !sc_core::folder::is_project_dir(&dir) {
            continue;
        }
        let Ok(p) = ProjectV1::load(&dir) else {
            continue;
        };
        let from = p
            .extra
            .get("imported_from")
            .and_then(|f| f.get("project_id"))
            .and_then(|v| v.as_str());
        let rank = if p.id == act.project_id {
            0
        } else if from == Some(act.project_id.as_str()) {
            1
        } else {
            continue;
        };
        let named = act.folder.as_deref() == Some(name.as_str());
        let near = act
            .edited
            .map_or(2, |there| match sc_core::edited::read(&dir) {
                Some(here) if here.at == there.at => 0,
                Some(here) if here.base == Some(there.at) => 1,
                _ => 2,
            });
        let key = (near, rank, !named, std::cmp::Reverse(name));
        if best.as_ref().is_none_or(|(k, _)| key < *k) {
            best = Some((key, dir));
        }
    }
    best.map(|(_, dir)| dir)
}

pub trait Continuation {
    fn local(&self, act: &Activity) -> Option<PathBuf>;
    fn paired(&self, device_id: &str) -> Result<bool, String>;
    /// Copies the project from the sender with the device link, showing progress, and returns
    /// the landed folder.
    fn pull(&self, act: &Activity) -> Result<PathBuf, PullError>;
    fn open(&self, dir: &Path) -> Result<(), String>;
    /// Says in the editor of `dir`, about to open, that the sender's copy has changes it lacks.
    fn offer(&self, dir: &Path, act: &Activity, other: Option<Other>);
    fn tell(&self, message: &str);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Opened(PathBuf),
    Copied(PathBuf),
    NotPaired,
    Failed(String),
}

fn open(env: &dyn Continuation, dir: PathBuf, copied: bool) -> Outcome {
    match env.open(&dir) {
        Ok(()) if copied => Outcome::Copied(dir),
        Ok(()) => Outcome::Opened(dir),
        Err(e) => {
            env.tell(&e);
            Outcome::Failed(e)
        }
    }
}

pub fn continue_activity(act: &Activity, env: &dyn Continuation) -> Outcome {
    let Some(dir) = env.local(act) else {
        return bring(act, env);
    };
    let other = act
        .edited
        .zip(sc_core::edited::read(&dir))
        .map(|(there, here)| sc_core::edited::compare(here, there))
        .filter(|o| matches!(o, Other::Newer | Other::Both));
    env.offer(&dir, act, other);
    open(env, dir, false)
}

/// Copies the project from the sender and opens the copy.
fn bring(act: &Activity, env: &dyn Continuation) -> Outcome {
    match env.paired(&act.device_id) {
        Ok(true) => match env.pull(act) {
            Ok(dir) => open(env, dir, true),
            Err(PullError::Failed(e)) if e == crate::import::ALREADY_HERE => match env.local(act) {
                Some(dir) => open(env, dir, false),
                None => Outcome::Failed(e),
            },
            Err(PullError::Unreachable) => {
                let m = unreachable_message(&act.device_name);
                env.tell(&m);
                Outcome::Failed(m)
            }
            // Your Devices already shows the failed copy with Try Again.
            Err(PullError::Failed(e)) => Outcome::Failed(e),
        },
        Ok(false) => {
            env.tell(&not_paired_message(&act.device_name));
            Outcome::NotPaired
        }
        Err(e) => {
            env.tell(&e);
            Outcome::Failed(e)
        }
    }
}

pub fn parse_identity(stdout: &[u8]) -> Option<(String, String)> {
    let line = std::str::from_utf8(stdout).ok()?.lines().next()?;
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v["ok"] != true {
        return None;
    }
    let id = v["device_id"].as_str().filter(|s| link_device_id(s))?;
    let name = v["device_name"]
        .as_str()
        .map(readable_text)
        .filter(|s| !s.is_empty());
    Some((id.to_owned(), name.unwrap_or_else(|| "Mac".to_owned())))
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;

    use serde_json::json;
    use tauri::Manager;

    use super::{Activity, Continuation, Offer, Other, PullError};
    use crate::core::{Core, lock};

    const PAIRED_WAIT: Duration = Duration::from_secs(10);

    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
    // Advertising waits on the helper off the main thread, so a stop can overtake it; the main
    // thread drops any change whose generation is no longer the latest.
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    static CURRENT: Mutex<Option<(usize, usize)>> = Mutex::new(None);
    static ADVERTISED: Mutex<Option<(PathBuf, Activity)>> = Mutex::new(None);
    static IDENTITY: Mutex<Option<(String, String)>> = Mutex::new(None);

    pub fn install(app: &tauri::AppHandle) {
        let _ = APP.set(app.clone());
        unsafe { crate::objc::install_continue_hook(continued) };
    }

    fn continued(kind: &str, info: Vec<(String, String)>) -> bool {
        if kind != super::ACTIVITY_TYPE {
            return false;
        }
        let Some(core) = APP
            .get()
            .and_then(|a| a.try_state::<Arc<Core>>())
            .map(|c| c.inner().clone())
        else {
            return false;
        };
        std::thread::spawn(move || match Activity::from_user_info(&info) {
            Ok(act) => {
                let outcome = super::continue_activity(&act, &Here(core));
                tracing::info!(?outcome, "handoff: continued");
            }
            Err(e) => {
                tracing::warn!("handoff: {e}");
                Here(core).tell(&e);
            }
        });
        true
    }

    struct Here(Arc<Core>);

    impl Continuation for Here {
        fn local(&self, act: &Activity) -> Option<PathBuf> {
            super::find_local(&self.0.projects_dir(), act)
        }

        fn paired(&self, device_id: &str) -> Result<bool, String> {
            self.0.link().paired(device_id, PAIRED_WAIT)
        }

        fn pull(&self, act: &Activity) -> Result<PathBuf, PullError> {
            if let Err(e) = self.0.show_window("library", true) {
                tracing::warn!("show the Library: {e}");
            }
            self.0.emit("link-show", json!({}));
            let link = self.0.link();
            if let Err(e) = link.pull_as(&act.device_id, &act.project_id, Some(&act.title)) {
                self.tell(&e);
                return Err(PullError::Failed(e));
            }
            link.wait_pull(&act.project_id)
                .map_err(|(code, message)| super::pull_error(&code, message))
        }

        fn offer(&self, dir: &Path, act: &Activity, other: Option<Other>) {
            *lock(&self.0.editor.offer) = other.map(|other| Offer {
                dir: dir.to_path_buf(),
                act: act.clone(),
                other,
            });
        }

        fn open(&self, dir: &Path) -> Result<(), String> {
            self.0.editor_open(dir).map(|_| ())
        }

        fn tell(&self, message: &str) {
            if let Err(e) = self.0.show_window("library", true) {
                tracing::warn!("show the Library: {e}");
            }
            self.0.emit("link-show", json!({ "error": message }));
        }
    }

    fn identity(core: &Core) -> Option<(String, String)> {
        if let Some(v) = lock(&IDENTITY).clone() {
            return Some(v);
        }
        let helper = sc_helpers::locate(sc_helpers::HelperKind::Companion)
            .map_err(|e| tracing::warn!("handoff: sc-companion: {e}"))
            .ok()?;
        let out = std::process::Command::new(helper)
            .arg("identity")
            .arg("--state-dir")
            .arg(crate::link::state_dir(&core.data_dir))
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .map_err(|e| tracing::warn!("handoff: identity: {e}"))
            .ok()?;
        let id = super::parse_identity(&out.stdout)?;
        *lock(&IDENTITY) = Some(id.clone());
        Some(id)
    }

    impl Core {
        pub fn handoff_advertise(
            self: &Arc<Self>,
            dir: &Path,
            project: &sc_core::project::ProjectV1,
        ) {
            let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
            let core = self.clone();
            let dir = dir.to_path_buf();
            let project = project.clone();
            std::thread::spawn(move || {
                let Some((id, name)) = identity(&core) else {
                    return;
                };
                if let Some(act) = Activity::for_project(&dir, &project, &id, &name) {
                    {
                        let mut advertised = lock(&ADVERTISED);
                        if GENERATION.load(Ordering::SeqCst) != generation {
                            return;
                        }
                        *advertised = Some((dir, act.clone()));
                    }
                    core.handoff_set(generation, Some(act));
                }
            });
        }

        /// Tells the other devices when the open project was changed, after a save.
        pub fn handoff_saved(&self, dir: &Path) {
            let info = {
                let mut advertised = lock(&ADVERTISED);
                let Some((_, act)) = advertised.as_mut().filter(|(d, _)| d == dir) else {
                    return;
                };
                let edited = sc_core::edited::read(dir);
                if act.edited == edited {
                    return;
                }
                act.edited = edited;
                act.user_info()
            };
            let run = self.app.run_on_main_thread(move || {
                if let Some((activity, _)) = *lock(&CURRENT) {
                    unsafe { crate::objc::user_activity_update(activity, &info) };
                }
            });
            if let Err(e) = run {
                tracing::warn!("handoff: {e}");
            }
        }

        /// Copies the other device's version next to the one that is open, and opens it.
        pub fn handoff_take_offer(self: &Arc<Self>) {
            let Some(offer) = lock(&self.editor.offer).take() else {
                return;
            };
            let core = self.clone();
            std::thread::spawn(move || {
                let outcome = super::bring(&offer.act, &Here(core));
                tracing::info!(?outcome, "handoff: the other copy");
            });
        }

        pub fn handoff_stop(&self) {
            let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
            *lock(&ADVERTISED) = None;
            self.handoff_set(generation, None);
        }

        fn handoff_set(&self, generation: u64, act: Option<Activity>) {
            let window = self
                .app
                .get_webview_window("editor")
                .and_then(|w| w.ns_window().ok())
                .map_or(0, |w| w as usize);
            let run = self.app.run_on_main_thread(move || {
                if GENERATION.load(Ordering::SeqCst) != generation {
                    return;
                }
                let mut current = lock(&CURRENT);
                if let Some((activity, attached)) = current.take() {
                    unsafe { crate::objc::user_activity_stop(activity, attached) };
                }
                if let Some(act) = act {
                    let activity = unsafe {
                        crate::objc::user_activity_start(
                            super::ACTIVITY_TYPE,
                            &act.title,
                            &act.user_info(),
                            window,
                        )
                    };
                    if activity != 0 {
                        *current = Some((activity, window));
                    }
                }
            });
            if let Err(e) = run {
                tracing::warn!("handoff: {e}");
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::install;

#[cfg(not(target_os = "macos"))]
pub fn install(_app: &tauri::AppHandle) {}

#[cfg(not(target_os = "macos"))]
impl Core {
    pub fn handoff_advertise(
        self: &std::sync::Arc<Self>,
        _dir: &Path,
        _project: &sc_core::project::ProjectV1,
    ) {
    }

    pub fn handoff_saved(&self, _dir: &Path) {}

    pub fn handoff_take_offer(self: &std::sync::Arc<Self>) {}

    pub fn handoff_stop(&self) {}
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use sc_core::project::ProjectState;
    use serde_json::json;

    use super::*;

    const MAC: &str = "89abcdef00112233445566778899aabb";
    const PHONE: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90";

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tmp() -> Tmp {
        let d = std::env::temp_dir().join(format!("sc-handoff-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(&d).expect("tmp");
        Tmp(d)
    }

    fn project(id: &str, title: &str, from: Option<&str>) -> ProjectV1 {
        let mut p = ProjectV1::new_recording(
            id.into(),
            title.into(),
            "2026-12-03T10:00:00-08:00".into(),
            "0.1.0".into(),
            sc_core::time::ClockKind::MachHost,
        );
        p.state = ProjectState::Finalized;
        if let Some(f) = from {
            p.extra.insert(
                "imported_from".into(),
                json!({ "device_id": PHONE, "project_id": f, "rev": "r1" }),
            );
        }
        p
    }

    fn save(library: &Path, folder: &str, p: &ProjectV1) -> PathBuf {
        let dir = library.join(folder);
        std::fs::create_dir_all(&dir).expect("dir");
        p.save(&dir).expect("save");
        dir
    }

    fn info(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn phone_activity() -> Activity {
        Activity::from_user_info(&info(&[
            ("project_id", "phone-take-1"),
            ("folder", "2026-12-01 08.30.00 Bike ride.sc"),
            ("title", "Bike ride"),
            ("device_id", PHONE),
            ("device_name", "My iPhone"),
        ]))
        .expect("parses")
    }

    #[test]
    fn the_user_info_round_trips_with_exactly_the_contract_keys() {
        let p = project(
            "0f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b",
            "Demo",
            Some("phone-take-1"),
        );
        let dir = Path::new("/Users/me/Movies/simple-capture/2026-12-03 10.00.00 Demo.sc");
        let act = Activity::for_project(dir, &p, MAC, "Ada’s MacBook Air").expect("activity");
        let pairs = act.user_info();
        assert_eq!(
            pairs,
            vec![
                (
                    "project_id",
                    "0f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b".to_owned()
                ),
                ("folder", "2026-12-03 10.00.00 Demo.sc".to_owned()),
                ("title", "Demo".to_owned()),
                ("device_id", MAC.to_owned()),
                ("device_name", "Ada’s MacBook Air".to_owned()),
            ]
        );
        let back = Activity::from_user_info(
            &pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect::<Vec<_>>(),
        )
        .expect("parses");
        assert_eq!(back, act);

        let untitled = project("abc", "", None);
        let act = Activity::for_project(Path::new("/x/Untitled.sc"), &untitled, MAC, "Mac")
            .expect("activity");
        assert_eq!(
            act.title, "Untitled",
            "the folder names an untitled project"
        );
        assert!(
            Activity::for_project(
                Path::new("/x/a.sc"),
                &project("../x", "t", None),
                MAC,
                "Mac"
            )
            .is_none(),
            "an id the link can't copy is not advertised"
        );
        assert!(Activity::for_project(Path::new("/x/a.sc"), &untitled, "not-hex", "Mac").is_none());
    }

    #[test]
    fn a_continued_user_info_is_checked() {
        let act = phone_activity();
        assert_eq!(act.title, "Bike ride");
        assert_eq!(
            act.folder.as_deref(),
            Some("2026-12-01 08.30.00 Bike ride.sc")
        );

        let lax = Activity::from_user_info(&info(&[
            ("project_id", "p1"),
            ("device_id", PHONE),
            ("folder", "../../etc.sc"),
            ("title", "  \u{7}  "),
            ("device_name", ""),
            ("extra", "ignored"),
        ]))
        .expect("parses");
        assert_eq!(lax.folder, None, "a path is not a folder name");
        assert_eq!(lax.title, "this project");
        assert_eq!(lax.device_name, "the other device");
        let long = "é".repeat(400);
        let cut = Activity::from_user_info(&info(&[
            ("project_id", "p1"),
            ("device_id", PHONE),
            ("title", &long),
        ]))
        .expect("parses");
        assert!(cut.title.len() <= TEXT_MAX && cut.title.chars().all(|c| c == 'é'));

        for bad in [
            info(&[("device_id", PHONE)]),
            info(&[("project_id", "a/b"), ("device_id", PHONE)]),
            info(&[("project_id", &"x".repeat(65)), ("device_id", PHONE)]),
            info(&[("project_id", "p1")]),
            info(&[("project_id", "p1"), ("device_id", "A1B2C3D4E5F60718")]),
            info(&[("project_id", "p1"), ("device_id", "abc")]),
        ] {
            assert!(Activity::from_user_info(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_library_copy_is_found_by_id_then_by_where_it_came_from() {
        let lib = tmp();
        let act = phone_activity();
        assert_eq!(find_local(&lib.0, &act), None);

        save(
            &lib.0,
            "2026-12-01 Other.sc",
            &project("other", "Other", None),
        );
        let imported = save(
            &lib.0,
            "2026-12-02 Bike ride.sc",
            &project("mac-copy", "Bike ride", Some("phone-take-1")),
        );
        assert_eq!(
            find_local(&lib.0, &act),
            Some(imported),
            "a copy made from it"
        );
        let newer = save(
            &lib.0,
            "2026-12-03 Bike ride.sc",
            &project("mac-copy-2", "Bike ride", Some("phone-take-1")),
        );
        assert_eq!(
            find_local(&lib.0, &act),
            Some(newer),
            "the newest of equal copies"
        );
        let named = save(
            &lib.0,
            "2026-12-01 08.30.00 Bike ride.sc",
            &project("mac-copy-3", "Bike ride", Some("phone-take-1")),
        );
        assert_eq!(
            find_local(&lib.0, &act),
            Some(named),
            "the advertised folder name first"
        );
        let same = save(
            &lib.0,
            "2026-11-30 Bike ride.sc",
            &project("phone-take-1", "Bike ride", None),
        );
        assert_eq!(
            find_local(&lib.0, &act),
            Some(same.clone()),
            "the same id first"
        );
        save(
            &lib.0.join(crate::library::INCOMING),
            "2026-12-04 Bike ride.sc",
            &project("phone-take-1", "x", None),
        );
        let mut act = act;
        let taken = |at, base: i64| {
            let mut p = project("mac-copy-4", "Bike ride", Some("phone-take-1"));
            p.extra["imported_from"]["edited_at"] = base.into();
            let dir = save(&lib.0, "2026-10-01 Bike ride.sc", &p);
            let file = dir.join("project.json");
            let mut v: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            v["edited"]["at"] = serde_json::json!(at);
            std::fs::write(&file, v.to_string()).unwrap();
            dir
        };
        let copy = taken(9_000, 5_000);
        act.edited = Some(sc_core::edited::Edit {
            at: 5_000,
            base: None,
        });
        assert_eq!(
            find_local(&lib.0, &act),
            Some(copy),
            "the copy taken from this very version, edited here since"
        );
        act.edited = None;
        assert_eq!(
            find_local(&lib.0, &act),
            Some(same),
            "never a half-landed copy"
        );
    }

    #[test]
    fn the_time_of_the_last_change_travels_and_a_newer_copy_is_offered() {
        let lib = tmp();
        let p = project("phone-take-1", "Bike ride", None);
        let dir = save(&lib.0, "2026-12-01 08.30.00 Bike ride.sc", &p);
        let mut act = Activity::for_project(&dir, &p, PHONE, "My iPhone").expect("activity");
        let here = act.edited.expect("a saved project has a time");
        act.edited = Some(Edit {
            at: here.at + 5,
            base: Some(here.at),
        });
        let sent: Vec<(String, String)> = act
            .user_info()
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        assert_eq!(Activity::from_user_info(&sent).expect("parses"), act);

        let open = |act: &Activity| {
            let env = Fake::new(dir.to_str(), Ok(true), Err("unused"));
            let outcome = continue_activity(act, &env);
            assert_eq!(outcome, Outcome::Opened(dir.clone()));
            env.log()
        };
        let opened = format!("open {}", dir.display());
        assert_eq!(open(&act), ["local", "offer Newer", opened.as_str()]);
        act.edited = Some(here);
        assert_eq!(open(&act), ["local", opened.as_str()], "the same");
        act.edited = None;
        assert_eq!(
            open(&act),
            ["local", opened.as_str()],
            "an older version doesn't say"
        );
    }

    struct Fake {
        local: RefCell<Vec<Option<PathBuf>>>,
        paired: Result<bool, String>,
        pull: Result<PathBuf, PullError>,
        log: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(local: Option<&str>, paired: Result<bool, &str>, pull: Result<&str, &str>) -> Fake {
            Fake {
                local: RefCell::new(vec![local.map(PathBuf::from)]),
                paired: paired.map_err(str::to_owned),
                pull: pull
                    .map(PathBuf::from)
                    .map_err(|e| PullError::Failed(e.to_owned())),
                log: RefCell::new(Vec::new()),
            }
        }

        fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl Continuation for Fake {
        fn offer(&self, _dir: &Path, _act: &Activity, other: Option<Other>) {
            if let Some(o) = other {
                self.log.borrow_mut().push(format!("offer {o:?}"));
            }
        }

        fn local(&self, _act: &Activity) -> Option<PathBuf> {
            self.log.borrow_mut().push("local".into());
            let mut l = self.local.borrow_mut();
            if l.len() > 1 {
                l.remove(0)
            } else {
                l[0].clone()
            }
        }

        fn paired(&self, device_id: &str) -> Result<bool, String> {
            self.log.borrow_mut().push(format!("paired {device_id}"));
            self.paired.clone()
        }

        fn pull(&self, act: &Activity) -> Result<PathBuf, PullError> {
            self.log
                .borrow_mut()
                .push(format!("pull {} {}", act.device_id, act.project_id));
            self.pull.clone()
        }

        fn open(&self, dir: &Path) -> Result<(), String> {
            self.log
                .borrow_mut()
                .push(format!("open {}", dir.display()));
            if dir.ends_with("busy.sc") {
                return Err("this recording is still in progress".into());
            }
            Ok(())
        }

        fn tell(&self, message: &str) {
            self.log.borrow_mut().push(format!("tell {message}"));
        }
    }

    #[test]
    fn a_project_in_the_library_opens_without_asking_the_link() {
        let f = Fake::new(Some("/lib/a.sc"), Ok(true), Ok("/lib/b.sc"));
        assert_eq!(
            continue_activity(&phone_activity(), &f),
            Outcome::Opened("/lib/a.sc".into())
        );
        assert_eq!(f.log(), ["local", "open /lib/a.sc"]);

        let f = Fake::new(Some("/lib/busy.sc"), Ok(true), Ok("/lib/b.sc"));
        assert!(matches!(
            continue_activity(&phone_activity(), &f),
            Outcome::Failed(_)
        ));
        assert_eq!(f.log()[2], "tell this recording is still in progress");
    }

    #[test]
    fn a_paired_sender_is_copied_from_then_opened() {
        let f = Fake::new(None, Ok(true), Ok("/lib/landed.sc"));
        assert_eq!(
            continue_activity(&phone_activity(), &f),
            Outcome::Copied("/lib/landed.sc".into())
        );
        assert_eq!(
            f.log(),
            [
                "local".to_owned(),
                format!("paired {PHONE}"),
                format!("pull {PHONE} phone-take-1"),
                "open /lib/landed.sc".to_owned()
            ]
        );

        let f = Fake::new(None, Ok(true), Err("My iPhone is not on the network"));
        assert_eq!(
            continue_activity(&phone_activity(), &f),
            Outcome::Failed("My iPhone is not on the network".into())
        );
        assert!(
            !f.log()
                .iter()
                .any(|l| l.starts_with("open") || l.starts_with("tell")),
            "Your Devices shows the failed copy itself"
        );

        let mut f = Fake::new(None, Ok(true), Ok("/lib/x.sc"));
        f.pull = Err(pull_error(
            "offline",
            "My iPhone is not on the network".into(),
        ));
        assert_eq!(
            continue_activity(&phone_activity(), &f),
            Outcome::Failed(
                "Open simple-capture on My iPhone and turn on Your Devices, then try again.".into()
            )
        );
        assert_eq!(
            f.log().last().map(String::as_str),
            Some("tell Open simple-capture on My iPhone and turn on Your Devices, then try again."),
            "ADR-082: an unreachable sender gets a message saying what to do"
        );
        assert_eq!(pull_error("background", "x".into()), PullError::Unreachable);
        assert_eq!(
            pull_error("busy", "x".into()),
            PullError::Failed("x".into())
        );

        let f = Fake::new(None, Ok(true), Err(crate::import::ALREADY_HERE));
        f.local.borrow_mut().push(Some("/lib/there.sc".into()));
        assert_eq!(
            continue_activity(&phone_activity(), &f),
            Outcome::Opened("/lib/there.sc".into()),
            "landed meanwhile: open it, never a second copy"
        );
    }

    #[test]
    fn an_unpaired_sender_gets_a_message_and_nothing_is_copied() {
        let f = Fake::new(None, Ok(false), Ok("/lib/x.sc"));
        assert_eq!(continue_activity(&phone_activity(), &f), Outcome::NotPaired);
        assert_eq!(
            f.log().last().map(String::as_str),
            Some("tell Pair My iPhone in Your Devices to continue its projects here.")
        );
        assert!(!f.log().iter().any(|l| l.starts_with("pull")));

        let f = Fake::new(
            None,
            Err("The device link did not answer."),
            Ok("/lib/x.sc"),
        );
        assert_eq!(
            continue_activity(&phone_activity(), &f),
            Outcome::Failed("The device link did not answer.".into())
        );
        assert_eq!(
            f.log().last().map(String::as_str),
            Some("tell The device link did not answer.")
        );
    }

    #[test]
    fn the_identity_line_is_read_and_checked() {
        let line =
            format!("{{\"ok\":true,\"device_id\":\"{MAC}\",\"device_name\":\"Ada’s Mac\"}}\n");
        assert_eq!(
            parse_identity(line.as_bytes()),
            Some((MAC.to_owned(), "Ada’s Mac".to_owned()))
        );
        assert_eq!(
            parse_identity(br#"{"ok":false,"code":"internal","message":"x"}"#),
            None
        );
        assert_eq!(
            parse_identity(br#"{"ok":true,"device_id":"nope","device_name":"x"}"#),
            None
        );
        assert_eq!(parse_identity(b"garbage"), None);
    }

    #[test]
    fn the_bundle_declares_the_activity_type() {
        let plist = include_str!("../macos/Info.bundle.plist").replace("\r\n", "\n");
        let want = format!(
            "<key>NSUserActivityTypes</key>\n    <array>\n        <string>{ACTIVITY_TYPE}</string>\n    </array>"
        );
        assert!(
            plist.contains(&want),
            "Info.bundle.plist lacks NSUserActivityTypes"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_built_helper_names_this_mac_once_without_a_key() {
        let Ok(companion) = sc_helpers::locate(sc_helpers::HelperKind::Companion) else {
            eprintln!("skipped: sc-companion is not built");
            return;
        };
        let state = tmp();
        let run = || {
            let out = std::process::Command::new(&companion)
                .arg("identity")
                .arg("--state-dir")
                .arg(&state.0)
                .output()
                .expect("run sc-companion identity");
            parse_identity(&out.stdout).expect("an identity line")
        };
        let (id, name) = run();
        assert_eq!(id.len(), 32);
        assert!(!name.is_empty());
        assert_eq!(run().0, id, "made once");
        assert_eq!(
            std::fs::read_to_string(state.0.join("device_id"))
                .expect("device_id")
                .trim(),
            id,
            "the id the link uses"
        );
        assert!(!state.0.join("link_key").exists());
    }
}
