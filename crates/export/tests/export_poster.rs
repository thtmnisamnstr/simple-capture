mod common;

use std::sync::Arc;

use common::*;
use sc_export::poster::{poster, poster_path, save_frame};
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
    let file = poster(&dir, Arc::new(SctrkDecoder), ()).expect("poster");
    assert_eq!(file, dir.join("thumbs/poster-v1.png"));
    assert_eq!(file, poster_path(&dir));
    assert_eq!(png_size(&std::fs::read(&file).expect("read")), (480, 270));

    std::fs::write(&file, b"cached").expect("stand-in");
    assert_eq!(
        poster(&dir, Arc::new(SctrkDecoder), ()).expect("cached"),
        file
    );
    assert_eq!(
        std::fs::read(&file).expect("read"),
        b"cached",
        "not redrawn"
    );
}

#[test]
fn the_gpu_is_free_before_the_picture_is_written() {
    struct Gpu(std::path::PathBuf, Arc<std::sync::Mutex<Vec<bool>>>);
    impl Drop for Gpu {
        fn drop(&mut self) {
            self.1.lock().expect("log").push(self.0.exists());
        }
    }
    let tmp = TempDir::new("poster-gpu");
    let mut proj = new_project(tmp.path(), "Frame", 1_000);
    proj.segment(Seg::new(0, 1_000, 640, 360));
    let dir = proj.save();
    let written = Arc::new(std::sync::Mutex::new(Vec::new()));
    let gpu = |file| Gpu(file, written.clone());
    poster(&dir, Arc::new(SctrkDecoder), gpu(poster_path(&dir))).expect("poster");
    let file = tmp.path().join("Frame at 0.00.0.png");
    let saved = save_frame(&dir, Arc::new(SctrkDecoder), 0, None, gpu(file.clone()));
    assert_eq!(saved.expect("frame"), file);
    assert_eq!(*written.lock().expect("log"), [false, false]);
}

#[test]
fn a_folder_without_a_project_has_no_poster() {
    let tmp = TempDir::new("poster-missing");
    let dir = tmp.path().join("Missing.sc");
    std::fs::create_dir_all(&dir).expect("dir");
    assert!(poster(&dir, Arc::new(SctrkDecoder), ()).is_err());
    assert!(!poster_path(&dir).exists());
}

#[test]
fn a_saved_frame_is_full_size_and_shows_that_moment() {
    let tmp = TempDir::new("save-frame");
    let mut proj = new_project(tmp.path(), "Frame", 3_000);
    proj.segment(Seg::new(0, 3_000, 1280, 720));
    let dir = proj.save();
    let save = |ms: i64, out| {
        save_frame(&dir, Arc::new(SctrkDecoder), ms * MS, out, ()).expect("save the frame")
    };
    let a = save(0, None);
    assert_eq!(a, tmp.path().join("Frame at 0.00.0.png"));
    let again = save(0, None);
    assert_eq!(again, tmp.path().join("Frame at 0.00.0 2.png"));
    let elsewhere = tmp.path().join("Pictures");
    let late = save(99_000, Some(&elsewhere));
    assert_eq!(late, elsewhere.join("Frame at 0.02.9.png"));
    let read = |f| std::fs::read(f).expect("read");
    assert_eq!(png_size(&read(&a)), (1280, 720));
    assert!(read(&a) == read(&again));
    assert!(read(&a) != read(&late));
}
