//! "Import Video…" (ADR-092): any MP4, MOV or M4V becomes a new project, as the phone's Import
//! does (iOS ADR-028, ADR-063). The clip is re-encoded by `sc_av_apple::import` (upright,
//! constant frame rate, SDR BT.709, sound mixed to 48 kHz stereo) into a project built in
//! `<Library>/.sc-incoming/<id>.part/`, which moves into the Library with one rename once it is
//! finalized, so the Library never lists a half-made import and a crash leaves only a `.part`
//! folder for `import::sweep`. One import runs at a time; more wait in a queue.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use sc_capture_macos::import::{self as clip, ClipInfo, ImportError, Transcoded};
use sc_core::ClockKind;
use sc_core::folder::{self, LocalDateTime};
use sc_core::project::{
    AudioInfo, AudioMixEntry, ColorInfo, EndReason, Extra, ProjectState, ProjectV1, Resolution,
    ScreenSegment, SourceDescriptor, StartReason, SystemAudioMode, Track, TrackHealth, TrackKind,
    Via, VideoInfo,
};
use sc_geometry::{Aspect, Ratio, RectPx, SizePx};
use sc_platform::Decoder;
use serde_json::{Value, json};

use crate::core::{Core, Reply, lock};

pub const EXTENSIONS: [&str; 3] = ["mp4", "mov", "m4v"];
pub const MAIN_TRACK_ID: &str = "screen-000";
pub const AUDIO_TRACK_ID: &str = "device_audio";
const SEGMENT_ID: &str = "s0";
const DEVICE_ID: &str = "mac:import";
const DEVICE_NAME: &str = "Imported video";
/// The title when the file's name gives none (the phone's title for every video import).
pub const DEFAULT_TITLE: &str = "Video";
const MAX_TITLE_CHARS: usize = 100;
/// The export rule (ADR-028 rule 8): 500 MB to spare beyond the re-encoded tracks.
const SPARE_BYTES: u64 = 500_000_000;

/// An MP4, MOV or M4V file, by its extension.
pub fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
        && !p.is_dir()
}

/// The new project's title: the file's name without its extension, at most 100 characters;
/// [`DEFAULT_TITLE`] when that is empty.
pub fn title_for(src: &Path) -> String {
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .unwrap_or("");
    let t: String = stem.chars().take(MAX_TITLE_CHARS).collect();
    let t = t.trim();
    if t.is_empty() {
        DEFAULT_TITLE.to_string()
    } else {
        t.to_string()
    }
}

/// The bytes still to free before importing a clip whose tracks take `estimate`, or `None`
/// when `free` is enough (or unknown).
pub fn shortfall(estimate: u64, free: Option<u64>) -> Option<u64> {
    let need = estimate.saturating_add(SPARE_BYTES);
    free.filter(|f| *f < need).map(|f| need - f)
}

pub fn room_for(info: &ClipInfo, free: Option<u64>) -> Result<(), String> {
    match shortfall(info.estimated_bytes(), free) {
        Some(more) => Err(format!(
            "There isn't enough free space to import this clip. Free up {} and try again.",
            bytes_text(more)
        )),
        None => Ok(()),
    }
}

fn bytes_text(n: u64) -> String {
    let mb = n as f64 / 1e6;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{} MB", mb.ceil().max(1.0) as u64)
    }
}

fn video_info(size: SizePx, fps: u32) -> VideoInfo {
    VideoInfo {
        size_px: size,
        nominal_fps: fps,
        vfr: true,
        keyframe_interval_s: clip::KEYFRAME_INTERVAL_S,
        color: ColorInfo {
            primaries: "bt709".into(),
            transfer: "bt709".into(),
            matrix: "bt709".into(),
            range: "limited".into(),
            extra: Extra::new(),
        },
        extra: Extra::new(),
    }
}

fn track(id: &str, kind: TrackKind, video: Option<VideoInfo>, audio: Option<AudioInfo>) -> Track {
    let is_video = video.is_some();
    Track {
        id: id.into(),
        kind,
        segment_id: is_video.then(|| SEGMENT_ID.into()),
        take: None,
        file: format!("tracks/{id}.mov"),
        container: "mov_fragmented".into(),
        codec: if is_video { "hevc" } else { "aac" }.into(),
        first_sample_offset_ns: 0,
        duration_ns: None,
        video,
        audio,
        device: None,
        health: TrackHealth {
            frames: 0,
            dropped: 0,
            writer_not_ready: 0,
            gaps: Vec::new(),
            extra: Extra::new(),
        },
        fragment_interval_s: clip::FRAGMENT_INTERVAL_S,
        extra: Extra::new(),
    }
}

