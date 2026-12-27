//! The edit as files of its own (ADR-125): what each holds, and that they line up. Skipped when
//! the helpers are not built, unless `SC_REQUIRE_HELPERS=1`.

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use common::*;
use sc_core::project::{
    AudioMixEntry, CameraKey, CameraShape, Clip, ColorInfo, Speed, TrackKind, VideoInfo,
};
use sc_core::sounds::Sound;
use sc_export::plan::ExportRequest;
use sc_export::separate::separate;
use sc_export::settings::{ExportSettings, Format};
use sc_export::{ExportJob, ExportState};
use sc_geometry::{Aspect, PointF, SizePx};
use sc_platform::synthetic::{Scenario, SyntheticPlatform};
use sc_platform::{CpuNv12Frame, Platform};
use sc_player::video::Show;

fn platform() -> Arc<dyn Platform> {
    SyntheticPlatform::new(Scenario::new())
}

fn clip(id: &str, a_ms: i64, b_ms: i64) -> Clip {
    Clip {
        fx: Default::default(),
        id: id.into(),
        src_in_rec_ns: a_ms * MS,
        src_out_rec_ns: b_ms * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Default::default(),
    }
}

/// Two seconds of screen, camera, microphone, system audio and music, cut down to 1.5 s.
fn project(t: &TempDir) -> Proj {
    let mut p = new_project(t.path(), "Apart", 2_000);
    p.aspect(Aspect::R16x9);
    p.segment(Seg::new(0, 2_000, 640, 360));
    let size = SizePx { w: 320, h: 240 };
    let key = CameraKey::new(0, CameraShape::Circle, PointF { x: 0.75, y: 0.5 }, 0.3);
    p.camera(
        CpuNv12Frame::filled(size, 63, 102, 240, false),
        2_000,
        vec![key],
    );
    for t in &mut p.project.recording.tracks {
        t.video = Some(VideoInfo {
            size_px: size,
            nominal_fps: 30,
            vfr: false,
            keyframe_interval_s: 1.0,
            color: ColorInfo {
                primaries: "bt709".into(),
                transfer: "bt709".into(),
                matrix: "bt709".into(),
                range: "limited".into(),
                extra: Default::default(),
            },
            extra: Default::default(),
        });
    }
    let level = |v: f32| vec![v; 96_000];
    p.audio("mic", TrackKind::Mic, 48_000, 1, 0, &level(0.4));
    p.audio(
        "system_audio",
        TrackKind::SystemAudio,
        48_000,
        1,
        0,
        &level(0.2),
    );
    p.audio("music-1", TrackKind::Music, 48_000, 1, 0, &level(0.1));
    let music = p.project.recording.tracks.pop().expect("a track");
    p.project.sound_tracks.push(music);
    p.project.sounds.push(Sound {
        id: "m".into(),
        track_id: "music-1".into(),
        start_tl_ns: 500 * MS,
        src_in_ns: 0,
        src_out_ns: 500 * MS,
        fade_in_ns: 0,
        fade_out_ns: 0,
        duck_db: 0.0,
        speed: sc_core::project::Speed::ONE,
        extra: Default::default(),
    });
    p.project.edl.clips = vec![clip("a", 0, 1_000), clip("b", 1_500, 2_000)];
    p.project.audio_mix.insert(
        "mic".into(),
        AudioMixEntry {
            gain_db: -6.0,
            muted: false,
            effect: None,
            extra: Default::default(),
        },
    );
    p.project.fades.in_ns = 1_000 * MS;
    p
}

fn request(dir: &Path) -> ExportRequest {
    ExportRequest {
        project_dir: dir.to_path_buf(),
        settings: ExportSettings {
            separate: true,
            ..ExportSettings::for_format(Format::Mp4)
        },
        out_path: None,
        canvas: None,
        range: None,
    }
}

fn names(paths: impl IntoIterator<Item = std::path::PathBuf>) -> Vec<String> {
    let name = |p: std::path::PathBuf| Some(p.file_name()?.to_str()?.to_string());
    let mut v: Vec<String> = paths.into_iter().filter_map(name).collect();
    v.sort();
    v
}

#[test]
fn a_camera_that_does_not_say_its_size_still_gets_a_file() {
    let t = TempDir::new("separate-unknown");
    let mut p = project(&t);
    for t in &mut p.project.recording.tracks {
        t.video = None;
    }
    let dir = p.save();
    let s = separate(&p.project, &request(&dir), platform().local_now()).expect("plan");
    let camera = s.videos.iter().find(|v| v.show == Show::Camera);
    assert_eq!(camera.map(|v| v.canvas), Some(SizePx { w: 1280, h: 720 }));
}

