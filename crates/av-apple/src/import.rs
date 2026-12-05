//! Any video as a new project's tracks (ADR-092): the phone's import rules (iOS ADR-028) on
//! AVFoundation. One `AVAssetReader` with two outputs: the picture through an
//! `AVVideoComposition` that turns it upright, renders a constant frame rate and converts to
//! 8-bit SDR BT.709 (`420v`; HDR is tone-mapped because the composition's colour is BT.709),
//! and every sound track mixed to 48 kHz stereo float. Both feed the recorder's own writers, so
//! an imported track has exactly the settings of a recorded one. The first frame is at file
//! time zero.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_av_foundation::{
    AVAsset, AVAssetReader, AVAssetReaderAudioMixOutput, AVAssetReaderOutput, AVAssetReaderStatus,
    AVAssetReaderVideoCompositionOutput, AVAssetTrack, AVMediaCharacteristicContainsHDRVideo,
    AVMediaTypeAudio, AVMediaTypeVideo, AVMutableVideoComposition,
    AVMutableVideoCompositionInstruction, AVMutableVideoCompositionLayerInstruction, AVURLAsset,
    AVVideoColorPrimaries_ITU_R_709_2, AVVideoCompositionInstruction,
    AVVideoCompositionInstructionProtocol, AVVideoCompositionLayerInstruction,
    AVVideoTransferFunction_ITU_R_709_2, AVVideoYCbCrMatrix_ITU_R_709_2,
};
use objc2_core_foundation::{CGAffineTransform, CGSize};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeRange};
use objc2_core_video::{kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferPixelFormatTypeKey};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use sc_geometry::SizePx;
use sc_platform::{AudioWriterSpec, TrackWriter, VideoCodec, VideoWriterSpec};

use crate::frames::{MacAudioSample, PIX_420V};
use crate::util::{
    as_obj, cfstr_as_ns, cmtime_to_ns, dict, ns_error_text, ns_to_cmtime, nsstr, num_b, num_f,
    num_i,
};
use crate::writer::{AudioWriter, VideoWriter, key};

/// Output frame rates are whole numbers from 1 to 60; slow-motion and 120 Hz clips come out at
/// 60, a clip without a rate at 30.
pub const MAX_FPS: u32 = 60;
/// The long side of the output is at most this many pixels (4K UHD).
pub const MAX_LONG_SIDE: f64 = 3840.0;
pub const AUDIO_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: u16 = 2;
/// The recorder's own track settings (sc_record's session control).
pub const KEYFRAME_INTERVAL_S: f64 = 1.0;
pub const FRAGMENT_INTERVAL_S: f64 = 1.0;
/// How long a writer may stay "not ready" before the import gives up.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);

/// What an import says when it stops; the text is shown as is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    Cancelled,
    NoVideo,
    Unreadable(String),
    Failed(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Cancelled => f.write_str("The import was cancelled."),
            ImportError::NoVideo => f.write_str("This file has no video to import."),
            ImportError::Unreadable(why) => write!(f, "This video can't be read. {why}"),
            ImportError::Failed(why) => write!(f, "The clip could not be imported. {why}"),
        }
    }
}

impl std::error::Error for ImportError {}

/// The facts about a clip that the import needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipInfo {
    /// The stored picture size, before rotation.
    pub natural: SizePx,
    /// The upright output size (even numbers).
    pub size: SizePx,
    /// Draws the stored picture into the upright output.
    pub render_transform: CGAffineTransform,
    pub fps: u32,
    /// The video track's end: the project's length.
    pub duration_ns: i64,
    pub audio_tracks: usize,
    pub hdr: bool,
}

impl ClipInfo {
    pub fn has_audio(&self) -> bool {
        self.audio_tracks > 0
    }

    pub fn video_spec(&self) -> VideoWriterSpec {
        VideoWriterSpec {
            size: self.size,
            fps: self.fps,
            codec: VideoCodec::Hevc,
            keyframe_interval_s: KEYFRAME_INTERVAL_S,
            fragment_interval_s: FRAGMENT_INTERVAL_S,
            bits_per_pixel: crate::DEFAULT_BITS_PER_PIXEL,
        }
    }

    pub fn audio_spec() -> AudioWriterSpec {
        AudioWriterSpec {
            sample_rate: AUDIO_RATE,
            channels: AUDIO_CHANNELS,
            bitrate: AudioWriterSpec::aac_bitrate(AUDIO_RATE, AUDIO_CHANNELS),
            fragment_interval_s: FRAGMENT_INTERVAL_S,
        }
    }

