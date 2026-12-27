//! From a text to speech with the time of every word.

use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::model::{MOST_SOUNDS, Model, RATE, STEP, Style};
use crate::said::{Accent, Own, Said, Speller};
use crate::sounds::{MARKS, model_id};
use crate::text::{Sentence, sentences};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voice {
    /// The name of its file, and of the voice in projects.
    pub id: &'static str,
    pub name: &'static str,
    pub accent: Accent,
    pub woman: bool,
}

const fn voice(id: &'static str, name: &'static str) -> Voice {
    let id_bytes = id.as_bytes();
    Voice {
        id,
        name,
        accent: if id_bytes[0] == b'a' {
            Accent::American
        } else {
            Accent::British
        },
        woman: id_bytes[1] == b'f',
    }
}

/// Best first within each accent, by the grades of the model's authors.
pub const VOICES: [Voice; 15] = [
    voice("af_heart", "Heart"),
    voice("af_bella", "Bella"),
    voice("af_nicole", "Nicole"),
    voice("af_aoede", "Aoede"),
    voice("af_kore", "Kore"),
    voice("af_sarah", "Sarah"),
    voice("af_nova", "Nova"),
    voice("af_alloy", "Alloy"),
    voice("am_michael", "Michael"),
    voice("am_fenrir", "Fenrir"),
    voice("am_puck", "Puck"),
    voice("bf_emma", "Emma"),
    voice("bf_isabella", "Isabella"),
    voice("bm_george", "George"),
    voice("bm_fable", "Fable"),
];

pub fn voice_of(id: &str) -> Option<Voice> {
    VOICES.into_iter().find(|v| v.id == id)
}

pub const SPEED: std::ops::RangeInclusive<f32> = 0.5..=2.0;
/// The model rushes what is longer than this.
const LONG: usize = 220;
/// Alone, less than this comes out weak.
const SHORT: usize = 18;

/// When a word is heard, in samples from the start of its sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordAt {
    /// Its bytes in the text, marks included.
    pub at: Range<usize>,
    pub from: usize,
    pub to: usize,
}

/// A sentence as speech.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub at: Range<usize>,
    /// At [`RATE`], from its first sound to its last.
    pub samples: Vec<f32>,
    pub words: Vec<WordAt>,
    pub ends_paragraph: bool,
}

/// A sentence before it is spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub at: Range<usize>,
    pub ends_paragraph: bool,
    pub words: Vec<Said>,
}

/// The sentences of `text`, also those with nothing to say in them.
pub(crate) fn read(text: &str, accent: Accent, own: &[Own]) -> Vec<Plan> {
    let read = |s: Sentence| {
        let mut words = Speller::of(accent).read(&text[s.at.clone()], own);
        for w in &mut words {
            w.at = w.at.start + s.at.start..w.at.end + s.at.start;
        }
        Plan {
            at: s.at,
            ends_paragraph: s.ends_paragraph,
            words,
        }
    };
    sentences(text).into_iter().map(read).collect()
}

/// The ones that have something to say in them.
pub(crate) fn sayable(read: Vec<Plan>) -> Vec<Plan> {
    let mut out: Vec<Plan> = Vec::new();
    for p in read {
        if p.words.iter().any(|w| has_sound(&w.sounds)) {
            out.push(p);
        } else if let Some(last) = out.last_mut() {
            last.ends_paragraph |= p.ends_paragraph;
        }
    }
    out
}

pub fn plan(text: &str, accent: Accent, own: &[Own]) -> Vec<Plan> {
    sayable(read(text, accent, own))
}

fn has_sound(sounds: &str) -> bool {
    sounds.chars().any(|c| !MARKS.contains(c) && c != ' ')
}

/// Ids said in one go, and which word of which sentence each belongs to.
#[derive(Default, Clone)]
struct Batch {
    ids: Vec<i64>,
    of: Vec<Option<(usize, usize)>>,
}

impl Batch {
    fn push(&mut self, sounds: &str, word: (usize, usize)) {
        if !self.ids.is_empty() {
            self.ids.extend(model_id(' '));
            self.of.push(None);
        }
        for c in sounds.chars() {
            if let Some(id) = model_id(c) {
                self.ids.push(id);
                let marks = MARKS.contains(c) || c == ' ';
                self.of.push((!marks).then_some(word));
            }
        }
    }

    fn append(&mut self, other: &Batch) {
        if !self.ids.is_empty() {
            self.ids.extend(model_id(' '));
            self.of.push(None);
        }
        self.ids.extend(&other.ids);
        self.of.extend(&other.of);
    }
}