#[test]
fn it_plans_only_what_the_edit_uses() {
    let t = TempDir::new("separate-plan");
    let mut p = project(&t);
    let dir = p.save();
    let now = platform().local_now();
    let s = separate(&p.project, &request(&dir), now).expect("plan");
    assert_eq!(s.folder, t.path().join("Apart"));
    let shows: Vec<_> = s.videos.iter().map(|v| (v.show, v.canvas)).collect();
    let screen = SizePx { w: 640, h: 360 };
    let camera = SizePx { w: 320, h: 240 };
    assert_eq!(shows, [(Show::Screen, screen), (Show::Camera, camera)]);
    assert!(s.videos.iter().all(|v| !v.audio && v.frames == 45));
    let sounds = |s: &sc_export::separate::Separate| names(s.sounds.iter().map(|w| w.path.clone()));
    assert_eq!(
        sounds(&s),
        ["Microphone.wav", "Music.wav", "System Audio.wav"]
    );
    assert_eq!(s.samples, 72_000);

    p.project.sounds.clear();
    if let Some(m) = p.project.audio_mix.get_mut("mic") {
        m.muted = true;
    }
    for c in &mut p.project.edl.clips {
        c.hidden = true;
    }
    std::fs::create_dir(t.path().join("Apart")).expect("mkdir");
    let s = separate(&p.project, &request(&dir), now).expect("plan");
    assert_eq!(s.folder, t.path().join("Apart 2"));
    assert_eq!(s.videos.len(), 1, "no screen where only the camera shows");
    assert_eq!(sounds(&s), ["System Audio.wav"]);
}

/// The middle of what `file` holds at `ms`, as RGB.
fn colour(file: &Path, ms: i64) -> [u8; 3] {
    let ffmpeg = sc_helpers::locate(sc_helpers::HelperKind::Ffmpeg).expect("ffmpeg");
    let out = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-ss",
            &format!("{:.3}", ms as f64 / 1e3),
            "-i",
        ])
        .arg(file)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .expect("ffmpeg");
    let at = out.stdout.len() / 2 / 3 * 3;
    assert!(at > 0, "{}", String::from_utf8_lossy(&out.stderr));
    [out.stdout[at], out.stdout[at + 1], out.stdout[at + 2]]
}

fn length(video: &Path) -> String {
    let ffprobe = sc_helpers::locate(sc_helpers::HelperKind::Ffprobe).expect("ffprobe");
    let out = Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "format=duration"])
        .args(["-of", "default=nk=1:nw=1"])
        .arg(video)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn samples(file: &Path) -> Vec<f32> {
    let bytes = std::fs::read(file).expect("wav");
    let at = bytes.windows(4).position(|w| w == b"data").expect("data") + 8;
    let v = bytes[at..].as_chunks::<8>().0;
    v.iter()
        .map(|f| f32::from_le_bytes([f[0], f[1], f[2], f[3]]))
        .collect()
}

#[test]
fn every_file_is_as_long_as_the_edit_and_at_its_own_level() {
    if !helpers_available() {
        return;
    }
    let t = TempDir::new("separate");
    let dir = project(&t).save();
    let obs = Arc::new(Obs::default());
    let job = ExportJob::start_with(platform(), request(&dir), obs.clone()).expect("start");
    let folder = job.wait().expect("export");
    assert_eq!(folder, t.path().join("Apart"));
    let done = ExportState::Done {
        path: folder.clone(),
    };
    assert_eq!(obs.last_state(), Some(done));
    let there = std::fs::read_dir(&folder).expect("folder").flatten();
    assert_eq!(
        names(there.map(|e| e.path())),
        [
            "Camera.mp4",
            "Microphone.wav",
            "Music.wav",
            "Screen.mp4",
            "System Audio.wav"
        ]
    );
    for video in ["Screen.mp4", "Camera.mp4"] {
        assert_eq!(length(&folder.join(video)), "1.500000");
        let first = colour(&folder.join(video), 0);
        assert!(
            first.iter().any(|c| *c > 24),
            "{video} does not fade in with the video: {first:?}"
        );
    }
    let mic = samples(&folder.join("Microphone.wav"));
    let music = samples(&folder.join("Music.wav"));
    assert_eq!((mic.len(), music.len()), (72_000, 72_000));
    assert!((mic[12_000] - 0.2005).abs() < 1e-3, "{}", mic[12_000]);
    assert_eq!((music[12_000], music[60_000]), (0.0, 0.0));
    assert!((music[36_000] - 0.1).abs() < 1e-3);

    let progress = obs.progress.lock().expect("progress");
    assert!(
        progress
            .windows(2)
            .all(|w| w[0].frames_done <= w[1].frames_done)
    );
    let last = progress.last().expect("progress");
    assert_eq!((last.frames_done, last.frames_total), (90, 90));
}

#[test]
fn a_canceled_export_leaves_no_folder() {
    if !helpers_available() {
        return;
    }
    let t = TempDir::new("separate-cancel");
    let dir = project(&t).save();
    let obs = Arc::new(Obs::default());
    let job = ExportJob::start_with(platform(), request(&dir), obs.clone()).expect("start");
    job.cancel();
    assert!(job.wait().is_err());
    assert_eq!(obs.last_state(), Some(ExportState::Canceled));
    assert_eq!(t.names(), vec!["Apart.sc".to_string()]);
}
