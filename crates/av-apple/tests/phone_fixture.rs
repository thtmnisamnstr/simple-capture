//! The phone-made fixture (IOS_PLAN D5.3) decodes to the right frames through AVFoundation, the
//! decoder the Mac app uses.
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};

use sc_platform::Decoder;
use sc_platform::synthetic::{read_code, source_hash};

const S: i64 = 1_000_000_000;

fn track(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tracks/tests/fixtures/phone-v1.sc/tracks")
        .join(name)
}

/// `(file_ns, source hash, index)` of every frame from a reader. AVFoundation fills the time
/// before a track's first sample with a blank frame, which carries no code.
fn frames(mut r: Box<dyn sc_platform::VideoReader>, first_ns: i64) -> Vec<(i64, u32, u32)> {
    let mut out = Vec::new();
    while let Some(f) = r.next_frame().expect("decode") {
        let mut code = None;
        f.frame
            .0
            .with_nv12(&mut |v| code = read_code(&v))
            .expect("nv12");
        match code {
            Some(c) => out.push((f.file_ns, c.source_hash, c.index)),
            None => assert!(f.file_ns < first_ns, "frame at {} has no code", f.file_ns),
        }
    }
    out
}

/// The frame shown at `at` in file time: the last one at or before it.
fn frame_at(d: &dyn Decoder, path: &Path, at: i64, first_ns: i64) -> (u32, u32) {
    let all = frames(d.open_video_at(path, at).expect("open at"), first_ns);
    let (_, h, i) = *all
        .iter()
        .take_while(|f| f.0 <= at)
        .last()
        .unwrap_or_else(|| panic!("no frame at or before {at} in {all:?}"));
    (h, i)
}

/// A joined recording's timeline asks the first recording's sound for times after its end.
#[test]
fn sound_past_the_end_of_a_file_is_silence() {
    let d = sc_av_apple::decoder();
    for at in [2 * S, 3 * S, 4_000 * S] {
        let mut r = d
            .open_audio_at(&track("mic.mov"), 48_000, 2, at)
            .expect("open past the end");
        assert_eq!(r.read(&mut [0.0; 960]).expect("read"), 0);
    }
    let mut inside = d
        .open_audio_at(&track("mic.mov"), 48_000, 2, S)
        .expect("open inside");
    assert!(inside.read(&mut [0.0; 960]).expect("read") > 0);
    assert!(d.open_audio_at(&track("none.mov"), 48_000, 2, S).is_err());
}

#[test]
fn phone_fixture_decodes() {
    let d = sc_av_apple::decoder();
    for (file, source, count, first_ns) in [
        ("screen-000.mov", "back", 60_u32, 0_i64),
        ("camera.mov", "front", 57, 100_000_000),
    ] {
        let path = track(file);
        let all = frames(d.open_video(&path).expect("open"), first_ns);
        assert_eq!(all.len(), count as usize, "{file}");
        assert_eq!(all[0].0, first_ns, "{file}: the first frame's file time");
        let last = *all.last().expect("frames");
        assert_eq!(
            (last.1, last.2),
            (source_hash(source), count - 1),
            "{file} last frame"
        );
        for at in [S, S / 2, 3 * S / 2] {
            let want = u32::try_from((at - first_ns) * 30 / S).expect("index");
            assert_eq!(
                frame_at(d.as_ref(), &path, at, first_ns),
                (source_hash(source), want),
                "{file}: the frame at {at} ns"
            );
        }
    }
}
