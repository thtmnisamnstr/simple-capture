use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::json;

use super::*;

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let d = std::env::temp_dir().join(format!("sc-cloud-{}", crate::ids::new_id()));
        for part in ["mac", "phone", "drive"] {
            std::fs::create_dir_all(d.join(part)).expect("scratch");
        }
        Tmp(d)
    }

    fn at(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }

    fn drive(&self) -> Folder {
        Folder(self.at("drive"))
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const NOW: i64 = 1_800_000_000;

fn phone() -> Device {
    Device {
        id: "phone-1".into(),
        name: "Phone".into(),
    }
}

fn mac() -> Device {
    Device {
        id: "mac-1".into(),
        name: "Mac".into(),
    }
}

fn project(library: &Path, id: &str, frames: &[u8]) -> PathBuf {
    let dir = library.join(format!("2026-11-30 09.05.07 {id}.sc"));
    std::fs::create_dir_all(dir.join("tracks")).expect("tracks");
    let mut p = ProjectV1::new_recording(
        id.into(),
        "Walk".into(),
        "2026-11-30T09:05:07-08:00".into(),
        "0.2.0".into(),
        crate::time::ClockKind::MachHost,
    );
    p.state = ProjectState::Finalized;
    p.recording.start_host_ns = 1_000;
    p.recording.stop_host_ns = Some(2_000_001_000);
    p.recording.tracks.push(
        serde_json::from_value(json!({
            "id": "screen-000", "kind": "screen", "file": "tracks/screen-000.mov",
            "container": "mov_fragmented", "codec": "hevc", "first_sample_offset_ns": 0,
            "duration_ns": 2_000_000_000_i64, "fragment_interval_s": 1.0,
            "health": { "frames": 60, "dropped": 0, "writer_not_ready": 0, "gaps": [] }
        }))
        .expect("track"),
    );
    p.save(&dir).expect("save");
    std::fs::write(dir.join("tracks/screen-000.mov"), frames).expect("track file");
    dir
}

fn send(t: &Tmp, dir: &Path, from: &Device, now: i64) -> Result<String, String> {
    put(
        &t.drive(),
        dir,
        dir.parent().expect("library"),
        from,
        now,
        &mut |_, _| true,
    )
}

fn add(drive: &dyn Drive, name: &str, library: &Path) -> Result<Landed, String> {
    take(
        drive,
        name,
        library,
        &AtomicBool::new(false),
        &mut |_, _| true,
    )
}

fn empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none())
}

fn edit_item(t: &Tmp, name: &str, f: impl FnOnce(&mut serde_json::Value)) {
    let file = t.at("drive").join(OUTBOX).join(name).join(ITEM);
    let mut v = serde_json::from_slice(&std::fs::read(&file).expect("item")).expect("json");
    f(&mut v);
    std::fs::write(&file, v.to_string()).expect("write");
}

