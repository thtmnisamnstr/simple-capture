//! Importing a video (ADR-092): a portrait clip with sound comes out upright, at a constant
//! frame rate, with its sound mixed to 48 kHz stereo, through the recorder's own writers.
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use objc2_av_foundation::{
    AVAssetTrack, AVMediaTypeAudio, AVMediaTypeVideo, AVMutableComposition, AVURLAsset,
};
use objc2_core_foundation::CGAffineTransform;
use objc2_core_media::{CMTimeRange, kCMPersistentTrackID_Invalid};
use objc2_foundation::{NSString, NSURL};
use sc_av_apple::import::{self, ImportError};
use sc_av_apple::util::ns_to_cmtime;
use sc_av_apple::writer::{AudioWriter, VideoWriter, write_nv12};
use sc_core::time::HostTime;
use sc_geometry::SizePx;
use sc_platform::{
    AudioBuffer, AudioData, AudioWriterSpec, Nv12View, TrackWriter, VideoCodec, VideoWriterSpec,
};

const W: u32 = 320;
const H: u32 = 240;
const FPS: i64 = 30;
const FRAMES: i64 = 60;
const S: i64 = 1_000_000_000;

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!(
            "sc-import-{name}-{}-{}",
            std::process::id(),
            sc_core::ids::new_id()
        ));
        std::fs::create_dir_all(&p).expect("tmp dir");
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait(w: &dyn TrackWriter) {
    let start = std::time::Instant::now();
    while !w.is_ready() {
        assert!(start.elapsed().as_secs() < 30, "writer stalled");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Two seconds of a picture whose left half is white and right half black.
fn write_source_video(path: &Path) {
    let spec = VideoWriterSpec {
        size: SizePx { w: W, h: H },
        fps: FPS as u32,
        codec: VideoCodec::H264,
        keyframe_interval_s: 1.0,
        fragment_interval_s: 1.0,
        bits_per_pixel: 0.2,
    };
    let mut w = VideoWriter::create(path, &spec).expect("video writer");
    let mut y = vec![16u8; (W * H) as usize];
    for row in y.chunks_mut(W as usize) {
        row[..(W / 2) as usize].fill(235);
    }
    let uv = vec![128u8; (W * H / 2) as usize];
    for i in 0..FRAMES {
        let pb = w.new_pixel_buffer().expect("pixel buffer");
        write_nv12(
            &pb,
            &Nv12View {
                size: SizePx { w: W, h: H },
                y: &y,
                y_stride: W as usize,
                uv: &uv,
                uv_stride: W as usize,
                full_range: false,
            },
        )
        .expect("fill");
        wait(&w);
        w.append_pixel_buffer(&pb, i * S / FPS).expect("append");
    }
    Box::new(w).finish(None).expect("finish video");
}

/// Two seconds of a 440 Hz tone, 44.1 kHz mono: the import mixes it to 48 kHz stereo.
fn write_source_audio(path: &Path) {
    let rate = 44_100u32;
    let spec = AudioWriterSpec {
        sample_rate: rate,
        channels: 1,
        bitrate: AudioWriterSpec::aac_bitrate(rate, 1),
        fragment_interval_s: 1.0,
    };
    let mut w = AudioWriter::create(path, &spec).expect("audio writer");
    let chunk = 1024u32;
    let total = rate * 2;
    let mut at = 0u32;
    while at < total {
        let n = chunk.min(total - at);
        let data: Vec<f32> = (at..at + n)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5)
            .collect();
        let buf = AudioBuffer {
            pts: HostTime(0),
            sample_rate: rate,
            channels: 1,
            frames: n,
            data: AudioData::F32Interleaved(Arc::from(data)),
        };
        wait(&w);
        w.append_audio(&buf, i64::from(at) * S / i64::from(rate), 0)
            .expect("append audio");
        at += n;
    }
    Box::new(w).finish(None).expect("finish audio");
}

#[allow(deprecated)]
fn first_track(path: &Path, video: bool) -> objc2::rc::Retained<AVAssetTrack> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().expect("utf-8")));
    // SAFETY: a valid file URL and framework constants.
    unsafe {
        let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
        let mt = if video {
            AVMediaTypeVideo
        } else {
            AVMediaTypeAudio
        };
        asset
            .tracksWithMediaType(mt.expect("media type"))
            .firstObject()
            .expect("a track")
    }
}

/// A clip as an iPhone stores a portrait video: landscape pixels turned 90° by the track's
/// `preferredTransform`, plus a sound track.
fn portrait_clip(video: &Path, audio: &Path) -> objc2::rc::Retained<AVMutableComposition> {
    let v = first_track(video, true);
    let a = first_track(audio, false);
    // SAFETY: tracks from loaded assets; ranges within them.
    unsafe {
        let comp = AVMutableComposition::composition();
        let range = CMTimeRange {
            start: ns_to_cmtime(0),
            duration: ns_to_cmtime(2 * S),
        };
        let vt = comp
            .addMutableTrackWithMediaType_preferredTrackID(
                AVMediaTypeVideo.expect("video"),
                kCMPersistentTrackID_Invalid,
            )
            .expect("video track");
        vt.insertTimeRange_ofTrack_atTime_error(range, &v, ns_to_cmtime(0))
            .expect("insert video");
        vt.setPreferredTransform(CGAffineTransform {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            tx: f64::from(H),
            ty: 0.0,
        });
        let at = comp
            .addMutableTrackWithMediaType_preferredTrackID(
                AVMediaTypeAudio.expect("audio"),
                kCMPersistentTrackID_Invalid,
            )
            .expect("audio track");
        at.insertTimeRange_ofTrack_atTime_error(range, &a, ns_to_cmtime(0))
            .expect("insert audio");
        comp
    }
}