/// Cuts a long sentence after the mark, or else the word, nearest its middle.
fn cut(plan: &Plan, s: usize, words: Range<usize>, out: &mut Vec<Batch>) {
    let mut batch = Batch::default();
    for w in words.clone() {
        let sounds = &plan.words[w].sounds;
        if !sounds.is_empty() {
            batch.push(sounds, (s, w));
        }
    }
    if batch.ids.len() <= LONG || words.len() < 2 {
        batch.ids.truncate(MOST_SOUNDS);
        batch.of.truncate(MOST_SOUNDS);
        out.push(batch);
        return;
    }
    let middle = words.start + words.len() / 2;
    let far = |w: &usize| w.abs_diff(middle);
    let quarter = words.len() / 4;
    let at_mark = (words.start + quarter..words.end - quarter)
        .filter(|w| plan.words[*w].sounds.ends_with([',', ';', ':', '—', '…']))
        .min_by_key(far);
    let split = at_mark.map_or(middle, |w| w + 1);
    cut(plan, s, words.start..split, out);
    cut(plan, s, split..words.end, out);
}

/// What the model is asked to say at once: a sentence, a part of a long one, or a short one
/// together with one beside it.
fn batches(plans: &[Plan]) -> Vec<Batch> {
    let mut out: Vec<Batch> = Vec::new();
    let mut open = false;
    for (s, plan) in plans.iter().enumerate() {
        let mut parts = Vec::new();
        cut(plan, s, 0..plan.words.len(), &mut parts);
        let end = model_id('.');
        if let Some(last) = parts.last_mut()
            && !plan
                .words
                .iter()
                .any(|w| w.sounds.ends_with(['.', '!', '?', '…', '”', ')']))
        {
            last.ids.extend(end);
            last.of.push(None);
        }
        let short = parts.len() == 1 && parts[0].ids.len() < SHORT;
        let fits = |b: &Batch| b.ids.len() + parts[0].ids.len() < LONG;
        match out.last_mut().filter(|b| (open || short) && fits(b)) {
            Some(b) => {
                b.append(&parts[0]);
                out.extend(parts.drain(1..));
            }
            None => out.extend(parts),
        }
        // What follows joins it while all of it is still too short.
        open = out.last().is_some_and(|b| b.ids.len() < SHORT);
    }
    out
}

/// The sound of an id begins this many steps before its length says, with every voice.
const EARLY: usize = 3;
const FRAME: usize = RATE as usize / 200;

fn loudness(samples: &[f32]) -> f32 {
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len().max(1) as f32).sqrt()
}

/// Where the sound starts and ends in `samples`, with a little room.
fn heard(samples: &[f32]) -> Range<usize> {
    let peak = samples.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    let floor = (peak * 0.004).max(1e-4);
    let loud = |f: &[f32]| loudness(f) > floor;
    let first = samples.chunks(FRAME).position(loud).unwrap_or(0);
    let last = samples.chunks(FRAME).rposition(loud).unwrap_or(0);
    let from = (first * FRAME).saturating_sub(4 * FRAME);
    from..((last + 1) * FRAME + 10 * FRAME).min(samples.len())
}

/// The quietest place in `span`.
fn quietest(samples: &[f32], span: Range<usize>) -> usize {
    let span = span.start.min(samples.len())..span.end.min(samples.len());
    let mut best = (f32::MAX, span.start);
    let mut at = span.start;
    while at + 2 * FRAME <= span.end {
        let l = loudness(&samples[at..at + 2 * FRAME]);
        if l < best.0 {
            best = (l, at + FRAME);
        }
        at += FRAME;
    }
    best.1
}

fn soften_ends(samples: &mut [f32]) {
    let n = FRAME.min(samples.len() / 2);
    for i in 0..n {
        let gain = i as f32 / n as f32;
        samples[i] *= gain;
        let last = samples.len() - 1 - i;
        samples[last] *= gain;
    }
}

struct Take {
    samples: Vec<f32>,
    lengths: Vec<i64>,
}

