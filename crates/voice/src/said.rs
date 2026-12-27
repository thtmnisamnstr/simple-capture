//! From text to the sounds the voice model reads. The rules for endings, stress and the small
//! words are those of misaki (Apache-2.0), which the model learned English from.

use std::ops::Range;
use std::sync::OnceLock;

use crate::expand::{Part, expand, word};
use crate::guess::Guesser;
use crate::sounds::{MARKS, PRIMARY, SECONDARY, is_stress, is_vowel, stressed_once};
use crate::tags::{Near, Tag, tag_of};
use crate::text::{Chunk, chunks, is_short_form};
use crate::words::Words;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Accent {
    American,
    British,
}

/// A word as it is said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// Its bytes in the text, the marks around it included.
    pub at: Range<usize>,
    /// Marks included. Empty when there is nothing in it to say.
    pub sounds: String,
    /// It is in no list, so how it is said is a guess.
    pub guessed: bool,
    /// Written in letters there is no English sound for.
    pub unsayable: bool,
}

/// How a person wants a word said, written the way it sounds: "nginx" as "engine x".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Own {
    pub word: String,
    pub say: String,
}

/// Names of the trade that the lists have no way for, or the wrong one.
const NAMES: &str = include_str!("../data/names.txt");

static AMERICAN: (&[u8], &[u8]) = (
    include_bytes!("../data/us.words"),
    include_bytes!("../data/us.guess"),
);
static BRITISH: (&[u8], &[u8]) = (
    include_bytes!("../data/gb.words"),
    include_bytes!("../data/gb.guess"),
);

fn same_word(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// What a person wants said for `word`, or for the word it is the possessive of.
fn own_way<'a>(own: &'a [Own], word: &str) -> Option<&'a Own> {
    let of = |w: &str| own.iter().find(|o| same_word(&o.word, w));
    of(word).or_else(|| of(word.strip_suffix("'s")?))
}

pub struct Speller {
    accent: Accent,
    words: Words<'static>,
    guesser: Guesser,
}

/// What follows a word, which changes how "the", "to" and "a" are said.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Pause,
    Vowel,
    Consonant,
}

#[derive(Default, Clone)]
struct Sounds {
    text: String,
    guessed: bool,
}

fn known(text: String) -> Option<Sounds> {
    Some(Sounds {
        text,
        guessed: false,
    })
}

struct Item {
    chunk: usize,
    part: Part,
    near: usize,
}