/// The project for a clip, in state `recording` until [`finalize`]: one segment over the whole
/// clip from the "Imported video" source, the picture as the main track and, with sound, a
/// device-sound track (the phone's import shape, G.1).
pub fn new_project(info: &ClipInfo, title: &str, created_at: String) -> ProjectV1 {
    let mut p = ProjectV1::new_recording(
        sc_core::ids::new_id(),
        title.to_string(),
        created_at,
        env!("CARGO_PKG_VERSION").to_string(),
        ClockKind::MachHost,
    );
    let size = info.size;
    let r = &mut p.recording;
    r.screen.fps_requested = info.fps;
    r.screen.resolution = Resolution::Native;
    r.screen.cursor = false;
    r.screen.click_highlight = false;
    r.system_audio = SystemAudioMode::Off;
    r.screen.segments.push(ScreenSegment {
        id: SEGMENT_ID.into(),
        track_id: MAIN_TRACK_ID.into(),
        start_rec_ns: 0,
        end_rec_ns: None,
        start_reason: StartReason::RecordStart,
        end_reason: None,
        via: Via::SystemPicker,
        source: SourceDescriptor::Camera {
            device_id: DEVICE_ID.into(),
            device_name: Some(DEVICE_NAME.into()),
        },
        frame_px: size,
        content_px: RectPx {
            x: 0,
            y: 0,
            w: size.w,
            h: size.h,
        },
        extra: Extra::new(),
    });
    r.tracks.push(track(
        MAIN_TRACK_ID,
        TrackKind::Screen,
        Some(video_info(size, info.fps)),
        None,
    ));
    if info.has_audio() {
        r.tracks.push(track(
            AUDIO_TRACK_ID,
            TrackKind::DeviceAudio,
            None,
            Some(AudioInfo {
                sample_rate: clip::AUDIO_RATE,
                channels: clip::AUDIO_CHANNELS,
                extra: Extra::new(),
            }),
        ));
        p.audio_mix.insert(
            AUDIO_TRACK_ID.into(),
            AudioMixEntry {
                gain_db: 0.0,
                muted: false,
                effect: None,
                extra: Extra::new(),
            },
        );
    }
    p.recording
        .extra
        .insert("mac".into(), json!({ "origin": "import", "kind": "video" }));
    if p.output.canvas.aspect == Aspect::Original {
        p.output.canvas.ratio = Ratio::of(size);
    }
    p
}

/// Fills lengths and health from the written files and marks the project finalized. A sound
/// track that cannot be read is dropped (the picture is what was asked for).
pub fn finalize(
    dir: &Path,
    p: &mut ProjectV1,
    done: &Transcoded,
    t0_host_ns: i64,
    decoder: &dyn Decoder,
) -> Result<(), String> {
    let mut duration = None;
    let mut dropped = Vec::new();
    for t in &mut p.recording.tracks {
        let path = t.path_in(dir).map_err(|e| e.to_string())?;
        let probe = decoder
            .probe(&path)
            .ok()
            .filter(|pr| pr.readable && pr.samples > 0);
        let main = t.id == MAIN_TRACK_ID;
        let Some(probe) = probe else {
            if main {
                return Err("The imported picture can't be read back.".into());
            }
            dropped.push(t.id.clone());
            continue;
        };
        let origin = match (&t.audio, main) {
            (Some(a), false) => decoder
                .open_audio(&path, a.sample_rate, a.channels)
                .map(|r| r.first_sample_file_ns())
                .unwrap_or(0),
            _ => 0,
        };
        t.first_sample_offset_ns = origin;
        t.duration_ns = probe.duration_ns.map(|end| (end - origin).max(0));
        t.health.frames = if main {
            done.video_frames
        } else {
            done.audio_frames.unwrap_or(probe.samples)
        };
        if main {
            duration = probe.duration_ns;
            if let (Some(v), Some(size)) = (t.video.as_mut(), probe.size)
                && size.w > 0
                && size.h > 0
            {
                v.size_px = size;
            }
        }
    }
    let duration = duration
        .filter(|d| *d > 0)
        .ok_or("The imported picture has no length.")?;
    p.recording.tracks.retain(|t| !dropped.contains(&t.id));
    for id in &dropped {
        p.audio_mix.remove(id);
    }
    if let Some(s) = p.recording.screen.segments.first_mut() {
        s.end_rec_ns = Some(duration);
        s.end_reason = Some(EndReason::RecordStop);
    }
    p.recording.start_host_ns = t0_host_ns;
    p.recording.stop_host_ns = Some(t0_host_ns + duration);
    p.edl = sc_core::edit::edl_between_pauses(duration, &[]);
    p.state = ProjectState::Finalized;
    p.save(dir).map_err(|e| e.to_string())
}

