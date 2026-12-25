use super::*;
use crate::project::TrackKind;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let d = std::env::temp_dir().join(format!("sc-landing-{}", crate::ids::new_id()));
        std::fs::create_dir_all(&d).expect("scratch");
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const CREATED: &str = "2026-11-30T09:05:07-08:00";
const NAME: &str = "2026-11-30 09.05.07 From the phone.sc";

fn project(dir: &Path, id: &str, track_bytes: &[u8]) {
    std::fs::create_dir_all(dir.join("tracks")).expect("tracks");
    let mut p = ProjectV1::new_recording(
        id.into(),
        "From the phone".into(),
        CREATED.into(),
        "0.1.0".into(),
        crate::time::ClockKind::MachHost,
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
    std::fs::write(dir.join("tracks/screen-000.mov"), track_bytes).expect("track file");
}

fn staged(root: &Path, id: &str, track_bytes: &[u8]) -> PathBuf {
    let part = root.join(INCOMING).join(format!("{id}.part"));
    project(&part, id, track_bytes);
    part
}

fn origin(rev: &str) -> Origin {
    Origin {
        device_id: Some("phone-1".into()),
        rev: rev.into(),
    }
}

/// Copies every project file of `src` into `<root>/.sc-incoming/<name>`, as a device link does.
fn copied(src: &Path, root: &Path, name: &str) -> PathBuf {
    let to = root.join(INCOMING).join(name);
    for (rel, from) in project_files(src).expect("files") {
        let dest = to.join(&rel);
        std::fs::create_dir_all(dest.parent().expect("parent")).expect("dirs");
        std::fs::copy(&from, &dest).expect("copy");
    }
    to
}

fn listed(root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(root)
        .expect("root")
        .flatten()
        .map(|e| e.path())
        .filter(|p| crate::folder::is_project_dir(p))
        .collect();
    out.sort();
    out
}

#[test]
fn land_renames_the_staged_folder_into_the_library() {
    let root = Scratch::new();
    let part = staged(&root.0, "p1", b"frames");
    std::fs::write(part.join(MANIFEST), b"{}").expect("manifest");
    let edited = crate::edited::read(&part).expect("time").at;
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(part.join("tracks/screen-000.mov"))
            .expect("meta")
            .ino()
    };
    let landed = land(&part, &root.0, &origin("r1")).expect("landed");
    let dir = root.0.join(NAME);
    assert_eq!(
        landed,
        Landed {
            dir: dir.clone(),
            already: false,
            id: "p1".into(),
            fresh_id: false
        },
        "named like create_project_dir, from the recording's own time"
    );
    assert!(!part.exists(), "the staged folder is gone");
    assert!(!dir.join(MANIFEST).exists());
    assert_eq!(
        std::fs::read(dir.join("tracks/screen-000.mov")).expect("track"),
        b"frames"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let after = std::fs::metadata(dir.join("tracks/screen-000.mov")).expect("meta");
        assert_eq!(
            after.ino(),
            ino,
            "moved by a rename on the same volume, not copied"
        );
    }
    let p = ProjectV1::load(&dir).expect("loads");
    assert_eq!(p.id, "p1");
    assert_eq!(
        p.extra.get(IMPORTED_FROM),
        Some(&json!({
            "device_id": "phone-1", "project_id": "p1", "rev": "r1", "edited_at": edited,
        }))
    );
    assert_eq!(listed(&root.0), [dir], "only the landed project is listed");
}

#[test]
fn land_refuses_a_project_with_a_missing_track() {
    let root = Scratch::new();
    let part = staged(&root.0, "p2", b"frames");
    std::fs::remove_file(part.join("tracks/screen-000.mov")).expect("remove");
    let err = land(&part, &root.0, &origin("r1")).expect_err("missing track");
    assert_eq!(
        err,
        "This recording is missing files: tracks/screen-000.mov"
    );
    assert!(part.is_dir(), "the staged folder is left for a retry");
    assert!(listed(&root.0).is_empty());
}