    /// The re-encoded tracks' size: the recorder's HEVC bitrate plus stereo AAC.
    pub fn estimated_bytes(&self) -> u64 {
        let v = self.video_spec();
        let mut bits_per_s = (f64::from(self.size.w)
            * f64::from(self.size.h)
            * f64::from(self.fps)
            * v.bits_per_pixel)
            .max(100_000.0);
        if self.has_audio() {
            bits_per_s += f64::from(Self::audio_spec().bitrate);
        }
        (bits_per_s * self.duration_ns.max(0) as f64 / 1e9 / 8.0) as u64
    }
}

pub fn output_fps(nominal: f32) -> u32 {
    if !nominal.is_finite() || nominal <= 0.0 {
        return 30;
    }
    (nominal.round() as u32).clamp(1, MAX_FPS)
}

fn concat(a: CGAffineTransform, b: CGAffineTransform) -> CGAffineTransform {
    CGAffineTransform {
        a: a.a * b.a + a.b * b.c,
        b: a.a * b.b + a.b * b.d,
        c: a.c * b.a + a.d * b.c,
        d: a.c * b.b + a.d * b.d,
        tx: a.tx * b.a + a.ty * b.c + b.tx,
        ty: a.tx * b.b + a.ty * b.d + b.ty,
    }
}

fn apply(t: CGAffineTransform, x: f64, y: f64) -> (f64, f64) {
    (t.a * x + t.c * y + t.tx, t.b * x + t.d * y + t.ty)
}

/// The upright size and the transform that draws the stored picture into it: the clip's
/// `preferredTransform` moved so the rotated picture starts at the origin, then scaled down
/// when its long side exceeds [`MAX_LONG_SIDE`]. Sizes are rounded down to even numbers.
pub fn upright(
    natural_w: f64,
    natural_h: f64,
    t: CGAffineTransform,
) -> (SizePx, CGAffineTransform) {
    let corners = [
        apply(t, 0.0, 0.0),
        apply(t, natural_w, 0.0),
        apply(t, 0.0, natural_h),
        apply(t, natural_w, natural_h),
    ];
    let min_x = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
    let max_x = corners
        .iter()
        .map(|c| c.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
    let max_y = corners
        .iter()
        .map(|c| c.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut transform = concat(
        t,
        CGAffineTransform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: -min_x,
            ty: -min_y,
        },
    );
    let (mut w, mut h) = (max_x - min_x, max_y - min_y);
    let long = w.max(h);
    if long > MAX_LONG_SIDE {
        let s = MAX_LONG_SIDE / long;
        transform = concat(
            transform,
            CGAffineTransform {
                a: s,
                b: 0.0,
                c: 0.0,
                d: s,
                tx: 0.0,
                ty: 0.0,
            },
        );
        w *= s;
        h *= s;
    }
    let even = |v: f64| ((v.round().max(0.0) as u32) & !1).max(2);
    (
        SizePx {
            w: even(w),
            h: even(h),
        },
        transform,
    )
}

fn asset_at(path: &Path) -> Result<Retained<AVURLAsset>, ImportError> {
    if !path.is_file() {
        return Err(ImportError::Unreadable(format!(
            "{} isn't a file.",
            path.display()
        )));
    }
    let s = path
        .to_str()
        .ok_or_else(|| ImportError::Unreadable("Its name isn't readable.".into()))?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(s));
    // SAFETY: a valid file URL.
    Ok(unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) })
}

#[allow(deprecated)]
fn tracks(asset: &AVAsset, video: bool) -> Result<Retained<NSArray<AVAssetTrack>>, ImportError> {
    // SAFETY: framework constants; the synchronous getter loads the asset's tracks.
    unsafe {
        let mt = if video {
            AVMediaTypeVideo
        } else {
            AVMediaTypeAudio
        };
        let mt = key(mt, "AVMediaType").map_err(|e| ImportError::Failed(e.to_string()))?;
        Ok(asset.tracksWithMediaType(mt))
    }
}

/// Reads what [`transcode`] needs to know about the clip at `path`.
pub fn probe_clip(path: &Path) -> Result<ClipInfo, ImportError> {
    let asset = asset_at(path)?;
    probe_asset(&asset)
}

