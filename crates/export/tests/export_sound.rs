//! Sound taken into a project from a file (ADR-122) or from another recording's edit (ADR-124).

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use common::*;
use sc_core::project::{AudioMixEntry, Clip, Speed, TrackKind};
use sc_core::sounds::VoiceFile;
use sc_export::sound::{from_file, from_recording};
use sc_platform::Decoder;
use sc_platform::synthetic::{SctrkDecoder, SctrkWriterFactory};

fn samples(dir: &Path, v: &VoiceFile) -> Vec<f32> {
    let mut r = SctrkDecoder
        .open_audio(&v.path_in(dir).expect("inside"), 48_000, 2)
        .expect("open");
    let mut out = Vec::new();
    let mut buf = vec![0f32; 9_600];
    loop {
        let n = r.read(&mut buf).expect("read");
        if n == 0 {
            return out;
        }
        out.extend_from_slice(&buf[..n]);
    }
}

#[test]
fn a_sound_file_comes_in_whole() {
    let t = TempDir::new("sound-file");
    let mut p = new_project(t.path(), "Song", 1_000);
    p.audio("song", TrackKind::Mic, 44_100, 1, 0, &vec![0.25; 44_100]);
    let src = p.dir.join("tracks/song.sctrk");
    let out = t.path().join("adding");
    let no = AtomicBool::new(false);
    let v = from_file(&SctrkDecoder, &SctrkWriterFactory, &src, &out, &no).expect("song");
    let len = v.duration_ns.expect("length");
    assert!((len - 1_000 * MS).abs() < MS, "{len}");
    let s = samples(&out, &v);
    assert!((s[48_000] - 0.25).abs() < 1e-3, "{}", s[48_000]);

    let text = t.path().join("notes.mp3");
    std::fs::write(&text, b"not a song").expect("write");
    let err =
        from_file(&SctrkDecoder, &SctrkWriterFactory, &text, &out, &no).expect_err("not a sound");
    assert_eq!(
        err.to_string(),
        "There is no sound in this file that can be read."
    );
    let stop = AtomicBool::new(true);
    assert!(from_file(&SctrkDecoder, &SctrkWriterFactory, &src, &out, &stop).is_err());
}

#[test]
fn a_recordings_sound_comes_in_as_its_edit_plays_it() {
    let t = TempDir::new("sound-recording");
    let mut p = new_project(t.path(), "Talk", 2_000);
    p.segment(Seg::new(0, 2_000, 640, 360));
    let level: Vec<f32> = (0..96_000)
        .map(|i| if i < 48_000 { 0.1 } else { 0.5 })
        .collect();
    p.audio("mic", TrackKind::Mic, 48_000, 1, 0, &level);
    p.project.edl.clips = vec![Clip {
        fx: Default::default(),
        id: "a".into(),
        src_in_rec_ns: 1_000 * MS,
        src_out_rec_ns: 1_800 * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Default::default(),
    }];
    let quieter = AudioMixEntry {
        gain_db: -6.0,
        muted: false,
        effect: None,
        extra: Default::default(),
    };
    p.project.audio_mix.insert("mic".into(), quieter);
    p.project.fades.in_ns = 500 * MS;
    let dir = p.save();
    let out = t.path().join("adding");
    let no = AtomicBool::new(false);
    let v = from_recording(Arc::new(SctrkDecoder), &SctrkWriterFactory, &dir, &out, &no)
        .expect("sound");
    assert_eq!(v.duration_ns, Some(800 * MS));
    let s = samples(&out, &v);
    assert_eq!(s.len(), 76_800);
    assert!((s[4_800] - 0.2506).abs() < 2e-3, "{}", s[4_800]);

    let mut silent = new_project(t.path(), "Silent", 1_000);
    silent.segment(Seg::new(0, 1_000, 640, 360));
    let dir = silent.save();
    let err = from_recording(Arc::new(SctrkDecoder), &SctrkWriterFactory, &dir, &out, &no)
        .expect_err("silent");
    assert_eq!(err.to_string(), "That recording has no sound.");
}
