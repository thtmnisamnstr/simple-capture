//! The sounds of English as the voice model reads them: the IPA-like letters of misaki, one `char`
//! each, and the ids the model has for them.

/// Every sound the word lists use; a sound's place in it is its code in the data files.
pub const SOUNDS: &str = "ˈˌAIOQWYabdfhijklmnpstuvwzæðŋɑɒɔəɛɜɡɪɹɾʃʊʌʒʤʧːθᵊᵻʔɐ ";

pub const PRIMARY: char = 'ˈ';
pub const SECONDARY: char = 'ˌ';

/// The marks the model makes a pause or another tone of.
pub const MARKS: &str = ";:,.!?—…\"()“”";

/// The model's symbols, each with its id.
const MODEL: [(char, u8); 66] = [
    (';', 1),
    (':', 2),
    (',', 3),
    ('.', 4),
    ('!', 5),
    ('?', 6),
    ('—', 9),
    ('…', 10),
    ('"', 11),
    ('(', 12),
    (')', 13),
    ('“', 14),
    ('”', 15),
    (' ', 16),
    ('A', 24),
    ('I', 25),
    ('O', 31),
    ('Q', 33),
    ('T', 36),
    ('W', 39),
    ('Y', 41),
    ('ᵊ', 42),
    ('a', 43),
    ('b', 44),
    ('d', 46),
    ('f', 48),
    ('h', 50),
    ('i', 51),
    ('j', 52),
    ('k', 53),
    ('l', 54),
    ('m', 55),
    ('n', 56),
    ('p', 58),
    ('s', 61),
    ('t', 62),
    ('u', 63),
    ('v', 64),
    ('w', 65),
    ('z', 68),
    ('ɑ', 69),
    ('ɐ', 70),
    ('ɒ', 71),
    ('æ', 72),
    ('ɔ', 76),
    ('ð', 81),
    ('ʤ', 82),
    ('ə', 83),
    ('ɛ', 86),
    ('ɜ', 87),
    ('ɡ', 92),
    ('ɪ', 102),
    ('ŋ', 112),
    ('θ', 119),
    ('ɹ', 123),
    ('ɾ', 125),
    ('ʃ', 131),
    ('ʧ', 133),
    ('ʊ', 135),
    ('ʌ', 138),
    ('ʒ', 147),
    ('ʔ', 148),
    ('ˈ', 156),
    ('ˌ', 157),
    ('ː', 158),
    ('ᵻ', 177),
];

/// The model's id of a sound or a mark.
pub fn model_id(c: char) -> Option<i64> {
    MODEL
        .iter()
        .find(|(m, _)| *m == c)
        .map(|(_, id)| i64::from(*id))
}

pub fn is_vowel(c: char) -> bool {
    "AIOQWYaiuæɑɒɔəɛɜɪʊʌᵻᵊɐ".contains(c)
}

pub fn is_stress(c: char) -> bool {
    c == PRIMARY || c == SECONDARY
}

pub fn code(c: char) -> Option<u8> {
    SOUNDS.chars().position(|s| s == c).map(|i| i as u8)
}

/// The sounds of codes from a data file.
pub fn decoded(codes: &[u8]) -> String {
    codes
        .iter()
        .filter_map(|c| SOUNDS.chars().nth(usize::from(*c)))
        .collect()
}

/// The word with one main stress: the last of several, or one it is given.
pub fn stressed_once(p: &str) -> String {
    let main = p.matches(PRIMARY).count();
    if main == 1 || !p.chars().any(is_vowel) {
        return p.to_string();
    }
    if main > 1 {
        let last = p.rfind(PRIMARY).unwrap_or(0);
        return p[..last].replace(PRIMARY, &SECONDARY.to_string()) + &p[last..];
    }
    if p.contains(SECONDARY) {
        return p.replacen(SECONDARY, &PRIMARY.to_string(), 1);
    }
    let strong = |c: char| is_vowel(c) && !"əᵊᵻɐ".contains(c);
    let at = p.find(strong).or_else(|| p.find(is_vowel)).unwrap_or(0);
    format!("{}{PRIMARY}{}", &p[..at], &p[at..])
}
