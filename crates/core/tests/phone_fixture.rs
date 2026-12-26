//! The phone-made fixture (IOS_PLAN D5.3, made by the iOS repo's `just fixture`) is an ordinary
//! version-1 project that this build loads unchanged.

use std::path::{Path, PathBuf};

use sc_core::project::{ProjectState, ProjectV1, TrackKind};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tracks/tests/fixtures/phone-v1.sc")
}

fn bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .expect("read dir")
        .map(|e| {
            let p = e.expect("entry").path();
            if p.is_dir() {
                bytes(&p)
            } else {
                std::fs::metadata(&p).expect("metadata").len()
            }
        })
        .sum()
}

#[test]
fn project_v1_loads_the_phone_fixture() {
    let dir = fixture();
    let p = ProjectV1::load(&dir).expect("the phone project loads");
    assert_eq!(p.state, ProjectState::Finalized);
    assert_eq!(p.duration_ns(), Some(2_000_000_000));
    let kinds: Vec<(&str, TrackKind, &str, &str)> = p
        .recording
        .tracks
        .iter()
        .map(|t| {
            (
                t.id.as_str(),
                t.kind,
                t.container.as_str(),
                t.codec.as_str(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("screen-000", TrackKind::Screen, "mov_fragmented", "hevc"),
            ("camera", TrackKind::Camera, "mov_fragmented", "hevc"),
            ("mic", TrackKind::Mic, "mov_fragmented", "aac"),
        ]
    );
    assert!(p.missing_files(&dir).is_empty());
    assert!(bytes(&dir) < 200 * 1024, "{} bytes", bytes(&dir));
}
