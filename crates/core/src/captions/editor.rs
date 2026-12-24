//! Captions in an editor: which track is captioned, the transcript cache in the project's
//! `thumbs` folder, the caption items' look and reveal, and swapping every caption item in one
//! undo step. Recognition is the app's.

use std::path::{Path, PathBuf};

use sc_geometry::PointF;
use serde_json::{Value, json};

use super::{
    Limits, MARKER_VERSION, OUTPUT_KEY, OutputCaptions, Transcript, Word, caption_ids, fingerprint,
    group, to_timeline,
};
use crate::edit::{Doc, EditOp, History, Limits as EditLimits};
use crate::project::{
    Anim, Extra, ProjectV1, Rgba, TextAnim, TextBackground, TextBackgroundKind, TextItem,
    TextStyle, TextTransform, TrackKind,
};

/// The tracks captions can be made from, in the order G.7 prefers them.
pub const TRACK_ORDER: [TrackKind; 3] = [
    TrackKind::Mic,
    TrackKind::DeviceAudio,
    TrackKind::SystemAudio,
];

fn thumbs(dir: &Path) -> PathBuf {
    dir.join("thumbs")
}

pub fn track_name(k: TrackKind) -> &'static str {
    match k {
        TrackKind::Screen => "screen",
        TrackKind::Camera => "camera",
        TrackKind::Mic => "mic",
        TrackKind::SystemAudio => "system_audio",
        TrackKind::DeviceAudio => "device_audio",
    }
}

pub fn parse_track(s: &str) -> Result<TrackKind, String> {
    TRACK_ORDER
        .into_iter()
        .find(|k| track_name(*k) == s)
        .ok_or_else(|| format!("captions can't be made from the {s:?} track"))
}

/// `mic` if the recording has one, else `device_audio`, else `system_audio`. A camera take's
/// microphone runs on its own clock and is never the recording's sound.
pub fn choose_track(p: &ProjectV1) -> Option<TrackKind> {
    TRACK_ORDER.into_iter().find(|k| {
        p.recording
            .tracks
            .iter()
            .any(|t| t.kind == *k && t.take.is_none())
    })
}

/// The track asked for by name, else [`choose_track`].
pub fn resolve_track(p: &ProjectV1, asked: Option<&str>) -> Result<TrackKind, String> {
    match asked {
        Some(t) => parse_track(t),
        None => choose_track(p).ok_or_else(|| "This recording has no sound to caption.".into()),
    }
}

/// A BCP 47 identifier; it also names the cached transcript's file.
pub fn check_locale(l: &str) -> Result<&str, String> {
    let ok = !l.is_empty()
        && l.len() <= 64
        && l.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(l)
    } else {
        Err(format!("{l:?} is not a language identifier"))
    }
}

/// The 16 kHz mono WAV the recognizer reads: `thumbs/speech-<track>.wav`.
pub fn wav_path(dir: &Path, track: TrackKind) -> PathBuf {
    thumbs(dir).join(format!("speech-{}.wav", track_name(track)))
}

/// The cached transcript: `thumbs/transcript-v1-<track>-<locale>.json`.
pub fn transcript_path(dir: &Path, track: TrackKind, locale: &str) -> PathBuf {
    thumbs(dir).join(format!("transcript-v1-{}-{locale}.json", track_name(track)))
}

/// Locales with a cached transcript for `track`, sorted.
pub fn cached_locales(dir: &Path, track: TrackKind) -> Vec<String> {
    let prefix = format!("transcript-v1-{}-", track_name(track));
    let mut out: Vec<String> = std::fs::read_dir(thumbs(dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let l = name.strip_prefix(&prefix)?.strip_suffix(".json")?;
            check_locale(l).ok().map(str::to_string)
        })
        .collect();
    out.sort();
    out
}

