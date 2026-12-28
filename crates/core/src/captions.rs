//! Captions (IOS_PLAN G.7): words recognized on one audio track in recording time, placed on the
//! edited timeline the way [`crate::silence`] places pauses, and grouped into short text items.
//! A caption is an ordinary [`TextItem`] whose `extra` carries a `caption` marker; the output's
//! `extra` carries `captions` with the fingerprint of the clips the captions were made for.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

mod editor;
mod looks;
mod speech;
pub mod spoken;

pub use editor::{
    TRACK_ORDER, apply_cached, apply_to_new, apply_transcript, cached_locales, caption_closed,
    caption_items, caption_style, check_locale, check_transcript, choose_track, parse_track,
    read_cached, remove_all, resolve_track, save_transcript, status, track_name, transcript_path,
    uncaptioned_track, wav_path, with_captions, words_anim,
};
pub(crate) use editor::{refit_captions, set_look};
pub use looks::{CaptionLook, looks};
pub use speech::{
    caption_added_speech, caption_speech, is_from_speech, speech_status, uncaption_speech,
};

use crate::edit::{Doc, starts, tl_of};
use crate::project::{Clip, Edl, Extra, Output, Speed, TextItem, TrackKind};

pub const MIN_CAPTION_NS: i64 = 300_000_000;
pub const MARKER_VERSION: u32 = 1;
pub const ITEM_KEY: &str = "caption";
pub const OUTPUT_KEY: &str = "captions";

/// One recognized word. From the recognizer: recording time of one track. From
/// [`to_timeline`]: the edited timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub start_ns: i64,
    pub end_ns: i64,
    pub text: String,
}

/// What `sc-companion transcribe` writes (G.6). Word times are those of the WAV it was given;
/// add the track's recording-time offset before [`to_timeline`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    pub v: u32,
    pub locale: String,
    pub words: Vec<Word>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_chars: usize,
    pub max_ns: i64,
    pub gap_ns: i64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_chars: 32,
            max_ns: 4_000_000_000,
            gap_ns: 600_000_000,
        }
    }
}

/// One caption on the timeline; `words` keep their own timeline times.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    pub start_ns: i64,
    pub end_ns: i64,
    pub text: String,
    pub words: Vec<Word>,
}

/// The clips a track's sound plays through: the microphone follows the camera's clips, system and
/// device audio follow the screen's (as the player mixes them).
pub fn lane(doc: &Doc, track: TrackKind) -> &Edl {
    match track {
        TrackKind::Mic => doc.camera_clips(),
        _ => &doc.edl,
    }
}

/// Where the recording-time `words` of `track` are heard on the timeline, sorted by start. A word
/// belongs to every stretch of clips that holds its midpoint (twice for a duplicated clip) and is
/// clipped to that stretch; words in hidden or muted clips are not heard and are left out. A
/// stretch is a run of clips that continue each other at one speed, so a split changes nothing
/// (as in [`fingerprint`]). A camera take's clips play the take's own microphone, not `words`, and
/// nobody understands words played backwards.
pub fn to_timeline(words: &[Word], doc: &Doc, track: TrackKind) -> Vec<Word> {
    let edl = lane(doc, track);
    let st = starts(edl);
    let mut runs: Vec<Run<'_>> = Vec::new();
    for (k, c) in edl.clips.iter().enumerate() {
        if c.hidden || c.muted || c.source.is_some() || c.fx.reversed {
            continue;
        }
        let ramp = c.fx.ramp.is_some().then_some(c);
        let speed = reduced(c.speed.num, c.speed.den);
        match runs.last_mut() {
            Some(r)
                if r.last + 1 == k
                    && r.src_out == c.src_in_rec_ns
                    && r.speed == speed
                    && r.ramp.is_none()
                    && ramp.is_none() =>
            {
                r.last = k;
                r.src_out = c.src_out_rec_ns;
            }
            _ => runs.push(Run {
                tl_in: st[k],
                last: k,
                src_in: c.src_in_rec_ns,
                src_out: c.src_out_rec_ns,
                speed,
                clip_speed: c.speed,
                ramp,
            }),
        }
    }
    let mut out = Vec::new();
    for r in &runs {
        let tl_out = st[r.last + 1];
        let at = |rec: i64| {
            let into = match r.ramp {
                Some(c) => c.tl_at(rec),
                None => tl_of(rec.clamp(r.src_in, r.src_out) - r.src_in, r.clip_speed),
            };
            (r.tl_in + into).min(tl_out)
        };
        for w in words {
            let text = w.text.trim();
            let (a, b) = (w.start_ns, w.end_ns.max(w.start_ns));
            let mid = a + (b - a) / 2;
            if text.is_empty() || mid < r.src_in || mid >= r.src_out {
                continue;
            }
            out.push(Word {
                start_ns: at(a),
                end_ns: at(b),
                text: text.to_string(),
            });
        }
    }
    out.sort_by_key(|w| (w.start_ns, w.end_ns));
    out
}