impl Speller {
    /// The one for `accent`, made when it is first asked for.
    pub fn of(accent: Accent) -> &'static Speller {
        static US: OnceLock<Speller> = OnceLock::new();
        static GB: OnceLock<Speller> = OnceLock::new();
        let (cell, data) = match accent {
            Accent::American => (&US, AMERICAN),
            Accent::British => (&GB, BRITISH),
        };
        cell.get_or_init(|| Speller {
            accent,
            words: Words::new(data.0),
            guesser: Guesser::new(data.1),
        })
    }

    /// The words of `text`, one sentence, with their sounds: one for everything between two
    /// spaces.
    pub fn read(&self, text: &str, own: &[Own]) -> Vec<Said> {
        let chunks = chunks(text);
        let core = |i: Option<usize>| i.and_then(|i| chunks.get(i)).map_or("", |c| &*c.core);
        let mut items: Vec<Item> = Vec::new();
        let mut near: Vec<Near> = Vec::new();
        let mut plural = vec![false; chunks.len()];
        for (i, c) in chunks.iter().enumerate() {
            let british = self.accent == Accent::British && self.is_listed(&c.core);
            let mine = own
                .iter()
                .any(|o| c.core.to_lowercase().starts_with(&o.word.to_lowercase()));
            let named = Some(()).filter(|()| !british || mine);
            let (parts, s) = named
                .and_then(|()| self.named(&c.core, own))
                .unwrap_or_else(|| {
                    if self.is_listed(&c.core) {
                        return (vec![word(&c.core)], false);
                    }
                    let around = (core(i.checked_sub(1)), core(Some(i + 1)));
                    (expand(&c.core, around.0, around.1), false)
                });
            plural[i] = s;
            for part in parts {
                if let Part::Mark(_) = part
                    && let Some(n) = near.last_mut()
                {
                    n.pause_after = true;
                }
                match &part {
                    Part::Word { text, .. } | Part::Letters(text) => near.push(near_of(text)),
                    Part::Sounds(_) => near.push(near_of(&c.core)),
                    Part::Mark(_) => {}
                }
                items.push(Item {
                    chunk: i,
                    part,
                    near: near.len().saturating_sub(1),
                });
            }
            let pauses = |m: &str| m.contains([',', ';', ':', '.', '!', '?', '…', '(', ')', '—']);
            let opens = chunks.get(i + 1).is_some_and(|n| n.before.contains('('));
            let short = c.after == "." && is_short_form(&c.core);
            if (pauses(&c.after) && !short || opens)
                && let Some(n) = near.last_mut()
            {
                n.pause_after = true;
            }
        }
        let shouting = {
            let long = near.iter().filter(|n| n.text.len() > 1);
            near.len() > 2 && long.clone().count() > 1 && long.clone().all(|n| n.shouted)
        };
        if shouting {
            near.iter_mut().for_each(|n| n.shouted = false);
        }

        let mut said: Vec<Sounds> = vec![Sounds::default(); items.len()];
        let mut next = Next::Pause;
        for (k, item) in items.iter().enumerate().rev() {
            let last_of_chunk = items.get(k + 1).is_none_or(|n| n.chunk != item.chunk);
            if last_of_chunk
                && chunks[item.chunk]
                    .after
                    .contains([',', ';', ':', '.', '!', '?', '…'])
            {
                next = Next::Pause;
            }
            said[k] = match &item.part {
                Part::Mark(m) => Sounds {
                    text: m.to_string(),
                    guessed: false,
                },
                Part::Letters(l) => Sounds {
                    text: self.spelled(l).unwrap_or_default(),
                    guessed: false,
                },
                Part::Sounds(s) => Sounds {
                    text: s.clone(),
                    guessed: false,
                },
                Part::Word { text, .. }
                    if text.eq_ignore_ascii_case("re") && joins(&items, k + 1) =>
                {
                    Sounds {
                        text: "ɹi".into(),
                        guessed: false,
                    }
                }
                Part::Word { text, .. } => self.word(text, &near, item.near, next, shouting),
            };
            let first = said[k].text.chars().find(|c| !is_stress(*c));
            if let Some(c) = first {
                next = match c {
                    c if is_vowel(c) => Next::Vowel,
                    c if MARKS.contains(c) => Next::Pause,
                    _ => Next::Consonant,
                };
            }
        }
        let mut out = self.gathered(&chunks, &items, said, &plural);
        // However it is said, a person said how.
        for (s, c) in out.iter_mut().zip(&chunks) {
            let core = c.core.replace('’', "'");
            s.guessed &= own_way(own, &core).is_none();
        }
        out
    }

    /// Letters only, and the lists have them as they are.
    fn is_listed(&self, core: &str) -> bool {
        let letters = |c: char| c.is_alphabetic() || "-'’".contains(c);
        core.chars().count() > 1
            && core.chars().all(letters)
            && self
                .whole(&folded(core), &|| Tag::Any, Next::Consonant, None)
                .is_some_and(|s| !s.guessed)
    }

    /// What a person, or the list of names, wants said for `core`, and whether an s belongs
    /// after it.
    fn named(&self, core: &str, own: &[Own]) -> Option<(Vec<Part>, bool)> {
        if core.is_empty() {
            return None;
        }
        let say = |word: &str| -> Option<String> {
            if let Some(o) = own.iter().find(|o| same_word(&o.word, word)) {
                return Some(o.say.clone());
            }
            let word = word.to_lowercase();
            let mut names = NAMES.lines().filter_map(|l| l.split_once(" = "));
            names.find(|(w, _)| *w == word).map(|(_, s)| s.to_string())
        };
        let plain = core.replace('’', "'");
        let (text, s) = match say(&plain) {
            Some(t) => (t, false),
            None => (say(plain.strip_suffix("'s")?)?, true),
        };
        let parts = text.split_whitespace().flat_map(|w| {
            let sounds = w.strip_prefix('/').and_then(|w| w.strip_suffix('/'));
            if let Some(s) = sounds.filter(|s| s.contains(is_vowel)) {
                return vec![Part::Sounds(self.in_accent(s))];
            }
            let shouted = w.len() > 1 && w.bytes().all(|b| b.is_ascii_uppercase());
            if shouted {
                return vec![Part::Letters(w.to_string())];
            }
            expand(w, "", "")
        });
        Some((parts.collect(), s))
    }

    /// Sounds written the American way.
    fn in_accent(&self, sounds: &str) -> String {
        if self.accent == Accent::American {
            return sounds.to_string();
        }
        let mut out = String::new();
        let mut chars = sounds.chars().peekable();
        while let Some(c) = chars.next() {
            let r = chars.peek() == Some(&'ɹ') && {
                let mut after = chars.clone();
                after.next();
                !after.find(|c| !is_stress(*c)).is_some_and(is_vowel)
            };
            let said = match (c, r) {
                ('ə', true) => "ə",
                ('ɜ', _) => "ɜː",
                ('ɔ', _) => "ɔː",
                ('ɑ', true) => "ɑː",
                ('ɛ', true) => "ɛː",
                ('ɪ', true) => "ɪə",
                ('ɑ', _) => "ɒ",
                ('æ', _) => "a",
                ('O', _) => "Q",
                ('T', _) => "t",
                ('ᵻ', _) => "ɪ",
                ('u', _) => "uː",
                ('i', _) if out.ends_with(is_stress) || chars.peek().is_none() => "iː",
                _ => {
                    out.push(c);
                    continue;
                }
            };
            out.push_str(said);
            if r {
                chars.next();
            }
        }
        out
    }

    fn gathered(
        &self,
        chunks: &[Chunk],
        items: &[Item],
        said: Vec<Sounds>,
        plural: &[bool],
    ) -> Vec<Said> {
        let mut said = said;
        lighten(items, &mut said);
        let mut out: Vec<Said> = Vec::new();
        for (i, c) in chunks.iter().enumerate() {
            let mut sounds = String::new();
            let mut guessed = false;
            for (item, s) in items.iter().zip(&said).filter(|(it, _)| it.chunk == i) {
                let gap = match item.part {
                    Part::Word { joined, .. } => !joined,
                    Part::Letters(_) | Part::Sounds(_) => true,
                    Part::Mark(m) => m == '—',
                };
                if gap && !sounds.is_empty() && !s.text.is_empty() {
                    sounds.push(' ');
                }
                sounds.push_str(&s.text);
                guessed |= s.guessed;
            }
            if plural[i] {
                sounds = self.with_s(&sounds);
            }
            let silent = !sounds.contains(is_vowel);
            let unsayable = silent && c.core.contains(char::is_alphabetic);
            let marked = with_marks(c, &sounds, i + 1 == chunks.len());
            out.push(Said {
                at: c.at.clone(),
                sounds: marked.replace('ɾ', "T").replace('ʔ', "t"),
                guessed: guessed && !silent,
                unsayable,
            });
        }
        out
    }

    fn word(&self, text: &str, near: &[Near], i: usize, next: Next, shouting: bool) -> Sounds {
        let plain = folded(text);
        let text = if shouting && plain.len() > 1 {
            plain.to_lowercase()
        } else {
            plain
        };
        if !text.contains(|c: char| c.is_ascii_alphabetic()) {
            return Sounds::default();
        }
        let tag = || tag_of(near, i);
        let after = near.get(i + 1).map_or("", |n| n.text.as_str());
        if let Some(s) = self.small_word(&text, &near[i], next, after) {
            return Sounds {
                text: s,
                guessed: false,
            };
        }
        let stress = if text == text.to_lowercase() {
            None
        } else if text == text.to_uppercase() {
            Some(2.0)
        } else {
            Some(0.5)
        };
        self.whole(&text, &tag, next, stress).unwrap_or_else(|| {
            let shouted = text.len() > 1 && text == text.to_uppercase();
            let has_vowel = text.contains(|c: char| "AEIOUYaeiouy".contains(c));
            if (shouted && text.len() <= 5 || !has_vowel)
                && let Some(s) = self.spelled(&text)
            {
                return Sounds {
                    text: s,
                    guessed: false,
                };
            }
            Sounds {
                text: self.guesser.guess(&text).unwrap_or_default(),
                guessed: true,
            }
        })
    }

    fn small_word(&self, text: &str, near: &Near, next: Next, after: &str) -> Option<String> {
        let one = |s: &str| Some(s.to_string());
        match text {
            "a" => one("ɐ"),
            "A" if !near.pause_after && !after.is_empty() => one("ɐ"),
            "an" | "An" => one("ɐn"),
            "am" if next != Next::Pause => one("ɐm"),
            "I" => one("ˌI"),
            "to" | "To" => match next {
                Next::Pause => None,
                Next::Vowel => one("tʊ"),
                Next::Consonant => one("tə"),
            },
            "in" | "In" => one(if next == Next::Pause { "ˈɪn" } else { "ɪn" }),
            "the" | "The" | "THE" => one(if next == Next::Vowel { "ði" } else { "ðə" }),
            "vs" => self
                .words
                .find("versus")
                .map(|e| e.way(Tag::Any).to_string()),
            _ => None,
        }
    }

    /// From the lists, with or without an ending taken off.
    fn whole(
        &self,
        text: &str,
        tag: &impl Fn() -> Tag,
        next: Next,
        stress: Option<f32>,
    ) -> Option<Sounds> {
        let small = text.to_lowercase();
        let look = |w: &str, stress| self.look(w, tag, next, stress);
        let mut word = text;
        let one_capital = text.chars().skip(1).all(char::is_lowercase);
        if small != text
            && self.words.exact(text).is_none()
            && (one_capital || text == text.to_uppercase())
            && (self.words.find(&small).is_some()
                || self.ended(&small, tag, next, stress).is_some())
        {
            word = &small;
        }
        if let Some(s) = look(word, stress) {
            return known(s);
        }
        if let Some(stem) = word.strip_suffix("s'")
            && let Some(s) = look(&format!("{stem}'s"), stress)
        {
            return known(s);
        }
        if let Some(stem) = word.strip_suffix('\'')
            && let Some(s) = look(stem, stress)
        {
            return known(s);
        }
        if let Some(s) = self.ended(word, tag, next, stress) {
            return known(s);
        }
        // "PDFs", "APIs", "Kokoro's".
        let stem = word.strip_suffix("'s").or_else(|| word.strip_suffix('s'))?;
        let capitals = stem.len() > 1 && stem == stem.to_uppercase();
        if !capitals && !word.ends_with("'s") {
            return None;
        }
        let base = if capitals && self.words.find(stem).is_none() {
            Sounds {
                text: self.spelled(stem)?,
                guessed: false,
            }
        } else {
            self.whole(stem, tag, next, stress).or_else(|| {
                Some(Sounds {
                    text: self.guesser.guess(stem)?,
                    guessed: true,
                })
            })?
        };
        Some(Sounds {
            text: self.with_s(&base.text),
            guessed: base.guessed,
        })
    }

    fn look(
        &self,
        word: &str,
        tag: &impl Fn() -> Tag,
        next: Next,
        stress: Option<f32>,
    ) -> Option<String> {
        let entry = self.words.find(word)?;
        let way = if next == Next::Pause && entry.has(Tag::Last) {
            entry.way(Tag::Last)
        } else if entry.ways.len() > 1 {
            entry.way(tag())
        } else {
            entry.way(Tag::Any)
        };
        if way.is_empty() {
            return self.spelled(word);
        }
        Some(stressed(way, stress))
    }

    fn ended(
        &self,
        word: &str,
        tag: &impl Fn() -> Tag,
        next: Next,
        stress: Option<f32>,
    ) -> Option<String> {
        let known = |stem: &str| stem.len() > 1 && self.words.find(stem).is_some();
        let look = |stem: &str, stress| self.look(stem, tag, next, stress);
        let n = word.len();
        if !word.is_ascii() {
            return None;
        }
        if n >= 3 && word.ends_with('s') {
            let stem = if !word.ends_with("ss") && known(&word[..n - 1]) {
                Some(word[..n - 1].to_string())
            } else if (word.ends_with("'s")
                || n > 4 && word.ends_with("es") && !word.ends_with("ies"))
                && known(&word[..n - 2])
            {
                Some(word[..n - 2].to_string())
            } else if n > 4 && word.ends_with("ies") && known(&format!("{}y", &word[..n - 3])) {
                Some(format!("{}y", &word[..n - 3]))
            } else {
                None
            };
            if let Some(stem) = stem {
                return look(&stem, stress).map(|s| self.with_s(&s));
            }
        }
        if n >= 4 && word.ends_with('d') {
            let stem = if !word.ends_with("dd") && known(&word[..n - 1]) {
                Some(&word[..n - 1])
            } else if n > 4
                && word.ends_with("ed")
                && !word.ends_with("eed")
                && known(&word[..n - 2])
            {
                Some(&word[..n - 2])
            } else {
                None
            };
            if let Some(stem) = stem {
                return look(stem, stress).map(|s| self.with_ed(&s));
            }
        }
        if n >= 5 && word.ends_with("ing") {
            let stem = &word[..n - 3];
            let with_e = format!("{stem}e");
            let last = stem.as_bytes();
            let doubled = n > 5
                && last.len() > 2
                && (last[last.len() - 1] == last[last.len() - 2] || stem.ends_with("ck"));
            let stem = if n > 5 && known(stem) {
                stem
            } else if known(&with_e) {
                &with_e
            } else if doubled && known(&stem[..stem.len() - 1]) {
                &stem[..stem.len() - 1]
            } else {
                return None;
            };
            return self.with_ing(&look(stem, stress.or(Some(0.5)))?);
        }
        None
    }

    fn weak_i(&self) -> char {
        match self.accent {
            Accent::American => 'ᵻ',
            Accent::British => 'ɪ',
        }
    }

    fn with_s(&self, stem: &str) -> String {
        match stem.chars().last() {
            None => String::new(),
            Some(c) if "ptkfθ".contains(c) => format!("{stem}s"),
            Some(c) if "szʃʒʧʤ".contains(c) => format!("{stem}{}z", self.weak_i()),
            _ => format!("{stem}z"),
        }
    }

    /// Between these an American t is a quick d.
    fn taps(&self, stem: &str) -> bool {
        let mut back = stem.chars().rev();
        self.accent == Accent::American
            && back.next() == Some('t')
            && back.next().is_some_and(|c| "AIOWYiuæɑəɛɪɹʊʌ".contains(c))
    }

    fn with_ed(&self, stem: &str) -> String {
        match stem.chars().last() {
            None => String::new(),
            Some(c) if "pkfθʃsʧ".contains(c) => format!("{stem}t"),
            Some('d') => format!("{stem}{}d", self.weak_i()),
            Some('t') if self.taps(stem) => format!("{}ɾᵻd", &stem[..stem.len() - 1]),
            Some('t') => format!("{stem}{}d", self.weak_i()),
            _ => format!("{stem}d"),
        }
    }

    fn with_ing(&self, stem: &str) -> Option<String> {
        if self.accent == Accent::British && stem.ends_with(['ə', 'ː']) {
            return None;
        }
        if self.taps(stem) {
            return Some(format!("{}ɾɪŋ", &stem[..stem.len() - 1]));
        }
        Some(format!("{stem}ɪŋ"))
    }

    /// Letter by letter, the last one with the main stress.
    fn spelled(&self, letters: &str) -> Option<String> {
        let mut out = String::new();
        for c in letters.chars().filter(|c| *c != '\'') {
            let name = self.words.exact(&c.to_uppercase().to_string())?;
            out.push_str(name.way(Tag::Any));
        }
        if out.is_empty() {
            return None;
        }
        let light = out.replace(PRIMARY, &SECONDARY.to_string());
        Some(match light.rfind(SECONDARY) {
            Some(at) => {
                let rest = at + SECONDARY.len_utf8();
                format!("{}{PRIMARY}{}", &light[..at], &light[rest..])
            }
            None => stressed_once(&light),
        })
    }
}