#[test]
fn a_duplicate_id_is_already_here_or_lands_as_a_fresh_copy() {
    let root = Scratch::new();
    let first = land(&staged(&root.0, "p3", b"take one"), &root.0, &origin("r1"))
        .expect("first copy")
        .dir;

    let again = staged(&root.0, "p3", b"take one");
    let same = land(&again, &root.0, &origin("r1")).expect("same rev");
    assert_eq!(
        same,
        Landed {
            dir: first.clone(),
            already: true,
            id: "p3".into(),
            fresh_id: false
        }
    );
    assert!(again.is_dir(), "the caller deletes the staged folder");
    std::fs::remove_dir_all(&again).expect("clear");

    let edited = staged(&root.0, "p3", b"take two");
    let second = land(&edited, &root.0, &origin("r2")).expect("new rev lands");
    assert!(!second.already && second.fresh_id);
    assert_ne!(second.dir, first, "never overwrites");
    assert_eq!(
        second.dir,
        root.0.join("2026-11-30 09.05.07 From the phone 2.sc")
    );
    let a = ProjectV1::load(&first).expect("first");
    let b = ProjectV1::load(&second.dir).expect("second");
    assert_eq!(a.id, "p3");
    assert_ne!(b.id, "p3", "the copy gets a fresh id");
    assert_eq!(second.id, b.id);
    assert_eq!(b.extra[IMPORTED_FROM]["project_id"], "p3");
    assert_eq!(b.extra[IMPORTED_FROM]["rev"], "r2");
    assert_eq!(
        std::fs::read(first.join("tracks/screen-000.mov")).expect("first track"),
        b"take one",
        "never merges"
    );

    let third = staged(&root.0, "p3", b"take two");
    let counted = land(&third, &root.0, &origin("r2")).expect("the fresh copy counts");
    assert!(counted.already);
    assert_eq!(counted.dir, second.dir);
    assert_eq!(counted.id, b.id);
}

#[test]
fn the_same_id_with_other_content_and_no_rev_gets_a_copy() {
    let root = Scratch::new();
    let own = root.0.join("2026-11-30 09.05.07 Mine.sc");
    project(&own, "p4", b"mine");
    let landed = land(
        &staged(&root.0, "p4", b"edited elsewhere"),
        &root.0,
        &origin("r1"),
    )
    .expect("lands");
    assert!(!landed.already && landed.fresh_id);
    assert_ne!(ProjectV1::load(&landed.dir).expect("copy").id, "p4");
    assert_eq!(ProjectV1::load(&own).expect("own").id, "p4");
}

#[test]
fn the_same_id_and_content_with_no_rev_is_already_here() {
    let root = Scratch::new();
    let own = root.0.join("2026-11-30 09.05.07 Mine.sc");
    project(&own, "p4", b"mine");
    let part = copied(&own, &root.0, "p4.part");
    let landed = land(&part, &root.0, &origin("r1")).expect("lands");
    assert_eq!(
        landed,
        Landed {
            dir: own.clone(),
            already: true,
            id: "p4".into(),
            fresh_id: false
        }
    );
    assert_eq!(listed(&root.0), [own]);
}

#[test]
fn a_project_that_comes_back_with_imported_from_added_is_already_here() {
    let phone = Scratch::new();
    let mac = Scratch::new();
    let own = phone.0.join(NAME);
    project(&own, "p5", b"take");
    let before = std::fs::read(own.join(ProjectV1::FILE_NAME)).expect("json");

    let sent = copied(&own, &mac.0, "p5.part");
    let on_mac = land(&sent, &mac.0, &origin(&rev(&sent).expect("rev"))).expect("to the Mac");
    assert!(!on_mac.already);
    assert!(
        ProjectV1::load(&on_mac.dir)
            .expect("mac copy")
            .extra
            .contains_key(IMPORTED_FROM)
    );

    let back = copied(&on_mac.dir, &phone.0, "p5.part");
    let from_mac = Origin {
        device_id: Some("mac-1".into()),
        rev: rev(&back).expect("rev"),
    };
    let landed = land(&back, &phone.0, &from_mac).expect("back on the phone");
    assert_eq!(
        landed,
        Landed {
            dir: own.clone(),
            already: true,
            id: "p5".into(),
            fresh_id: false
        }
    );
    assert_eq!(listed(&phone.0), std::slice::from_ref(&own), "no duplicate");
    assert_eq!(
        std::fs::read(own.join(ProjectV1::FILE_NAME)).expect("json"),
        before,
        "the phone's own project is untouched"
    );

    let again = copied(&landed.dir, &mac.0, "p5.part");
    let rev_again = rev(&again).expect("rev");
    assert!(
        land(&again, &mac.0, &origin(&rev_again))
            .expect("to the Mac again")
            .already
    );
}

