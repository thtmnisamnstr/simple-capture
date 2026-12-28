//! The phone-made fixture (IOS_PLAN D5.3: HEVC 320×180 at 30 fps, 2 s, every frame's index drawn
//! as a frame code) decodes to the right frames through the FFmpeg helper on every OS.

use std::path::{Path, PathBuf};

use sc_platform::Decoder;
use sc_platform::synthetic::{read_code, source_hash};
use sc_tracks::HelperDecoder;

const S: i64 = 1_000_000_000;

/// The bundled helper, else an `ffmpeg` on PATH (CI's Linux runner).
fn ffmpeg() -> Option<PathBuf> {
    let on_path = || {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX)))
                .find(|p| p.is_file())
        })
    };
    match sc_helpers::locate(sc_helpers::HelperKind::Ffmpeg) {
        Ok(p) => Some(p),
        Err(_) if on_path().is_some() => on_path(),
        Err(e) => {
            assert!(
                std::env::var("SC_REQUIRE_HELPERS").as_deref() != Ok("1"),
                "{e}"
            );
            None
        }
    }
}

fn track(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/phone-v1.sc/tracks")
        .join(name)
}

/// `(file_ns, source hash, index)` of every frame from a reader.
fn frames(mut r: Box<dyn sc_platform::VideoReader>) -> Vec<(i64, u32, u32)> {
    let mut out = Vec::new();
    while let Some(f) = r.next_frame().expect("decode") {
        let mut code = None;
        f.frame
            .0
            .with_nv12(&mut |v| code = read_code(&v))
            .expect("nv12");
        let c = code.expect("every frame carries its code");
        out.push((f.file_ns, c.source_hash, c.index));
    }
    out
}

/// The frame shown at `at` in file time: the last one at or before it.
fn frame_at(d: &dyn Decoder, path: &Path, at: i64) -> (u32, u32) {
    let all = frames(d.open_video_at(path, at).expect("open at"));
    let (_, h, i) = *all
        .iter()
        .take_while(|f| f.0 <= at)
        .last()
        .unwrap_or_else(|| panic!("no frame at or before {at} in {all:?}"));
    (h, i)
}

#[test]
fn phone_fixture_decodes() {
    let Some(ffmpeg) = ffmpeg() else {
        eprintln!("SKIPPED: no FFmpeg helper");
        return;
    };
    let d = HelperDecoder::new(ffmpeg);
    // (file, source, frames, first frame's file time)
    for (file, source, count, first_ns) in [
        ("screen-000.mov", "back", 60_u32, 0_i64),
        ("camera.mov", "front", 57, 100_000_000),
    ] {
        let path = track(file);
        let all = frames(d.open_video(&path).expect("open"));
        assert_eq!(all.len(), count as usize, "{file}");
        let last = *all.last().expect("frames");
        assert_eq!(
            (last.1, last.2),
            (source_hash(source), count - 1),
            "{file} last frame"
        );
        for (i, f) in all.iter().enumerate() {
            let at = first_ns + i64::try_from(i).expect("i") * S / 30;
            assert!((f.0 - at).abs() <= 1_000, "{file} frame {i} at {} ns", f.0);
            assert_eq!(f.2, u32::try_from(i).expect("i"), "{file}: frames in order");
        }
        for at in [S, S / 2, 3 * S / 2] {
            let want = u32::try_from((at - first_ns) * 30 / S).expect("index");
            assert_eq!(
                frame_at(&d, &path, at),
                (source_hash(source), want),
                "{file}: the frame at {at} ns"
            );
        }
    }
}