fn near_of(text: &str) -> Near {
    let one = text.strip_suffix("'s").or(text.strip_suffix('s'));
    let one = one.unwrap_or(text);
    Near {
        capital: text.starts_with(char::is_uppercase),
        shouted: one.len() > 1 && one == one.to_uppercase(),
        text: text.to_lowercase(),
        pause_after: false,
    }
}

fn joins(items: &[Item], k: usize) -> bool {
    let part = items.get(k).map(|i| &i.part);
    matches!(part, Some(Part::Word { joined: true, .. }))
}

/// Of a word made of several, not every part keeps its main stress.
fn lighten(items: &[Item], said: &mut [Sounds]) {
    let mut from = 0;
    while from < items.len() {
        let mut to = from + 1;
        while joins(items, to) {
            to += 1;
        }
        if to - from > 1 {
            let weight = |s: &str| {
                let long = s.chars().filter(|c| "AIOQWYʤʧ".contains(*c)).count();
                s.chars().count() + long
            };
            let mut order: Vec<(bool, usize, usize)> = (from..to)
                .filter(|k| !said[*k].text.is_empty())
                .map(|k| {
                    let s = &said[k].text;
                    (s.contains(PRIMARY), weight(s), k)
                })
                .collect();
            let strong = order.iter().filter(|(main, _, _)| *main).count();
            if strong > order.len().div_ceil(2) {
                let first_is_letter = order.len() == 2
                    && matches!(&items[from].part, Part::Word { text, .. } if text.len() == 1);
                let light: Vec<usize> = if first_is_letter {
                    vec![order[1].2]
                } else {
                    order.sort_unstable();
                    order[..order.len() / 2].iter().map(|o| o.2).collect()
                };
                for k in light {
                    said[k].text = stressed(&said[k].text, Some(-0.5));
                }
            }
        }
        from = to;
    }
}