type Key = (&'static str, u32, Vec<i64>);

/// Makes speech, and remembers what it made last, so that nothing is made twice.
pub struct Talker {
    dir: PathBuf,
    model: Option<Model>,
    style: Option<(&'static str, Style)>,
    made: VecDeque<(Key, Arc<Take>)>,
}

/// About ten minutes of speech.
const KEPT_SAMPLES: usize = RATE as usize * 600;

impl Talker {
    /// `dir` has `model.onnx` and a file for each voice.
    pub fn new(dir: &Path) -> Talker {
        Talker {
            dir: dir.to_path_buf(),
            model: None,
            style: None,
            made: VecDeque::new(),
        }
    }

    pub fn is_ready(&self) -> bool {
        crate::model::is_built() && self.dir.join("model.onnx").is_file()
    }

    /// Closes the model, which takes some hundred megabytes while it is open.
    pub fn rest(&mut self) {
        self.model = None;
        self.style = None;
    }

    /// The speech for the sentences `which` of `plans`; the others matter to how these are said.
    /// `progress` is told how much is done, from 0 to 1; None when `cancel` said so. The model
    /// stays open until [`Talker::rest`].
    pub fn say(
        &mut self,
        plans: &[Plan],
        which: Range<usize>,
        voice: Voice,
        speed: f32,
        progress: &mut dyn FnMut(f64),
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<Vec<Line>>, String> {
        let speed = speed.clamp(*SPEED.start(), *SPEED.end());
        let mut batches = batches(plans);
        let wanted = |b: &Batch| b.of.iter().flatten().any(|(s, _)| which.contains(s));
        batches.retain(wanted);
        let all: usize = batches.iter().map(|b| b.ids.len()).sum();
        let mut takes = Vec::with_capacity(batches.len());
        let mut done = 0;
        for b in &batches {
            if cancel() {
                return Ok(None);
            }
            let key = (voice.id, speed.to_bits(), b.ids.clone());
            let take = match self.remembered(&key) {
                Some(t) => t,
                None => {
                    let style = match self.style.take().filter(|(of, _)| *of == voice.id) {
                        Some((_, s)) => s,
                        None => Style::open(&self.dir.join(format!("{}.bin", voice.id)))?,
                    };
                    let (_, style) = self.style.insert((voice.id, style));
                    let model = match self.model.take() {
                        Some(m) => m,
                        None => Model::open(&self.dir.join("model.onnx"))?,
                    };
                    let model = self.model.insert(model);
                    let mut ids = vec![0];
                    ids.extend(&b.ids);
                    ids.push(0);
                    let style = style.of(b.ids.len());
                    let Some(said) = model.say(&ids, style, speed, cancel)? else {
                        return Ok(None);
                    };
                    let take = Arc::new(Take {
                        samples: said.samples,
                        lengths: said.lengths,
                    });
                    self.remember(key, take.clone());
                    take
                }
            };
            takes.push(take);
            done += b.ids.len();
            progress(done as f64 / all.max(1) as f64);
        }
        let mut lines: Vec<Line> = plans
            .iter()
            .map(|p| Line {
                at: p.at.clone(),
                samples: Vec::new(),
                words: Vec::new(),
                ends_paragraph: p.ends_paragraph,
            })
            .collect();
        for (b, take) in batches.iter().zip(&takes) {
            hand_out(b, take, plans, &mut lines);
        }
        let mut s = 0..;
        lines.retain(|l| s.next().is_some_and(|s| which.contains(&s)) && !l.words.is_empty());
        lines.iter_mut().for_each(level);
        Ok(Some(lines))
    }

    fn remembered(&mut self, key: &Key) -> Option<Arc<Take>> {
        let i = self.made.iter().position(|(k, _)| k == key)?;
        let kept = self.made.remove(i)?;
        let take = kept.1.clone();
        self.made.push_back(kept);
        Some(take)
    }

    fn remember(&mut self, key: Key, take: Arc<Take>) {
        self.made.push_back((key, take));
        let held = |made: &VecDeque<(Key, Arc<Take>)>| -> usize {
            made.iter().map(|(_, t)| t.samples.len()).sum()
        };
        while self.made.len() > 1 && held(&self.made) > KEPT_SAMPLES {
            self.made.pop_front();
        }
    }
}

/// Between the parts of a sentence that was too long to say at once.
const BREATH: usize = RATE as usize * 3 / 20;

/// Cuts what was said at once into its sentences, and finds each word in them.
fn hand_out(b: &Batch, take: &Take, plans: &[Plan], lines: &mut [Line]) {
    // Of each id, its samples. The first and the last length are of the zeros around them.
    let mut ends = Vec::with_capacity(take.lengths.len());
    let mut at = 0;
    for l in &take.lengths {
        at += usize::try_from(*l).unwrap_or(0) * STEP;
        ends.push(at.saturating_sub(EARLY * STEP).min(take.samples.len()));
    }
    let span = |i: usize| {
        let end = ends.get(i + 1).copied().unwrap_or(take.samples.len());
        ends.get(i).copied().unwrap_or(end)..end
    };
    let mut first = 0;
    let mut from = 0;
    while first < b.of.len() {
        let Some(s) = b.of[first..].iter().flatten().next().map(|(s, _)| *s) else {
            break;
        };
        let last = (first..b.of.len())
            .rev()
            .find(|i| b.of[*i].is_some_and(|(o, _)| o == s))
            .unwrap_or(first);
        let next = (last + 1..b.of.len()).find(|i| b.of[*i].is_some());
        let to = match next {
            Some(n) => quietest(&take.samples, span(last).end..span(n).start),
            None => take.samples.len(),
        };
        let piece = &take.samples[from.min(to)..to];
        let heard = heard(piece);
        let start = from + heard.start;
        let mut samples = piece[heard].to_vec();
        soften_ends(&mut samples);

        let line = &mut lines[s];
        if !line.samples.is_empty() {
            let more = line.samples.len() + BREATH;
            line.samples.resize(more, 0.0);
        }
        let offset = line.samples.len();
        let place = |x: usize| offset + x.saturating_sub(start).min(samples.len());
        for (i, of) in b.of.iter().enumerate().take(last + 1).skip(first) {
            let Some((_, w)) = *of else { continue };
            let at = &plans[s].words[w].at;
            let (a, z) = (place(span(i).start), place(span(i).end));
            match line.words.last_mut().filter(|l| l.at == *at) {
                Some(l) => l.to = z,
                None => line.words.push(WordAt {
                    at: at.clone(),
                    from: a,
                    to: z,
                }),
            }
        }
        line.samples.extend(samples);
        let Some(n) = next else { break };
        (first, from) = (n, to);
    }
}

/// Brings every voice to one loudness, -20 dB where there is speech, and no peak over -1.5 dB.
/// Each sentence on its own, so that it sounds the same whatever is made with it.
fn level(line: &mut Line) {
    let frames = line.samples.chunks(4 * FRAME);
    let loud: Vec<f32> = frames.map(loudness).filter(|l| *l > 0.005).collect();
    let peak = line.samples.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    if loud.is_empty() || peak <= 0.0 {
        return;
    }
    let mean = (loud.iter().map(|l| l * l).sum::<f32>() / loud.len() as f32).sqrt();
    let gain = (0.1 / mean).min(0.84 / peak);
    line.samples.iter_mut().for_each(|s| *s *= gain);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plans(text: &str) -> Vec<Plan> {
        plan(text, Accent::American, &[])
    }

    fn sentences_in(b: &Batch) -> Vec<usize> {
        let mut s: Vec<usize> = b.of.iter().flatten().map(|(s, _)| *s).collect();
        s.dedup();
        s
    }

    #[test]
    fn short_sentences_are_said_with_their_neighbours() {
        let text = "Yes. No. This is a sentence that is long enough. Really? \
            This is another one that is long enough.";
        let b = batches(&plans(text));
        let which: Vec<_> = b.iter().map(sentences_in).collect();
        assert_eq!(which, [vec![0, 1, 2, 3], vec![4]]);
    }

    #[test]
    fn a_long_sentence_is_cut_at_a_comma() {
        let part = "we walk along the river and look at the boats in the harbor today";
        let text = format!("First {part}, {part}, {part}, {part}, and {part}.");
        let b = batches(&plans(&text));
        assert!(b.len() > 1);
        for (i, b) in b.iter().enumerate() {
            assert!(b.ids.len() <= LONG, "{} is {}", i, b.ids.len());
        }
        let comma = model_id(',').unwrap_or(0);
        assert!(
            b[..b.len() - 1]
                .iter()
                .all(|b| b.ids.last() == Some(&comma))
        );
    }

    #[test]
    fn nothing_to_say_is_no_sentence() {
        assert!(plans(" ... \u{1F600} ").is_empty());
        let p = plans("Hello.\n\n***\n\nBye.");
        assert_eq!(p.len(), 2);
        assert!(p[0].ends_paragraph);
    }

    #[test]
    fn speech_is_cut_where_it_is_quiet() {
        let p = plans("Go on. Stop it.");
        let b = &batches(&p)[0];
        // Two steps for every id, silent for the marks and spaces.
        let mut lengths = vec![2; b.ids.len() + 2];
        lengths[0] += EARLY as i64;
        let mut samples = Vec::new();
        for i in 0..lengths.len() {
            let sound = i
                .checked_sub(1)
                .and_then(|i| b.of.get(i))
                .is_some_and(Option::is_some);
            let step = |k: usize| {
                if sound {
                    (k as f32 * 0.3).sin() * 0.5
                } else {
                    0.0
                }
            };
            samples.extend((0..2 * STEP).map(step));
        }
        let mut lines: Vec<Line> = p
            .iter()
            .map(|p| Line {
                at: p.at.clone(),
                samples: Vec::new(),
                words: Vec::new(),
                ends_paragraph: false,
            })
            .collect();
        hand_out(b, &Take { samples, lengths }, &p, &mut lines);
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[1].words.len(), 2);
        for l in &lines {
            let (first, last) = (&l.words[0], &l.words[1]);
            assert!(first.from < 5 * FRAME, "{first:?}");
            assert!(first.to <= last.from);
            assert!(last.to <= l.samples.len());
            assert!(loudness(&l.samples[first.from + FRAME..first.to]) > 0.1);
        }
    }
}
