//! What is written but not said as written: numbers, units, signs, keys, addresses, file names.

use crate::numbers::{cardinal, digits, in_pairs, number, ordinal};
use crate::text::is_initials;

/// One word to look up, or one mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Word {
        text: String,
        /// Said as one word with the part before it: "step-by-step", "TypeScript".
        joined: bool,
    },
    /// Said letter by letter.
    Letters(String),
    /// Said exactly so.
    Sounds(String),
    Mark(char),
}

pub fn word(text: &str) -> Part {
    Part::Word {
        text: text.to_string(),
        joined: false,
    }
}

fn words(list: &[&str]) -> Vec<Part> {
    list.iter().map(|w| word(w)).collect()
}

/// `(as written, one of it, several)`
const UNITS: [(&str, &str, &str); 41] = [
    ("fps", "frame per second", "frames per second"),
    ("kbps", "kilobit per second", "kilobits per second"),
    ("Mbps", "megabit per second", "megabits per second"),
    ("Gbps", "gigabit per second", "gigabits per second"),
    ("KB", "kilobyte", "kilobytes"),
    ("kB", "kilobyte", "kilobytes"),
    ("MB", "megabyte", "megabytes"),
    ("GB", "gigabyte", "gigabytes"),
    ("TB", "terabyte", "terabytes"),
    ("Hz", "hertz", "hertz"),
    ("kHz", "kilohertz", "kilohertz"),
    ("MHz", "megahertz", "megahertz"),
    ("GHz", "gigahertz", "gigahertz"),
    ("ms", "millisecond", "milliseconds"),
    ("s", "second", "seconds"),
    ("sec", "second", "seconds"),
    ("secs", "second", "seconds"),
    ("min", "minute", "minutes"),
    ("mins", "minute", "minutes"),
    ("h", "hour", "hours"),
    ("hr", "hour", "hours"),
    ("hrs", "hour", "hours"),
    ("px", "pixel", "pixels"),
    ("pt", "point", "points"),
    ("dB", "decibel", "decibels"),
    ("mm", "millimeter", "millimeters"),
    ("cm", "centimeter", "centimeters"),
    ("m", "meter", "meters"),
    ("km", "kilometer", "kilometers"),
    ("km/h", "kilometer per hour", "kilometers per hour"),
    ("mph", "mile per hour", "miles per hour"),
    ("mg", "milligram", "milligrams"),
    ("g", "gram", "grams"),
    ("kg", "kilogram", "kilograms"),
    ("lb", "pound", "pounds"),
    ("lbs", "pound", "pounds"),
    ("oz", "ounce", "ounces"),
    ("ft", "foot", "feet"),
    ("kW", "kilowatt", "kilowatts"),
    ("M", "million", "million"),
    ("B", "billion", "billion"),
];

/// Written with a space before them, these mean something else more often than the unit.
const ONLY_ATTACHED: [&str; 7] = ["s", "h", "m", "g", "M", "B", "pt"];

const MONEY: [(char, &str, &str, &str, &str); 4] = [
    ('$', "dollar", "dollars", "cent", "cents"),
    ('€', "euro", "euros", "cent", "cents"),
    ('£', "pound", "pounds", "penny", "pence"),
    ('¥', "yen", "yen", "", ""),
];

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

const KEYS: [(&str, &str); 21] = [
    ("⌘", "command"),
    ("⇧", "shift"),
    ("⌥", "option"),
    ("⌃", "control"),
    ("⏎", "return"),
    ("↩", "return"),
    ("⌫", "delete"),
    ("⎋", "escape"),
    ("⇥", "tab"),
    ("⇪", "caps lock"),
    ("cmd", "command"),
    ("command", "command"),
    ("ctrl", "control"),
    ("control", "control"),
    ("alt", "alt"),
    ("option", "option"),
    ("opt", "option"),
    ("shift", "shift"),
    ("win", "windows"),
    ("fn", "function"),
    ("esc", "escape"),
];

const ENDINGS: [&str; 22] = [
    "com", "org", "net", "io", "dev", "app", "ai", "co", "edu", "gov", "tv", "me", "uk", "us",
    "ca", "de", "fr", "eu", "au", "info", "blog", "studio",
];

fn key(name: &str) -> Option<&'static str> {
    let low = name.to_lowercase();
    KEYS.iter().find(|(k, _)| *k == low).map(|(_, w)| *w)
}

