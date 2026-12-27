//! The shortcuts for TikTok, Reels, Shorts and YouTube (ADR-120), through the bundled helper.

mod common;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use common::*;
use sc_core::folder::LocalDateTime;
use sc_core::project::ProjectV1;
use sc_export::encode::{pick_video_encoder, video_args_with};
use sc_export::places::Place;
use sc_export::plan::ExportRequest;
use sc_export::settings::{Encoder, ExportSettings};
use sc_export::store::estimate;
use sc_export::{ExportJob, ExportSize, recipe::quick_canvas};
use sc_geometry::{Aspect, SizePx};
use sc_platform::synthetic::{Scenario, SyntheticPlatform};

fn place(id: &str) -> ExportSettings {
    Place::find(id).expect(id).settings()
}

/// The interface's browser mock and its tests read this file. `SC_WRITE_PLACES=1` writes it.
#[test]
fn the_interfaces_copy_of_the_places_is_this_table() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lib/places.json");
    let table = sc_export::places::list();
    if std::env::var("SC_WRITE_PLACES").as_deref() == Ok("1") {
        let text = serde_json::to_string_pretty(&table).expect("json") + "\n";
        std::fs::write(&file, text).expect("write");
    }
    let copy: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).expect("places.json")).expect("json");
    assert_eq!(copy, table);
}

fn wide_project(t: &TempDir) -> (std::path::PathBuf, ProjectV1) {
    let mut p = new_project(t.path(), "Small", 1_000);
    p.aspect(Aspect::R16x9);
    p.segment(Seg::new(0, 1_000, 640, 360));
    let dir = p.save();
    (dir, p.project.clone())
}

#[test]
fn a_vertical_place_makes_1080_by_1920_of_a_small_wide_recording_and_leaves_the_project() {
    let t = TempDir::new("places");
    let (dir, project) = wide_project(&t);
    let before = std::fs::read(dir.join("project.json")).expect("project.json");
    for id in ["tiktok", "reels", "shorts"] {
        let e = estimate(
            &project,
            &dir,
            &place(id),
            None,
            None,
            LocalDateTime::now(),
            None,
        )
        .expect("estimate");
        assert_eq!(
            e["canvas"],
            serde_json::json!({ "w": 1080, "h": 1920 }),
            "{id}"
        );
    }
    let wide = estimate(
        &project,
        &dir,
        &place("youtube"),
        None,
        None,
        LocalDateTime::now(),
        None,
    )
    .expect("estimate");
    let own = quick_canvas(&project, ExportSize::Reference);
    assert_eq!(wide["canvas"], serde_json::json!(own));

    if helpers_available() {
        let job = ExportJob::start_with(
            SyntheticPlatform::new(Scenario::new()),
            ExportRequest {
                project_dir: dir.clone(),
                settings: place("tiktok"),
                out_path: None,
                canvas: None,
                range: None,
            },
            Arc::new(Obs::default()),
        )
        .expect("start");
        let file = job.wait().expect("export");
        let v = probe(&file);
        assert_eq!((v.0, v.1), (1080, 1920));
    }
    assert_eq!(
        std::fs::read(dir.join("project.json")).expect("project.json"),
        before
    );
}

fn probe(file: &Path) -> (u32, u32) {
    let ffprobe = sc_helpers::locate(sc_helpers::HelperKind::Ffprobe).expect("ffprobe");
    let out = Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
        .args(["stream=width,height", "-of", "csv=p=0"])
        .arg(file)
        .output()
        .expect("run ffprobe");
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (w, h) = text.split_once(',').expect("w,h");
    (w.parse().expect("w"), h.parse().expect("h"))
}

const NOISE: SizePx = SizePx { w: 640, h: 360 };
const NOISE_S: u32 = 4;

/// The encoder used and the bitrate it made of noise, which is as hard as a picture gets. At full
/// strength VideoToolbox can't go below about 9 Mbps whatever it is asked, so it is weaker.
fn encode_noise(st: &ExportSettings, out: &Path) -> (&'static str, f64) {
    let pick = pick_video_encoder(st, NOISE, 30, encoder_built, || true).expect("encoder");
    let encoder = pick.encoder;
    let args = video_args_with(st, pick, None, out).expect("args");
    let ffmpeg = sc_helpers::locate(sc_helpers::HelperKind::Ffmpeg).expect("ffmpeg");
    let mut child = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("ffmpeg");
    let mut pipe = child.stdin.take().expect("stdin");
    let header = format!(
        "YUV4MPEG2 W{} H{} F30:1 Ip A1:1 C420mpeg2\n",
        NOISE.w, NOISE.h
    );
    pipe.write_all(header.as_bytes()).expect("header");
    let mut x = 0x9e37_79b9u32;
    let mut frame = vec![0u8; (NOISE.w * NOISE.h * 3 / 2) as usize];
    for _ in 0..30 * NOISE_S {
        for b in &mut frame {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = 84 + (x % 88) as u8;
        }
        pipe.write_all(b"FRAME\n").expect("frame");
        pipe.write_all(&frame).expect("frame");
    }
    drop(pipe);
    assert!(child.wait().expect("wait").success(), "{encoder}");
    let bits = std::fs::metadata(out).expect("file").len() as f64 * 8.0;
    (encoder, bits / 1000.0 / f64::from(NOISE_S))
}

#[test]
fn the_most_a_place_takes_holds_for_the_hardest_picture() {
    if !helpers_available() {
        return;
    }
    let t = TempDir::new("cap");
    for speed in [Encoder::Best, Encoder::Fast] {
        let mut st = place("reels");
        st.encoder = speed;
        let fast = speed == Encoder::Fast;
        if fast && !cfg!(target_os = "macos")
            || std::env::var("SC_ALLOW_NO_HW_ENCODER").as_deref() == Ok("1")
                && (fast || !encoder_built("libx264"))
        {
            continue;
        }
        st.max_kbps = None;
        let (_, free) = encode_noise(&st, &t.path().join("free.mp4"));
        for most in [4_000, 12_000] {
            st.max_kbps = Some(most);
            let (encoder, held) = encode_noise(&st, &t.path().join("held.mp4"));
            println!("{encoder}: {free:.0} kbps free, {held:.0} held at {most}");
            assert!(free > 20_000.0, "{encoder}: the noise is too easy: {free}");
            let buffered_s = 1.0;
            let bound = f64::from(most) * (1.0 + buffered_s / f64::from(NOISE_S));
            assert!(held < bound, "{encoder}: {held} at {most}");
        }
    }
}