struct Run<'a> {
    tl_in: i64,
    last: usize,
    src_in: i64,
    src_out: i64,
    speed: (u32, u32),
    clip_speed: Speed,
    /// The clip, when its speed changes.
    ramp: Option<&'a Clip>,
}

/// Groups timeline `words` into captions: a new one starts after a pause longer than `gap_ns`,
/// when the text would pass `max_chars` or the caption `max_ns`, and after a word ending a
/// sentence once the caption has three words. Each caption lasts at least [`MIN_CAPTION_NS`]
/// (taken from the following pause first, then the preceding one, and only then by starting
/// the next caption later) and none overlaps the next.
pub fn group(words: &[Word], lim: Limits) -> Vec<Caption> {
    let mut sorted: Vec<Word> = words
        .iter()
        .filter(|w| !w.text.trim().is_empty())
        .map(|w| Word {
            start_ns: w.start_ns,
            end_ns: w.end_ns.max(w.start_ns),
            text: w.text.trim().to_string(),
        })
        .collect();
    sorted.sort_by_key(|w| (w.start_ns, w.end_ns));

    let mut groups: Vec<Vec<Word>> = Vec::new();
    let mut cur: Vec<Word> = Vec::new();
    let mut chars = 0;
    for w in sorted {
        let len = w.text.chars().count();
        if let (Some(first), Some(last)) = (cur.first(), cur.last()) {
            let joined = chars + usize::from(spaced(&last.text, &w.text)) + len;
            if w.start_ns - last.end_ns > lim.gap_ns
                || joined > lim.max_chars
                || w.end_ns - first.start_ns > lim.max_ns
                || (cur.len() >= 3 && ends_sentence(&last.text))
            {
                groups.push(std::mem::take(&mut cur));
            } else {
                chars = joined;
                cur.push(w);
                continue;
            }
        }
        chars = len;
        cur.push(w);
    }
    if !cur.is_empty() {
        groups.push(cur);
    }

    let natural: Vec<(i64, i64)> = groups
        .iter()
        .map(|g| (g[0].start_ns, g.iter().map(|w| w.end_ns).max().unwrap_or(0)))
        .collect();
    let mut out: Vec<Caption> = Vec::with_capacity(groups.len());
    for (i, words) in groups.into_iter().enumerate() {
        let lo = out.last().map_or(0, |c| c.end_ns);
        let next = natural.get(i + 1).map_or(i64::MAX, |n| n.0);
        let mut s = natural[i].0.max(lo);
        let mut e = natural[i].1.max(s);
        if e - s < MIN_CAPTION_NS {
            e = (s + MIN_CAPTION_NS).min(next.max(e));
        }
        if e - s < MIN_CAPTION_NS {
            s = (e - MIN_CAPTION_NS).max(lo);
        }
        if e - s < MIN_CAPTION_NS {
            e = s + MIN_CAPTION_NS;
        }
        out.push(Caption {
            start_ns: s,
            end_ns: e,
            text: join(&words),
            words,
        });
    }
    out
}

/// A stable hash of the clips captions are placed through (both tracks' clips, ignoring clip
/// ids and splits that change nothing), lower-case hex. Text, framing and mix edits keep it.
pub fn fingerprint(doc: &Doc) -> String {
    let mut h = Sha256::new();
    h.update(b"sc-captions-layout-v1");
    let lanes = [(b'S', Some(&doc.edl)), (b'C', doc.camera_edl.as_ref())];
    for (tag, edl) in lanes {
        let Some(edl) = edl else { continue };
        h.update([tag]);
        type Run<'a> = (i64, i64, u32, u32, bool, bool, Option<&'a str>);
        let mut uneven = Vec::new();
        let mut runs: Vec<Run<'_>> = Vec::new();
        for c in &edl.clips {
            let (num, den) = reduced(c.speed.num, c.speed.den);
            let src = c.source.as_deref();
            let after_uneven = uneven.last().is_some_and(|(k, _)| k + 1 == runs.len());
            if !c.is_even() {
                uneven.push((runs.len(), c));
            }
            match runs.last_mut() {
                Some(r)
                    if c.is_even()
                        && !after_uneven
                        && r.1 == c.src_in_rec_ns
                        && (r.2, r.3, r.4, r.5, r.6) == (num, den, c.muted, c.hidden, src) =>
                {
                    r.1 = c.src_out_rec_ns;
                }
                _ => runs.push((
                    c.src_in_rec_ns,
                    c.src_out_rec_ns,
                    num,
                    den,
                    c.muted,
                    c.hidden,
                    src,
                )),
            }
        }
        h.update((runs.len() as u64).to_le_bytes());
        for (a, b, num, den, muted, hidden, src) in runs {
            h.update(a.to_le_bytes());
            h.update(b.to_le_bytes());
            h.update(num.to_le_bytes());
            h.update(den.to_le_bytes());
            h.update([u8::from(muted), u8::from(hidden)]);
            if let Some(src) = src {
                h.update(b"T");
                h.update((src.len() as u64).to_le_bytes());
                h.update(src.as_bytes());
            }
        }
        for (k, c) in uneven {
            h.update(b"U");
            h.update((k as u64).to_le_bytes());
            h.update([u8::from(c.fx.reversed)]);
            for p in c.fx.ramp.iter().flat_map(|r| &r.points) {
                h.update(p.at.to_le_bytes());
                h.update(p.speed.to_le_bytes());
            }
        }
    }
    crate::sha::hex(&h.finalize())
}