#[test]
fn a_project_edited_on_the_other_device_comes_back_as_a_copy() {
    let phone = Scratch::new();
    let mac = Scratch::new();
    let own = phone.0.join(NAME);
    project(&own, "p6", b"take");
    let sent = copied(&own, &mac.0, "p6.part");
    let on_mac = land(&sent, &mac.0, &origin(&rev(&sent).expect("rev"))).expect("to the Mac");
    std::fs::write(on_mac.dir.join("edit.json"), b"{\"cut\":1}").expect("an edit");

    let back = copied(&on_mac.dir, &phone.0, "p6.part");
    let landed = land(&back, &phone.0, &origin(&rev(&back).expect("rev"))).expect("lands");
    assert!(!landed.already && landed.fresh_id);
    assert_eq!(listed(&phone.0).len(), 2);
}

#[test]
fn a_taken_folder_name_gets_the_next_number() {
    let root = Scratch::new();
    project(&root.0.join(NAME), "other", b"another recording");
    std::fs::create_dir_all(root.0.join("2026-11-30 09.05.07 From the phone 2.sc"))
        .expect("an empty folder");
    let landed = land(&staged(&root.0, "p7", b"take"), &root.0, &origin("r1")).expect("lands");
    assert_eq!(
        landed.dir,
        root.0.join("2026-11-30 09.05.07 From the phone 3.sc")
    );
    assert!(!landed.already && !landed.fresh_id, "a name is not an id");
    assert_eq!(landed.id, "p7");
}

#[test]
fn rev_follows_the_g5_lines() {
    let s = Scratch::new();
    project(&s.0, "p8", b"abc");
    let json = std::fs::read(s.0.join("project.json")).expect("json");
    let lines = format!(
        "project.json\0{}\0{}\ntracks/screen-000.mov\03\0{}\n",
        json.len(),
        crate::sha::sha256_bytes(&json),
        crate::sha::sha256_bytes(b"abc"),
    );
    assert_eq!(
        rev(&s.0).expect("rev"),
        crate::sha::sha256_bytes(lines.as_bytes())
    );
}

#[test]
fn created_at_gives_the_folder_time() {
    let t = created_local(CREATED).expect("parses");
    assert_eq!((t.y, t.mo, t.d, t.h, t.mi, t.s), (2026, 11, 30, 9, 5, 7));
    assert!(created_local("yesterday").is_none());
    assert!(created_local("2026-13-30T09:05:07Z").is_none());
}

/// An original in `mac`, a copy of it in `phone` that was then given `title` and one more file.
fn sent_out_and_edited(mac: &Path, phone: &Path, title: &str) -> (PathBuf, PathBuf) {
    let original = land(&staged(mac, "p1", b"frames"), mac, &origin("r0"))
        .expect("original")
        .dir;
    let mut o = ProjectV1::load(&original).expect("load");
    o.extra.remove(IMPORTED_FROM);
    o.save(&original).expect("save");
    let out = copied(&original, phone, "in.part");
    let copy = land(&out, phone, &origin(&rev(&original).expect("rev")))
        .expect("copy")
        .dir;
    let mut c = ProjectV1::load(&copy).expect("load");
    c.title = title.into();
    c.extra.insert("future_key".into(), json!([1, 2]));
    c.save(&copy).expect("save");
    std::fs::write(copy.join("tracks/camera-take.mov"), b"take").expect("take");
    (original, copy)
}