/// Imports the clip at `src` into the Library at `root`; returns the new project's folder.
/// `host_now` stamps the recording's start (it has no other meaning for an import). Nothing is
/// left behind when it fails or is cancelled.
pub fn import_video(
    src: &Path,
    root: &Path,
    free: Option<u64>,
    decoder: &dyn Decoder,
    host_now: &dyn Fn() -> i64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<PathBuf, String> {
    let info = clip::probe_clip(src).map_err(|e| e.to_string())?;
    room_for(&info, free)?;
    if cancel.load(Ordering::SeqCst) {
        return Err(ImportError::Cancelled.to_string());
    }
    crate::import::sweep(root);
    let now = LocalDateTime::now();
    let mut p = new_project(&info, &title_for(src), folder::rfc3339(&now));
    let part = crate::import::part_dir(root, &p.id).ok_or("The new project's id is not valid.")?;
    let made = (|| {
        std::fs::create_dir_all(part.join("tracks"))
            .map_err(|e| format!("create {}: {e}", part.display()))?;
        p.save(&part).map_err(|e| e.to_string())?;
        let audio = info
            .has_audio()
            .then(|| part.join(format!("tracks/{AUDIO_TRACK_ID}.mov")));
        let t0 = host_now();
        let done = clip::transcode(
            src,
            &info,
            &part.join(format!("tracks/{MAIN_TRACK_ID}.mov")),
            audio.as_deref(),
            cancel,
            progress,
        )
        .map_err(|e| e.to_string())?;
        if done.audio_frames.is_none_or(|n| n == 0)
            && let Some(a) = &audio
        {
            let _ = std::fs::remove_file(a);
        }
        finalize(&part, &mut p, &done, t0, decoder)?;
        let dir = folder::create_project_dir(root, &now, &p.title).map_err(|e| e.to_string())?;
        // rename(2) onto an empty directory takes its place.
        std::fs::rename(&part, &dir).map_err(|e| {
            let _ = std::fs::remove_dir(&dir);
            format!("move the project into the Library: {e}")
        })?;
        Ok(dir)
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    made
}

/// Clips waiting for the import that is running, and that import's cancel flag.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<PathBuf>,
    running: Option<Arc<AtomicBool>>,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    waiting: VecDeque::new(),
    running: None,
});

fn name_of(p: &Path) -> String {
    p.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("This clip")
        .to_string()
}

impl Core {
    /// "Import Video…" in the Library or the File menu: asks for a video and imports it.
    /// `null` when the person cancels.
    pub fn import_video_choose(self: &Arc<Self>) -> Reply {
        let (tx, rx) = std::sync::mpsc::channel();
        self.platform.desktop().choose_file(
            "Videos",
            &EXTENSIONS,
            Box::new(move |p| {
                let _ = tx.send(p);
            }),
        );
        let Some(src) = rx
            .recv()
            .map_err(|_| "the file chooser went away".to_string())?
        else {
            return Ok(Value::Null);
        };
        if !is_video(&src) {
            return Err("Choose an MP4, MOV or M4V video.".into());
        }
        self.import_videos(vec![src]);
        Ok(json!({ "started": true }))
    }

    /// Queues the videos among `paths` (a drop on the Library) and starts importing.
    pub fn import_videos(self: &Arc<Self>, paths: Vec<PathBuf>) {
        let videos: Vec<PathBuf> = paths.into_iter().filter(|p| is_video(p)).collect();
        if videos.is_empty() {
            return;
        }
        let start = {
            let mut q = lock(&QUEUE);
            q.waiting.extend(videos);
            let idle = q.running.is_none();
            if idle {
                q.running = Some(Arc::new(AtomicBool::new(false)));
            }
            idle
        };
        if !start {
            self.emit_import_queue();
            return;
        }
        let core = self.clone();
        let spawned = std::thread::Builder::new()
            .name("video-import".into())
            .spawn(move || core.run_imports());
        if let Err(e) = spawned {
            lock(&QUEUE).running = None;
            self.emit(
                "video-import",
                json!({ "state": "failed", "error": e.to_string() }),
            );
        }
    }

    /// Cancel: stops the import that is running and drops the ones waiting.
    pub fn import_video_cancel(&self) -> Reply {
        let mut q = lock(&QUEUE);
        q.waiting.clear();
        if let Some(c) = &q.running {
            c.store(true, Ordering::SeqCst);
        }
        Ok(Value::Null)
    }

    fn emit_import_queue(&self) {
        let waiting = lock(&QUEUE).waiting.len();
        self.emit(
            "video-import",
            json!({ "state": "queued", "waiting": waiting }),
        );
    }

    fn run_imports(self: Arc<Self>) {
        loop {
            let (src, cancel, waiting) = {
                let mut q = lock(&QUEUE);
                match q.waiting.pop_front() {
                    // Cancel emptied the queue, so this one was asked for since.
                    Some(src) => {
                        let cancel = Arc::new(AtomicBool::new(false));
                        q.running = Some(cancel.clone());
                        (src, cancel, q.waiting.len())
                    }
                    None => {
                        q.running = None;
                        drop(q);
                        self.emit("video-import", json!({ "state": "idle" }));
                        return;
                    }
                }
            };
            let name = name_of(&src);
            let root = self.projects_dir();
            let free = self.platform.free_disk_bytes(&root).ok();
            let decoder = self.platform.decoder();
            self.emit(
                "video-import",
                json!({ "state": "preparing", "name": name, "fraction": 0.0, "waiting": waiting }),
            );
            let core = self.clone();
            let progress_name = name.clone();
            let mut progress = move |f: f64| {
                core.emit(
                    "video-import",
                    json!({ "state": "preparing", "name": progress_name, "fraction": f, "waiting": waiting }),
                );
            };
            let platform = self.platform.clone();
            let r = import_video(
                &src,
                &root,
                free,
                decoder.as_ref(),
                &|| platform.host_now().0,
                &cancel,
                &mut progress,
            );
            match r {
                Ok(dir) => {
                    self.emit("library-changed", json!({}));
                    self.emit("library-opened", json!({ "dir": dir }));
                    self.emit(
                        "video-import",
                        json!({ "state": "done", "name": name, "dir": dir }),
                    );
                }
                Err(_) if cancel.load(Ordering::SeqCst) => {
                    self.emit(
                        "video-import",
                        json!({ "state": "cancelled", "name": name }),
                    );
                }
                Err(e) => {
                    tracing::warn!(path = %src.display(), "import a video: {e}");
                    self.emit(
                        "video-import",
                        json!({ "state": "failed", "name": name, "error": e }),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mp4_mov_and_m4v_files_are_videos() {
        assert!(is_video(Path::new("/x/Clip.MOV")));
        assert!(is_video(Path::new("/x/a.mp4")));
        assert!(is_video(Path::new("/x/a.m4v")));
        assert!(!is_video(Path::new("/x/a.gif")));
        assert!(!is_video(Path::new("/x/Demo.sc")));
        assert!(!is_video(Path::new("/x/mov")));
    }

    #[test]
    fn the_title_is_the_files_name_counted_in_characters() {
        assert_eq!(title_for(Path::new("/x/Team demo.mov")), "Team demo");
        assert_eq!(title_for(Path::new("/x/ .mp4")), DEFAULT_TITLE);
        let long = format!("/x/{}.mov", "é".repeat(150));
        assert_eq!(title_for(Path::new(&long)).chars().count(), 100);
        let emoji = format!("/x/{}.mov", "🎬".repeat(120));
        assert_eq!(title_for(Path::new(&emoji)), "🎬".repeat(100));
    }

    #[test]
    fn imports_keep_500_mb_spare() {
        assert_eq!(shortfall(1_000_000_000, None), None);
        assert_eq!(shortfall(1_000_000_000, Some(2_000_000_000)), None);
        assert_eq!(
            shortfall(1_000_000_000, Some(1_400_000_000)),
            Some(100_000_000)
        );
        assert_eq!(bytes_text(100_000_000), "100 MB");
        assert_eq!(bytes_text(2_345_000_000), "2.3 GB");
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            let d =
                std::env::temp_dir().join(format!("sc-video-import-{}", sc_core::ids::new_id()));
            std::fs::create_dir_all(&d).expect("scratch");
            Scratch(d)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// One second of grey at 25 fps through the recorder's own writer.
    fn clip(path: &Path) {
        use sc_platform::{
            CpuNv12Frame, FrameBuffer, StreamTag, VideoCodec, VideoFrame, VideoWriterSpec,
        };
        let size = SizePx { w: 160, h: 120 };
        let spec = VideoWriterSpec {
            size,
            fps: 25,
            codec: VideoCodec::H264,
            keyframe_interval_s: 1.0,
            fragment_interval_s: 1.0,
            bits_per_pixel: 0.2,
        };
        let mut w = sc_capture_macos::writers()
            .video(path, &spec)
            .expect("writer");
        for i in 0..25i64 {
            let f = VideoFrame {
                stream: StreamTag(1),
                pts: sc_core::time::HostTime(0),
                size,
                content_rect_pt: None,
                content_scale: None,
                buffer: FrameBuffer(Arc::new(CpuNv12Frame::filled(size, 120, 128, 128, false))),
            };
            loop {
                match w.append_video(&f, i * 40_000_000).expect("append") {
                    sc_platform::Append::Written => break,
                    sc_platform::Append::NotReady => {
                        std::thread::sleep(std::time::Duration::from_millis(1))
                    }
                }
            }
        }
        w.finish(None).expect("finish");
    }

    fn lands(root: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| folder::is_project_dir(p))
            .collect()
    }

    fn leftovers(root: &Path) -> usize {
        std::fs::read_dir(root.join(crate::library::INCOMING))
            .map(|rd| rd.count())
            .unwrap_or(0)
    }

    #[test]
    fn a_video_becomes_a_finalized_project_in_the_library() {
        let s = Scratch::new();
        let src = s.0.join("Team demo.mp4");
        clip(&s.0.join("Team demo.mov"));
        std::fs::rename(s.0.join("Team demo.mov"), &src).expect("rename");
        let root = s.0.join("Library");
        let decoder = sc_capture_macos::decoder();
        let mut seen = Vec::new();
        let dir = import_video(
            &src,
            &root,
            Some(u64::MAX),
            decoder.as_ref(),
            &|| 42,
            &AtomicBool::new(false),
            &mut |f| seen.push(f),
        )
        .expect("import");
        assert_eq!(lands(&root), vec![dir.clone()]);
        assert_eq!(leftovers(&root), 0, "nothing stays in .sc-incoming");
        assert!(
            dir.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(" Team demo.sc")),
            "{}",
            dir.display()
        );
        let p = ProjectV1::load(&dir).expect("load");
        assert_eq!(p.state, ProjectState::Finalized);
        assert_eq!(p.title, "Team demo");
        assert!(p.missing_files(&dir).is_empty());
        let ids: Vec<&str> = p.recording.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, [MAIN_TRACK_ID], "no sound track for a silent clip");
        let t = &p.recording.tracks[0];
        assert_eq!(
            t.video.as_ref().map(|v| (v.size_px, v.nominal_fps)),
            Some((SizePx { w: 160, h: 120 }, 25))
        );
        assert_eq!(t.health.frames, 25);
        let d = p.duration_ns().expect("length");
        assert!((d - 1_000_000_000).abs() < 50_000_000, "length {d}");
        assert_eq!(p.recording.start_host_ns, 42);
        assert_eq!(p.recording.stop_host_ns, Some(42 + d));
        assert_eq!(p.recording.screen.segments[0].end_rec_ns, Some(d));
        assert_eq!(p.edl.clips.len(), 1);
        assert_eq!(
            p.recording.extra.get("mac"),
            Some(&json!({ "origin": "import", "kind": "video" }))
        );
        assert_eq!(seen.last(), Some(&1.0));
        assert!(src.exists(), "the original stays where it is");
    }

    #[test]
    fn a_cancelled_or_refused_import_leaves_nothing() {
        let s = Scratch::new();
        let src = s.0.join("clip.mov");
        clip(&src);
        let root = s.0.join("Library");
        let decoder = sc_capture_macos::decoder();
        let err = import_video(
            &src,
            &root,
            None,
            decoder.as_ref(),
            &|| 0,
            &AtomicBool::new(true),
            &mut |_| {},
        )
        .expect_err("cancelled");
        assert_eq!(err, "The import was cancelled.");
        let err = import_video(
            &src,
            &root,
            Some(1_000),
            decoder.as_ref(),
            &|| 0,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .expect_err("no space");
        assert!(
            err.starts_with("There isn't enough free space to import this clip. Free up "),
            "{err}"
        );
        let text = s.0.join("notes.mp4");
        std::fs::write(&text, b"not a movie").expect("write");
        assert!(
            import_video(
                &text,
                &root,
                None,
                decoder.as_ref(),
                &|| 0,
                &AtomicBool::new(false),
                &mut |_| {}
            )
            .is_err()
        );
        assert!(lands(&root).is_empty());
        assert_eq!(leftovers(&root), 0);
    }
}
