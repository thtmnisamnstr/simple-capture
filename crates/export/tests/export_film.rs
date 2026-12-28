//! A video taken into a project to lie over the video (ADR-129).

#[path = "../../decode/tests/common/mod.rs"]
mod common;

use std::sync::atomic::{AtomicBool, Ordering};

use common::{MS, SegSpec, TempDir, every, identify, project, write_audio, write_segments};
use sc_core::edit::Doc;
use sc_core::films::join_film;
use sc_core::pictures::{Picture, copy_asset};
use sc_core::project::ProjectV1;
use sc_export::film::{finish, write_video};
use sc_platform::Decoder;
use sc_platform::synthetic::{SctrkDecoder, SctrkWriterFactory};

const D: SctrkDecoder = SctrkDecoder;
const W: SctrkWriterFactory = SctrkWriterFactory;

#[test]
fn a_video_file_becomes_part_of_the_project() {
    let other = TempDir::new("film-src");
    let mut from = project();
    let frames = every(20, 100, 2100);
    write_segments(other.path(), &mut from, &[SegSpec::new(3, 0, 2100, frames)]);
    let src = other.path().join(&from.recording.tracks[0].file);

    let dir = TempDir::new("film-dst");
    let mut p = project();
    write_segments(
        dir.path(),
        &mut p,
        &[SegSpec::new(0, 0, 5000, every(20, 0, 5000))],
    );
    p.recording.stop_host_ns = Some(5000 * MS);
    p.edl = sc_core::edit::edl_between_pauses(5000 * MS, &[]);
    p.save(dir.path()).expect("saved");

    let out = dir.path().join(".adding");
    let no = AtomicBool::new(false);
    let mut told = Vec::new();
    let video = write_video(&D, &W, &src, &out, &no, &mut |f| told.push(f)).expect("video written");
    assert!(told.is_sorted() && told.last().is_some_and(|l| *l > 0.9));
    let (film, poster, size) = finish(&D, &W, (&src, "Cat"), video, &out, &no).expect("a film");
    assert_eq!((size.w, size.h), (320, 180));
    assert!(film.sound.is_none());
    assert!((film.duration_ns - 2000 * MS).abs() <= 20 * MS);

    let file = copy_asset(&poster, dir.path()).expect("poster");
    let doc = Doc::of(&p);
    let item = Picture::new(file, size, 1000 * MS, doc.duration());
    let id = item.id.clone();
    let joined = join_film(&p, &doc, 5000 * MS, dir.path(), &film, item).expect("joined");
    let p = ProjectV1::load(dir.path()).expect("loads");
    assert_eq!(p, joined.project);
    assert!(p.missing_files(dir.path()).is_empty());
    let [track] = p.film_tracks.as_slice() else {
        panic!("{:?}", p.film_tracks);
    };
    assert_eq!((track.id.as_str(), film.name.as_str()), ("film-1", "Cat"));
    let [shown] = p.pictures.as_slice() else {
        panic!("{:?}", p.pictures);
    };
    assert_eq!(shown.id, id);
    assert_eq!(shown.end_tl_ns - shown.start_tl_ns, film.duration_ns);
    let path = track.path_in(dir.path()).expect("inside");
    let mut r = D.open_video(&path).expect("opens");
    let first = r.next_frame().expect("reads").expect("a frame");
    assert_eq!((first.file_ns, identify(&first.frame).1), (0, 100));

    let stop = AtomicBool::new(true);
    assert!(write_video(&D, &W, &src, &out, &stop, &mut |_| ()).is_err());
    assert!(stop.load(Ordering::Relaxed));
}

#[test]
fn a_file_without_pictures_is_refused() {
    let dir = TempDir::new("film-sound");
    let mut p = project();
    write_audio(dir.path(), &mut p, "mic", 48_000, 1, 0, &[0.1; 48_000]);
    let src = dir.path().join("tracks/mic.sctrk");
    let out = dir.path().join("out");
    let no = AtomicBool::new(false);
    assert!(write_video(&D, &W, &src, &out, &no, &mut |_| ()).is_err());
}