fn now(f: &mut dyn FnMut()) {
    f();
}

fn to_bin(bin: &Path) -> impl FnOnce(&Path) -> Result<(), String> + '_ {
    move |dir| {
        std::fs::create_dir_all(bin).map_err(|e| e.to_string())?;
        std::fs::rename(dir, bin.join(dir.file_name().expect("name"))).map_err(|e| e.to_string())
    }
}

#[test]
fn sending_back_replaces_an_unchanged_original_and_keeps_it_in_the_bin() {
    let (mac, phone, bin) = (Scratch::new(), Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "From the phone");
    let before = std::fs::read(original.join("project.json")).expect("read");
    let part = copied(&copy, &mac.0, "back");
    let SentBack::Replaced {
        dir,
        already: false,
        rev: new_rev,
    } = land_back(&part, &mac.0, &origin("x"), |_| false, to_bin(&bin.0), now).expect("back")
    else {
        panic!("replaced")
    };
    assert_eq!(dir, original, "the same folder");
    assert_eq!(listed(&mac.0), vec![original.clone()]);
    assert_eq!(new_rev, rev(&dir).expect("rev"));
    let p = ProjectV1::load(&dir).expect("load");
    assert_eq!(p.id, "p1");
    assert!(!p.extra.contains_key(IMPORTED_FROM), "still the original");
    assert_eq!(p.extra["future_key"], json!([1, 2]));
    assert!(dir.join("tracks/camera-take.mov").is_file());
    let kept = bin.0.join(original.file_name().expect("name"));
    assert_eq!(
        std::fs::read(kept.join("project.json")).expect("read"),
        before
    );
    let versions = crate::versions::list(&dir);
    assert!(!versions.is_empty(), "the Mac's own versions stay with it");
    assert_eq!(versions, crate::versions::list(&kept));
}

#[test]
fn a_copy_can_be_sent_back_again_once_it_knows_the_new_rev() {
    let (mac, phone, bin) = (Scratch::new(), Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "First edit");
    let part = copied(&copy, &mac.0, "back");
    let SentBack::Replaced {
        dir, rev: new_rev, ..
    } = land_back(&part, &mac.0, &origin("x"), |_| false, to_bin(&bin.0), now).expect("back")
    else {
        panic!("replaced")
    };
    assert_ne!(dir, original, "a new title gets its own folder name");
    assert_eq!(listed(&mac.0), vec![dir.clone()]);

    let mut c = ProjectV1::load(&copy).expect("load");
    assert!(!based_on(&mut c, "someone-else", &new_rev, None));
    assert!(based_on(&mut c, "p1", &new_rev, Some(5)));
    c.save(&copy).expect("save");
    let again = copied(&copy, &mac.0, "same");
    assert!(matches!(
        land_back(
            &again,
            &mac.0,
            &origin("x"),
            |_| true,
            |_| panic!("kept"),
            now
        ),
        Ok(SentBack::Replaced { already: true, .. })
    ));
    c.title = "Second edit".into();
    c.save(&copy).expect("save");
    let part = copied(&copy, &mac.0, "back2");
    let SentBack::Replaced { dir, .. } =
        land_back(&part, &mac.0, &origin("x"), |_| false, to_bin(&bin.0), now).expect("back")
    else {
        panic!("replaced")
    };
    assert_eq!(listed(&mac.0), vec![dir.clone()]);
    assert_eq!(ProjectV1::load(&dir).expect("load").title, "Second edit");
}