#[test]
fn a_copy_crosses_whole_and_is_known_on_both_sides() {
    let t = Tmp::new();
    let dir = project(&t.at("phone"), "p1", b"frames");
    std::fs::create_dir_all(dir.join("thumbs")).expect("thumbs");
    std::fs::write(dir.join("thumbs/a.jpg"), b"x").expect("thumb");
    let rev = crate::landing::rev(&dir).expect("rev");
    let name = send(&t, &dir, &phone(), NOW).expect("put");
    assert!(empty(&t.at("phone").join(INCOMING)), "nothing stays staged");

    let here = list(&t.drive(), &mac(), &t.at("mac")).expect("list");
    assert_eq!(here.len(), 1);
    let e = &here[0];
    assert_eq!((e.name.as_str(), e.title.as_str()), (name.as_str(), "Walk"));
    assert_eq!(e.device_name, "Phone");
    assert!(!e.mine && !e.in_library && e.usable);
    assert_eq!((e.here_bytes, e.sent_bytes), (e.bytes, e.bytes));
    assert_eq!(e.duration_ns, Some(2_000_000_000));

    let landed = add(&t.drive(), &name, &t.at("mac")).expect("take");
    assert!(!landed.already);
    assert_eq!(
        std::fs::read(landed.dir.join("tracks/screen-000.mov")).expect("track"),
        b"frames"
    );
    assert!(!landed.dir.join("thumbs").exists());
    let p = ProjectV1::load(&landed.dir).expect("load");
    assert_eq!(
        p.extra.get(crate::landing::IMPORTED_FROM),
        Some(&json!({
            "device_id": "phone-1", "project_id": "p1", "rev": rev,
            "edited_at": crate::edited::read(&dir).expect("time").at,
        }))
    );
    assert!(empty(&t.at("mac").join(INCOMING)));

    let left = list(&t.drive(), &mac(), &t.at("mac")).expect("list");
    assert!(left.is_empty(), "an added copy leaves iCloud");
    assert_eq!(add(&t.drive(), &name, &t.at("mac")), Err(GONE.into()));

    assert_eq!(send(&t, &dir, &phone(), NOW).expect("put"), name);
    assert!(list(&t.drive(), &mac(), &t.at("mac")).expect("list")[0].in_library);
    let own = &list(&t.drive(), &phone(), &t.at("phone")).expect("list")[0];
    assert!(own.mine && own.in_library);
    let again = add(&t.drive(), &name, &t.at("mac")).expect("take");
    assert!(again.already);
    assert_eq!(again.dir, landed.dir);
}

#[test]
fn the_list_says_which_copy_was_changed_later() {
    let t = Tmp::new();
    let dir = project(&t.at("phone"), "p1", b"frames");
    let first = send(&t, &dir, &phone(), NOW).expect("put");
    let seen = |t: &Tmp| {
        let l = list(&t.drive(), &mac(), &t.at("mac")).expect("list");
        (l[0].name.clone(), l[0].other)
    };
    assert_eq!(seen(&t), (first.clone(), None), "nothing here to compare");
    let landed = add(&t.drive(), &first, &t.at("mac")).expect("take").dir;
    let retitle = |dir: &Path, title: &str| {
        let mut p = ProjectV1::load(dir).expect("load");
        p.title = title.into();
        p.save(dir).expect("save");
    };
    retitle(&dir, "Run");
    let second = send(&t, &dir, &phone(), NOW + 1).expect("put");
    assert_eq!(seen(&t), (second.clone(), Some(Other::Newer)));
    retitle(&landed, "Hike");
    assert_eq!(seen(&t), (second.clone(), Some(Other::Both)));
    edit_item(&t, &second, |v| {
        v.as_object_mut().expect("object").remove("edited");
    });
    assert_eq!(seen(&t), (second, None), "from a version that doesn't say");
}

#[test]
fn it_works_the_other_way_too() {
    let t = Tmp::new();
    let dir = project(&t.at("mac"), "p1", b"frames");
    let name = send(&t, &dir, &mac(), NOW).expect("put");
    let landed = add(&t.drive(), &name, &t.at("phone")).expect("take");
    assert_eq!(landed.id, "p1");
    let back = send(&t, &landed.dir, &phone(), NOW).expect("put back");
    let home = add(&t.drive(), &back, &t.at("mac")).expect("take back");
    assert!(
        home.already,
        "an unchanged copy that comes home adds nothing"
    );
    assert_eq!(home.dir, dir);
}

#[test]
fn the_same_content_is_copied_once_and_an_edit_replaces_the_older_copy() {
    let t = Tmp::new();
    let dir = project(&t.at("phone"), "p1", b"frames");
    let first = send(&t, &dir, &phone(), NOW).expect("put");
    assert_eq!(send(&t, &dir, &phone(), NOW + 5).expect("again"), first);
    let theirs = project(&t.at("mac"), "p1", b"other");
    let other = send(&t, &theirs, &mac(), NOW + 6).expect("mac");
    let mut p = ProjectV1::load(&dir).expect("load");
    p.title = "Run".into();
    p.save(&dir).expect("save");
    let second = send(&t, &dir, &phone(), NOW + 9).expect("edited");
    assert_ne!(first, second);
    let names: Vec<String> = list(&t.drive(), &phone(), &t.at("phone"))
        .expect("list")
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, [second, other], "another device's copy stays");
}

