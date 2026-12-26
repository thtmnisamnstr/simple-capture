use super::*;
use crate::landing::{Origin, land};

struct Tmp(std::path::PathBuf);
impl Tmp {
    fn new() -> Tmp {
        let p = std::env::temp_dir().join(format!("sc-edited-{}", crate::ids::new_id()));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(dir: &Path) -> ProjectV1 {
    let mut p: ProjectV1 =
        serde_json::from_str(include_str!("../../tests/data/architecture_example.json")).unwrap();
    p.recording.tracks.clear();
    p.sound_tracks.clear();
    std::fs::create_dir_all(dir).unwrap();
    p.save(dir).unwrap();
    p
}

fn raw(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join(ProjectV1::FILE_NAME)).unwrap()).unwrap()
}

fn age(dir: &Path, at: i64) {
    let mut v = raw(dir);
    v[KEY]["at"] = json!(at);
    std::fs::write(dir.join(ProjectV1::FILE_NAME), v.to_string()).unwrap();
}

#[test]
fn only_a_change_moves_the_time() {
    let t = Tmp::new();
    let p = project(&t.0);
    age(&t.0, 1000);
    let mut p = p;
    p.save(&t.0).unwrap();
    assert_eq!(read(&t.0).unwrap().at, 1000, "saved again, unchanged");
    p.export_presets.last_format = "gif".into();
    p.id = "another".into();
    p.save(&t.0).unwrap();
    assert_eq!(read(&t.0).unwrap().at, 1000, "an export is no edit");
    p.title = "New".into();
    p.save(&t.0).unwrap();
    assert!(read(&t.0).unwrap().at > 1000);
    let ahead = now() + 60_000;
    age(&t.0, ahead);
    p.title = "Newer".into();
    p.save(&t.0).unwrap();
    assert_eq!(
        read(&t.0).unwrap().at,
        ahead + 1,
        "never before what it changed"
    );
}

#[test]
fn numbers_worked_out_here_read_back_the_same() {
    let t = Tmp::new();
    let mut p = project(&t.0);
    p.title = "Computed".into();
    p.extra
        .insert("computed".into(), json!([0.42917262500000003, 0.1 + 0.2]));
    p.save(&t.0).unwrap();
    let at = read(&t.0).expect("the time is still known").at;
    p.save(&t.0).unwrap();
    assert_eq!(read(&t.0).map(|e| e.at), Some(at));
}

#[test]
fn a_change_by_a_version_that_does_not_know_the_time_makes_it_unknown() {
    let t = Tmp::new();
    let p = project(&t.0);
    let mut v = raw(&t.0);
    v["title"] = json!("Changed elsewhere");
    std::fs::write(t.0.join(ProjectV1::FILE_NAME), v.to_string()).unwrap();
    assert_eq!(read(&t.0), None);
    let mut same = ProjectV1::load(&t.0).unwrap();
    assert!(!same.extra.contains_key(KEY));
    same.save(&t.0).unwrap();
    assert_eq!(read(&t.0), None, "saving it again doesn't make up a time");
    assert!(raw(&t.0).get(KEY).is_none());
    same.title = p.title;
    same.save(&t.0).unwrap();
    assert!(read(&t.0).is_some());
}

#[test]
fn a_copy_keeps_the_time_and_remembers_the_one_it_was_made_from() {
    let t = Tmp::new();
    let staged = t.0.join("staged");
    let p = project(&staged);
    age(&staged, 1000);
    let library = t.0.join("library");
    std::fs::create_dir_all(&library).unwrap();
    let from = Origin {
        device_id: None,
        rev: "r".into(),
    };
    let dir = land(&staged, &library, &from).unwrap().dir;
    let copied = Edit {
        at: 1000,
        base: Some(1000),
    };
    assert_eq!(read(&dir), Some(copied));
    let copies = Copies::of(&library);
    let there = |at| Edit { at, base: None };
    assert_eq!(copies.compare(&p.id, there(1000)), Some(Other::Same));
    assert_eq!(copies.compare(&p.id, there(2000)), Some(Other::Newer));
    assert_eq!(copies.compare("someone else's", there(2000)), None);
}