/// The `caption` marker in a caption item's `extra`; word times are relative to the item's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptionMarker {
    pub v: u32,
    pub track: TrackKind,
    pub locale: String,
    pub words: Vec<(i64, i64, String)>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl CaptionMarker {
    /// Word times are kept inside the caption, which may have been stretched or shifted to keep
    /// the 300 ms minimum.
    pub fn of(c: &Caption, track: TrackKind, locale: &str) -> CaptionMarker {
        let len = c.end_ns - c.start_ns;
        let rel = |t: i64| (t - c.start_ns).clamp(0, len);
        CaptionMarker {
            v: MARKER_VERSION,
            track,
            locale: locale.to_string(),
            words: c
                .words
                .iter()
                .map(|w| (rel(w.start_ns), rel(w.end_ns), w.text.clone()))
                .collect(),
            extra: Extra::new(),
        }
    }

    pub fn read(extra: &Extra) -> Option<CaptionMarker> {
        serde_json::from_value(extra.get(ITEM_KEY)?.clone()).ok()
    }

    pub fn write(&self, extra: &mut Extra) {
        extra.insert(ITEM_KEY.into(), to_value(self));
    }
}

/// The `captions` entry in the output's `extra`. The panel offers "Regenerate" when its
/// fingerprint differs from the document's, since moving clips does not move text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputCaptions {
    pub v: u32,
    pub track: TrackKind,
    pub locale: String,
    pub fingerprint: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl OutputCaptions {
    pub fn new(track: TrackKind, locale: &str, doc: &Doc) -> OutputCaptions {
        OutputCaptions {
            v: MARKER_VERSION,
            track,
            locale: locale.to_string(),
            fingerprint: fingerprint(doc),
            extra: Extra::new(),
        }
    }

    pub fn read(output: &Output) -> Option<OutputCaptions> {
        serde_json::from_value(output.extra.get(OUTPUT_KEY)?.clone()).ok()
    }

    pub fn write(&self, output: &mut Output) {
        output.extra.insert(OUTPUT_KEY.into(), to_value(self));
    }

    pub fn clear(output: &mut Output) {
        output.extra.remove(OUTPUT_KEY);
    }
}

/// True for a marker of any version, so "Remove captions" also removes ones a newer app made.
pub fn is_caption(item: &TextItem) -> bool {
    item.extra.contains_key(ITEM_KEY)
}

pub fn caption_ids(doc: &Doc) -> Vec<String> {
    doc.text
        .iter()
        .filter(|t| is_caption(t))
        .map(|t| t.id.clone())
        .collect()
}

impl Caption {
    pub fn to_item(&self, track: TrackKind, locale: &str) -> TextItem {
        let mut item = TextItem::new(self.start_ns, self.end_ns, &self.text);
        CaptionMarker::of(self, track, locale).write(&mut item.extra);
        item
    }
}

fn to_value<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("caption markers have string keys")
}

fn reduced(num: u32, den: u32) -> (u32, u32) {
    let (mut a, mut b) = (num, den);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    num.checked_div(a)
        .zip(den.checked_div(a))
        .unwrap_or((num, den))
}

fn ends_sentence(word: &str) -> bool {
    word.trim_end_matches(['"', '\'', '\u{201D}', '\u{2019}', ')', ']'])
        .ends_with([
            '.', '?', '!', '\u{2026}', '\u{3002}', '\u{FF1F}', '\u{FF01}',
        ])
}

fn unspaced_script(c: char) -> bool {
    matches!(u32::from(c),
        0x0E00..=0x0E7F | 0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF)
}

/// Chinese, Japanese and Thai write words without spaces between them.
fn spaced(before: &str, after: &str) -> bool {
    match (before.chars().next_back(), after.chars().next()) {
        (Some(a), Some(b)) => !(unspaced_script(a) && unspaced_script(b)),
        _ => false,
    }
}

fn join(words: &[Word]) -> String {
    let mut s = String::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 && spaced(&words[i - 1].text, &w.text) {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

#[cfg(test)]
mod tests;