#[test]
fn a_damaged_copy_is_never_added() {
    let t = Tmp::new();
    let name = send(&t, &project(&t.at("phone"), "p1", b"frames"), &phone(), NOW).expect("put");
    let track = file_in(
        &t.at("drive").join(OUTBOX).join(&name),
        "tracks/screen-000.mov",
    );
    std::fs::write(&track, b"fromes").expect("damage");
    let e = add(&t.drive(), &name, &t.at("mac")).expect_err("damaged");
    assert!(e.contains("did not arrive whole"), "{e}");
    assert!(empty(&t.at("mac").join(INCOMING)));
    assert!(crate::library::list(&t.at("mac")).is_empty());
}

#[test]
fn a_list_that_points_outside_or_is_newer_is_refused() {
    for (path, message) in [
        ("../../evil", "can't be read"),
        ("/etc/evil", "can't be read"),
        ("tracks/.hidden", "can't be read"),
        ("tracks\\evil", "can't be read"),
        ("PROJECT.JSON", "can't be read"),
    ] {
        let t = Tmp::new();
        let name = send(&t, &project(&t.at("phone"), "p1", b"f"), &phone(), NOW).expect("put");
        edit_item(&t, &name, |v| {
            v["files"]
                .as_array_mut()
                .expect("files")
                .push(json!({ "path": path, "bytes": 1, "sha256": "00" }));
        });
        let e = add(&t.drive(), &name, &t.at("mac")).expect_err(path);
        assert!(e.contains(message), "{path}: {e}");
        let listed = &list(&t.drive(), &mac(), &t.at("mac")).expect("list")[0];
        assert!(!listed.usable && listed.problem.is_some(), "{path}");
    }
    let t = Tmp::new();
    let name = send(&t, &project(&t.at("phone"), "p1", b"f"), &phone(), NOW).expect("put");
    edit_item(&t, &name, |v| v["v"] = json!(2));
    assert_eq!(
        add(&t.drive(), &name, &t.at("mac")).expect_err("newer"),
        NEWER
    );
    assert!(add(&t.drive(), "../x", &t.at("mac")).is_err());
    assert!(remove(&t.drive(), "..").is_err());
}

#[test]
fn unknown_fields_of_the_same_version_are_read_past() {
    let t = Tmp::new();
    let name = send(&t, &project(&t.at("phone"), "p1", b"f"), &phone(), NOW).expect("put");
    edit_item(&t, &name, |v| v["later"] = json!({ "x": 1 }));
    add(&t.drive(), &name, &t.at("mac")).expect("take");
}

#[test]
fn old_copies_of_this_device_expire_and_others_stay() {
    let t = Tmp::new();
    let old = project(&t.at("phone"), "old", b"1");
    let new = project(&t.at("phone"), "new", b"2");
    let theirs = project(&t.at("mac"), "theirs", b"3");
    send(&t, &old, &phone(), NOW).expect("old");
    let kept = send(&t, &new, &phone(), NOW + 10).expect("new");
    let other = send(&t, &theirs, &mac(), NOW).expect("theirs");
    assert_eq!(expire(&t.drive(), &phone(), NOW + KEPT_S + 1), 1);
    let names: Vec<String> = list(&t.drive(), &phone(), &t.at("phone"))
        .expect("list")
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, [kept.clone(), other]);
    remove(&t.drive(), &kept).expect("remove");
    remove(&t.drive(), &kept).expect("a copy that is gone already");
    assert!(new.exists(), "the Library keeps the recording");
}

