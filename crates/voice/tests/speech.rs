//! Speech from the real model. Skipped where third_party/voice/build.sh hasn't run, unless
//! SC_REQUIRE_VOICE is set.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use sc_voice::model::{RATE, is_built};
use sc_voice::{Accent, Asked, Line, Talker, VOICES, plan, voice_of};

fn voice_dir() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/out/voice");
    if is_built() && dir.join("model.onnx").is_file() {
        return Some(dir);
    }
    let required = std::env::var_os("SC_REQUIRE_VOICE").is_some();
    assert!(!required, "no voice library, or no voice files");
    eprintln!("skipped: third_party/voice/build.sh hasn't run");
    None
}

fn say(t: &mut Talker, text: &str, voice: &str, speed: f32) -> Vec<Line> {
    let voice = voice_of(voice).expect("a voice");
    let plans = plan(text, voice.accent, &[]);
    t.say(&plans, 0..plans.len(), voice, speed, &mut |_| {}, &|| false)
        .expect("speech")
        .expect("not stopped")
}

fn seconds(samples: usize) -> f64 {
    samples as f64 / f64::from(RATE)
}

fn loudness(s: &[f32]) -> f32 {
    (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

#[test]
fn a_text_is_spoken_with_the_time_of_every_word() {
    let Some(dir) = voice_dir() else { return };
    let mut t = Talker::new(&dir);
    assert!(t.is_ready());
    let text = "Yes. Today I will show you how to record your screen. Then we share it.";
    let lines = say(&mut t, text, "af_heart", 1.0);
    assert_eq!(lines.len(), 3);
    for l in &lines {
        let words: Vec<_> = text[l.at.clone()].split_whitespace().collect();
        assert_eq!(l.words.len(), words.len());
        assert!(l.words[0].from < RATE as usize / 5, "{:?}", l.words[0]);
        for (w, next) in l.words.iter().zip(&l.words[1..]) {
            assert!(w.from < w.to && w.to <= next.from, "{w:?} {next:?}");
        }
        let level = loudness(&l.samples);
        assert!((0.04..0.3).contains(&level), "{level}");
        assert!(l.samples.iter().all(|s| s.abs() <= 0.85));
    }
    let long = seconds(lines[1].samples.len());
    assert!((1.8..4.5).contains(&long), "{long} s");
}

#[test]
fn it_speaks_faster_and_slower() {
    let Some(dir) = voice_dir() else { return };
    let mut t = Talker::new(&dir);
    let text = "Today I will show you how to record your screen.";
    let long = |t: &mut Talker, speed| say(t, text, "am_michael", speed)[0].samples.len() as f64;
    let normal = long(&mut t, 1.0);
    let ratio = (normal / long(&mut t, 1.5), normal / long(&mut t, 0.75));
    assert!((1.3..1.7).contains(&ratio.0), "{ratio:?}");
    assert!((0.65..0.85).contains(&ratio.1), "{ratio:?}");
}

#[test]
fn what_was_said_is_not_made_again_and_can_be_stopped() {
    let Some(dir) = voice_dir() else { return };
    let mut t = Talker::new(&dir);
    let voice = voice_of("bf_emma").expect("a voice");
    let text = "This is the first sentence of the text. Here is another one that follows it. \
        And this one is the last of them all.";
    let plans = plan(text, Accent::British, &[]);
    let asked = AtomicUsize::new(0);
    let stop = || asked.fetch_add(1, Ordering::Relaxed) > 0;
    let stopped = t.say(&plans, 0..plans.len(), voice, 1.0, &mut |_| {}, &stop);
    assert_eq!(stopped, Ok(None));
    let first = t.say(&plans, 0..plans.len(), voice, 1.0, &mut |_| {}, &|| false);
    let begun = std::time::Instant::now();
    let mut told = Vec::new();
    let again = t.say(
        &plans,
        0..plans.len(),
        voice,
        1.0,
        &mut |p| told.push(p),
        &|| false,
    );
    assert!(begun.elapsed().as_millis() < 500);
    assert_eq!(told.last(), Some(&1.0));
    assert_eq!(first, again);
}

#[test]
fn every_voice_speaks() {
    let Some(dir) = voice_dir() else { return };
    let mut t = Talker::new(&dir);
    for v in VOICES {
        let lines = say(&mut t, "Hello, and welcome to this short video.", v.id, 1.0);
        let long = seconds(lines[0].samples.len());
        assert!((1.5..5.0).contains(&long), "{}: {long} s", v.id);
        assert!(loudness(&lines[0].samples) > 0.03, "{}", v.id);
    }
}

#[test]
fn a_text_becomes_one_file_and_its_sentences_can_be_heard_alone() {
    let Some(dir) = voice_dir() else { return };
    let mut t = Talker::new(&dir);
    let asked = Asked {
        text: "First we open the app. Then we record the whole screen!\n\nThat is it.".into(),
        voice: "am_michael".into(),
        speed: 1.2,
        say_as: Vec::new(),
    };
    let heard = t.listen(&asked, 1, &|| false).unwrap().unwrap();
    let (speech, samples) = t.speech(&asked, &mut |_| {}, &|| false).unwrap().unwrap();
    assert_eq!(speech.lines.len(), 3);
    assert_eq!(speech.lines[1].text(), "Then we record the whole screen!");
    assert!(speech.lines[1].ends_paragraph);
    let at = |ns: i64| (ns as f64 * 48_000.0 / 1e9).round() as usize;
    for l in &speech.lines {
        assert!(loudness(&samples[at(l.start_ns)..at(l.end_ns)]) > 0.03);
        assert!(l.words[0].start_ns >= l.start_ns);
        assert!(l.words.last().unwrap().end_ns <= l.end_ns);
    }
    for (l, next) in speech.lines.iter().zip(&speech.lines[1..]) {
        assert!(loudness(&samples[at(l.end_ns) + 100..at(next.start_ns) - 100]) < 1e-4);
    }
    let alone = (heard.len() - 44) / 2;
    assert_eq!(
        alone,
        (at(speech.lines[1].end_ns) - at(speech.lines[1].start_ns)) / 2
    );
    let look = asked.look().unwrap();
    let long = speech
        .lines
        .iter()
        .map(|l| (l.end_ns - l.start_ns) as f64 / 1e9);
    let long = long.sum::<f64>() + 1.0;
    eprintln!("{} s, thought {} s", long, look.seconds);
    assert!((0.7..1.4).contains(&(look.seconds / long)));
    t.rest();
    assert!(t.listen(&asked, 0, &|| false).unwrap().is_some());
}
