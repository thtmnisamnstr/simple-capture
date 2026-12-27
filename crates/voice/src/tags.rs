//! Which part of speech a word is, as far as it changes how the word is said: "a record" and "to
//! record", "a live video" and "they live here". By rules, from the words around it.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    /// The way a word is said when nothing asks for another.
    Any,
    Noun,
    Verb,
    Adjective,
    Adverb,
    /// "They read it."
    Past,
    /// "They have read it."
    Participle,
    /// "They read it every day."
    Present,
    Determiner,
    /// Before a pause: "what is it for?"
    Last,
}

const CODES: [(Tag, &str); 10] = [
    (Tag::Any, "DEFAULT"),
    (Tag::Noun, "NOUN"),
    (Tag::Verb, "VERB"),
    (Tag::Adjective, "ADJ"),
    (Tag::Adverb, "ADV"),
    (Tag::Past, "VBD"),
    (Tag::Participle, "VBN"),
    (Tag::Present, "VBP"),
    (Tag::Determiner, "DT"),
    (Tag::Last, "None"),
];

impl Tag {
    pub fn from_code(code: u8) -> Tag {
        CODES.get(usize::from(code)).map_or(Tag::Any, |(t, _)| *t)
    }

    /// The code of the name misaki's lists have for it.
    pub fn code_of(name: &str) -> Option<u8> {
        CODES.iter().position(|(_, n)| *n == name).map(|i| i as u8)
    }

    pub fn parent(self) -> Tag {
        match self {
            Tag::Past | Tag::Participle | Tag::Present => Tag::Verb,
            t => t,
        }
    }
}

/// A word among its neighbours.
#[derive(Debug, Clone, Default)]
pub struct Near {
    pub text: String,
    /// Starts with a capital, or is written in capitals only.
    pub capital: bool,
    pub shouted: bool,
    /// A mark stands between it and the next word.
    pub pause_after: bool,
}

const DETERMINERS: &str = " a an the this that these those my your his her its our their some any no \
    each every another one two three four five which what whose both all little much more less many \
    several ";
const PREPOSITIONS: &str = " of in on at by for with from into about after before during without \
    over under between through via as per like since until onto toward towards ";
const BEFORE_VERB: &str = " to will would can could should shall may might must do does did don't \
    doesn't didn't won't can't cannot couldn't shouldn't wouldn't let's lets please gonna wanna \
    i'll you'll we'll they'll he'll she'll it'll i'd you'd we'd they'd help helps ";
const SUBJECTS: &str = " i you we they who ";
const ONE_SUBJECT: &str = " he she it that which this ";
const OBJECTS: &str = " it them me us him her yourself myself itself everything something anything \
    nothing everyone someone anyone ";
const BE: &str = " is are was were be been being am isn't aren't wasn't weren't it's that's he's \
    she's there's i'm you're we're they're ";
const HAVE: &str = " have has had having i've you've we've they've haven't hasn't hadn't get got ";
const JOINING: &str = " and or then but ";
const PRESSED: &str = " press pressing pressed click clicking clicked tap tapping tapped hit choose \
    select selected called says labeled labelled ";
const PAST: &str = " yesterday ago last already earlier when once previously finally later had was \
    were did ";
const ADVERBS: &str = " also just now always never not only often sometimes usually still already \
    even ever soon then too really simply quickly automatically ";

fn among(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn is_adverb(word: &str) -> bool {
    among(ADVERBS, word) || word.len() > 4 && word.ends_with("ly")
}

/// Words that begin a sentence as an order far more often than as its subject.
const ORDERS: &str = " record separate present duplicate update transfer import export produce \
    combine convert increase decrease reduce discard compress extract insert invert isolate redo \
    replay restart rewind refresh reject replace use close compact ";
const QUALITIES: &str = " new old first last other same next best whole own separate single small \
    large big long short good free final previous current ";
/// The usual way to say these is as an adjective, which stays before a noun.
const ADJECTIVES: &str = " invalid covert overweight overhead content ";

struct Around<'a> {
    words: &'a [Near],
    i: usize,
}

