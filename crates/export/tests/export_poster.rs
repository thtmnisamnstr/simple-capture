mod common;

use std::sync::Arc;

use common::*;
use sc_export::poster::{poster, poster_path};
use sc_platform::synthetic::SctrkDecoder;

fn png_size(b: &[u8]) -> (u32, u32) {
    assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n", "a PNG");
    assert_eq!(&b[12..16], b"IHDR");
    let be = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    (be(16), be(20))
}

#[test]
fn the_poster_is_a_480_px_png_and_is_cached() {
    let tmp = TempDir::new("poster");
    let mut proj = new_project(tmp.path(), "poster", 3_000);
    proj.segment(Seg::new(0, 3_000, 1280, 720));
    let dir = proj.save();
    let file = poster(&dir, Arc::new(SctrkDecoder)).expect("poster");
    assert_eq!(file, dir.join("thumbs/poster-v1.png"));
    assert_eq!(file, poster_path(&dir));
    assert_eq!(png_size(&std::fs::read(&file).expect("read")), (480, 270));

    std::fs::write(&file, b"cached").expect("stand-in");
    assert_eq!(poster(&dir, Arc::new(SctrkDecoder)).expect("cached"), file);
    assert_eq!(
        std::fs::read(&file).expect("read"),
        b"cached",
        "not redrawn"
    );
}

#[test]
fn a_folder_without_a_project_has_no_poster() {
    let tmp = TempDir::new("poster-missing");
    let dir = tmp.path().join("Missing.sc");
    std::fs::create_dir_all(&dir).expect("dir");
    assert!(poster(&dir, Arc::new(SctrkDecoder)).is_err());
    assert!(!poster_path(&dir).exists());
}
