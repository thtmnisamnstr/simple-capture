//! Finds text on the screen that looks private (ADR-113), from what a text reader saw, and turns
//! it into blur boxes to suggest.

use serde::Serialize;

use crate::edit::{Doc, Limits, MAX_REDACTIONS, MIN_TEXT_NS, upsert_redaction};
use crate::project::{RectNorm, Redaction};
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct TextWord {
    pub text: String,
    /// Fractions of the picture it was read from, from the top left.
    pub rect: RectNorm,
}

/// Words that were read as one line, in order.
pub type TextLine = Vec<TextWord>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Email,
    Card,
    Key,
    Password,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub kind: Kind,
    pub text: String,
    pub rect: RectNorm,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub start_rec_ns: i64,
    pub end_rec_ns: i64,
    pub rect_norm: RectNorm,
}

/// One piece of text and everywhere it shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    pub kind: Kind,
    pub text: String,
    pub places: Vec<Place>,
}

const KEY_PREFIXES: [&str; 25] = [
    "sk-",
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "whsec_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xapp-",
    "AKIA",
    "ASIA",
    "AIza",
    "ya29.",
    "npm_",
    "hf_",
    "pcsk_",
    "pypi-",
    "dop_v1_",
    "SG.",
];
const PASSWORD_LABELS: [&str; 8] = [
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "passcode",
    "secret",
    "api_key",
    "token",
];

pub fn find(line: &[TextWord]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut hidden_next = false;
    for (i, w) in line.iter().enumerate() {
        let after_label = std::mem::take(&mut hidden_next);
        let (name, value) = match w.text.split_once(['=', ':']) {
            Some((n, v)) if !v.starts_with("//") => (Some(n), v),
            _ => (None, w.text.as_str()),
        };
        let value = trim(value);
        let labelled = name.is_some_and(|n| {
            let n = trim(n).to_ascii_lowercase();
            PASSWORD_LABELS.iter().any(|l| n.ends_with(l))
        });
        let kind = if is_email(value) {
            Some((Kind::Email, value))
        } else if is_key(value) {
            Some((Kind::Key, value))
        } else if (labelled || after_label) && is_secret(value) {
            Some((Kind::Password, value))
        } else {
            hidden_next = labelled && value.is_empty();
            None
        };
        if let Some((kind, text)) = kind {
            out.push(Found {
                kind,
                text: text.to_string(),
                rect: line[i].rect,
            });
        }
    }
    cards(line, &mut out);
    out
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | ',' | ';' | ':' | '(' | ')' | '[' | ']'
            )
            || matches!(c, '<' | '>' | '{' | '}' | '|' | '“' | '”' | '‘' | '’')
    })
    .trim_end_matches('.')
}

fn is_email(s: &str) -> bool {
    let s = s.strip_prefix("mailto:").unwrap_or(s);
    let Some((user, host)) = s.split_once('@') else {
        return false;
    };
    let Some((name, tld)) = host.rsplit_once('.') else {
        return false;
    };
    let ok = |s: &str, more: &str| {
        !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || more.contains(c))
    };
    ok(user, "._%+-") && ok(name, ".-") && tld.len() >= 2 && tld.chars().all(char::is_alphabetic)
}

fn is_key(s: &str) -> bool {
    let plain = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    if !plain(s) {
        return false;
    }
    if s.len() >= 16 && KEY_PREFIXES.iter().any(|p| s.starts_with(p)) {
        return s.chars().any(|c| c.is_ascii_digit());
    }
    if s.starts_with("eyJ") && s.matches('.').count() == 2 {
        return true;
    }
    let has = |f: fn(&char) -> bool| s.chars().filter(f).count() >= 3;
    s.len() >= 28
        && !s.contains('.')
        && has(char::is_ascii_digit)
        && has(char::is_ascii_uppercase)
        && has(char::is_ascii_lowercase)
}

fn is_secret(s: &str) -> bool {
    s.chars().count() >= 4 && s.chars().any(|c| c.is_alphanumeric())
}

fn cards(line: &[TextWord], out: &mut Vec<Found>) {
    let digits = |s: &str| -> Option<String> {
        let s = trim(s);
        (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '-'))
            .then(|| s.replace('-', ""))
    };
    let mut i = 0;
    while i < line.len() {
        let mut number = String::new();
        let mut hit = None;
        for (j, w) in line.iter().enumerate().skip(i) {
            let Some(d) = digits(&w.text) else { break };
            number.push_str(&d);
            if number.len() > 19 {
                break;
            }
            if is_card(&number) {
                hit = Some((j, number.clone()));
            }
        }
        let Some((last, text)) = hit else {
            i += 1;
            continue;
        };
        let rect = line[i..=last]
            .iter()
            .map(|w| w.rect)
            .reduce(union)
            .unwrap_or(line[i].rect);
        out.push(Found {
            kind: Kind::Card,
            text,
            rect,
        });
        i = last + 1;
    }
}

fn is_card(d: &str) -> bool {
    if !(13..=19).contains(&d.len()) || !d.starts_with(['2', '3', '4', '5', '6']) {
        return false;
    }
    let sum: u32 = d
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let v = u32::from(b - b'0') * if i % 2 == 1 { 2 } else { 1 };
            if v > 9 { v - 9 } else { v }
        })
        .sum();
    sum.is_multiple_of(10)
}