impl Around<'_> {
    fn text(&self, i: Option<usize>) -> &str {
        i.and_then(|i| self.words.get(i))
            .map_or("", |w| w.text.as_str())
    }

    /// The nth word to the left, adverbs left out, or nothing past a pause.
    fn left(&self, n: usize) -> &str {
        let mut left = n;
        for k in (0..self.i).rev() {
            if self.words[k].pause_after {
                return "";
            }
            if is_adverb(&self.words[k].text) {
                continue;
            }
            left -= 1;
            if left == 0 {
                return &self.words[k].text;
            }
        }
        ""
    }

    fn next(&self) -> &str {
        if self.words[self.i].pause_after {
            return "";
        }
        self.text(Some(self.i + 1))
    }

    fn after_next(&self) -> &str {
        if self.next().is_empty() || self.words[self.i + 1].pause_after {
            return "";
        }
        self.text(Some(self.i + 2))
    }

    /// Something that a verb acts on comes next.
    fn has_object(&self) -> bool {
        let n = self.next();
        among(DETERMINERS, n) || among(OBJECTS, n) || n.ends_with("'s")
    }

    fn before_noun(&self) -> bool {
        let n = self.next();
        !n.is_empty()
            && ![
                DETERMINERS,
                PREPOSITIONS,
                BEFORE_VERB,
                SUBJECTS,
                ONE_SUBJECT,
                BE,
                HAVE,
                JOINING,
            ]
            .iter()
            .any(|l| among(l, n))
            && !is_adverb(n)
    }

    fn is_verb(&self) -> bool {
        let (word, left, next) = (&self.words[self.i], self.left(1), self.next());
        let base = !word.text.ends_with('s');
        let made_to = [
            "let", "lets", "make", "makes", "help", "helps", "see", "watch", "have", "has",
        ];
        if base && among(OBJECTS, next)
            || base && made_to.contains(&self.left(2)) && among(OBJECTS, left)
        {
            return true;
        }
        let pressed = among(PRESSED, left) || next == "button";
        if pressed && (word.capital || next == "button") {
            return true;
        }
        if left.is_empty() {
            // "Audio: separate tracks" has no order in it.
            let first = self.i == 0 || word.text != "separate";
            return base
                && (self.has_object()
                    || first
                        && among(ORDERS, &word.text)
                        && next != "of"
                        && !among(BE, next)
                        && !among(HAVE, next)
                        && !among(BEFORE_VERB, next));
        }
        if left == "to" {
            let place = [
                "back", "next", "close", "due", "go", "goes", "going", "switch",
            ];
            return base && !(place.contains(&self.left(2)) && self.before_noun());
        }
        if among(BEFORE_VERB, left) {
            return base;
        }
        if among(SUBJECTS, left) {
            return base || left == "who";
        }
        if among(ONE_SUBJECT, left) {
            return !base && (left != "this" || self.has_object());
        }
        if among(JOINING, left) {
            return self.has_object();
        }
        if among(DETERMINERS, left)
            || among(PREPOSITIONS, left)
            || among(BE, left)
            || left.ends_with("'s")
        {
            return false;
        }
        // "The camera records your face", "people record their screens", "the app records in 4K".
        let goes_on = among(PREPOSITIONS, next) && next != "of" || is_adverb(next);
        let one_does = !base
            && !left.ends_with('s')
            && !among(QUALITIES, left)
            && among(DETERMINERS, self.left(2));
        self.has_object() && base == left.ends_with('s') || goes_on && one_does
    }

    fn is_noun(&self) -> bool {
        let left = self.left(1);
        let shown = |w: &str| {
            among(DETERMINERS, w) || among(PREPOSITIONS, w) && w != "to" || w.ends_with("'s")
        };
        if among(ADJECTIVES, &self.words[self.i].text) && self.before_noun() && !shown(left) {
            return false;
        }
        shown(left)
            || !left.is_empty()
                && !among(BE, left)
                && !among(HAVE, left)
                && !among(JOINING, left)
                && !among(OBJECTS, left)
                && shown(self.left(2))
                && !self.has_object()
            || left.is_empty() && among(BE, self.next())
    }
}

/// How the `i`th of `words` is used. Asked only for words with more than one way to say them.
pub fn tag_of(words: &[Near], i: usize) -> Tag {
    let a = Around { words, i };
    let (word, left, next) = (words[i].text.as_str(), a.left(1), a.next());
    if words[i].shouted && word.len() > 1 {
        return Tag::Noun;
    }
    match word {
        "read" | "reread" => {
            let one = among(ONE_SUBJECT, left);
            let past = (0..words.len()).any(|k| k != i && among(PAST, &words[k].text));
            return if among(HAVE, left) || among(BE, left) {
                Tag::Participle
            } else if one || among(SUBJECTS, left) && past {
                Tag::Past
            } else {
                Tag::Any
            };
        }
        "used" => {
            let done = among(BE, left) && !a.after_next().ends_with("ing");
            let known = done && !(among(DETERMINERS, a.after_next()));
            return if next == "to" && !known {
                Tag::Past
            } else {
                Tag::Any
            };
        }
        "wound" => {
            let done = ["up", "down", "around"].contains(&next);
            let by_someone = among(SUBJECTS, left) || among(ONE_SUBJECT, left);
            return if done || by_someone && a.has_object() {
                Tag::Past
            } else {
                Tag::Any
            };
        }
        "that's" => return Tag::Determiner,
        "that" => {
            let alone = next.is_empty() || among(BE, next);
            return if alone || among(PREPOSITIONS, left) {
                Tag::Determiner
            } else {
                Tag::Any
            };
        }
        "live" | "lives" if a.is_verb() => {
            let on_air = ["go", "going", "goes", "went", "gone"].contains(&left);
            let shown = left == "to" && a.before_noun();
            return if on_air || shown { Tag::Any } else { Tag::Verb };
        }
        "lives" => {
            let place = among(PREPOSITIONS, next) || next == "here" || next == "there";
            let owned = among(DETERMINERS, left) || among(PREPOSITIONS, left);
            return if place && !owned { Tag::Verb } else { Tag::Any };
        }
        "minute" | "bass" | "learned" | "arithmetic" => return Tag::Any,
        _ => {}
    }
    if a.is_verb() {
        return Tag::Verb;
    }
    if word.ends_with("ate") && (among(DETERMINERS, left) || among(BE, left)) && a.before_noun() {
        return Tag::Adjective;
    }
    if word != "close" && a.is_noun() {
        return Tag::Noun;
    }
    if among(BE, left) {
        return Tag::Adjective;
    }
    Tag::Any
}
