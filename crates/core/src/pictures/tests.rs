use super::*;
use crate::edit::{EditOp, Limits, apply, copy_range};
use crate::project::{Clip, ProjectV1, Speed};
use crate::time::ClockKind;

const S: i64 = 1_000_000_000;

fn project() -> ProjectV1 {
    let mut p = ProjectV1::new_recording(
        "id".into(),
        "Title".into(),
        "now".into(),
        "0".into(),
        ClockKind::MachHost,
    );
    p.edl.clips.push(Clip {
        id: "c".into(),
        src_in_rec_ns: 0,
        src_out_rec_ns: 20 * S,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Extra::new(),
    });
    p
}

fn logo(at: i64) -> Picture {
    let px = SizePx { w: 400, h: 200 };
    Picture::new("assets/picture-0.png".into(), px, at, 20 * S)
}

fn run(d: &Doc, op: EditOp) -> Doc {
    apply(d, &op, &Limits::of(&project(), 20 * S)).expect("edit")
}

fn spans(d: &Doc) -> Vec<(i64, i64)> {
    let span = |p: &Picture| (p.start_tl_ns, p.end_tl_ns);
    d.pictures.iter().map(span).collect()
}

#[test]
fn a_picture_starts_at_the_playhead_and_stays_on_the_timeline() {
    assert_eq!(logo(3 * S).start_tl_ns, 3 * S);
    assert_eq!(logo(3 * S).end_tl_ns, 8 * S);
    assert_eq!(logo(18 * S).end_tl_ns, 20 * S);
}

#[test]
fn one_added_where_the_video_ends_shows_over_its_last_seconds() {
    let span = |at| {
        let p = logo(at);
        (p.start_tl_ns, p.end_tl_ns)
    };
    assert_eq!(span(20 * S), (15 * S, 20 * S));
    assert_eq!(span(25 * S), (15 * S, 20 * S));
    assert_eq!(span(18 * S), (18 * S, 20 * S));
}

#[test]
fn a_picture_copied_from_another_recording_is_refused() {
    let dir = std::env::temp_dir().join(format!("sc-picture-{}", crate::ids::new_id()));
    std::fs::create_dir_all(dir.join("assets")).expect("folder");
    let put = EditOp::UpsertPicture { item: logo(0) };
    assert!(super::check_file(&put, &dir).is_err());
    std::fs::write(dir.join("assets/picture-0.png"), b"x").expect("file");
    assert!(super::check_file(&put, &dir).is_ok());
    std::fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn it_keeps_its_shape_and_fades() {
    let mut p = logo(0);
    let canvas = SizePx { w: 1920, h: 1080 };
    assert_eq!(p.size_on(canvas), (540.0, 270.0));
    p.opacity = 0.8;
    assert_eq!(p.opacity_at(-1), None);
    assert_eq!(p.opacity_at(0), Some(0.0));
    assert_eq!(p.opacity_at(150_000_000), Some(0.4));
    assert_eq!(p.opacity_at(2 * S), Some(0.8));
    assert_eq!(p.opacity_at(5 * S), None);
    p.fade_ns = 0;
    assert_eq!(p.opacity_at(0), Some(0.8));
    (p.end_tl_ns, p.fade_ns) = (S, 4 * S);
    assert_eq!(
        p.opacity_at(S / 2),
        Some(0.8),
        "a fade is half of it at most"
    );
}

#[test]
fn pictures_move_with_the_timeline_like_text() {
    let mut d = Doc::of(&project());
    for at in [2 * S, 10 * S] {
        d = run(&d, EditOp::UpsertPicture { item: logo(at) });
    }
    let cut = run(
        &d,
        EditOp::DeleteRange {
            a_tl_ns: 4 * S,
            b_tl_ns: 9 * S,
        },
    );
    assert_eq!(spans(&cut), [(2 * S, 4 * S), (5 * S, 10 * S)]);
    let held = run(
        &d,
        EditOp::Hold {
            at_tl_ns: S,
            len_ns: 2 * S,
        },
    );
    assert_eq!(spans(&held), [(4 * S, 9 * S), (12 * S, 17 * S)]);
    let fast = run(
        &d,
        EditOp::SetSpeed {
            ids: vec!["c".into()],
            speed: Speed { num: 2, den: 1 },
        },
    );
    assert_eq!(spans(&fast), [(S, 7 * S / 2), (5 * S, 15 * S / 2)]);

    let copied = copy_range(&d, S, 8 * S);
    let twice = run(
        &d,
        EditOp::Paste {
            at_tl_ns: 20 * S,
            clipboard: copied,
        },
    );
    assert_eq!(spans(&twice)[2], (21 * S, 26 * S));
    assert_ne!(twice.pictures[2].id, d.pictures[0].id);

    let ids = vec![d.pictures[0].id.clone()];
    let one = run(&d, EditOp::DeletePictures { ids });
    assert_eq!(spans(&one), [(10 * S, 15 * S)]);
}

#[test]
fn odd_numbers_and_paths_are_refused_or_brought_in() {
    let d = Doc::of(&project());
    let lim = Limits::of(&project(), 20 * S);
    let put = |item| apply(&d, &EditOp::UpsertPicture { item }, &lim);
    for bad in [
        Picture {
            file: "../secret.png".into(),
            ..logo(0)
        },
        Picture {
            size_norm: f64::NAN,
            ..logo(0)
        },
        Picture {
            end_tl_ns: 5,
            ..logo(0)
        },
        Picture {
            px: SizePx { w: 0, h: 3 },
            ..logo(0)
        },
    ] {
        assert!(put(bad).is_err());
    }
    let wild = Picture {
        size_norm: 90.0,
        opacity: 3.0,
        corner_radius: -1.0,
        center_norm: PointF { x: 9.0, y: -9.0 },
        ..logo(0)
    };
    let p = put(wild).expect("brought in").pictures.remove(0);
    assert_eq!((p.size_norm, p.opacity, p.corner_radius), (6.0, 1.0, 0.0));
    assert_eq!(p.center_norm, PointF { x: 2.0, y: -1.0 });
}

#[test]
fn a_project_keeps_its_pictures_and_names_them_for_older_versions() {
    let dir = std::env::temp_dir().join(format!("sc-pictures-{}", crate::ids::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let from = dir.join("logo.PNG");
    std::fs::write(&from, b"\x89PNG\r\n\x1a\nrest").unwrap();
    let file = copy_asset(&from, &dir).unwrap();
    assert!(file.starts_with("assets/picture-") && file.ends_with(".png"));
    assert_eq!(copy_asset(&from, &dir).unwrap(), file);
    std::fs::write(&from, b"GIF89a").unwrap();
    assert!(copy_asset(&from, &dir).is_err());

    let mut p = project();
    let before = serde_json::to_value(&p).unwrap();
    assert!(before.get("pictures").is_none() && before.get("fades").is_none());
    let item = Picture { file, ..logo(0) };
    run(&Doc::of(&p), EditOp::UpsertPicture { item }).apply_to(&mut p);
    p.pictures[0].extra.insert("later".into(), 7.into());
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(v["uses"][0]["id"], "pictures");
    assert_eq!(serde_json::from_value::<ProjectV1>(v).unwrap(), p);
    assert!(p.missing_files(&dir).is_empty());
    std::fs::remove_dir_all(dir.join("assets")).unwrap();
    assert_eq!(p.missing_files(&dir), [p.pictures[0].file.clone()]);
    std::fs::remove_dir_all(&dir).unwrap();
}
