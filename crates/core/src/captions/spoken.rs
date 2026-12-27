//! When each word of a text is said (ADR-132).

use std::ops::Range;

use super::CaptionMarker;
use crate::project::{SpokenKind, TextItem};

/// A word of an item's text, in bytes, and when it begins, from the item's start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub at: Range<usize>,
    pub from_ns: i64,
}

/// The words of `item` and when they are said. A caption's are where they were heard, also after
/// someone corrected some of them; any other text's are spread over the time it shows.
pub fn said(item: &TextItem) -> Vec<Said> {
    let text = &item.content;
    let marker = CaptionMarker::read(&item.extra);
    let heard = marker.map(|m| m.words).unwrap_or_default();
    let mut found = Vec::with_capacity(heard.len());
    let mut from = 0;
    for (start, _, word) in &heard {
        let next = text[from..].find(word.as_str()).map(|i| from + i);
        let Some(at) = next.filter(|at| !word.is_empty() && text[from..*at].trim().is_empty())
        else {
            break;
        };
        from = at + word.len();
        found.push(Said {
            at: at..from,
            from_ns: *start,
        });
    }
    if !heard.is_empty() && found.len() == heard.len() && text[from..].trim().is_empty() {
        return found;
    }
    let words = apart(text);
    if words.len() == heard.len() {
        let both = words.into_iter().zip(&heard);
        return both
            .map(|(at, (start, _, _))| Said {
                at,
                from_ns: *start,
            })
            .collect();
    }
    let (a, b) = match (heard.first(), heard.last()) {
        (Some(first), Some(last)) => (first.0, last.1),
        _ => (0, item.end_tl_ns - item.start_tl_ns),
    };
    let long = |r: &Range<usize>| text[r.clone()].chars().count() as i64 + 1;
    let all: i64 = words.iter().map(long).sum();
    let mut before = 0;
    let spread = words.into_iter().map(|at| {
        let from_ns = a + ((b - a) as i128 * before as i128 / all.max(1) as i128) as i64;
        before += long(&at);
        Said { at, from_ns }
    });
    spread.collect()
}

fn apart(text: &str) -> Vec<Range<usize>> {
    let start = |w: &str| w.as_ptr() as usize - text.as_ptr() as usize;
    let words = text.split_whitespace();
    words.map(|w| start(w)..start(w) + w.len()).collect()
}

/// Which of `words` is being said at `t`, the last one until the next begins, and for how long
/// it has been.
pub fn now(words: &[Said], t: i64) -> Option<(usize, i64)> {
    let i = words.partition_point(|w| w.from_ns <= t).checked_sub(1)?;
    Some((i, t - words[i].from_ns))
}

/// Whether `item` changes while it is said.
pub fn follows(item: &TextItem) -> bool {
    let kind = item.style.spoken.as_ref().map(|s| &s.kind);
    kind.is_some_and(|k| !matches!(k, SpokenKind::Other(_)))
}