fn union(a: RectNorm, b: RectNorm) -> RectNorm {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    RectNorm {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

fn area(r: RectNorm) -> f64 {
    r.w * r.h
}

fn overlap(a: RectNorm, b: RectNorm) -> f64 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / area(a).min(area(b)).max(1e-12)
}

fn padded(r: RectNorm) -> RectNorm {
    let by = 0.2 * r.h;
    let (x, y) = ((r.x - by).max(0.0), (r.y - by).max(0.0));
    RectNorm {
        x,
        y,
        w: (r.x + r.w + by).min(1.0) - x,
        h: (r.y + r.h + by).min(1.0) - y,
    }
}

struct Open {
    found: Found,
    start: i64,
    seen: bool,
}

/// Follows what is found from one looked-at moment to the next. Text is taken to be there from the
/// moment before it was first seen until the first one without it.
#[derive(Default)]
pub struct Follow {
    before: Option<i64>,
    open: Vec<Open>,
    out: Vec<Suggestion>,
}

impl Follow {
    pub fn saw(&mut self, t_rec_ns: i64, lines: &[TextLine]) {
        for o in &mut self.open {
            o.seen = false;
        }
        for f in lines.iter().flat_map(|l| find(l)) {
            let f = Found {
                rect: padded(f.rect),
                ..f
            };
            let same = |o: &&mut Open| {
                !o.seen && o.found.kind == f.kind && overlap(o.found.rect, f.rect) > 0.8
            };
            if let Some(o) = self.open.iter_mut().find(same) {
                o.found.rect = union(o.found.rect, f.rect);
                o.seen = true;
            } else {
                self.open.push(Open {
                    found: f,
                    start: self.before.unwrap_or(t_rec_ns),
                    seen: true,
                });
            }
        }
        let (stay, gone) = std::mem::take(&mut self.open)
            .into_iter()
            .partition(|o| o.seen);
        self.open = stay;
        self.close(gone, t_rec_ns);
        self.before = Some(t_rec_ns);
    }

    /// The picture at `t_rec_ns` is the one before it.
    pub fn same(&mut self, t_rec_ns: i64) {
        self.before = Some(t_rec_ns);
    }

    /// Nothing carries over from here: another source, or a part that was cut out.
    pub fn cut(&mut self, t_rec_ns: i64) {
        let open = std::mem::take(&mut self.open);
        self.close(open, t_rec_ns);
        self.before = None;
    }

    pub fn finish(mut self, end_rec_ns: i64) -> Vec<Suggestion> {
        self.cut(end_rec_ns);
        for s in &mut self.out {
            s.places.sort_by_key(|p| p.start_rec_ns);
        }
        self.out
            .sort_by_key(|s| s.places.first().map(|p| p.start_rec_ns));
        self.out
    }

    fn close(&mut self, open: Vec<Open>, end: i64) {
        for o in open.into_iter().filter(|o| end > o.start) {
            let place = Place {
                start_rec_ns: o.start,
                end_rec_ns: end,
                rect_norm: o.found.rect,
            };
            let same = |s: &&mut Suggestion| s.kind == o.found.kind && s.text == o.found.text;
            match self.out.iter_mut().find(same) {
                Some(s) => s.places.push(place),
                None => self.out.push(Suggestion {
                    kind: o.found.kind,
                    text: o.found.text,
                    places: vec![place],
                }),
            }
        }
    }
}

/// Adds `items`. Where more boxes would show at once than can be drawn, the new ones that are
/// closest together become one.
pub(crate) fn add_all(d: &mut Doc, items: &[Redaction], lim: &Limits) -> Result<()> {
    let mut new = items.to_vec();
    for r in &mut new {
        // What shows for less than a box may last is still hidden.
        r.end_rec_ns = r
            .end_rec_ns
            .max(r.start_rec_ns + MIN_TEXT_NS)
            .min(lim.rec_len_ns);
        r.start_rec_ns = r.start_rec_ns.min(r.end_rec_ns - MIN_TEXT_NS).max(0);
    }
    let at = |r: &Redaction, t: i64| r.start_rec_ns <= t && t < r.end_rec_ns;
    let starts = |d: &Doc, new: &[Redaction]| -> Vec<i64> {
        let all = d.redactions.iter().chain(new);
        all.map(|r| r.start_rec_ns).collect()
    };
    while let Some(t) = starts(d, &new).into_iter().find(|t| {
        new.iter().any(|r| at(r, *t))
            && d.redactions
                .iter()
                .chain(&new)
                .filter(|r| at(r, *t))
                .count()
                > MAX_REDACTIONS
    }) {
        let there: Vec<usize> = (0..new.len()).filter(|i| at(&new[*i], t)).collect();
        let mut best: Option<(f64, usize, usize)> = None;
        for (n, &i) in there.iter().enumerate() {
            for &j in &there[n + 1..] {
                let (a, b) = (new[i].rect_norm, new[j].rect_norm);
                let more = area(union(a, b)) - area(a) - area(b);
                if best.is_none_or(|(m, ..)| more < m) {
                    best = Some((more, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else {
            return Err(Error::Invalid(format!(
                "at most {MAX_REDACTIONS} blur boxes can show at once"
            )));
        };
        let b = new.remove(j);
        let a = &mut new[i];
        a.rect_norm = union(a.rect_norm, b.rect_norm);
        a.start_rec_ns = a.start_rec_ns.min(b.start_rec_ns);
        a.end_rec_ns = a.end_rec_ns.max(b.end_rec_ns);
    }
    for r in &new {
        upsert_redaction(d, r, lim)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
