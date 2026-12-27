//! Text to speech in a project (ADR-135). Speech is a voice-over: one file for the whole text,
//! and a [`Sound`] for each sentence, so that every sentence can have a place of its own. What
//! was said, and when each word is heard in the file, is in the track's `extra`.

use serde::{Deserialize, Serialize};

use crate::captions::Word;
use crate::edit::Doc;
use crate::project::{Extra, ProjectV1, Speed, Track};
use crate::sounds::{MIN_SOUND_NS, Sound};

pub const SPEECH_KEY: &str = "speech";
pub const SPEECH_VERSION: u32 = 1;
/// What a speech track is called where nobody knows better.
pub const SPEECH_NAME: &str = "Speech";

/// The pauses between two sentences, and where the text has an empty line.
pub const SENTENCE_GAP_NS: i64 = 300_000_000;
pub const PARAGRAPH_GAP_NS: i64 = 700_000_000;
/// What is left between two sentences that would run into each other.
const LEAST_GAP_NS: i64 = 100_000_000;

/// How a person wants a word said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SayAs {
    pub word: String,
    pub say: String,
}

/// One sentence, in the time of its file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeechLine {
    pub start_ns: i64,
    pub end_ns: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ends_paragraph: bool,
    pub words: Vec<Word>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl SpeechLine {
    pub fn text(&self) -> String {
        let words: Vec<&str> = self.words.iter().map(|w| w.text.as_str()).collect();
        words.join(" ")
    }

    /// Where the file can be cut before word `w`.
    pub fn cut_before(&self, w: usize) -> i64 {
        match (
            w.checked_sub(1).and_then(|b| self.words.get(b)),
            self.words.get(w),
        ) {
            (Some(before), Some(word)) => {
                before.end_ns + (word.start_ns - before.end_ns).max(0) / 2
            }
            (None, _) => self.start_ns,
            (_, None) => self.end_ns,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Speech {
    pub v: u32,
    /// As it was typed.
    pub text: String,
    pub voice: String,
    pub speed: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub say_as: Vec<SayAs>,
    pub lines: Vec<SpeechLine>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Speech {
    /// None for a track that isn't speech, or is a newer version's.
    pub fn read(t: &Track) -> Option<Speech> {
        let s: Speech = serde_json::from_value(t.extra.get(SPEECH_KEY)?.clone()).ok()?;
        (s.v == SPEECH_VERSION && !s.lines.is_empty()).then_some(s)
    }

    pub fn write(&self, t: &mut Track) {
        if let Ok(v) = serde_json::to_value(self) {
            t.extra.insert(SPEECH_KEY.into(), v);
        }
    }

    /// The sentence `s` plays, or most of it.
    pub fn line_of(&self, s: &Sound) -> Option<usize> {
        let heard = |l: &SpeechLine| s.src_out_ns.min(l.end_ns) - s.src_in_ns.max(l.start_ns);
        let best = (0..self.lines.len()).max_by_key(|i| heard(&self.lines[*i]))?;
        (heard(&self.lines[best]) > 0).then_some(best)
    }

    /// The first and the last word of sentence `line` that `s` plays.
    fn words_of(&self, line: usize, s: &Sound) -> Option<(usize, usize)> {
        let heard = |w: &Word| {
            let middle = w.start_ns + (w.end_ns - w.start_ns) / 2;
            (s.src_in_ns..s.src_out_ns).contains(&middle)
        };
        let words = &self.lines[line].words;
        Some((
            words.iter().position(heard)?,
            words.iter().rposition(heard)?,
        ))
    }
}

fn sound(track_id: &str, line: &SpeechLine, at: i64) -> Sound {
    Sound {
        id: crate::ids::new_id(),
        track_id: track_id.to_string(),
        start_tl_ns: at,
        src_in_ns: line.start_ns,
        src_out_ns: line.end_ns,
        fade_in_ns: 0,
        fade_out_ns: 0,
        duck_db: 0.0,
        speed: Speed::ONE,
        extra: Extra::new(),
    }
}

fn pause_after(line: &SpeechLine) -> i64 {
    if line.ends_paragraph {
        PARAGRAPH_GAP_NS
    } else {
        SENTENCE_GAP_NS
    }
}

/// The sentences one after another from `at`. The first ones start at `starts` instead, or as
/// soon after as the sentence before them is over.
pub fn laid_out(track_id: &str, speech: &Speech, at: i64, starts: &[i64]) -> Vec<Sound> {
    let mut next = at;
    let mut free = 0;
    let mut out = Vec::with_capacity(speech.lines.len());
    for (i, line) in speech.lines.iter().enumerate() {
        let start = starts.get(i).map_or(next, |s| (*s).max(free));
        let s = sound(track_id, line, start);
        free = s.end_tl_ns() + LEAST_GAP_NS;
        next = s.end_tl_ns() + pause_after(line);
        out.push(s);
    }
    out
}

/// Pairs of equal sentences of `a` and `b`, in order: the most there are.
fn same_lines(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let mut best = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i][j] = if a[i] == b[j] {
                best[i + 1][j + 1] + 1
            } else {
                best[i + 1][j].max(best[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The sounds that play `new` in place of those of `doc` that play `old`, and the ids of the ones
/// that have to go. A sentence that is in both stays where it is, with the places its words were
/// given; one that was deleted from the timeline stays deleted. A changed one takes the place of
/// the old one, and only sentences that would run into each other move on.
pub fn changed(
    doc: &Doc,
    (old_track, old): (&str, &Speech),
    (new_track, new): (&str, &Speech),
) -> (Vec<Sound>, Vec<String>) {
    let mut had: Vec<Vec<&Sound>> = vec![Vec::new(); old.lines.len()];
    let mut played: Vec<&Sound> = doc
        .sounds
        .iter()
        .filter(|s| s.track_id == old_track)
        .collect();
    played.sort_by_key(|s| s.start_tl_ns);
    for s in &played {
        if let Some(l) = old.line_of(s) {
            had[l].push(s);
        }
    }
    let texts = |s: &Speech| s.lines.iter().map(SpeechLine::text).collect::<Vec<_>>();
    let mut pairs = same_lines(&texts(old), &texts(new));
    let kept = pairs.len();
    // Between two that stayed, the changed ones belong to each other in order.
    let mut from = (0, 0);
    for k in 0..=kept {
        let to = if k < kept {
            pairs[k]
        } else {
            (old.lines.len(), new.lines.len())
        };
        pairs.extend((from.0..to.0).zip(from.1..to.1));
        from = (to.0 + 1, to.1 + 1);
    }
    let like = played.first().map(|s| (s.duck_db, s.speed));
    let mut out: Vec<Sound> = Vec::new();
    let mut end: Option<i64> = None;
    for (j, line) in new.lines.iter().enumerate() {
        let pair = pairs.iter().position(|(_, n)| *n == j);
        let mut sounds: Vec<Sound> = Vec::new();
        match pair.map(|k| (k < kept, pairs[k].0)) {
            Some((true, i)) => {
                for s in &had[i] {
                    let Some((first, last)) = old.words_of(i, s) else {
                        continue;
                    };
                    let mut s = (*s).clone();
                    s.track_id = new_track.to_string();
                    s.src_in_ns = line.cut_before(first);
                    s.src_out_ns = if last + 1 == line.words.len() {
                        line.end_ns
                    } else {
                        line.cut_before(last + 1)
                    };
                    sounds.push(s);
                }
            }
            Some((false, i)) => {
                if let Some(s) = had[i].first() {
                    sounds.push(Sound {
                        track_id: new_track.to_string(),
                        src_in_ns: line.start_ns,
                        src_out_ns: line.end_ns,
                        ..(*s).clone()
                    });
                }
            }
            None => {
                let first = played.first().map_or(0, |s| s.start_tl_ns);
                let after = j.checked_sub(1).map_or(0, |b| pause_after(&new.lines[b]));
                let mut s = sound(new_track, line, end.map_or(first, |e| e + after));
                if let Some((duck, speed)) = like {
                    (s.duck_db, s.speed) = (duck, speed);
                }
                sounds.push(s);
            }
        }
        for mut s in sounds.into_iter().filter(|s| s.len() >= MIN_SOUND_NS) {
            if let Some(e) = end {
                let joined = out.last().is_some_and(|l| l.src_out_ns == s.src_in_ns);
                let gap = if joined { 0 } else { LEAST_GAP_NS };
                if s.start_tl_ns < e + gap {
                    s.start_tl_ns = e + gap;
                }
            }
            end = Some(s.end_tl_ns());
            out.push(s);
        }
    }
    let gone = played.iter().map(|s| s.id.clone());
    let gone = gone.filter(|id| !out.iter().any(|s| &s.id == id)).collect();
    (out, gone)
}

/// Every word of speech that is heard on the timeline, in its time.
pub fn words_on(p: &ProjectV1, doc: &Doc) -> Vec<Word> {
    let total = doc.duration();
    let mut out = Vec::new();
    for t in &p.sound_tracks {
        let Some(speech) = Speech::read(t) else {
            continue;
        };
        for s in doc.sounds.iter().filter(|s| s.track_id == t.id) {
            let words = speech.lines.iter().flat_map(|l| &l.words);
            let clip = s.as_clip();
            let at = |ns: i64| s.start_tl_ns + clip.tl_at(ns.clamp(s.src_in_ns, s.src_out_ns));
            for w in words {
                let middle = w.start_ns + (w.end_ns - w.start_ns) / 2;
                let (a, b) = (at(w.start_ns), at(w.end_ns).min(total));
                if (s.src_in_ns..s.src_out_ns).contains(&middle) && b > a {
                    out.push(Word {
                        start_ns: a,
                        end_ns: b,
                        text: w.text.clone(),
                    });
                }
            }
        }
    }
    out.sort_by_key(|w| w.start_ns);
    out
}

#[cfg(test)]
mod tests;