/// [`probe_clip`] for an asset already open (a file, or a composition in tests).
pub fn probe_asset(asset: &AVAsset) -> Result<ClipInfo, ImportError> {
    let video = tracks(asset, true)?;
    let audio = tracks(asset, false)?;
    let track = video.firstObject().ok_or(ImportError::NoVideo)?;
    // SAFETY: plain getters on a loaded track; the framework constant may be missing.
    let (natural, transform, nominal, range, hdr) = unsafe {
        let hdr =
            AVMediaCharacteristicContainsHDRVideo.is_some_and(|c| track.hasMediaCharacteristic(c));
        (
            track.naturalSize(),
            track.preferredTransform(),
            track.nominalFrameRate(),
            track.timeRange(),
            hdr,
        )
    };
    if natural.width <= 0.0 || natural.height <= 0.0 {
        return Err(ImportError::NoVideo);
    }
    let start = cmtime_to_ns(range.start).unwrap_or(0);
    let end = cmtime_to_ns(range.duration).map(|d| start + d).unwrap_or(0);
    if end <= 0 {
        return Err(ImportError::NoVideo);
    }
    let (size, render_transform) = upright(natural.width, natural.height, transform);
    Ok(ClipInfo {
        natural: SizePx {
            w: natural.width.round() as u32,
            h: natural.height.round() as u32,
        },
        size,
        render_transform,
        fps: output_fps(nominal),
        duration_ns: end,
        audio_tracks: audio.count(),
        hdr,
    })
}

/// What [`transcode`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transcoded {
    pub video_frames: u64,
    /// Sample frames written to the sound track; `None` without one.
    pub audio_frames: Option<u64>,
}

fn composition(
    track: &AVAssetTrack,
    info: &ClipInfo,
) -> Result<Retained<AVMutableVideoComposition>, ImportError> {
    let k = |v: Option<&'static NSString>, n: &str| {
        key(v, n).map_err(|e| ImportError::Failed(e.to_string()))
    };
    // SAFETY: the composition and its instructions are built before the reader uses them.
    unsafe {
        let layer =
            AVMutableVideoCompositionLayerInstruction::videoCompositionLayerInstructionWithAssetTrack(
                track,
            );
        layer.setTransform_atTime(info.render_transform, ns_to_cmtime(0));
        let instruction = AVMutableVideoCompositionInstruction::videoCompositionInstruction();
        instruction.setTimeRange(CMTimeRange {
            start: ns_to_cmtime(0),
            duration: ns_to_cmtime(info.duration_ns),
        });
        let base_layer: &AVVideoCompositionLayerInstruction = &layer;
        instruction.setLayerInstructions(&NSArray::from_slice(&[base_layer]));
        let base: &AVVideoCompositionInstruction = &instruction;
        let proto: &ProtocolObject<dyn AVVideoCompositionInstructionProtocol> =
            ProtocolObject::from_ref(base);
        let c = AVMutableVideoComposition::videoComposition();
        c.setInstructions(&NSArray::from_slice(&[proto]));
        c.setRenderSize(CGSize {
            width: f64::from(info.size.w),
            height: f64::from(info.size.h),
        });
        c.setFrameDuration(CMTime::new(1, info.fps.max(1) as i32));
        c.setColorPrimaries(Some(k(AVVideoColorPrimaries_ITU_R_709_2, "709 primaries")?));
        c.setColorTransferFunction(Some(k(
            AVVideoTransferFunction_ITU_R_709_2,
            "709 transfer",
        )?));
        c.setColorYCbCrMatrix(Some(k(AVVideoYCbCrMatrix_ITU_R_709_2, "709 matrix")?));
        Ok(c)
    }
}

fn audio_settings() -> Retained<NSDictionary<NSString, AnyObject>> {
    let lpcm = num_i(i64::from(u32::from_be_bytes(*b"lpcm")));
    let rate = num_f(f64::from(AUDIO_RATE));
    let ch = num_i(i64::from(AUDIO_CHANNELS));
    let bits = num_i(32);
    let (yes, no) = (num_b(true), num_b(false));
    let keys = [
        nsstr("AVFormatIDKey"),
        nsstr("AVSampleRateKey"),
        nsstr("AVNumberOfChannelsKey"),
        nsstr("AVLinearPCMBitDepthKey"),
        nsstr("AVLinearPCMIsFloatKey"),
        nsstr("AVLinearPCMIsBigEndianKey"),
        nsstr("AVLinearPCMIsNonInterleaved"),
    ];
    dict(&[
        (&keys[0], as_obj(&*lpcm)),
        (&keys[1], as_obj(&*rate)),
        (&keys[2], as_obj(&*ch)),
        (&keys[3], as_obj(&*bits)),
        (&keys[4], as_obj(&*yes)),
        (&keys[5], as_obj(&*no)),
        (&keys[6], as_obj(&*no)),
    ])
}