/// Mean luma of the top and bottom halves of a decoded frame.
fn halves(f: &sc_platform::DecodedFrame) -> (f64, f64) {
    let mut out = (0.0, 0.0);
    f.frame
        .0
        .with_nv12(&mut |v| {
            let (w, h) = (v.size.w as usize, v.size.h as usize);
            let mean = |rows: std::ops::Range<usize>| {
                let n = rows.len() * w;
                rows.map(|r| {
                    v.y[r * v.y_stride..r * v.y_stride + w]
                        .iter()
                        .map(|&p| f64::from(p))
                        .sum::<f64>()
                })
                .sum::<f64>()
                    / n as f64
            };
            out = (mean(0..h / 2 - 8), mean(h / 2 + 8..h));
        })
        .expect("nv12");
    out
}

#[test]
fn a_portrait_clip_with_sound_comes_out_upright_at_a_constant_rate() {
    let tmp = Tmp::new("portrait");
    let (sv, sa) = (tmp.0.join("src-v.mov"), tmp.0.join("src-a.mov"));
    write_source_video(&sv);
    write_source_audio(&sa);
    let clip = portrait_clip(&sv, &sa);

    let info = import::probe_asset(&clip).expect("probe");
    assert_eq!(info.natural, SizePx { w: W, h: H });
    assert_eq!(info.size, SizePx { w: H, h: W }, "upright size");
    assert_eq!(info.fps, 30);
    assert_eq!(info.audio_tracks, 1);
    assert!(!info.hdr);
    assert!(
        (info.duration_ns - 2 * S).abs() < S / 100,
        "duration {}",
        info.duration_ns
    );

    let (ov, oa) = (tmp.0.join("screen-000.mov"), tmp.0.join("device_audio.mov"));
    let mut seen = Vec::new();
    let done = import::transcode_asset(
        &clip,
        &info,
        &ov,
        Some(&oa),
        &AtomicBool::new(false),
        &mut |p| seen.push(p),
    )
    .expect("transcode");
    let audio = done.audio_frames.expect("a sound track");
    assert!(
        (audio as i64 - 96_000).abs() < 2_048,
        "48 kHz for two seconds, got {audio}"
    );
    assert_eq!(seen.last(), Some(&1.0));
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "progress {seen:?}");

    let d = sc_av_apple::decoder();
    let mut r = d.open_video(&ov).expect("open the import");
    assert_eq!(r.size(), SizePx { w: H, h: W });
    let mut times = Vec::new();
    while let Some(f) = r.next_frame().expect("decode") {
        if times.is_empty() {
            let (top, bottom) = halves(&f);
            assert!(
                top > 180.0 && bottom < 60.0,
                "the white half is on top once upright: top {top}, bottom {bottom}"
            );
        }
        times.push(f.file_ns);
    }
    assert_eq!(
        (done.video_frames, times.len()),
        (FRAMES as u64, FRAMES as usize),
        "pictures at {times:?}"
    );
    for (i, t) in times.iter().enumerate() {
        let want = i as i64 * S / FPS;
        assert!(
            (t - want).abs() < 1_000_000,
            "frame {i} at {t}, want {want}"
        );
    }
    let probe = d.probe(&oa).expect("probe the sound");
    assert!(probe.readable);
    let len = probe.duration_ns.expect("sound length");
    assert!((len - 2 * S).abs() < S / 20, "sound length {len}");
}

#[test]
fn a_cancelled_import_says_so() {
    let tmp = Tmp::new("cancel");
    let sv = tmp.0.join("src-v.mov");
    write_source_video(&sv);
    let info = import::probe_clip(&sv).expect("probe");
    assert_eq!(info.size, SizePx { w: W, h: H });
    assert_eq!(info.audio_tracks, 0);
    let err = import::transcode(
        &sv,
        &info,
        &tmp.0.join("out.mov"),
        None,
        &AtomicBool::new(true),
        &mut |_| {},
    )
    .expect_err("cancelled");
    assert_eq!(err, ImportError::Cancelled);
}

#[test]
fn files_without_a_picture_are_refused() {
    let tmp = Tmp::new("refused");
    let sa = tmp.0.join("sound.mov");
    write_source_audio(&sa);
    assert_eq!(import::probe_clip(&sa), Err(ImportError::NoVideo));
    let text = tmp.0.join("notes.mov");
    std::fs::write(&text, b"not a movie").expect("write");
    assert!(import::probe_clip(&text).is_err());
    assert!(matches!(
        import::probe_clip(&tmp.0.join("missing.mov")),
        Err(ImportError::Unreadable(_))
    ));
}