#[test]
fn sending_back_never_replaces_an_original_that_changed_or_is_gone() {
    let (mac, phone) = (Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "Phone title");
    let mut o = ProjectV1::load(&original).expect("load");
    o.title = "Mac title".into();
    o.save(&original).expect("save");
    let part = copied(&copy, &mac.0, "back");
    let Ok(SentBack::Copied {
        landed,
        why: Kept::Changed,
    }) = land_back(
        &part,
        &mac.0,
        &origin("x"),
        |_| false,
        |_| panic!("kept"),
        now,
    )
    else {
        panic!("a copy")
    };
    assert!(landed.fresh_id);
    assert_eq!(ProjectV1::load(&original).expect("load").title, "Mac title");
    assert_eq!(listed(&mac.0).len(), 2);

    std::fs::remove_dir_all(&original).expect("deleted on the Mac");
    std::fs::remove_dir_all(&landed.dir).expect("and the copy");
    let part = copied(&copy, &mac.0, "back");
    assert!(matches!(
        land_back(
            &part,
            &mac.0,
            &origin("x"),
            |_| false,
            |_| panic!("none"),
            now
        ),
        Ok(SentBack::Copied {
            why: Kept::Gone,
            ..
        })
    ));
}

#[test]
fn an_original_in_use_or_that_cannot_be_moved_stays_and_the_staged_copy_is_untouched() {
    let (mac, phone, bin) = (Scratch::new(), Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "From the phone");
    let part = copied(&copy, &mac.0, "back");
    let arrived = rev(&part).expect("rev");
    let was = rev(&original).expect("rev");
    assert_eq!(
        land_back(
            &part,
            &mac.0,
            &origin("x"),
            |d| d == original,
            |_| panic!("kept"),
            now
        ),
        Err(SendBackError::InUse)
    );
    assert_eq!(
        land_back(
            &part,
            &mac.0,
            &origin("x"),
            |_| false,
            |_| Err("no Trash".into()),
            now
        ),
        Err(SendBackError::Failed("no Trash".into()))
    );
    assert_eq!(
        rev(&part).expect("rev"),
        arrived,
        "a retry sends nothing again"
    );
    assert_eq!(rev(&original).expect("rev"), was);
    assert!(matches!(
        land_back(&part, &mac.0, &origin("x"), |_| false, to_bin(&bin.0), now),
        Ok(SentBack::Replaced { already: false, .. })
    ));
}

fn edit(dir: &Path, key: &str) {
    let mut p = ProjectV1::load(dir).expect("load");
    p.extra.insert(key.into(), json!(true));
    p.save(dir).expect("save");
}

#[test]
fn an_edit_saved_while_the_original_was_being_read_is_never_replaced() {
    let (mac, phone) = (Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "From the phone");
    let part = copied(&copy, &mac.0, "back");
    let edited = std::cell::Cell::new(false);
    // The editor saves and closes after the files were read, just before the swap.
    let late = |f: &mut dyn FnMut()| {
        if !edited.replace(true) {
            edit(&original, "mac_edit");
        }
        f();
    };
    let Ok(SentBack::Copied {
        landed,
        why: Kept::Changed,
    }) = land_back(
        &part,
        &mac.0,
        &origin("x"),
        |_| false,
        |_| panic!("kept"),
        late,
    )
    else {
        panic!("a copy")
    };
    assert_ne!(landed.dir, original);
    let p = ProjectV1::load(&original).expect("load");
    assert!(p.extra.contains_key("mac_edit"));
}

#[test]
fn a_project_opened_just_before_the_swap_stays_and_a_retry_sends_nothing() {
    let (mac, phone) = (Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "From the phone");
    let part = copied(&copy, &mac.0, "back");
    let arrived = rev(&part).expect("rev");
    let open = std::cell::Cell::new(false);
    let r = land_back(
        &part,
        &mac.0,
        &origin("x"),
        |_| open.get(),
        |_| panic!("kept"),
        |f| {
            open.set(true);
            f();
        },
    );
    assert_eq!(r, Err(SendBackError::InUse));
    assert_eq!(rev(&part).expect("rev"), arrived);
    assert_eq!(listed(&mac.0), vec![original]);
}

