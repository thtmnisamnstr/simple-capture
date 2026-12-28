//! Captions for text to speech (ADR-135): its words and their times are known, so nothing has to
//! be recognized, on any system.

use serde_json::{Value, json};

use super::editor::{commit, items_for};
use super::{CaptionLook, CaptionMarker, ITEM_KEY, OutputCaptions, Word, is_caption};
use crate::edit::{Doc, EditOp, History, Limits as EditLimits, apply};
use crate::project::{ProjectV1, TextItem, TrackKind};
use crate::speech::words_on;

/// In a caption's marker.
const FROM_SPEECH: &str = "speech";
const LOCALE: &str = "en";

pub fn is_from_speech(item: &TextItem) -> bool {
    let marker = item.extra.get(ITEM_KEY);
    marker.and_then(|m| m.get(FROM_SPEECH)) == Some(&Value::Bool(true))
}

pub(super) fn mark_from_speech(item: &mut TextItem) {
    if let Some(Value::Object(m)) = item.extra.get_mut(ITEM_KEY) {
        m.insert(FROM_SPEECH.into(), Value::Bool(true));
    }
}

/// Rounding, and the 300 ms a caption lasts at least, move words by less.
const SAME_NS: u64 = 60_000_000;

/// How many `words` of speech are heard, the `count` of captions made from them, and whether the
/// speech was moved or changed since (`stale`).
pub fn speech_status(p: &ProjectV1, doc: &Doc) -> Value {
    let words = words_on(p, doc);
    let caps: Vec<&TextItem> = doc.text.iter().filter(|t| is_from_speech(t)).collect();
    let mut shown: Vec<Word> = Vec::new();
    for t in &caps {
        for (a, b, text) in CaptionMarker::read(&t.extra).map_or(Vec::new(), |m| m.words) {
            shown.push(Word {
                start_ns: t.start_tl_ns + a,
                end_ns: t.start_tl_ns + b,
                text,
            });
        }
    }
    shown.sort_by_key(|w| w.start_ns);
    let same =
        |(a, b): (&Word, &Word)| a.text == b.text && a.start_ns.abs_diff(b.start_ns) <= SAME_NS;
    let fit = words.len() == shown.len() && words.iter().zip(&shown).all(same);
    json!({ "words": words.len(), "count": caps.len(), "stale": !caps.is_empty() && !fit })
}

/// Removes only the captions made from speech: how many there were and whether the document
/// changed.
pub fn uncaption_speech(h: &mut History, lim: &EditLimits) -> Result<(usize, bool), String> {
    let doc = h.doc().clone();
    let from_speech = doc.text.iter().filter(|t| is_from_speech(t));
    let ids: Vec<String> = from_speech.map(|t| t.id.clone()).collect();
    let count = ids.len();
    if count == 0 {
        return Ok((0, false));
    }
    let op = EditOp::DeleteText { ids };
    let mut next = apply(&doc, &op, lim).map_err(|e| e.to_string())?;
    if !next.text.iter().any(is_caption) {
        OutputCaptions::clear(&mut next.output);
    }
    Ok((count, commit(h, next)))
}

/// Makes the captions of all speech on the timeline again, in one undo step, and leaves the
/// others: how many there are and whether the document changed.
pub fn caption_speech(
    h: &mut History,
    lim: &EditLimits,
    p: &ProjectV1,
) -> Result<(usize, bool), String> {
    let words = words_on(p, h.doc());
    if words.is_empty() {
        return Err("There is no speech in this video.".into());
    }
    let (count, next) = captioned(h.doc(), lim, &words)?;
    Ok((count, commit(h, next)))
}

/// Captions for speech that was just added, in its undo step: when they are `wanted`, or when
/// there are captions from speech already. Returns whether the document changed.
pub fn caption_added_speech(
    h: &mut History,
    lim: &EditLimits,
    p: &ProjectV1,
    wanted: bool,
) -> Result<bool, String> {
    let words = words_on(p, h.doc());
    if words.is_empty() || !(wanted || h.doc().text.iter().any(is_from_speech)) {
        return Ok(false);
    }
    let (_, next) = captioned(h.doc(), lim, &words)?;
    Ok(h.amend(next))
}

fn captioned(doc: &Doc, lim: &EditLimits, words: &[Word]) -> Result<(usize, Doc), String> {
    let look = CaptionLook::read(&doc.output);
    let mut items = items_for(words, TrackKind::Mic, LOCALE, lim.shape(doc), &look);
    items.iter_mut().for_each(mark_from_speech);
    let old = doc
        .text
        .iter()
        .filter(|t| is_caption(t) && is_from_speech(t));
    let ids: Vec<String> = old.map(|t| t.id.clone()).collect();
    let mut ops = Vec::new();
    if !ids.is_empty() {
        ops.push(EditOp::DeleteText { ids });
    }
    let count = items.len();
    ops.extend(items.into_iter().map(|item| EditOp::UpsertText { item }));
    let mut next = doc.clone();
    for op in &ops {
        next = apply(&next, op, lim).map_err(|e| e.to_string())?;
    }
    if OutputCaptions::read(&next.output).is_none() {
        let mut marker = OutputCaptions::new(TrackKind::Mic, LOCALE, doc);
        look.write(&mut marker);
        marker.write(&mut next.output);
    }
    Ok((count, next))
}