fn video_settings() -> Retained<NSDictionary<NSString, AnyObject>> {
    let pf = num_i(i64::from(PIX_420V));
    let empty: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
    // SAFETY: CoreVideo key constants.
    unsafe {
        dict(&[
            (cfstr_as_ns(kCVPixelBufferPixelFormatTypeKey), as_obj(&*pf)),
            (
                cfstr_as_ns(kCVPixelBufferIOSurfacePropertiesKey),
                as_obj(&*empty),
            ),
        ])
    }
}

fn reader_error(r: &AVAssetReader) -> Option<String> {
    // SAFETY: plain getter.
    unsafe { r.error() }.map(|e| ns_error_text(&e))
}

/// Re-encodes the clip at `src` (probed as `info`) into the video track `video_out` and, when
/// the clip has sound and `audio_out` is given, the mixed sound into `audio_out`. `progress`
/// gets 0…1. Setting `cancel` stops it with [`ImportError::Cancelled`]; the caller removes the
/// half-written files.
pub fn transcode(
    src: &Path,
    info: &ClipInfo,
    video_out: &Path,
    audio_out: Option<&Path>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Transcoded, ImportError> {
    let asset = asset_at(src)?;
    transcode_asset(&asset, info, video_out, audio_out, cancel, progress)
}

/// [`transcode`] for an asset already open.
pub fn transcode_asset(
    asset: &AVAsset,
    info: &ClipInfo,
    video_out: &Path,
    audio_out: Option<&Path>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Transcoded, ImportError> {
    let track = tracks(asset, true)?
        .firstObject()
        .ok_or(ImportError::NoVideo)?;
    let audio_tracks = match audio_out {
        Some(_) => tracks(asset, false)?,
        None => NSArray::new(),
    };
    let composition = composition(&track, info)?;
    // SAFETY: a loaded asset; outputs are added before startReading and used from this thread.
    let (reader, video, audio) = unsafe {
        let reader = AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), asset)
            .map_err(|e| ImportError::Unreadable(ns_error_text(&e)))?;
        reader.setTimeRange(CMTimeRange {
            start: ns_to_cmtime(0),
            duration: ns_to_cmtime(info.duration_ns),
        });
        let video = AVAssetReaderVideoCompositionOutput::assetReaderVideoCompositionOutputWithVideoTracks_videoSettings(
            &NSArray::from_slice(&[&*track]),
            Some(&video_settings()),
        );
        video.setVideoComposition(Some(&composition));
        video.setAlwaysCopiesSampleData(false);
        if !reader.canAddOutput(&video) {
            return Err(ImportError::Failed("The video could not be read.".into()));
        }
        reader.addOutput(&video);
        let mut audio = None;
        if audio_tracks.count() > 0 {
            let out =
                AVAssetReaderAudioMixOutput::assetReaderAudioMixOutputWithAudioTracks_audioSettings(
                    &audio_tracks,
                    Some(&audio_settings()),
                );
            out.setAlwaysCopiesSampleData(false);
            if reader.canAddOutput(&out) {
                reader.addOutput(&out);
                audio = Some(out);
            }
        }
        (reader, video, audio)
    };
    let mut vw = VideoWriter::create(video_out, &info.video_spec())
        .map_err(|e| ImportError::Failed(e.to_string()))?;
    let mut aw = match (&audio, audio_out) {
        (Some(_), Some(path)) => Some(
            AudioWriter::create(path, &ClipInfo::audio_spec())
                .map_err(|e| ImportError::Failed(e.to_string()))?,
        ),
        _ => None,
    };
    // SAFETY: outputs are added.
    if cancel.load(Ordering::SeqCst) || !unsafe { reader.startReading() } {
        if cancel.load(Ordering::SeqCst) {
            return Err(ImportError::Cancelled);
        }
        return Err(ImportError::Unreadable(
            reader_error(&reader).unwrap_or_else(|| "Reading did not start.".into()),
        ));
    }
    let result = pump(
        &reader,
        &video,
        audio.as_deref().map(|a| -> &AVAssetReaderOutput { a }),
        &mut vw,
        aw.as_mut(),
        info.duration_ns,
        cancel,
        progress,
    );
    if result.is_err() {
        // SAFETY: cancelling is allowed in any state; the read loop has stopped.
        unsafe { reader.cancelReading() };
    }
    let (video_frames, audio_frames) = result?;
    let v = Box::new(vw)
        .finish(None)
        .map_err(|e| ImportError::Failed(e.to_string()))?;
    let a = aw
        .map(|w| Box::new(w).finish(None))
        .transpose()
        .map_err(|e| ImportError::Failed(e.to_string()))?;
    if cancel.load(Ordering::SeqCst) {
        return Err(ImportError::Cancelled);
    }
    if v.samples == 0 || video_frames == 0 {
        return Err(ImportError::NoVideo);
    }
    progress(1.0);
    Ok(Transcoded {
        video_frames,
        audio_frames: a.map(|_| audio_frames),
    })
}