fn sign(c: char) -> Option<&'static str> {
    Some(match c {
        '&' => "and",
        '+' => "plus",
        '=' => "equals",
        '%' => "percent",
        '@' => "at",
        '±' => "plus or minus",
        '×' => "by",
        '÷' => "divided by",
        '√' => "square root of",
        '~' | '≈' => "about",
        '<' => "less than",
        '>' => "greater than",
        '≤' => "at most",
        '≥' => "at least",
        '≠' => "is not",
        '°' => "degrees",
        '©' => "copyright",
        '№' => "number",
        '½' => "one half",
        '¼' => "one quarter",
        '¾' => "three quarters",
        _ => return None,
    })
}

fn said(text: &str) -> Vec<Part> {
    text.split(' ').map(word).collect()
}

/// `core` alone between spaces, with no letter or digit in it.
fn only_signs(core: &str) -> Vec<Part> {
    match core {
        "-" | "–" | "—" | "--" | "―" => return vec![Part::Mark('—')],
        "→" | "➜" | "⇒" | "->" | "=>" | ">" | "›" | "|" | "/" | "•" | "·" => {
            return vec![Part::Mark(',')];
        }
        "#" => return said("number"),
        _ => {}
    }
    let mut out = Vec::new();
    for c in core.chars() {
        if let Some(k) = key(&c.to_string()).or_else(|| sign(c)) {
            out.extend(said(k));
        }
    }
    out
}

/// "Ctrl+Shift+S", "⌘⇧S".
fn shortcut(core: &str) -> Option<Vec<Part>> {
    let is_sign = |c: char| !c.is_alphanumeric() && key(&c.to_string()).is_some();
    let mut out = Vec::new();
    if core.starts_with(is_sign) {
        for c in core.chars().take_while(|c| is_sign(*c)) {
            out.extend(said(key(&c.to_string())?));
        }
        let rest = core.trim_start_matches(is_sign).trim_start_matches('+');
        out.extend(pressed(rest));
        return Some(out);
    }
    let names: Vec<&str> = core.split(['+', '-']).collect();
    if names.len() < 2 || !names[..names.len() - 1].iter().all(|n| key(n).is_some()) {
        return None;
    }
    if core.contains('-') && names[names.len() - 1].len() > 1 {
        return None;
    }
    for n in &names {
        match key(n) {
            Some(k) => out.extend(said(k)),
            None => out.extend(pressed(n)),
        }
    }
    Some(out)
}

fn pressed(name: &str) -> Vec<Part> {
    let mut letters = name.chars();
    match (letters.next(), letters.next()) {
        (None, _) => Vec::new(),
        (Some(c), None) if c.is_alphabetic() => vec![Part::Letters(c.to_uppercase().collect())],
        (Some(c), None) if sign(c).is_some() => said(sign(c).unwrap_or("")),
        (Some(','), None) => words(&["comma"]),
        (Some('.'), None) => words(&["period"]),
        (Some('/'), None) => words(&["slash"]),
        _ if name.contains(|c: char| c.is_ascii_digit()) => signs_and_numbers(name, "", ""),
        _ => plain(name),
    }
}

/// Web and mail addresses, file names and paths.
fn address(core: &str) -> Option<Vec<Part>> {
    let bare = core
        .split_once("://")
        .map_or(core, |(_, rest)| rest)
        .trim_start_matches("www.")
        .trim_end_matches('/');
    let host = bare.split(['/', '@']).find(|p| p.contains('.'));
    let site = host.is_some_and(|h| {
        let end = h.rsplit('.').next().unwrap_or("").to_lowercase();
        let known = ENDINGS.contains(&end.as_str());
        known && !is_initials(h) && !h.contains(' ') && h.starts_with(char::is_alphanumeric)
    });
    let mail = core.contains('@') && !core.starts_with('@') && site;
    let path = core.starts_with("~/")
        || core.starts_with('/') && core.len() > 1
        || core.matches('/').count() > 1 && !site && !core.contains(|c: char| c.is_ascii_digit());
    let end = core.rsplit_once('.').map(|(_, e)| e);
    let file = !is_initials(core)
        && end.is_some_and(|e| {
            (1..=5).contains(&e.len())
                && e.bytes().all(|b| b.is_ascii_alphanumeric())
                && e.bytes().any(|b| b.is_ascii_lowercase())
                && !e.bytes().all(|b| b.is_ascii_digit())
        })
        && !core.starts_with(|c: char| "$€£¥".contains(c))
        && !core.contains("..");
    if !(site || mail || path || file || core.contains("://")) {
        return None;
    }
    let mut out = Vec::new();
    let mut piece = String::new();
    let all = if path { core } else { bare };
    for c in all.chars() {
        let name = match c {
            '.' => "dot",
            '/' if out.is_empty() && piece.is_empty() && !path => "",
            '/' => "slash",
            '@' => "at",
            '_' => "underscore",
            '-' if site => "dash",
            '~' => "tilde",
            ':' | '?' | '=' | '&' | '#' | '%' => "",
            _ => {
                piece.push(c);
                continue;
            }
        };
        out.extend(small_name(&piece));
        piece.clear();
        if !name.is_empty() {
            out.push(word(name));
        }
    }
    out.extend(small_name(&piece));
    Some(out)
}

