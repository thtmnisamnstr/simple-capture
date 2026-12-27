//! What a person asks to be said, and the speech for it as a project keeps it: one file for the
//! whole text, with the times of its sentences and words (sc_core::speech). Both apps use this.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use sc_core::captions::Word;
use sc_core::project::Extra;
use sc_core::sfx::wav_of;
use sc_core::speech::{SPEECH_VERSION, SayAs, Speech, SpeechLine};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::RATE;
use crate::said::{Accent, Own};
use crate::speak::{Line, Plan, SPEED, Talker, VOICES, Voice, read, sayable, voice_of};

/// In characters: more than half an hour of speech.
pub const MOST_TEXT: usize = 30_000;
/// Between two sentences in the file, so that nothing of one is heard with the other.
const APART: usize = RATE as usize / 5;
/// Sounds in a second of speech, over all the voices.
const PACE: f64 = 16.0;

static RESOURCES: OnceLock<PathBuf> = OnceLock::new();

/// Where the app bundle has the voice files.
pub fn set_resource_dir(dir: PathBuf) {
    let _ = RESOURCES.set(dir);
}

/// `SC_VOICE_FILES`, the app bundle's folder, or what third_party/voice/build.sh made.
pub fn files_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SC_VOICE_FILES") {
        return PathBuf::from(d);
    }
    let made = || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/out/voice");
    let bundled = RESOURCES.get().filter(|d| d.join("model.onnx").is_file());
    bundled.cloned().unwrap_or_else(made)
}

/// For the list the person chooses from.
pub fn voices() -> Value {
    let one = |v: Voice| {
        let accent = match v.accent {
            Accent::American => "american",
            Accent::British => "british",
        };
        json!({ "id": v.id, "name": v.name, "accent": accent, "woman": v.woman })
    };
    VOICES.into_iter().map(one).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub text: String,
    pub voice: String,
    #[serde(default = "normal")]
    pub speed: f64,
    #[serde(default)]
    pub say_as: Vec<SayAs>,
}

fn normal() -> f64 {
    1.0
}

/// What is known of a text before it is spoken.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Look {
    pub lines: Vec<LookLine>,
    /// Words nobody taught the voice, so it may say them wrong.
    pub guessed: Vec<String>,
    /// Words in letters it can't say, which are left out.
    pub left_out: Vec<String>,
    /// About how long it will be, the pauses between the sentences included.
    pub seconds: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LookLine {
    pub text: String,
    pub ends_paragraph: bool,
}

fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

impl Asked {
    fn read(&self) -> Result<(Voice, Vec<Plan>), String> {
        let voice = voice_of(&self.voice);
        let voice = voice.ok_or_else(|| format!("There is no voice {:?}.", self.voice))?;
        if self.text.chars().count() > MOST_TEXT {
            return Err(format!(
                "This text is too long. It can have {MOST_TEXT} characters; split it into two."
            ));
        }
        let own = self.say_as.iter().filter(|o| !o.say.trim().is_empty());
        let own = own.map(|o| Own {
            word: o.word.clone(),
            say: o.say.clone(),
        });
        let own: Vec<Own> = own.collect();
        Ok((voice, read(&self.text, voice.accent, &own)))
    }

    fn plans(&self) -> Result<(Voice, Vec<Plan>), String> {
        let (voice, read) = self.read()?;
        Ok((voice, sayable(read)))
    }

    pub fn look(&self) -> Result<Look, String> {
        let (_, read) = self.read()?;
        let mut look = Look {
            lines: Vec::new(),
            guessed: Vec::new(),
            left_out: Vec::new(),
            seconds: 0.0,
        };
        for w in read.iter().flat_map(|p| &p.words) {
            let list = match (w.guessed, w.unsayable) {
                (_, true) => &mut look.left_out,
                (true, _) => &mut look.guessed,
                _ => continue,
            };
            let word = bare(&self.text[w.at.clone()]);
            if !word.is_empty() && !list.iter().any(|g| g.eq_ignore_ascii_case(word)) {
                list.push(word.into());
            }
        }
        let plans = sayable(read);
        let mut sounds = 0;
        for (i, p) in plans.iter().enumerate() {
            look.lines.push(LookLine {
                text: self.text[p.at.clone()].trim().into(),
                ends_paragraph: p.ends_paragraph,
            });
            let said = p.words.iter().map(|w| w.sounds.chars().count() + 1);
            sounds += said.sum::<usize>();
            if i + 1 < plans.len() {
                look.seconds += pause(p.ends_paragraph);
            }
        }
        look.seconds += sounds as f64 / PACE / self.speed();
        Ok(look)
    }

    fn speed(&self) -> f64 {
        let s = if self.speed.is_finite() {
            self.speed
        } else {
            1.0
        };
        s.clamp(f64::from(*SPEED.start()), f64::from(*SPEED.end()))
    }
}

fn pause(ends_paragraph: bool) -> f64 {
    let ns = if ends_paragraph {
        sc_core::speech::PARAGRAPH_GAP_NS
    } else {
        sc_core::speech::SENTENCE_GAP_NS
    };
    ns as f64 / 1e9
}

fn ns(samples: usize) -> i64 {
    samples as i64 * 1_000_000_000 / i64::from(RATE)
}

