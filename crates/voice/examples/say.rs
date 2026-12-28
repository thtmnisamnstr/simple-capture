//! `cargo run --release --example say -- VOICES_DIR af_heart 1.0 out.wav "Some text."` writes the
//! speech as a WAV file and prints when each word is heard.

use std::path::Path;

use sc_voice::model::RATE;
use sc_voice::{Talker, plan, voice_of};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, voice, speed, out, text] = &args[..] else {
        return Err("DIR VOICE SPEED OUT.wav TEXT".into());
    };
    let voice = voice_of(voice).ok_or("no such voice")?;
    let speed: f32 = speed.parse().map_err(|_| "no such speed")?;
    let plans = plan(text, voice.accent, &[]);
    for p in &plans {
        let sounds: Vec<_> = p.words.iter().map(|w| w.sounds.as_str()).collect();
        println!("{}", sounds.join(" "));
    }
    let begun = std::time::Instant::now();
    let lines = Talker::new(Path::new(dir))
        .say(&plans, 0..plans.len(), voice, speed, &mut |_| {}, &|| false)?
        .unwrap_or_default();
    let mut all: Vec<f32> = Vec::new();
    for l in &lines {
        for w in &l.words {
            let at = |s: usize| (all.len() + s) as f64 / f64::from(RATE);
            println!(
                "{:7.3} {:7.3} {}",
                at(w.from),
                at(w.to),
                &text[w.at.clone()]
            );
        }
        all.extend(&l.samples);
        let pause = if l.ends_paragraph { 7 } else { 3 };
        all.resize(all.len() + RATE as usize * pause / 10, 0.0);
    }
    println!(
        "{:.2} s of speech in {:.2} s",
        all.len() as f64 / f64::from(RATE),
        begun.elapsed().as_secs_f64()
    );
    let wav = sc_core::sfx::wav_of(&all, RATE);
    std::fs::write(out, wav).map_err(|e| e.to_string())
}