/// A piece of an address or a file name: "txt" and "mp4" are spelled.
fn small_name(piece: &str) -> Vec<Part> {
    let has_vowel = piece.contains(|c: char| "aeiouyAEIOUY".contains(c));
    let letters = piece.chars().all(|c| c.is_ascii_alphabetic());
    if letters && !has_vowel && (1..=5).contains(&piece.len()) {
        return vec![Part::Letters(piece.to_uppercase())];
    }
    if letters {
        return plain(piece);
    }
    let upper = piece.to_uppercase();
    signs_and_numbers(if has_vowel { piece } else { &upper }, "", "")
}

#[derive(Debug, Clone, PartialEq)]
enum Run<'a> {
    Digits(&'a str),
    Letters(&'a str),
    Sign(char),
}

fn runs(core: &str) -> Vec<Run<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = core[at..].chars().next() {
        let rest = &core[at..];
        let len = if c.is_ascii_digit() || c == '.' && digit_at(rest, 1) && ends_run(&out) {
            let mut end = 0;
            for (i, c) in rest.char_indices() {
                let between = ".,".contains(c) && digit_at(rest, i + 1);
                if !c.is_ascii_digit() && !between {
                    break;
                }
                end = i + 1;
            }
            out.push(Run::Digits(&rest[..end]));
            end
        } else if c.is_alphabetic() || c == '\'' || c == '’' {
            let len = rest
                .find(|c: char| !c.is_alphabetic() && c != '\'' && c != '’')
                .unwrap_or(rest.len());
            out.push(Run::Letters(&rest[..len]));
            len
        } else {
            out.push(Run::Sign(c));
            c.len_utf8()
        };
        at += len;
    }
    out
}

fn ends_run(out: &[Run<'_>]) -> bool {
    !matches!(out.last(), Some(Run::Letters(_) | Run::Digits(_)))
}

fn digit_at(s: &str, i: usize) -> bool {
    s.as_bytes().get(i).is_some_and(u8::is_ascii_digit)
}

/// A number the way it is said most: 1080 and 2026 in pairs, 1,500 whole, 1.2.3 with points.
fn spoken(d: &str) -> Vec<&'static str> {
    if d.matches('.').count() > 1 {
        let mut out = Vec::new();
        for (i, p) in d.split('.').enumerate() {
            if i > 0 {
                out.push("point");
            }
            out.extend(number(p));
        }
        return out;
    }
    match d.parse() {
        Ok(n) if d.len() == 4 && !d.starts_with('0') => in_pairs(n),
        _ => number(d),
    }
}

fn unit(name: &str, attached: bool) -> Option<(&'static str, &'static str)> {
    if !attached && ONLY_ATTACHED.contains(&name) {
        return None;
    }
    UNITS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, one, more)| (*one, *more))
}

fn is_one(d: &str) -> bool {
    d == "1"
}

