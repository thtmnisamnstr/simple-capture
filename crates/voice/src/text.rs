//! Text as a person writes it, cut into sentences and into the words of each.

use std::ops::Range;

/// What is between two spaces: a word with the marks around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Where in the text, marks included.
    pub at: Range<usize>,
    pub before: String,
    pub core: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    pub at: Range<usize>,
    /// The last one before an empty line.
    pub ends_paragraph: bool,
}

const OPENING: &str = "\"'“‘([{<*_`«„¿¡";
const CLOSING: &str = "\"'”’)]}>*_`»,;:.!?…";

/// Before a name, so a capital after it starts no sentence.
const TITLES: [&str; 13] = [
    "mr", "mrs", "ms", "dr", "prof", "st", "vs", "e.g", "i.e", "fig", "gen", "sen", "rev",
];
/// "U.S", "a.m": single letters with points between.
pub fn is_initials(core: &str) -> bool {
    core.contains('.')
        && core
            .split('.')
            .all(|p| p.chars().count() == 1 && p.chars().all(char::is_alphabetic))
}

fn is_title(core: &str) -> bool {
    let one_capital = core.len() == 1 && core.starts_with(|c: char| c.is_uppercase() && c != 'I');
    one_capital || TITLES.contains(&core.to_lowercase().as_str())
}

const SHORT: &str = " etc inc ltd co corp jr sr dept approx est min max sec jan feb mar apr jun jul \
    aug sep sept oct nov dec ave ";

/// Whether a point after `core` is a part of it, and no pause.
pub fn is_short_form(core: &str) -> bool {
    let word = format!(" {} ", core.to_lowercase());
    is_title(core) || is_initials(core) || SHORT.contains(&word)
}

fn chunk(text: &str, at: Range<usize>) -> Chunk {
    let all = &text[at.clone()];
    let numeric = |rest: &str| {
        let mut c = rest.chars().skip(1);
        c.next().is_some_and(|c| c.is_ascii_digit())
    };
    let mut from = 0;
    for (i, c) in all.char_indices() {
        let decade = "'’‘".contains(c) && numeric(&all[i..]);
        if !OPENING.contains(c) || decade || c == '<' && numeric(&all[i..]) {
            break;
        }
        from = i + c.len_utf8();
    }
    let mut to = all.len();
    for (i, c) in all[from..].char_indices().rev() {
        if !CLOSING.contains(c) || c == '>' && !all.starts_with('<') {
            break;
        }
        to = from + i;
    }
    Chunk {
        at,
        before: all[..from].to_string(),
        core: all[from..to].to_string(),
        after: all[to..].to_string(),
    }
}

pub fn chunks(text: &str) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                out.push(chunk(text, s..i));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    out
}

fn is_list_number(c: &Chunk) -> bool {
    c.core.len() <= 3
        && c.core.bytes().all(|b| b.is_ascii_digit())
        && !c.core.is_empty()
        && (c.after == "." || c.after == ")")
}

/// Cuts `text` where one sentence ends and another begins. A line that goes on with a small
/// letter belongs to the sentence before it.
pub fn sentences(text: &str) -> Vec<Sentence> {
    let chunks = chunks(text);
    let mut out: Vec<Sentence> = Vec::new();
    let mut from = 0;
    for (i, c) in chunks.iter().enumerate() {
        let next = chunks.get(i + 1);
        let gap = &text[c.at.end..next.map_or(text.len(), |n| n.at.start)];
        let lines = gap.matches('\n').count();
        let starts = next.is_none_or(|n| {
            let first = n.core.chars().next().or(n.after.chars().next());
            first.is_none_or(|f| !f.is_lowercase())
        });
        let first_of_line = i == 0 || text[chunks[i - 1].at.end..c.at.start].contains('\n');
        let marked = c.after.contains(['.', '!', '?', '…']);
        let belongs = c.after.starts_with('.')
            && !c.after.contains(['!', '?'])
            && (is_title(&c.core)
                || c.core.eq_ignore_ascii_case("no")
                    && next.is_some_and(|n| n.core.starts_with(|f: char| f.is_ascii_digit()))
                || is_initials(&c.core) && !c.core.ends_with(['m', 'M'])
                || first_of_line && is_list_number(c));
        let ends = next.is_none() || starts && (lines > 0 || marked && !belongs) || lines > 1;
        if ends {
            out.push(Sentence {
                at: chunks[from].at.start..c.at.end,
                ends_paragraph: lines > 1,
            });
            from = i + 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<&str> {
        sentences(text)
            .into_iter()
            .map(|s| &text[s.at])
            .collect::<Vec<_>>()
    }

    #[test]
    fn sentences_end_where_people_end_them() {
        assert_eq!(
            cut("Open the app. Then press Record! Ready? Go"),
            ["Open the app.", "Then press Record!", "Ready?", "Go"]
        );
        assert_eq!(
            cut("Dr. Lee paid $3.50, e.g. for tea. It was 5 p.m. We left."),
            [
                "Dr. Lee paid $3.50, e.g. for tea.",
                "It was 5 p.m.",
                "We left."
            ]
        );
        assert_eq!(cut("The U.S. Army came."), ["The U.S. Army came."]);
        assert_eq!(
            cut("See No. 5. No. That is all."),
            ["See No. 5.", "No.", "That is all."]
        );
        assert_eq!(cut("Version 2.0 is out."), ["Version 2.0 is out."]);
        assert_eq!(
            cut("\"Stop!\" he said. \"Why?\" They left."),
            ["\"Stop!\" he said.", "\"Why?\"", "They left."]
        );
    }

    #[test]
    fn lines_end_sentences_unless_they_go_on() {
        assert_eq!(
            cut("Settings\nOpen the menu\nand look."),
            ["Settings", "Open the menu\nand look."]
        );
        assert_eq!(
            cut("1. Open it.\n2. Close it."),
            ["1. Open it.", "2. Close it."]
        );
        let s = sentences("One.\n\nTwo.\nThree.");
        let last: Vec<_> = s.iter().map(|s| s.ends_paragraph).collect();
        assert_eq!(last, [true, false, false]);
        assert!(sentences(" \n ").is_empty());
    }

    #[test]
    fn marks_are_taken_off_words() {
        let c = &chunks("  (\"Hello,\")  ")[0];
        assert_eq!(
            (c.before.as_str(), c.core.as_str(), c.after.as_str()),
            ("(\"", "Hello", ",\")")
        );
        assert_eq!(chunks("C++ '90s <5")[0].core, "C++");
        assert_eq!(chunks("C++ '90s <5")[1].core, "'90s");
        assert_eq!(chunks("C++ '90s <5")[2].core, "<5");
        assert_eq!(chunks("…")[0].core, "");
    }
}