#[test]
fn a_recording_in_progress_or_with_missing_files_is_not_copied() {
    let t = Tmp::new();
    let dir = project(&t.at("phone"), "p1", b"frames");
    std::fs::remove_file(dir.join("tracks/screen-000.mov")).expect("remove");
    let e = send(&t, &dir, &phone(), NOW).expect_err("missing");
    assert!(e.contains("missing files"), "{e}");
    let dir = project(&t.at("phone"), "p2", b"frames");
    let mut p = ProjectV1::load(&dir).expect("load");
    p.state = ProjectState::Recording;
    p.save(&dir).expect("save");
    let e = send(&t, &dir, &phone(), NOW).expect_err("recording");
    assert!(e.contains("still in progress"), "{e}");
    assert!(empty(&t.at("phone").join(INCOMING)));
    assert!(
        list(&t.drive(), &phone(), &t.at("phone"))
            .expect("list")
            .is_empty()
    );
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let t = Tmp::new();
    let dir = project(&t.at("phone"), "p1", b"frames");
    let stopped = put(
        &t.drive(),
        &dir,
        &t.at("phone"),
        &phone(),
        NOW,
        &mut |done, _| done == 0,
    );
    assert_eq!(stopped.expect_err("cancelled"), CANCELLED);
    assert!(empty(&t.at("phone").join(INCOMING)));
    assert!(empty(&t.at("drive").join(OUTBOX)));
    let name = send(&t, &dir, &phone(), NOW).expect("put");
    let stop = AtomicBool::new(true);
    let e = take(&t.drive(), &name, &t.at("mac"), &stop, &mut |_, _| true).expect_err("stopped");
    assert_eq!(e, CANCELLED);
    assert!(empty(&t.at("mac").join(INCOMING)));
}

/// iCloud: files are elsewhere until they are asked for.
struct Slow {
    inner: Folder,
    asked: Mutex<HashSet<PathBuf>>,
    problem: Option<String>,
}

impl Drive for Slow {
    fn documents(&self) -> Option<PathBuf> {
        self.inner.documents()
    }

    fn state(&self, file: &Path) -> FileState {
        FileState {
            here: if self.asked.lock().expect("asked").contains(file) {
                1.0
            } else {
                0.25
            },
            sent: 1.0,
            problem: self.problem.clone(),
        }
    }

    fn download(&self, file: &Path) -> Result<(), String> {
        self.asked.lock().expect("asked").insert(file.into());
        Ok(())
    }

    fn alone(&self, p: &Path, f: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
        self.inner.alone(p, f)
    }
}

#[test]
fn files_that_are_only_in_icloud_are_asked_for_and_waited_for() {
    let t = Tmp::new();
    let name = send(&t, &project(&t.at("phone"), "p1", b"frames"), &phone(), NOW).expect("put");
    let mut slow = Slow {
        inner: t.drive(),
        asked: Mutex::default(),
        problem: None,
    };
    assert!(
        list(&slow, &mac(), &t.at("mac")).expect("list").is_empty(),
        "its list is on the way"
    );
    let e = &list(&slow, &mac(), &t.at("mac")).expect("list")[0];
    assert!(e.here_bytes > 0 && e.here_bytes < e.bytes);
    assert_eq!(e.sent_bytes, e.bytes);
    let mut seen = Vec::new();
    let landed = take(
        &slow,
        &name,
        &t.at("mac"),
        &AtomicBool::new(false),
        &mut |done, total| {
            seen.push((done, total));
            true
        },
    )
    .expect("take");
    assert!(landed.dir.exists());
    assert_eq!(seen.first().map(|s| s.0 < s.1), Some(true));
    assert_eq!(seen.last().map(|s| s.0 == s.1), Some(true));

    let name = send(&t, &project(&t.at("mac"), "p2", b"frames"), &mac(), NOW).expect("put");
    slow.problem = Some("iCloud is full".into());
    let item = t.at("drive").join(OUTBOX).join(&name).join(ITEM);
    *slow.asked.lock().expect("asked") = HashSet::from([item]);
    assert_eq!(
        add(&slow, &name, &t.at("phone")).expect_err("problem"),
        "iCloud is full"
    );
}

struct Off;

impl Drive for Off {
    fn documents(&self) -> Option<PathBuf> {
        None
    }