fn money(runs: &[Run<'_>], next: &str) -> Option<Vec<Part>> {
    let [Run::Sign(c), Run::Digits(d), rest @ ..] = runs else {
        return None;
    };
    let (_, one, more, cent, cents) = MONEY.iter().find(|m| m.0 == *c)?;
    let scale = match rest {
        [] => "",
        [Run::Letters("k" | "K")] => "thousand",
        [Run::Letters("m" | "M")] => "million",
        [Run::Letters("b" | "B" | "bn")] => "billion",
        _ => return None,
    };
    let (whole, part) = d.split_once('.').unwrap_or((d, ""));
    let mut out = Vec::new();
    if !scale.is_empty() {
        out.extend(words(&number(d)));
        out.extend(words(&[scale, more]));
    } else if SCALES.contains(&next.to_lowercase().as_str()) {
        out.extend(words(&number(d)));
    } else if part.len() == 2 && !cent.is_empty() {
        let small: u64 = part.parse().ok()?;
        if whole != "0" || small == 0 {
            out.extend(words(&number(whole)));
            out.push(word(if is_one(whole) { one } else { more }));
        }
        if small > 0 {
            if !out.is_empty() {
                out.push(word("and"));
            }
            out.extend(words(&cardinal(small)));
            out.push(word(if small == 1 { cent } else { cents }));
        }
    } else {
        out.extend(words(&number(d)));
        out.push(word(if is_one(d) { one } else { more }));
    }
    Some(out)
}

const SCALES: [&str; 4] = ["thousand", "million", "billion", "trillion"];

fn date(year: &str, month: &str, day: &str) -> Option<Vec<Part>> {
    let (y, m, d): (u64, usize, u64) = (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let name = MONTHS.get(m.checked_sub(1)?)?;
    if !(1..=31).contains(&d) || !(1000..3000).contains(&y) {
        return None;
    }
    let mut out = vec![word(name)];
    out.extend(words(&ordinal(d)));
    out.push(Part::Mark(','));
    out.extend(words(&in_pairs(y)));
    Some(out)
}

/// Shapes with a meaning of their own: dates, times, ratios, ranges, fractions.
fn shape(runs: &[Run<'_>], next: &str) -> Option<Vec<Part>> {
    use Run::{Digits as D, Letters as L, Sign as S};
    let small = |d: &str, most: u64| d.len() <= 2 && d.parse().is_ok_and(|n: u64| n <= most);
    let count = |d: &str| d.bytes().all(|b| b.is_ascii_digit());
    match runs {
        [D(y), S('-'), D(m), S('-'), D(d)] if y.len() == 4 => date(y, m, d),
        [D(m), S('/'), D(d), S('/'), D(y)] if y.len() == 4 && small(m, 12) => date(y, m, d),
        [D("24"), S('/'), D("7")] => Some(said("twenty four seven")),
        [D(a), S('/'), D(b)] if small(a, 99) && small(b, 99) => {
            let (n, of): (u64, u64) = (a.parse().ok()?, b.parse().ok()?);
            let mut out = words(&cardinal(n));
            let many = if n == 1 { "" } else { "s" };
            match of {
                2 if n == 1 => out.push(word("half")),
                4 => out.push(word(&format!("quarter{many}"))),
                3 | 5..=10 if n < of => out.push(word(&format!("{}{many}", ordinal(of)[0]))),
                _ => {
                    out.push(word("of"));
                    out.extend(words(&cardinal(of)));
                }
            }
            Some(out)
        }
        [D(a), S(':'), D(b), rest @ ..] if count(a) && count(b) => {
            let half_day = match rest {
                [L(l)] => Some(*l),
                [] => Some(next),
                _ => None,
            }
            .filter(|l| ["am", "pm", "a.m", "p.m"].contains(&l.to_lowercase().as_str()));
            let shape_of_picture = [
                "16:9", "9:16", "4:3", "3:4", "4:5", "5:4", "21:9", "2:3", "3:2",
            ];
            let ratio = format!("{a}:{b}");
            let mut out = words(&number(a));
            if half_day.is_none() && shape_of_picture.contains(&ratio.as_str()) {
                out.push(word("by"));
                out.extend(words(&number(b)));
            } else if b.len() == 2 && small(a, 24) && small(b, 59) {
                match (*b, half_day) {
                    ("00", Some(_)) => {}
                    ("00", None) => out.push(word("o'clock")),
                    (b, _) if b.starts_with('0') => {
                        out.push(word("oh"));
                        out.extend(words(&digits(&b[1..])));
                    }
                    (b, _) => out.extend(words(&number(b))),
                }
            } else {
                out.push(word("to"));
                out.extend(words(&number(b)));
            }
            match rest {
                [] => {}
                [L(l)] if half_day.is_some() => {
                    out.push(Part::Letters(l.to_uppercase()));
                }
                _ => return None,
            }
            Some(out)
        }
        [D(a), S('-' | '–' | '—'), D(b), rest @ ..] if count(a) && count(b) => {
            let (x, y): (u64, u64) = (a.parse().ok()?, b.parse().ok()?);
            let phone = a.len() == 3 && matches!(b.len(), 3 | 4) && runs.len() != 4;
            if phone || x >= y {
                return None;
            }
            let mut out = words(&spoken(a));
            out.push(word("to"));
            let mut end = vec![D(b)];
            end.extend_from_slice(rest);
            out.extend(in_turn(&end));
            Some(out)
        }
        _ => None,
    }
}

/// Run by run, for whatever has no shape of its own.
fn in_turn(runs: &[Run<'_>]) -> Vec<Part> {
    use Run::{Digits as D, Letters as L, Sign as S};
    let mut out: Vec<Part> = Vec::new();
    let phone = runs.len() > 2
        && runs.iter().enumerate().all(|(i, r)| match r {
            D(d) => i % 2 == 0 && d.len() >= 2 && !d.contains(['.', ',']),
            S('-') => i % 2 == 1,
            _ => false,
        });
    let mut i = 0;
    while i < runs.len() {
        let before = i.checked_sub(1).map(|b| &runs[b]);
        let (this, next) = (&runs[i], runs.get(i + 1));
        i += 1;
        match (this, next) {
            (D(d), _) if phone => out.extend(words(&digits(d))),
            (D(d), _) if before == Some(&S('.')) && d.len() == 3 => {
                out.extend(words(&digits(d)));
            }
            (D(d), Some(L("st" | "nd" | "rd" | "th"))) if !d.contains('.') => {
                i += 1;
                let n = d.replace(',', "").parse().unwrap_or(0);
                out.extend(words(&ordinal(n)));
            }
            (D(d), Some(L("s" | "'s" | "’s"))) if d.len() == 4 && d.ends_with('0') => {
                i += 1;
                out.extend(decade(d));
            }
            (D(d), Some(L("x" | "X"))) if matches!(runs.get(i + 1), Some(D(_))) => {
                i += 1;
                out.extend(words(&spoken(d)));
                out.push(word("by"));
            }
            (D(d), Some(L(l))) if unit(l, true).is_some() => {
                i += 1;
                out.extend(words(&spoken(d)));
                if let Some((one, more)) = unit(l, true) {
                    out.extend(said(if is_one(d) { one } else { more }));
                }
            }
            (D(d), _) => out.extend(words(&spoken(d))),
            (L("v" | "V"), Some(D(_))) => out.push(word("version")),
            (L("C"), None) if before == Some(&S('°')) => out.push(word("celsius")),
            (L("F"), None) if before == Some(&S('°')) => out.push(word("fahrenheit")),
            (L(l), _) if before.is_some() && l.chars().count() == 1 => {
                out.push(Part::Letters(l.to_uppercase()));
            }
            (L(l), Some(D(_))) if l.len() <= 4 && l.chars().all(char::is_uppercase) => {
                out.push(Part::Letters((*l).to_string()));
            }
            (L(l), _) => out.extend(plain(l)),
            (S('-' | '−'), Some(D(_))) if before.is_none() => out.push(word("minus")),
            (S('#'), Some(D(_))) => out.push(word("number")),
            (S('#'), Some(_)) => out.push(word("hashtag")),
            (S('.'), Some(L(_))) => out.push(word("dot")),
            (S('/'), _) if matches!(before, Some(L(_))) && matches!(next, Some(L(_))) => {}
            (S('/'), Some(L(_))) => out.push(word("per")),
            (S('+'), None) if before.is_some() => out.push(word("plus")),
            (S(c), _) => {
                if let Some(s) = sign(*c) {
                    out.extend(said(s));
                }
            }
        }
    }
    out
}

fn decade(d: &str) -> Vec<Part> {
    let mut said: Vec<String> = spoken(d).into_iter().map(String::from).collect();
    if let Some(last) = said.last_mut() {
        *last = match last.strip_suffix('y') {
            Some(stem) => format!("{stem}ies"),
            None => format!("{last}s"),
        };
    }
    said.iter().map(|w| word(w)).collect()
}

fn signs_and_numbers(core: &str, before: &str, next: &str) -> Vec<Part> {
    if let Some(years) = core
        .strip_prefix(['\'', '’', '‘'])
        .and_then(|c| c.strip_suffix('s'))
        .filter(|d| d.len() == 2 && d.ends_with('0'))
    {
        return decade(years);
    }
    if before.eq_ignore_ascii_case("the")
        && let Some(years) = core.strip_suffix('s')
        && years.len() == 2
        && years.ends_with('0')
        && years.bytes().all(|b| b.is_ascii_digit())
    {
        return decade(years);
    }
    let runs = runs(core);
    let month = MONTHS[..].contains(&before.to_lowercase().as_str());
    if let [Run::Digits(d)] = runs[..]
        && month
        && let Ok(n @ 1..=31) = d.parse()
    {
        return words(&ordinal(n));
    }
    money(&runs, next)
        .or_else(|| shape(&runs, next))
        .unwrap_or_else(|| in_turn(&runs))
}

/// Letters with nothing special about them: cut at hyphens and where a capital starts a word.
fn plain(core: &str) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    let mut piece = String::new();
    let mut joined = false;
    let letters: Vec<char> = core.chars().collect();
    let flush = |piece: &mut String, joined: &mut bool, out: &mut Vec<Part>, next: bool| {
        if !piece.is_empty() {
            out.push(Part::Word {
                text: std::mem::take(piece),
                joined: *joined,
            });
        }
        *joined = next && !out.is_empty();
    };
    for (i, &c) in letters.iter().enumerate() {
        match c {
            '-' | '–' | '‑' => flush(&mut piece, &mut joined, &mut out, true),
            '—' => {
                flush(&mut piece, &mut joined, &mut out, false);
                out.push(Part::Mark('—'));
            }
            ',' | ';' | ':' | '!' | '?' | '…' => {
                flush(&mut piece, &mut joined, &mut out, false);
                out.push(Part::Mark(c));
            }
            '’' | '‘' | '\'' => piece.push('\''),
            c if c.is_alphabetic() => {
                let last = piece.chars().last();
                let after = letters.get(i + 1);
                let new = c.is_uppercase()
                    && (last.is_some_and(char::is_lowercase)
                        || last.is_some_and(char::is_uppercase)
                            && after.is_some_and(|a| a.is_lowercase())
                            && letters.get(i + 1..) != Some(&['s'][..]));
                if new {
                    flush(&mut piece, &mut joined, &mut out, true);
                }
                piece.push(c);
            }
            c => {
                flush(&mut piece, &mut joined, &mut out, false);
                if let Some(s) = sign(c) {
                    out.extend(said(s));
                }
            }
        }
    }
    flush(&mut piece, &mut joined, &mut out, false);
    out
}

/// What to say for `core`, between the words `before` and `next`.
pub fn expand(core: &str, before: &str, next: &str) -> Vec<Part> {
    if !core.contains(char::is_alphanumeric) {
        return only_signs(core);
    }
    if let Some(s) = shortcut(core).or_else(|| address(core)) {
        return s;
    }
    let after_number = before.ends_with(|c: char| c.is_ascii_digit());
    if after_number && let Some((one, more)) = unit(core, false) {
        return said(if is_one(before) { one } else { more });
    }
    if SCALES.contains(&core.to_lowercase().as_str())
        && let Some(m) = before.chars().next().filter(|_| after_number)
        && let Some((_, _, more, _, _)) = MONEY.iter().find(|x| x.0 == m)
    {
        return vec![word(core), word(more)];
    }
    if after_number && ["am", "pm"].contains(&core) {
        return vec![Part::Letters(core.to_uppercase())];
    }
    match core.to_lowercase().as_str() {
        "w/" => return words(&["with"]),
        "w/o" => return words(&["without"]),
        "n/a" => return vec![Part::Letters("NA".into())],
        "c#" | "f#" => return words(&[&core[..1], "sharp"]),
        _ => {}
    }
    if is_initials(core) {
        return vec![Part::Letters(core.replace('.', "").to_uppercase())];
    }
    let special = |c: char| c.is_ascii_digit() || "#@+=%°/.&~<>$€£¥½¼¾±×".contains(c);
    if core.contains(special) {
        return signs_and_numbers(core, before, next);
    }
    plain(core)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        let chunks = crate::text::chunks(text);
        let core = |i: Option<usize>| {
            i.and_then(|i| chunks.get(i))
                .map_or("", |c| c.core.as_str())
        };
        let mut out: Vec<String> = Vec::new();
        for (i, c) in chunks.iter().enumerate() {
            for p in expand(&c.core, core(i.checked_sub(1)), core(Some(i + 1))) {
                match p {
                    Part::Word { text, joined: true } => {
                        let last = out.pop().unwrap_or_default();
                        out.push(format!("{last}·{text}"));
                    }
                    Part::Word { text, .. } => out.push(text),
                    Part::Letters(l) => out.push(format!("[{l}]")),
                    Part::Sounds(s) => out.push(s),
                    Part::Mark(m) => out.push(m.to_string()),
                }
            }
        }
        out.join(" ")
    }

    #[test]
    fn numbers_and_units() {
        assert_eq!(read("60 fps"), "sixty frames per second");
        assert_eq!(read("1 GB"), "one gigabyte");
        assert_eq!(read("2.5GB"), "two point five gigabytes");
        assert_eq!(read("1080p"), "ten eighty [P]");
        assert_eq!(read("4K"), "four [K]");
        assert_eq!(read("1920x1080"), "nineteen twenty by ten eighty");
        assert_eq!(read("16:9"), "sixteen by nine");
        assert_eq!(read("3:1"), "three to one");
        assert_eq!(read("10:30"), "ten thirty");
        assert_eq!(read("5:00 pm"), "five [PM]");
        assert_eq!(read("9:05am"), "nine oh five [AM]");
        assert_eq!(read("50%"), "fifty percent");
        assert_eq!(read("-5°C"), "minus five degrees celsius");
        assert_eq!(read("21st"), "twenty first");
        assert_eq!(read("1990s"), "nineteen nineties");
        assert_eq!(read("the 90s"), "the nineties");
        assert_eq!(read("30s"), "thirty seconds");
        assert_eq!(
            read("1/2 3/4 2/3 24/7"),
            "one half three quarters two thirds twenty four seven"
        );
        assert_eq!(read("5-10 clips"), "five to ten clips");
        assert_eq!(read("555-1234"), "five five five one two three four");
        assert_eq!(read("version 0.2.0"), "version zero point two point zero");
        assert_eq!(read("v2"), "version two");
        assert_eq!(read("H.264 MP4"), "H two six four [MP] four");
        assert_eq!(read("#3"), "number three");
        assert_eq!(
            read("2026-12-27"),
            "december twenty seventh , twenty twenty six"
        );
        assert_eq!(
            read("December 27, 2026"),
            "December twenty seventh twenty twenty six"
        );
        assert_eq!(read("100+"), "one hundred plus");
    }

    #[test]
    fn money_is_said_after_the_number() {
        assert_eq!(read("$3.50"), "three dollars and fifty cents");
        assert_eq!(read("$1"), "one dollar");
        assert_eq!(read("£0.99"), "ninety nine pence");
        assert_eq!(read("$5M"), "five million dollars");
        assert_eq!(read("$2.5 million"), "two point five million dollars");
        assert_eq!(read("€1,000"), "one thousand euros");
    }

    #[test]
    fn keys_signs_and_addresses() {
        assert_eq!(read("Ctrl+Shift+S"), "control shift [S]");
        assert_eq!(read("⌘⇧5"), "command shift five");
        assert_eq!(read("Cmd-R"), "command [R]");
        assert_eq!(read("File > Export"), "File , Export");
        assert_eq!(read("sound & video"), "sound and video");
        assert_eq!(read("example.com/docs"), "example dot com slash docs");
        assert_eq!(read("https://www.simple.dev/"), "simple dot dev");
        assert_eq!(read("me@example.org"), "me at example dot org");
        assert_eq!(read("notes.txt"), "notes dot [TXT]");
        assert_eq!(read("clip.mp4"), "clip dot [MP] four");
        assert_eq!(read("and/or"), "and or");
        assert_eq!(read("U.S. a.m."), "[US] [AM]");
        assert_eq!(read("C++ C#"), "C plus plus C sharp");
    }

    #[test]
    fn words_are_cut_where_new_ones_start() {
        assert_eq!(read("step-by-step"), "step·by·step");
        assert_eq!(read("TypeScript"), "Type·Script");
        assert_eq!(read("JSONParser"), "JSON·Parser");
        assert_eq!(read("PDFs"), "PDFs");
        assert_eq!(read("yes—no"), "yes — no");
        assert_eq!(read("don’t"), "don't");
    }
}
