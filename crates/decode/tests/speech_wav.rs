mod common;

use std::sync::Arc;

use common::{MS, TempDir, project, write_audio};
use sc_core::project::TrackKind;
use sc_decode::speech::{SAMPLE_RATE, write_wav};
use sc_platform::synthetic::SctrkDecoder;

const LEN: i64 = 3_000 * MS;

/// Three seconds at 48 kHz, loud from 500 to 1200 ms and quiet elsewhere.
fn speech() -> Vec<f32> {
    let rate = 48_000i64;
    (0..rate * LEN / 1_000_000_000)
        .map(|i| {
            let ms = i * 1000 / rate;
            let amp = if (500..1200).contains(&ms) { 0.8 } else { 0.01 };
            amp * ((i as f32) * 0.05).sin()
        })
        .collect()
}

fn header_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

#[test]
fn the_wav_is_16k_mono_16_bit_of_the_mic_in_recording_time() {
    let tmp = TempDir::new("speech");
    let dir = tmp.path();
    let mut p = project();
    write_audio(dir, &mut p, "mic", 48_000, 1, 0, &speech());
    let path = write_wav(Arc::new(SctrkDecoder), dir, &p, TrackKind::Mic, LEN).expect("wav");
    assert_eq!(path, dir.join("thumbs/speech-mic.wav"));
    assert_eq!(SAMPLE_RATE, 16_000);
    let b = std::fs::read(&path).expect("read");
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(header_u32(&b, 4) as usize, b.len() - 8);
    assert_eq!(&b[8..16], b"WAVEfmt ");
    assert_eq!(u16::from_le_bytes([b[20], b[21]]), 1, "integer PCM");
    assert_eq!(u16::from_le_bytes([b[22], b[23]]), 1, "mono");
    assert_eq!(header_u32(&b, 24), 16_000);
    assert_eq!(header_u32(&b, 28), 32_000, "byte rate");
    assert_eq!(u16::from_le_bytes([b[34], b[35]]), 16, "16-bit");
    assert_eq!(&b[36..40], b"data");
    let data = header_u32(&b, 40) as usize;
    assert_eq!(data, 3 * 16_000 * 2, "three seconds of recording time");
    assert_eq!(b.len(), 44 + data);
    let peak = |from_ms: usize, to_ms: usize| {
        b[44 + from_ms * 32..44 + to_ms * 32]
            .chunks(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
            .max()
            .unwrap_or(0)
    };
    let (loud, quiet) = (peak(600, 1_100), peak(1_300, 1_900));
    assert!(
        loud > quiet * 10,
        "loud where it was recorded: {loud} vs {quiet}"
    );
    assert!(!dir.join("thumbs/speech-mic.wav.part").exists());
}

#[test]
fn every_track_of_the_kind_is_mixed_and_a_late_one_starts_late() {
    let tmp = TempDir::new("speech-mix");
    let dir = tmp.path();
    let mut p = project();
    write_audio(dir, &mut p, "mic", 48_000, 1, 0, &vec![0.25; 48_000]);
    write_audio(
        dir,
        &mut p,
        "mic-2",
        48_000,
        1,
        500 * MS,
        &vec![0.25; 48_000],
    );
    let path = write_wav(Arc::new(SctrkDecoder), dir, &p, TrackKind::Mic, 1_000 * MS).expect("wav");
    let b = std::fs::read(path).expect("read");
    let at = |ms: usize| i16::from_le_bytes([b[44 + ms * 32], b[45 + ms * 32]]);
    assert_eq!(at(250), (0.25f32 * 32767.0).round() as i16, "one track");
    assert_eq!(at(750), (0.5f32 * 32767.0).round() as i16, "both tracks");
}

#[test]
fn a_camera_take_microphone_or_no_mic_is_refused() {
    let tmp = TempDir::new("speech-take");
    let dir = tmp.path();
    let mut p = project();
    let e = write_wav(Arc::new(SctrkDecoder), dir, &p, TrackKind::Mic, LEN).expect_err("no mic");
    assert_eq!(e, "This recording has no mic track.");
    write_audio(dir, &mut p, "mic", 48_000, 1, 0, &speech());
    p.recording.tracks[0].take = Some("camera-2".into());
    let e = write_wav(Arc::new(SctrkDecoder), dir, &p, TrackKind::Mic, LEN).expect_err("take mic");
    assert!(e.contains("no mic track"), "{e}");
    assert!(!dir.join("thumbs").exists(), "nothing written");
    let e =
        write_wav(Arc::new(SctrkDecoder), dir, &p, TrackKind::Mic, i64::MAX).expect_err("too long");
    assert!(
        e.contains("no mic track"),
        "the track is checked first: {e}"
    );
    p.recording.tracks[0].take = None;
    let e =
        write_wav(Arc::new(SctrkDecoder), dir, &p, TrackKind::Mic, i64::MAX).expect_err("too long");
    assert_eq!(e, "This recording is too long to caption.");
}
