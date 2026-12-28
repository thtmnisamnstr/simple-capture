//! A video from outside a project as files it can take in, to lay it over the video (ADR-129).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sc_core::films::FilmFile;
use sc_core::image::RgbaImage;
use sc_core::project::{ColorInfo, Extra, VideoInfo};
use sc_core::time::HostTime;
use sc_geometry::{RectPx, SizePx, even_round};
use sc_platform::{
    Decoder, Error, FrameBuffer, Result, StreamTag, VideoCodec, VideoFrame, VideoWriterSpec,
    WriterFactory,
};
use sc_render::{FrameJob, OutputFormat, ScreenLayer};

use crate::job::CANCELED;
use crate::sound::until_taken;

/// The endings of the files that can be added here.
#[cfg(target_vendor = "apple")]
pub const TYPES: &[&str] = &["mp4", "mov", "m4v"];
#[cfg(not(target_vendor = "apple"))]
pub const TYPES: &[&str] = &["mp4", "mov", "m4v", "mkv", "webm"];

const KEYFRAME_INTERVAL_S: f64 = 1.0;
const MAX_FPS: f64 = 60.0;
/// The long side of the picture that stands in for the video.
const POSTER_PX: u32 = 960;

fn unreadable() -> Error {
    Error::Other("There is no video in this file that can be read.".into())
}

/// Writes the pictures of `src` into the folder `out` as this system records them.
pub fn write_video(
    decoder: &dyn Decoder,
    writers: &dyn WriterFactory,
    src: &Path,
    out: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<PathBuf> {
    std::fs::create_dir_all(out)
        .map_err(|e| Error::Other(format!("create {}: {e}", out.display())))?;
    let probe = decoder.probe(src)?;
    let len = probe.duration_ns.filter(|d| *d > 0);
    let fps = len.map_or(30.0, |d| probe.samples as f64 * 1e9 / d as f64);
    let mut frames = decoder.open_video(src).map_err(|e| {
        tracing::info!(file = %src.display(), "film: {e}");
        unreadable()
    })?;
    let size = frames.size();
    let spec = VideoWriterSpec {
        size,
        fps: fps.round().clamp(1.0, MAX_FPS) as u32,
        codec: VideoCodec::Hevc,
        keyframe_interval_s: KEYFRAME_INTERVAL_S,
        fragment_interval_s: 1.0,
        bits_per_pixel: 2.0 * VideoWriterSpec::BITS_PER_PIXEL,
    };
    let file = out.join(format!("film.{}", writers.extension()));
    let mut w = writers.video(&file, &spec)?;
    let least = (1e9 / MAX_FPS) as i64 - 1_000_000;
    let (mut first, mut last) = (None, None);
    while let Some(f) = frames.next_frame()? {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Other(CANCELED.into()));
        }
        let at = f.file_ns - *first.get_or_insert(f.file_ns);
        if f.frame.0.size() != size || last.is_some_and(|l| at - l < least) {
            continue;
        }
        last = Some(at);
        let frame = VideoFrame {
            stream: StreamTag(0),
            pts: HostTime(at),
            size,
            content_rect_pt: None,
            content_scale: None,
            buffer: f.frame,
        };
        until_taken(|| w.append_video(&frame, at))?;
        if let Some(len) = len {
            progress((at as f64 / len as f64).min(1.0));
        }
    }
    let last = last.ok_or_else(unreadable)?;
    let end = len.map_or(last, |l| l - first.unwrap_or(0).max(0));
    w.finish(Some(end.max(last + (1e9 / fps.max(1.0)) as i64)))?;
    Ok(file)
}

/// What a project needs of `src` besides its pictures, which are in `video`: its sound, written
/// into `out`, how long it is, and its first frame as a PNG, also in `out`.
pub fn finish(
    decoder: &dyn Decoder,
    writers: &dyn WriterFactory,
    (src, name): (&Path, &str),
    video: PathBuf,
    out: &Path,
    cancel: &AtomicBool,
) -> Result<(FilmFile, PathBuf, SizePx)> {
    let probe = decoder.probe(&video)?;
    let duration_ns = probe
        .duration_ns
        .filter(|d| *d > 0)
        .ok_or_else(unreadable)?;
    let first = decoder.open_video(&video)?.next_frame()?;
    let first = first.ok_or_else(unreadable)?.frame;
    let size = first.0.size();
    let poster = out.join("first.png");
    std::fs::write(&poster, sc_text::encode_png(&still(&first, None)?)?)
        .map_err(|e| Error::Other(format!("write {}: {e}", poster.display())))?;
    let sound = match crate::sound::from_file(decoder, writers, src, out, cancel) {
        Ok(v) => v.path_in(out).map(|p| (v, p)),
        Err(_) if !cancel.load(Ordering::Relaxed) => None,
        Err(e) => return Err(e),
    };
    let fps = probe.samples as f64 * 1e9 / duration_ns as f64;
    let film = FilmFile {
        name: name.into(),
        file: video,
        video: VideoInfo {
            size_px: size,
            nominal_fps: fps.round().clamp(1.0, MAX_FPS) as u32,
            vfr: true,
            keyframe_interval_s: KEYFRAME_INTERVAL_S,
            color: ColorInfo {
                primaries: "bt709".into(),
                transfer: "bt709".into(),
                matrix: "bt709".into(),
                range: "limited".into(),
                extra: Extra::new(),
            },
            extra: Extra::new(),
        },
        duration_ns,
        sound,
    };
    Ok((film, poster, size))
}

/// The part `part` of a frame, or all of it, no larger than [`POSTER_PX`].
pub(crate) fn still(frame: &FrameBuffer, part: Option<RectPx>) -> Result<RgbaImage> {
    let whole = |s: SizePx| RectPx {
        x: 0,
        y: 0,
        w: s.w,
        h: s.h,
    };
    let src = part.unwrap_or(whole(frame.0.size()));
    let size = SizePx { w: src.w, h: src.h };
    let k = (f64::from(POSTER_PX) / f64::from(size.w.max(size.h).max(1))).min(1.0);
    let side = |v: u32| even_round(f64::from(v) * k).max(2);
    let canvas = SizePx {
        w: side(size.w),
        h: side(size.h),
    };
    let background = RgbaImage {
        size: canvas,
        stride: canvas.w as usize * 4,
        data: [0, 0, 0, 255].repeat(canvas.w as usize * canvas.h as usize),
    };
    let job = FrameJob {
        canvas,
        background: &background,
        background_key: None,
        screen: Some(ScreenLayer {
            frame,
            src,
            dst: whole(canvas),
            redact: &[],
            style: Default::default(),
            finish: Default::default(),
        }),
        pointer: None,
        camera: None,
        text: &[],
        mix: None,
    };
    let data = sc_render::cpu::render_cpu(&job, OutputFormat::Rgba8)?.data;
    Ok(RgbaImage {
        data,
        ..background.clone()
    })
}