/// `sounds` with its stress raised or lowered, as misaki counts it: 2 gives a word its main
/// stress, half a point at least a light one, minus a half takes the main one down.
fn stressed(sounds: &str, by: Option<f32>) -> String {
    let main = sounds.contains(PRIMARY);
    let light = sounds.contains(SECONDARY);
    let put = |mark: char| match sounds.find(is_vowel) {
        Some(at) => format!("{}{mark}{}", &sounds[..at], &sounds[at..]),
        None => sounds.to_string(),
    };
    match by {
        Some(by) if by < 0.0 && main => sounds
            .replace(SECONDARY, "")
            .replace(PRIMARY, &SECONDARY.to_string()),
        Some(by) if (0.0..=1.0).contains(&by) && !main && !light => put(SECONDARY),
        Some(by) if by >= 1.0 && !main && light => sounds.replace(SECONDARY, &PRIMARY.to_string()),
        Some(by) if by > 1.0 && !main => put(PRIMARY),
        _ => sounds.to_string(),
    }
}

/// Letters with marks on them as the plain ones: "café", "naïve".
fn folded(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let plain = match c.to_lowercase().next().unwrap_or(c) {
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'č' => "c",
            'ď' | 'đ' | 'ð' => "d",
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
            'ğ' => "g",
            'ì'..='ï' | 'ī' | 'į' | 'ı' => "i",
            'ł' => "l",
            'ñ' | 'ń' | 'ň' => "n",
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => "o",
            'œ' => "oe",
            'ř' => "r",
            'ś' | 'š' | 'ş' | 'ș' => "s",
            'ß' => "ss",
            'ť' | 'ț' | 'ţ' => "t",
            'þ' => "th",
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            '’' | '‘' => "'",
            _ => {
                out.push(c);
                continue;
            }
        };
        if c.is_uppercase() {
            out.push_str(&plain.to_uppercase());
        } else {
            out.push_str(plain);
        }
    }
    out
}