#[test]
fn the_library_is_read_again_only_where_a_project_changed() {
    let t = Tmp::new();
    let dir = t.0.join("Take.sc");
    let mut p = project(&dir);
    let ids = || -> Vec<String> { Copies::of(&t.0).0.into_iter().map(|c| c.id).collect() };
    assert_eq!(ids(), [p.id.as_str()]);

    let file = dir.join(ProjectV1::FILE_NAME);
    let saved = std::fs::read_to_string(&file).unwrap();
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
    let other: String = p.id.chars().rev().collect();
    assert_ne!(other, p.id);
    std::fs::write(&file, saved.replace(&p.id, &other)).unwrap();
    let f = std::fs::File::options().write(true).open(&file).unwrap();
    f.set_modified(modified).unwrap();
    assert_eq!(ids(), [p.id.as_str()], "nothing says that it changed");

    p.id = "another".into();
    p.save(&dir).unwrap();
    assert_eq!(ids(), ["another"]);
    std::fs::rename(&dir, t.0.join("Renamed.sc")).unwrap();
    assert_eq!(Copies::of(&t.0).0[0].dir, t.0.join("Renamed.sc"));
    std::fs::remove_dir_all(t.0.join("Renamed.sc")).unwrap();
    assert!(ids().is_empty());
}

#[test]
fn the_nearest_copy_is_the_one_to_open() {
    let copy = |name: &str, id: &str, from: Option<&str>, edit: Option<Edit>| Copy {
        dir: name.into(),
        id: id.into(),
        from: from.map(str::to_owned),
        rev: None,
        edit,
    };
    let e = |at, base| Some(Edit { at, base });
    let all = Copies(vec![
        copy("1 own.sc", "p", None, e(10, None)),
        copy("2 copy.sc", "a", Some("p"), None),
        copy("3 copy.sc", "b", Some("p"), None),
        copy("4 edited copy.sc", "c", Some("p"), e(50, Some(20))),
        copy("5 same.sc", "d", Some("p"), e(30, Some(15))),
        copy("6 other.sc", "q", None, e(30, None)),
    ]);
    let pick = |there, folder| {
        let c = all.nearest("p", there, folder).expect("a copy");
        c.dir.to_str().unwrap().to_owned()
    };
    assert_eq!(pick(e(30, None), Some("2 copy.sc")), "5 same.sc");
    assert_eq!(pick(e(20, None), None), "4 edited copy.sc");
    assert_eq!(pick(e(99, None), Some("2 copy.sc")), "1 own.sc");
    assert_eq!(pick(None, None), "1 own.sc");
    let copies = Copies(all.0[1..3].to_vec());
    let pick = |folder| copies.nearest("p", None, folder).unwrap().id.clone();
    assert_eq!(pick(Some("2 copy.sc")), "a");
    assert_eq!(pick(None), "b", "the newest folder name");
    assert!(all.nearest("nobody's", e(30, None), None).is_none());
}

#[test]
fn which_copy_is_newer() {
    let e = |at, base| Edit { at, base };
    for (here, there, want) in [
        (e(10, None), e(20, Some(10)), Other::Newer),
        (e(20, Some(10)), e(10, None), Other::Older),
        (e(10, Some(10)), e(30, None), Other::Newer),
        (e(30, None), e(10, Some(10)), Other::Older),
        (e(30, None), e(20, Some(10)), Other::Both),
        (e(20, Some(10)), e(30, None), Other::Both),
        (e(20, Some(10)), e(30, Some(10)), Other::Both),
        (e(20, Some(10)), e(10, Some(10)), Other::Older),
        (e(10, Some(10)), e(25, Some(25)), Other::Newer),
        (e(20, Some(10)), e(25, Some(25)), Other::Both),
        (e(20, Some(10)), e(25, Some(20)), Other::Newer),
        (e(25, Some(25)), e(20, Some(10)), Other::Both),
        (e(25, Some(25)), e(20, Some(20)), Other::Older),
        (e(25, Some(20)), e(10, Some(10)), Other::Older),
        (e(10, Some(10)), e(25, Some(20)), Other::Newer),
        (e(10, None), e(20, None), Other::Newer),
        (e(10, None), e(10, Some(5)), Other::Same),
    ] {
        assert_eq!(compare(here, there), want, "{here:?} {there:?}");
    }
}