pub fn read_cached(dir: &Path, track: TrackKind, locale: &str) -> Result<Transcript, String> {
    let path = transcript_path(dir, track, check_locale(locale)?);
    let bytes = std::fs::read(&path).map_err(|_| {
        format!(
            "There is no saved transcript in {locale} for this recording; generate captions first."
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A transcript this version understands, with a locale that is safe in a file name.
pub fn check_transcript(t: &Transcript) -> Result<(), String> {
    if t.v != MARKER_VERSION {
        return Err(format!("transcript version {} is not supported", t.v));
    }
    check_locale(&t.locale).map(|_| ())
}

/// Checks `t` and caches it at [`transcript_path`] under its own locale.
pub fn save_transcript(dir: &Path, track: TrackKind, t: &Transcript) -> Result<(), String> {
    check_transcript(t)?;
    let bytes = serde_json::to_vec(t).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(thumbs(dir)).map_err(|e| e.to_string())?;
    crate::fsio::atomic_write(&transcript_path(dir, track, &t.locale), &bytes)
        .map_err(|e| e.to_string())
}

/// The caption look (G.7): bottom centre, the existing `words` in-animation.
pub fn caption_style() -> TextStyle {
    TextStyle {
        font_family: "Inter".into(),
        size_1080: 60.0,
        weight: 700,
        line_height: 1.15,
        background: Some(TextBackground {
            kind: TextBackgroundKind::PerLine,
            color: Rgba([0.0, 0.0, 0.0, 0.6]),
            radius_1080: 10.0,
            padding_1080: PointF { x: 18.0, y: 6.0 },
            extra: Extra::new(),
        }),
        ..TextStyle::default()
    }
}

/// `words` reveals word k of n at k/n of its duration, so the last word shows when it is said.
pub fn words_anim(item_ns: i64, last_word_rel_ns: i64, n: usize) -> TextAnim {
    let len_s = item_ns as f64 / 1e9;
    let d = if n > 1 {
        last_word_rel_ns as f64 / 1e9 * n as f64 / (n - 1) as f64
    } else {
        0.1
    };
    TextAnim {
        in_: Some(Anim {
            kind: "words".into(),
            duration_s: d.clamp(0.1, len_s.max(0.1)),
            easing: "linear".into(),
            extra: Extra::new(),
        }),
        out: None,
        emphasis: None,
        extra: Extra::new(),
    }
}

/// The caption items for `words` (recording time of `track`) on `doc`.
pub fn caption_items(doc: &Doc, words: &[Word], track: TrackKind, locale: &str) -> Vec<TextItem> {
    group(&to_timeline(words, doc, track), Limits::default())
        .iter()
        .map(|c| {
            let mut item = c.to_item(track, locale);
            item.style = caption_style();
            item.transform = TextTransform {
                center_norm: PointF { x: 0.5, y: 0.86 },
                ..TextTransform::default()
            };
            let last = c.words.last().map_or(0, |w| w.start_ns - c.start_ns);
            item.anim = words_anim(c.end_ns - c.start_ns, last, c.words.len());
            item
        })
        .collect()
}

/// `doc` with its caption items swapped for `items` and the output's marker set, by sequential
/// [`crate::edit::apply`] calls (G.7: there is no caption `EditOp`).
pub fn with_captions(
    doc: &Doc,
    items: &[TextItem],
    marker: Option<&OutputCaptions>,
    lim: &EditLimits,
) -> Result<Doc, String> {
    let mut next = doc.clone();
    let old = caption_ids(doc);
    if !old.is_empty() {
        next = crate::edit::apply(&next, &EditOp::DeleteText { ids: old }, lim)
            .map_err(|e| e.to_string())?;
    }
    for item in items {
        next = crate::edit::apply(&next, &EditOp::UpsertText { item: item.clone() }, lim)
            .map_err(|e| e.to_string())?;
    }
    match marker {
        Some(m) => m.write(&mut next.output),
        None => OutputCaptions::clear(&mut next.output),
    }
    Ok(next)
}

/// Sealed on both sides so it is its own undo step.
fn commit(h: &mut History, next: Doc) -> bool {
    h.seal();
    let changed = h.commit(next, None);
    h.seal();
    changed
}

/// Places `t`'s words through the current clips in one undo step: the number of captions and
/// whether the document changed.
pub fn apply_transcript(
    h: &mut History,
    lim: &EditLimits,
    track: TrackKind,
    t: &Transcript,
) -> Result<(usize, bool), String> {
    let doc = h.doc().clone();
    let items = caption_items(&doc, &t.words, track, &t.locale);
    let marker = OutputCaptions::new(track, &t.locale, &doc);
    let next = with_captions(&doc, &items, Some(&marker), lim)?;
    Ok((items.len(), commit(h, next)))
}

/// [`apply_transcript`] with the transcript cached for `locale`.
pub fn apply_cached(
    h: &mut History,
    lim: &EditLimits,
    dir: &Path,
    track: TrackKind,
    locale: &str,
) -> Result<(usize, bool), String> {
    let t = read_cached(dir, track, locale)?;
    check_transcript(&t)?;
    apply_transcript(h, lim, track, &t)
}

/// The track a new recording is captioned from by itself; None when it has no sound or was
/// captioned before, also with captions a newer version made.
pub fn uncaptioned_track(p: &ProjectV1) -> Option<TrackKind> {
    let captioned = p.text.iter().any(super::is_caption) || p.output.extra.contains_key(OUTPUT_KEY);
    if captioned { None } else { choose_track(p) }
}

/// [`apply_transcript`] for a new recording that was not captioned meanwhile. Without speech the
/// document stays as it is.
pub fn apply_to_new(
    h: &mut History,
    lim: &EditLimits,
    track: TrackKind,
    t: &Transcript,
) -> Result<(usize, bool), String> {
    let doc = h.doc();
    if doc.output.extra.contains_key(OUTPUT_KEY)
        || !caption_ids(doc).is_empty()
        || caption_items(doc, &t.words, track, &t.locale).is_empty()
    {
        return Ok((0, false));
    }
    apply_transcript(h, lim, track, t)
}

/// [`apply_to_new`] for the project in `dir`, which no editor has open.
pub fn caption_closed(dir: &Path, track: TrackKind, t: &Transcript) -> Result<usize, String> {
    check_transcript(t)?;
    let mut p = ProjectV1::load(dir).map_err(|e| e.to_string())?;
    let doc = crate::takes::timeline_doc(&p);
    let lim = EditLimits::for_project(&p, &doc);
    let mut h = History::new(doc);
    let (count, changed) = apply_to_new(&mut h, &lim, track, t)?;
    if changed {
        h.doc().apply_to(&mut p);
        p.save(dir).map_err(|e| e.to_string())?;
    }
    Ok(count)
}

/// Deletes every caption item in one undo step: how many there were and whether the document
/// changed.
pub fn remove_all(h: &mut History, lim: &EditLimits) -> Result<(usize, bool), String> {
    let doc = h.doc().clone();
    let removed = caption_ids(&doc).len();
    let next = with_captions(&doc, &[], None, lim)?;
    Ok((removed, commit(h, next)))
}

/// What the Captions panel shows; a project captioned on another device reads the same keys.
pub fn status(dir: &Path, project: &ProjectV1, doc: &Doc) -> Value {
    let track = choose_track(project);
    let stored = OutputCaptions::read(&doc.output);
    let current = fingerprint(doc);
    let count = caption_ids(doc).len();
    json!({
        "available": true,
        "track": track.map(track_name),
        "cached": track.map(|t| cached_locales(dir, t)).unwrap_or_default(),
        "count": count,
        "captions": doc.output.extra.get(OUTPUT_KEY),
        "fingerprint": current,
        "regenerate": count > 0 && stored.is_some_and(|c| c.fingerprint != current),
    })
}

#[cfg(test)]
mod tests;