    fn state(&self, _: &Path) -> FileState {
        FileState::default()
    }

    fn download(&self, _: &Path) -> Result<(), String> {
        Err(OFF.into())
    }

    fn alone(&self, _: &Path, _: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
        Err(OFF.into())
    }
}

#[test]
fn without_icloud_drive_every_call_says_so() {
    let t = Tmp::new();
    let dir = project(&t.at("phone"), "p1", b"frames");
    let sent = put(&Off, &dir, &t.at("phone"), &phone(), NOW, &mut |_, _| true);
    assert_eq!(sent.expect_err("put"), OFF);
    assert_eq!(list(&Off, &mac(), &t.at("mac")).expect_err("list"), OFF);
    assert_eq!(add(&Off, "p1-x", &t.at("mac")).expect_err("take"), OFF);
    assert_eq!(expire(&Off, &phone(), NOW), 0);
}

fn finished(cloud: &Cloud, library: &Path) -> Outcome {
    for _ in 0..500 {
        let s = cloud.status(library);
        if let (None, Some(last)) = (s.running, s.last) {
            return last;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the copy never finished");
}

#[test]
fn copies_run_one_at_a_time_and_say_how_they_ended() {
    let t = Tmp::new();
    let dir = project(&t.at("phone"), "p1", b"frames");
    let told: Arc<Mutex<Vec<Outcome>>> = Arc::default();
    let into = told.clone();
    let drive = Arc::new(Slow {
        inner: t.drive(),
        asked: Mutex::default(),
        problem: None,
    });
    let cloud = Cloud::new(
        drive.clone(),
        phone(),
        Box::new(move |o| into.lock().expect("told").push(o.clone())),
    );
    assert!(cloud.status(&t.at("phone")).ready);
    cloud.put(dir, t.at("phone")).expect("put");
    let put = finished(&cloud, &t.at("phone"));
    assert!(put.ok, "{put:?}");
    assert_eq!((put.op.as_str(), put.title.as_str()), ("put", "Walk"));

    let mut items = cloud.status(&t.at("phone")).items;
    for _ in 0..5 {
        items = cloud.status(&t.at("phone")).items;
    }
    let name = items[0].name.clone();
    cloud.take(&name, t.at("mac")).expect("take");
    let busy = cloud.take(&name, t.at("mac")).expect_err("busy");
    assert!(busy.contains("still being copied"), "{busy}");
    let took = finished(&cloud, &t.at("mac"));
    assert!(took.ok && took.dir.is_some_and(|d| d.exists()), "added");
    // Told right after `status` says so.
    let mut waits = 0..500;
    while told.lock().expect("told").len() < 2 && waits.next().is_some() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let times = told.lock().expect("told").len();
    assert_eq!(times, 2);

    assert_eq!(cloud.take(&name, t.at("mac")), Err(GONE.into()));
}

#[test]
fn a_cancelled_copy_is_not_an_error() {
    let t = Tmp::new();
    let name = send(&t, &project(&t.at("phone"), "p1", b"f"), &phone(), NOW).expect("put");
    struct Never(Folder);
    impl Drive for Never {
        fn documents(&self) -> Option<PathBuf> {
            self.0.documents()
        }
        fn state(&self, file: &Path) -> FileState {
            FileState {
                here: if file.ends_with(ITEM) { 1.0 } else { 0.0 },
                ..FileState::default()
            }
        }
        fn download(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn alone(&self, p: &Path, f: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
            self.0.alone(p, f)
        }
    }
    let cloud = Cloud::new(Arc::new(Never(t.drive())), mac(), Box::new(|_| {}));
    cloud.take(&name, t.at("mac")).expect("take");
    assert!(cloud.status(&t.at("mac")).running.is_some());
    cloud.cancel();
    let out = finished(&cloud, &t.at("mac"));
    assert!(out.cancelled && !out.ok && out.error.is_none(), "{out:?}");
    assert!(crate::library::list(&t.at("mac")).is_empty());
}