fn next(reader: &AVAssetReader, out: &AVAssetReaderOutput) -> Option<Retained<CMSampleBuffer>> {
    // SAFETY: reading has started; plain getter and copy.
    unsafe {
        if reader.status() != AVAssetReaderStatus::Reading {
            return None;
        }
        out.copyNextSampleBuffer()
    }
}

fn pts_ns(sb: &CMSampleBuffer) -> Option<i64> {
    // SAFETY: a valid sample buffer.
    cmtime_to_ns(unsafe { sb.presentation_time_stamp() })
}

fn wait_ready(w: &dyn TrackWriter, cancel: &AtomicBool) -> Result<(), ImportError> {
    let start = Instant::now();
    while !w.is_ready() {
        if cancel.load(Ordering::SeqCst) {
            return Err(ImportError::Cancelled);
        }
        if start.elapsed() > STALL_TIMEOUT {
            return Err(ImportError::Failed(
                "The video encoder stopped responding.".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Takes samples from both outputs in time order (which keeps the reader's buffers balanced)
/// and appends them with the first frame at file time zero.
#[allow(clippy::too_many_arguments)]
fn pump(
    reader: &AVAssetReader,
    video_out: &AVAssetReaderOutput,
    audio_out: Option<&AVAssetReaderOutput>,
    vw: &mut VideoWriter,
    mut aw: Option<&mut AudioWriter>,
    duration_ns: i64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<(u64, u64), ImportError> {
    let fail = |fallback: ImportError| {
        if cancel.load(Ordering::SeqCst) {
            return ImportError::Cancelled;
        }
        reader_error(reader).map_or(fallback, ImportError::Unreadable)
    };
    let mut video = next(reader, video_out);
    let origin = match video.as_deref().and_then(pts_ns) {
        Some(o) => o,
        None => return Err(fail(ImportError::NoVideo)),
    };
    let mut audio = audio_out.and_then(|o| next(reader, o));
    let (mut frames, mut samples, mut last_video, mut shown) = (0u64, 0u64, None::<i64>, -1.0);
    while video.is_some() || audio.is_some() {
        if cancel.load(Ordering::SeqCst) {
            return Err(ImportError::Cancelled);
        }
        let take_video = match (&video, &audio) {
            (Some(v), Some(a)) => pts_ns(v).unwrap_or(i64::MIN) <= pts_ns(a).unwrap_or(i64::MAX),
            (v, _) => v.is_some(),
        };
        if take_video {
            let sb = video.take().expect("a video sample");
            if let (Some(rec), Some(pb)) = (
                pts_ns(&sb).map(|p| p - origin),
                // SAFETY: a valid sample buffer; the getter returns a +1 reference or None.
                unsafe { sb.image_buffer() },
            ) && rec >= 0
                && last_video.is_none_or(|l| rec > l)
            {
                wait_ready(vw, cancel)?;
                vw.append_pixel_buffer(&pb, rec)
                    .map_err(|e| ImportError::Failed(e.to_string()))?;
                last_video = Some(rec);
                frames += 1;
                if duration_ns > 0 {
                    let p = (rec as f64 / duration_ns as f64).clamp(0.0, 0.99);
                    if p - shown >= 0.01 {
                        shown = p;
                        progress(p);
                    }
                }
            }
            video = next(reader, video_out);
        } else {
            let sb = audio.take().expect("an audio sample");
            if let (Some(w), Some(buf), Some(pts)) = (
                aw.as_deref_mut(),
                MacAudioSample::audio_buffer(&sb),
                pts_ns(&sb),
            ) && buf.sample_rate > 0
            {
                // Sound before the first frame is trimmed: writing starts `skip` frames in.
                let rec = pts - origin;
                let skip = if rec < 0 {
                    let drop = ((-rec) as f64 * f64::from(buf.sample_rate) / 1e9).round();
                    u32::try_from(drop as u64).unwrap_or(u32::MAX)
                } else {
                    0
                };
                if skip < buf.frames {
                    wait_ready(w, cancel)?;
                    w.append_audio(&buf, rec, skip)
                        .map_err(|e| ImportError::Failed(e.to_string()))?;
                    samples += u64::from(buf.frames - skip);
                }
            }
            audio = audio_out.and_then(|o| next(reader, o));
        }
    }
    // SAFETY: plain getter.
    if unsafe { reader.status() } == AVAssetReaderStatus::Failed {
        return Err(fail(ImportError::Failed("Reading the clip failed.".into())));
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(ImportError::Cancelled);
    }
    Ok((frames, samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: CGAffineTransform = CGAffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    #[test]
    fn frame_rates_are_whole_numbers_from_one_to_sixty() {
        assert_eq!(output_fps(29.97), 30);
        assert_eq!(output_fps(23.976), 24);
        assert_eq!(output_fps(240.0), 60);
        assert_eq!(output_fps(0.4), 1);
        assert_eq!(output_fps(0.0), 30);
        assert_eq!(output_fps(f32::NAN), 30);
    }

    #[test]
    fn an_upright_clip_keeps_its_size() {
        let (size, t) = upright(1920.0, 1080.0, IDENTITY);
        assert_eq!(size, SizePx { w: 1920, h: 1080 });
        assert_eq!(apply(t, 1920.0, 1080.0), (1920.0, 1080.0));
    }

    #[test]
    fn a_portrait_phone_clip_is_turned_upright() {
        // What an iPhone writes for a portrait clip: a 90° turn moved right by the height.
        let phone = CGAffineTransform {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            tx: 1080.0,
            ty: 0.0,
        };
        let (size, t) = upright(1920.0, 1080.0, phone);
        assert_eq!(size, SizePx { w: 1080, h: 1920 });
        let (x, y) = apply(t, 0.0, 0.0);
        assert!((x - 1080.0).abs() < 1e-9 && y.abs() < 1e-9, "{x},{y}");
        let (x, y) = apply(t, 1920.0, 1080.0);
        assert!(x.abs() < 1e-9 && (y - 1920.0).abs() < 1e-9, "{x},{y}");
        let bare = CGAffineTransform { tx: 0.0, ..phone };
        let (size, t) = upright(1920.0, 1080.0, bare);
        assert_eq!(size, SizePx { w: 1080, h: 1920 });
        assert!((apply(t, 0.0, 0.0).0 - 1080.0).abs() < 1e-9);
    }

    #[test]
    fn upside_down_clips_stay_in_the_picture() {
        let turned = CGAffineTransform {
            a: -1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            tx: 0.0,
            ty: 0.0,
        };
        let (size, t) = upright(640.0, 480.0, turned);
        assert_eq!(size, SizePx { w: 640, h: 480 });
        assert_eq!(apply(t, 640.0, 480.0), (0.0, 0.0));
        assert_eq!(apply(t, 0.0, 0.0), (640.0, 480.0));
    }

    #[test]
    fn big_clips_are_scaled_to_4k_and_sizes_are_even() {
        let (size, t) = upright(7680.0, 4320.0, IDENTITY);
        assert_eq!(size, SizePx { w: 3840, h: 2160 });
        assert_eq!(apply(t, 7680.0, 4320.0), (3840.0, 2160.0));
        let (size, _) = upright(641.0, 359.0, IDENTITY);
        assert_eq!(size, SizePx { w: 640, h: 358 });
        let (size, _) = upright(1.0, 1.0, IDENTITY);
        assert_eq!(size, SizePx { w: 2, h: 2 });
    }

    #[test]
    fn the_estimate_counts_the_recorders_bitrates() {
        let mut info = ClipInfo {
            natural: SizePx { w: 1920, h: 1080 },
            size: SizePx { w: 1920, h: 1080 },
            render_transform: IDENTITY,
            fps: 30,
            duration_ns: 10_000_000_000,
            audio_tracks: 0,
            hdr: false,
        };
        let video = 1920.0 * 1080.0 * 30.0 * 0.05 * 10.0 / 8.0;
        assert_eq!(info.estimated_bytes(), video as u64);
        info.audio_tracks = 2;
        assert_eq!(
            info.estimated_bytes(),
            ((1920.0 * 1080.0 * 30.0 * 0.05 + 192_000.0) * 10.0 / 8.0) as u64
        );
    }
}