/// The marks the model knows, around the sounds of a word.
fn with_marks(c: &Chunk, sounds: &str, is_last: bool) -> String {
    let mut out = String::new();
    for m in c.before.chars() {
        match m {
            '"' | '“' | '„' | '«' => out.push('“'),
            '(' | '[' => out.push('('),
            _ => {}
        }
    }
    out.push_str(sounds);
    let short = !is_last && c.after == "." && is_short_form(&c.core);
    let after = if short { "" } else { &c.after };
    let mut after = after.replace("...", "…").replace(['«', '»'], "\"");
    if sounds.contains(is_vowel) && c.core.ends_with('.') {
        after.insert(0, '.');
    }
    let mut last = ' ';
    for m in after.chars() {
        let m = match m {
            '"' | '”' => '”',
            ')' | ']' => ')',
            ',' | ';' | ':' | '.' | '!' | '?' | '…' => m,
            _ => continue,
        };
        if m != last {
            out.push(m);
        }
        last = m;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        read_in(Accent::American, text, &[])
    }

    fn read_in(accent: Accent, text: &str, own: &[Own]) -> String {
        let said = Speller::of(accent).read(text, own);
        let sounds: Vec<_> = said.iter().map(|s| s.sounds.as_str()).collect();
        sounds.join(" ")
    }

    #[test]
    fn a_sentence_reads_as_misaki_has_it() {
        assert_eq!(
            read("Today I will show you how to record your screen."),
            "tədˈA ˌI wɪl ʃˈO ju hˌW tə ɹəkˈɔɹd jʊɹ skɹˈin."
        );
        assert_eq!(
            read_in(
                Accent::British,
                "Watching, waiting, editing and running.",
                &[]
            ),
            "wˈɒʧɪŋ, wˈAtɪŋ, ˈɛdɪtɪŋ and ɹˈʌnɪŋ."
        );
    }

    #[test]
    fn one_spelling_is_said_by_what_it_means() {
        let has = |text: &str, sounds: &str| {
            let said = read(text);
            assert!(said.contains(sounds), "{text}: {said}");
        };
        has("Press Record to start.", "ɹəkˈɔɹd");
        has("The app records in 4K.", "ɹəkˈɔɹdz");
        has("It is a new record.", "ɹˈɛkəɹd");
        has("Then record your voice.", "ɹəkˈɔɹd");
        has("Close the window.", "klˈOz");
        has("It is close to the edge.", "klˈOs");
        has("Go live now.", "lˈIv");
        has("They live in Paris.", "lˈɪv");
        has("Use the tool.", "jˈuz");
        has("It has one use.", "jˈus");
        has("I used to do it.", "jˈust");
        has("I have read it.", "ɹˈɛd");
        has("Read it twice.", "ɹˈid");
        has("Your content is ready.", "kˈɑntɛnt");
        has("Export the project.", "pɹˈɑʤˌɛkt");
        has("Separate the tracks.", "sˈɛpəɹˌAt");
        has("Two separate files.", "sˈɛpəɹət");
    }

    #[test]
    fn small_words_lean_on_the_next() {
        assert_eq!(read("the end the start"), "ði ˈɛnd ðə stˈɑɹt");
        assert_eq!(read("to open to close"), "tʊ ˈOpᵊn tə klˈOz");
        assert_eq!(read("a cat"), "ɐ kˈæt");
    }

    #[test]
    fn capitals_are_spelled_unless_they_make_a_word() {
        assert_eq!(read("the API"), "ði ˌApˌiˈI");
        assert_eq!(read("two PDFs"), "tˈu pˌidˌiˈɛfs");
        assert_eq!(read("bundle IDs"), "bˈʌndᵊl ˌIdˈiz");
        assert_eq!(read("STOP DOING THAT"), read("stop doing that"));
    }

    #[test]
    fn a_person_can_say_how() {
        let own = [Own {
            word: "Kestrl".into(),
            say: "kestrel".into(),
        }];
        let said = read_in(Accent::American, "Open kestrl, Kestrl's app.", &own);
        assert_eq!(said, "ˈOpᵊn kˈɛstɹəl, kˈɛstɹəlz ˈæp.");
        let guessed = |own: &[Own]| Speller::of(Accent::American).read("Kestrl", own)[0].guessed;
        assert!(guessed(&[]));
        assert!(!guessed(&own));
    }

    #[test]
    fn every_word_keeps_its_place() {
        let text = "Hi — press ⌘S, \u{1F600} then “go”.";
        let said = Speller::of(Accent::American).read(text, &[]);
        let words: Vec<_> = said.iter().map(|s| &text[s.at.clone()]).collect();
        assert_eq!(
            words,
            ["Hi", "—", "press", "⌘S,", "\u{1F600}", "then", "“go”."]
        );
        assert_eq!(said[4].sounds, "");
        assert_eq!(said[6].sounds, "“ɡˌO”.");
    }

    #[test]
    fn what_has_no_english_sound_is_told() {
        let said = Speller::of(Accent::American).read("Café 東京", &[]);
        assert_eq!(said[0].sounds, "kæfˈA");
        assert!(!said[0].unsayable);
        assert!(said[1].unsayable);
    }

    #[test]
    fn everything_said_is_something_the_model_knows() {
        let text = "On 2026-12-27 at 9:05am, Zoë’s MP4 (1920x1080, 60fps) cost $3.50 — why?! \
            Ctrl+Shift+S; a/b… nginx.conf & C++ 50% #3 “naïve” [x] {y} Kubernetes' ½ °";
        for accent in [Accent::American, Accent::British] {
            for s in Speller::of(accent).read(text, &[]) {
                for c in s.sounds.chars() {
                    assert!(
                        crate::sounds::model_id(c).is_some(),
                        "{c:?} in {}",
                        s.sounds
                    );
                }
            }
        }
    }
}