#[test]
fn the_rev_of_an_identical_project_never_covers_a_later_edit() {
    let (mac, phone, bin) = (Scratch::new(), Scratch::new(), Scratch::new());
    let (_, copy) = sent_out_and_edited(&mac.0, &phone.0, "First edit");
    let part = copied(&copy, &mac.0, "back");
    let Ok(SentBack::Replaced { dir, .. }) =
        land_back(&part, &mac.0, &origin("x"), |_| false, to_bin(&bin.0), now)
    else {
        panic!("replaced")
    };
    let mut same = ProjectV1::load(&copied(&copy, &mac.0, "again")).expect("load");
    same.id = "p1".into();
    let again = mac.0.join(INCOMING).join("again");
    let stale = ProjectV1::load(&dir).expect("load");
    let Some(Original::Same { rev: told, .. }) = original(&again, &mac.0, &same, "x") else {
        panic!("the same")
    };
    assert_eq!(told, rev(&dir).expect("rev"));
    edit(&dir, "mac_edit");
    assert_ne!(ProjectV1::load(&dir).expect("load"), stale);
    assert!(matches!(
        original(&again, &mac.0, &same, &told),
        Some(Original::Changed)
    ));
}

/// Nothing that needs disk space comes after the original left the Library.
#[cfg(unix)]
#[test]
fn a_disk_error_before_the_swap_keeps_the_original() {
    use std::os::unix::fs::PermissionsExt;
    let (mac, phone) = (Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "From the phone");
    let part = copied(&copy, &mac.0, "back");
    let mode = |m| std::fs::set_permissions(&part, std::fs::Permissions::from_mode(m));
    mode(0o555).expect("read only");
    let r = land_back(
        &part,
        &mac.0,
        &origin("x"),
        |_| false,
        |_| panic!("kept"),
        now,
    );
    mode(0o755).expect("writable");
    assert!(matches!(r, Err(SendBackError::Failed(_))), "{r:?}");
    assert_eq!(listed(&mac.0), vec![original]);
}

#[test]
fn a_replaced_original_put_back_gets_an_id_of_its_own() {
    let (mac, phone, bin) = (Scratch::new(), Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "Edited");
    let part = copied(&copy, &mac.0, "back");
    let Ok(SentBack::Replaced { dir, .. }) =
        land_back(&part, &mac.0, &origin("x"), |_| false, to_bin(&bin.0), now)
    else {
        panic!("replaced")
    };
    std::fs::rename(bin.0.join(original.file_name().expect("name")), &original).expect("put back");
    assert_eq!(separate_ids(&mac.0, |d| d == original), 0, "open: later");
    assert_eq!(separate_ids(&mac.0, |_| false), 1);
    assert_eq!(ProjectV1::load(&dir).expect("load").id, "p1");
    let back = ProjectV1::load(&original).expect("load");
    assert_ne!(back.id, "p1");
    assert_eq!(back.title, "From the phone");
    assert_eq!(separate_ids(&mac.0, |_| false), 0);
}

#[test]
fn a_take_not_added_yet_stays_with_the_project() {
    let (mac, phone, bin) = (Scratch::new(), Scratch::new(), Scratch::new());
    let (original, copy) = sent_out_and_edited(&mac.0, &phone.0, "From the phone");
    let rel = Path::new(crate::takes::TAKES_DIR).join("Take.sc/tracks/screen-000.mov");
    let take = original.join(&rel);
    std::fs::create_dir_all(take.parent().expect("parent")).expect("dirs");
    std::fs::write(&take, b"me").expect("take");
    let part = copied(&copy, &mac.0, "back");
    assert!(
        land_back(
            &part,
            &mac.0,
            &origin("x"),
            |_| false,
            |_| Err("no Trash".into()),
            now
        )
        .is_err()
    );
    assert!(take.exists(), "the original stayed, and so did its take");
    let Ok(SentBack::Replaced { dir, .. }) =
        land_back(&part, &mac.0, &origin("x"), |_| false, to_bin(&bin.0), now)
    else {
        panic!("replaced")
    };
    assert_eq!(std::fs::read(dir.join(&rel)).expect("take"), b"me");
}
