//! Sound taken into a project from a file (ADR-122) or from another recording's edit (ADR-124).

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use common::*;
use sc_core::edit::Doc;
use sc_core::project::{AudioMixEntry, Clip, ProjectV1, Speed, TrackKind};
use sc_core::sounds::VoiceFile;
use sc_core::takes::{effect_again, effect_track, join_effect};
use sc_export::sound::{from_effect, from_file, from_recording};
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

#[test]
fn a_sound_effect_is_written_once_and_used_again() {
    let t = TempDir::new("sound-effect");
    let mut p = new_project(t.path(), "Talk", 4_000);
    p.segment(Seg::new(0, 4_000, 320, 180));
    p.project.edl = sc_core::edit::edl_between_pauses(4_000 * MS, &[]);
    let dir = p.save();
    let out = t.path().join("adding");
    let v = from_effect(&SctrkWriterFactory, "click", &out).expect("written");
    let made = sc_core::sfx::make("click").expect("a click");
    let s = samples(&out, &v);
    assert!(s.len() >= 9_600, "a tenth of a second at least");
    for (i, v) in made.iter().enumerate() {
        assert_eq!((s[2 * i], s[2 * i + 1]), (*v, *v), "{i}");
    }
    assert!(s[2 * made.len()..].iter().all(|v| *v == 0.0));

    let project = ProjectV1::load(&dir).expect("loads");
    assert_eq!(effect_track(&project, &dir, "click"), None);
    let doc = Doc::of(&project);
    let from = v.path_in(&out).expect("inside");
    let joined = join_effect(
        &project,
        &doc,
        4_000 * MS,
        &dir,
        (&v, &from),
        "click",
        500 * MS,
    )
    .expect("in");
    let project = ProjectV1::load(&dir).expect("loads");
    assert_eq!(project, joined.project);
    let track = effect_track(&project, &dir, "click").expect("its track");
    assert_eq!(project.sound_tracks[0].id, track);
    let item = effect_again(&project, track, 900 * MS).expect("a sound");
    assert_eq!((item.start_tl_ns, item.duck_db), (900 * MS, 0.0));
    assert_eq!(project.sounds[0].start_tl_ns, 500 * MS);
    std::fs::remove_file(dir.join(&project.sound_tracks[0].file)).expect("removed");
    assert_eq!(
        effect_track(&project, &dir, "click"),
        None,
        "its file is gone"
    );
    assert!(from_effect(&SctrkWriterFactory, "nothing", &out).is_err());
}
