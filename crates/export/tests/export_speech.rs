//! Speech from a text to the exported sound (ADR-135): what the project says about each word is
//! when it is heard. Skipped where third_party/voice/build.sh hasn't run, unless
//! SC_REQUIRE_VOICE is set.

mod common;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use common::*;
use sc_core::captions::{caption_speech, speech_status};
use sc_core::edit::{Doc, EditOp, History};
use sc_core::project::ProjectV1;
use sc_core::speech::{Speech, words_on};
use sc_core::takes::{SpeechPlace, join_speech};
use sc_export::sound::{from_recording, from_samples};
use sc_platform::Decoder;
use sc_platform::synthetic::{SctrkDecoder, SctrkWriterFactory};
use sc_voice::{Asked, Talker, files_dir};

const RATE: i64 = 48_000;

fn sample(ns: i64) -> usize {
    (ns * RATE / 1_000_000_000) as usize
}

/// How alike two sounds are, 1 for the same at any loudness.
fn alike(a: &[f32], b: &[f32]) -> f32 {
    let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| p * q).sum::<f32>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-9)
}

fn loudest(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn an_exported_word_is_heard_when_the_project_says() {
    let mut talker = Talker::new(&files_dir());
    if !talker.is_ready() {
        let required = std::env::var_os("SC_REQUIRE_VOICE").is_some();
        assert!(!required, "no voice library, or no voice files");
        eprintln!("skipped: third_party/voice/build.sh hasn't run");
        return;
    }
    let t = TempDir::new("speech");
    let mut p = new_project(t.path(), "Demo", 20_000);
    p.segment(Seg::new(0, 20_000, 320, 180));
    p.project.edl = sc_core::edit::edl_between_pauses(20_000 * MS, &[]);
    let dir = p.save();

    let asked = Asked {
        text: "Now press the green button. Then wait for the list.".into(),
        voice: "af_heart".into(),
        speed: 1.0,
        say_as: Vec::new(),
    };
    let (speech, spoken) = talker
        .speech(&asked, &mut |_| {}, &|| false)
        .expect("speech")
        .expect("not stopped");
    let no = AtomicBool::new(false);
    let out = t.path().join("adding");
    let file = from_samples(&SctrkWriterFactory, &spoken, &out, &no).expect("written");

    let project = ProjectV1::load(&dir).expect("loads");
    let place = SpeechPlace::At {
        at_tl_ns: 1_000 * MS,
        starts: &[1_000 * MS, 9_000 * MS],
    };
    let from = file.path_in(&out).expect("inside");
    let joined = join_speech(
        &project,
        &Doc::of(&project),
        20_000 * MS,
        &dir,
        (&file, &from),
        &speech,
        place,
    )
    .expect("in the project");
    let (mut project, lim) = (joined.project, joined.limits);
    let mut h = History::new(Doc::of(&project));
    h.apply(&joined.op, &lim, None).expect("placed");
    let first = h.doc().sounds[0].clone();
    assert_eq!(first.start_tl_ns, 1_000 * MS);
    assert_eq!(h.doc().sounds[1].start_tl_ns, 9_000 * MS);

    let green = speech.lines[0].words.iter().position(|w| w.text == "green");
    let cut = speech.lines[0].cut_before(green.expect("said"));
    let sync = EditOp::SyncSound {
        id: first.id,
        src_ns: cut,
        at_tl_ns: 5_000 * MS,
    };
    h.apply(&sync, &lim, None).expect("moved");
    caption_speech(&mut h, &lim, &project).expect("captions");
    assert_eq!(speech_status(&project, h.doc())["stale"], false);

    h.doc().apply_to(&mut project);
    project.save(&dir).expect("saved");
    let project = ProjectV1::load(&dir).expect("loads");
    let kept = Speech::read(&project.sound_tracks[0]).expect("its text");
    assert_eq!(kept, speech);

    let mixed = t.path().join("mixed");
    let v = from_recording(
        Arc::new(SctrkDecoder),
        &SctrkWriterFactory,
        &dir,
        &mixed,
        &no,
    )
    .expect("the sound of the edit");
    let mut r = SctrkDecoder
        .open_audio(&v.path_in(&mixed).expect("inside"), RATE as u32, 2)
        .expect("opens");
    let (mut heard, mut buf) = (Vec::new(), vec![0f32; 9_600]);
    loop {
        let n = r.read(&mut buf).expect("reads");
        if n == 0 {
            break;
        }
        heard.extend(buf[..n].iter().step_by(2));
    }

    let words = words_on(&project, h.doc());
    let said: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(said.join(" "), asked.text);
    let of_file = speech.lines.iter().flat_map(|l| &l.words);
    for (on, from) in words.iter().zip(of_file) {
        let (a, b) = (sample(on.start_ns), sample(from.start_ns));
        let n = sample(from.end_ns - from.start_ns);
        let same = alike(&heard[a..a + n], &spoken[b..b + n]);
        assert!(same > 0.99, "“{}” is {same} like the voice", on.text);
    }
    let at = words[green.expect("said")].start_ns - 5_000 * MS;
    assert!((0..200 * MS).contains(&at), "“green” starts {at} ns after");
    let quiet = sample(6_500 * MS)..sample(8_900 * MS);
    assert!(loudest(&heard[quiet]) < 1e-3, "nothing between them");
}