impl Talker {
    /// Sentence `line` alone, to listen to, as a WAV file. None when `cancel` said so.
    pub fn listen(
        &mut self,
        asked: &Asked,
        line: usize,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<Vec<u8>>, String> {
        let (voice, plans) = asked.plans()?;
        let (which, speed) = (line..line + 1, asked.speed() as f32);
        let said = self.say(&plans, which, voice, speed, &mut |_| {}, cancel)?;
        let Some(said) = said else { return Ok(None) };
        let one = said
            .first()
            .ok_or("There is nothing to say in this text.")?;
        Ok(Some(wav_of(&one.samples, RATE)))
    }

    /// The whole text: what the project keeps of it, and its sound, one channel at twice
    /// [`RATE`]. None when `cancel` said so.
    pub fn speech(
        &mut self,
        asked: &Asked,
        progress: &mut dyn FnMut(f64),
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<(Speech, Vec<f32>)>, String> {
        let (voice, plans) = asked.plans()?;
        let speed = asked.speed();
        let all = 0..plans.len();
        let Some(said) = self.say(&plans, all, voice, speed as f32, progress, cancel)? else {
            return Ok(None);
        };
        if said.is_empty() {
            return Err("There is nothing to say in this text.".into());
        }
        let (lines, samples) = in_one_file(&asked.text, &said);
        let speech = Speech {
            v: SPEECH_VERSION,
            text: asked.text.clone(),
            voice: voice.id.into(),
            speed,
            say_as: asked.say_as.clone(),
            lines,
            extra: Extra::new(),
        };
        Ok(Some((speech, doubled(&samples))))
    }
}

fn in_one_file(text: &str, said: &[Line]) -> (Vec<SpeechLine>, Vec<f32>) {
    let mut samples: Vec<f32> = Vec::new();
    let mut lines = Vec::with_capacity(said.len());
    for l in said {
        let from = samples.len();
        let words = l.words.iter().map(|w| Word {
            start_ns: ns(from + w.from),
            end_ns: ns(from + w.to),
            text: text[w.at.clone()].into(),
        });
        lines.push(SpeechLine {
            start_ns: ns(from),
            end_ns: ns(from + l.samples.len()),
            ends_paragraph: l.ends_paragraph,
            words: words.collect(),
            extra: Extra::new(),
        });
        samples.extend(&l.samples);
        samples.resize(samples.len() + APART, 0.0);
    }
    (lines, samples)
}

/// How many samples on each side a new one is made from.
const REACH: usize = 24;

/// Twice as many samples a second, with the same sound.
fn doubled(s: &[f32]) -> Vec<f32> {
    let weight = |k: usize| {
        let x = k as f64 + 0.5;
        let t = x / (REACH as f64 + 0.5) * std::f64::consts::PI;
        let window = 0.42 + 0.5 * t.cos() + 0.08 * (2.0 * t).cos();
        let px = std::f64::consts::PI * x;
        (px.sin() / px * window) as f32
    };
    let weights: Vec<f32> = (0..REACH).map(weight).collect();
    let sum = 2.0 * weights.iter().sum::<f32>();
    let at = |i: Option<usize>| i.and_then(|i| s.get(i)).copied().unwrap_or(0.0);
    let mut out = Vec::with_capacity(2 * s.len());
    for (i, v) in s.iter().enumerate() {
        let sides = weights.iter().enumerate();
        let between = sides.map(|(k, w)| w * (at(i.checked_sub(k)) + at(Some(i + 1 + k))));
        out.push(*v);
        out.push(between.sum::<f32>() / sum);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(text: &str) -> Asked {
        Asked {
            text: text.into(),
            voice: "af_heart".into(),
            speed: 1.0,
            say_as: Vec::new(),
        }
    }

    #[test]
    fn a_text_is_looked_at_before_it_is_spoken() {
        let mut a = asked("Open Blorptastic now. Blorptastic is 你好 great.\n\nBye.");
        let look = a.look().expect("a look");
        let lines: Vec<_> = look.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            lines,
            [
                "Open Blorptastic now.",
                "Blorptastic is 你好 great.",
                "Bye."
            ]
        );
        assert!(look.lines[1].ends_paragraph);
        assert_eq!(look.guessed, ["Blorptastic"]);
        assert_eq!(look.left_out, ["你好"]);
        assert!((3.0..6.0).contains(&look.seconds), "{}", look.seconds);
        a.say_as.push(SayAs {
            word: "Blorptastic".into(),
            say: "blorp tastic".into(),
        });
        a.speed = 2.0;
        let faster = a.look().expect("a look");
        assert!(faster.seconds < look.seconds);
        assert!(faster.guessed.iter().all(|w| w != "Blorptastic"));
    }

    #[test]
    fn a_whole_sentence_that_is_left_out_is_told() {
        let look = asked("Hello. Привет, 你好!\n\nBye. *** ").look();
        let look = look.expect("a look");
        let lines: Vec<_> = look.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(lines, ["Hello.", "Bye."]);
        assert!(look.lines[0].ends_paragraph);
        assert_eq!(look.left_out, ["Привет", "你好"]);
    }

    #[test]
    fn what_cannot_be_asked_is_refused() {
        let mut a = asked("Hello.");
        a.voice = "nobody".into();
        assert!(a.look().is_err());
        assert!(asked(&"a ".repeat(MOST_TEXT)).look().is_err());
        assert_eq!(asked(" ").look().map(|l| l.lines.len()), Ok(0));
        let a: Asked = serde_json::from_value(json!({ "text": "Hi", "voice": "af_heart" }))
            .expect("the rest has defaults");
        assert_eq!(a, asked("Hi"));
    }

    #[test]
    fn doubling_keeps_the_sound() {
        for hz in [200.0, 3_000.0, 9_000.0] {
            let tone = |rate: f64, n: usize| -> Vec<f32> {
                let at = |i: usize| (i as f64 / rate * hz * std::f64::consts::TAU).sin() as f32;
                (0..n).map(at).collect()
            };
            let rate = f64::from(RATE);
            let (is, want) = (doubled(&tone(rate, 4_000)), tone(2.0 * rate, 8_000));
            let off = is[200..7_800].iter().zip(&want[200..7_800]);
            let most = off.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(most < 0.01, "{hz} Hz: {most}");
        }
    }
}
