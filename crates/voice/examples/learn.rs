//! Makes the word lists and the guesser in `data/` from misaki's lists (Apache-2.0,
//! github.com/hexgrad/misaki at fba1236595f2d2bf21d414ba6e57d25256afada3):
//!
//! ```text
//! cargo run --release -p simple-capture-voice --example learn -- MISAKI/misaki/data
//! ```
//!
//! With `check` after it, writes nothing: it learns from 95% of the words and says how many of
//! the others it gets right.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use sc_voice::guess::{
    END, FIRST, Guesser, ORDER, SLOT, START, pack_likelihood, pack_weight, slot_of,
};
use sc_voice::sounds::{code, is_stress, stressed_once};
use sc_voice::tags::Tag;
use sc_voice::words::{BLOCK, SILVER};
use serde_json::Value;

type Ways = Vec<(u8, Vec<u8>)>;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("the folder with us_gold.json");
    let check = args.next().is_some_and(|a| a == "check");
    for accent in ["us", "gb"] {
        let read = |list: &str| -> BTreeMap<String, Value> {
            let path = Path::new(&dir).join(format!("{accent}_{list}.json"));
            serde_json::from_slice(&std::fs::read(path).expect("read")).expect("a list of words")
        };
        let (gold, silver) = (read("gold"), read("silver"));
        let mut words: BTreeMap<String, (bool, Ways)> = BTreeMap::new();
        for (list, is_silver) in [(&silver, true), (&gold, false)] {
            for (w, v) in list {
                words.insert(w.clone(), (is_silver, ways(v)));
            }
        }
        let lessons = lessons(&words);
        if check {
            let (test, train): (Vec<_>, Vec<_>) = lessons
                .into_iter()
                .enumerate()
                .partition(|(i, _)| i % 20 == 0);
            let g = Guesser::new(learn(&strip(train)).leak());
            measure(accent, &g, &strip(test));
            continue;
        }
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let guess = learn(&lessons);
        println!("{accent}: guesser {} KB", guess.len() / 1000);
        std::fs::write(out.join(format!("{accent}.guess")), &guess).expect("write");
        let packed = pack(&words);
        println!(
            "{accent}: {} words, {} KB",
            words.len(),
            packed.len() / 1000
        );
        std::fs::write(out.join(format!("{accent}.words")), packed).expect("write");
    }
}

fn strip<T>(v: Vec<(usize, T)>) -> Vec<T> {
    v.into_iter().map(|(_, t)| t).collect()
}

fn codes(sounds: &str) -> Vec<u8> {
    sounds
        .chars()
        .map(|c| code(c).unwrap_or_else(|| panic!("no code for {c:?} in {sounds}")))
        .collect()
}

fn ways(v: &Value) -> Ways {
    match v {
        Value::String(s) => vec![(0, codes(s))],
        Value::Object(m) => m
            .iter()
            .map(|(tag, s)| {
                let tag = Tag::code_of(tag).unwrap_or_else(|| panic!("no tag {tag}"));
                (tag, codes(s.as_str().unwrap_or("")))
            })
            .collect(),
        _ => panic!("{v}"),
    }
}

fn pack(words: &BTreeMap<String, (bool, Ways)>) -> Vec<u8> {
    let blocks = words.len().div_ceil(BLOCK);
    let mut out = vec![0; 4 + 4 * blocks];
    out[..4].copy_from_slice(&(blocks as u32).to_le_bytes());
    let mut last: &[u8] = &[];
    for (i, (word, (silver, ways))) in words.iter().enumerate() {
        if i % BLOCK == 0 {
            let at = (out.len() as u32).to_le_bytes();
            out[4 + i / BLOCK * 4..][..4].copy_from_slice(&at);
            last = &[];
        }
        let w = word.as_bytes();
        let same = w.iter().zip(last).take_while(|(a, b)| a == b).count();
        out.push(same as u8 | if *silver { SILVER } else { 0 });
        out.push((w.len() - same) as u8);
        out.extend_from_slice(&w[same..]);
        out.push(ways.len() as u8);
        for (tag, sounds) in ways {
            out.push(*tag);
            out.push(sounds.len() as u8);
            out.extend_from_slice(sounds);
        }
        last = w;
    }
    out
}

/// A word and its sounds, a stress in one piece with the vowel after it.
type Lesson = (Vec<u8>, Vec<Vec<u8>>);

fn lessons(words: &BTreeMap<String, (bool, Ways)>) -> Vec<Lesson> {
    let mut by: BTreeMap<String, Vec<Vec<u8>>> = BTreeMap::new();
    for (word, (_, ways)) in words {
        let plain = word.to_lowercase();
        let spelled_out = word.len() > 1 && *word == word.to_uppercase();
        let sounds = ways.iter().find(|(tag, _)| *tag == 0).map(|(_, s)| s);
        let (Some(sounds), false) = (sounds.filter(|s| !s.is_empty()), spelled_out) else {
            continue;
        };
        if plain.len() < 2 || !plain.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'') {
            continue;
        }
        let stress = [code('ˈ'), code('ˌ')];
        let mut pieces: Vec<Vec<u8>> = Vec::new();
        for c in sounds {
            match pieces.last_mut() {
                Some(p) if p.len() == 1 && stress.contains(&Some(p[0])) => p.push(*c),
                _ => pieces.push(vec![*c]),
            }
        }
        let (n, m) = (plain.len(), pieces.len());
        if m <= n + 3 && 2 * m + 1 >= n - 1 {
            by.insert(plain, pieces);
        }
    }
    by.into_iter().map(|(w, p)| (w.into_bytes(), p)).collect()
}

/// Letters and sounds that can go together, and how likely that is before anything is learned.
const STEPS: [(usize, usize, f64); 6] = [
    (1, 1, 1.0),
    (1, 0, 0.3),
    (1, 2, 0.1),
    (2, 1, 0.2),
    (1, 3, 0.005),
    (2, 2, 0.01),
];

/// Letters and their sounds in one number: 2 bytes of letters, 6 of sounds, 1 for how many.
type Pair = u128;

fn pair(letters: &[u8], sounds: &[Vec<u8>]) -> Pair {
    let n = sounds.iter().map(Vec::len).sum::<usize>();
    let all = letters.iter().chain(sounds.iter().flatten());
    let bytes = all.fold(0, |k, b| k << 8 | u128::from(*b));
    bytes << 8 | (letters.len() * 16 + n) as u128
}

fn letters_and_sounds(pair: Pair) -> (Vec<u8>, Vec<u8>) {
    let (letters, sounds) = ((pair as u8 / 16) as usize, (pair as u8 % 16) as usize);
    let bytes = (pair >> 8).to_be_bytes();
    let all = &bytes[bytes.len() - letters - sounds..];
    (all[..letters].to_vec(), all[letters..].to_vec())
}

/// Which letters stand for which sounds, by expectation maximization over all alignments.
fn pairs(lessons: &[Lesson]) -> HashMap<Pair, f64> {
    let mut known: HashMap<Pair, f64> = HashMap::new();
    for round in 0..7 {
        let mut seen: HashMap<Pair, f64> = HashMap::new();
        // Every third word says enough about this.
        for (w, p) in lessons.iter().step_by(3) {
            let (n, m) = (w.len(), p.len());
            let of = |i: usize, j: usize, (a, b, first): (usize, usize, f64)| -> f64 {
                if i + a > n || j + b > m {
                    0.0
                } else if round == 0 {
                    first
                } else {
                    let pair = pair(&w[i..i + a], &p[j..j + b]);
                    known.get(&pair).copied().unwrap_or(0.0)
                }
            };
            let mut ahead = vec![vec![0.0; m + 1]; n + 1];
            ahead[0][0] = 1.0;
            for i in 0..n {
                for j in 0..=m {
                    if ahead[i][j] > 0.0 {
                        for s in STEPS {
                            let q = of(i, j, s);
                            if q > 0.0 {
                                ahead[i + s.0][j + s.1] += ahead[i][j] * q;
                            }
                        }
                    }
                }
            }
            let all = ahead[n][m];
            if all <= 0.0 {
                continue;
            }
            let mut back = vec![vec![0.0; m + 1]; n + 1];
            back[n][m] = 1.0;
            for i in (0..n).rev() {
                for j in (0..=m).rev() {
                    for s in STEPS {
                        let q = of(i, j, s);
                        if q <= 0.0 || back[i + s.0][j + s.1] <= 0.0 {
                            continue;
                        }
                        let rest = q * back[i + s.0][j + s.1];
                        back[i][j] += rest;
                        if ahead[i][j] > 0.0 {
                            let pair = pair(&w[i..i + s.0], &p[j..j + s.1]);
                            *seen.entry(pair).or_default() += ahead[i][j] * rest / all;
                        }
                    }
                }
            }
        }
        seen.retain(|_, c| *c > 0.5);
        let total: f64 = seen.values().sum();
        known = seen.into_iter().map(|(k, c)| (k, c / total)).collect();
    }
    known
}

fn align(w: &[u8], p: &[Vec<u8>], pairs: &HashMap<Pair, f64>) -> Option<Vec<Pair>> {
    let (n, m) = (w.len(), p.len());
    let mut best: Vec<Vec<Option<(f64, usize)>>> = vec![vec![None; m + 1]; n + 1];
    best[0][0] = Some((0.0, 0));
    for i in 0..n {
        for j in 0..=m {
            let Some((ln, _)) = best[i][j] else { continue };
            for (k, (a, b, _)) in STEPS.into_iter().enumerate() {
                if i + a > n || j + b > m {
                    continue;
                }
                let pair = pair(&w[i..i + a], &p[j..j + b]);
                let Some(q) = pairs.get(&pair) else { continue };
                let there = &mut best[i + a][j + b];
                if there.is_none_or(|(t, _)| ln + q.ln() > t) {
                    *there = Some((ln + q.ln(), k));
                }
            }
        }
    }
    let (mut i, mut j) = (n, m);
    let mut out = Vec::new();
    while (i, j) != (0, 0) {
        let (a, b, _) = STEPS[best[i][j]?.1];
        out.push(pair(&w[i - a..i], &p[j - b..j]));
        (i, j) = (i - a, j - b);
    }
    out.reverse();
    Some(out)
}

/// The least a run of this many units must have been seen to be kept.
const LEAST: [u32; ORDER + 1] = [0, 1, 1, 2, 2];

/// Interpolated Kneser-Ney, written as likelihoods with weights for the shorter context.
fn learn(lessons: &[Lesson]) -> Vec<u8> {
    let pairs = pairs(lessons);
    let mut ids: HashMap<Pair, u16> = HashMap::new();
    let mut units: Vec<Pair> = Vec::new();
    let mut runs: Vec<Vec<u16>> = Vec::new();
    for (w, p) in lessons {
        let Some(aligned) = align(w, p, &pairs) else {
            continue;
        };
        let mut run = vec![START];
        for pair in aligned {
            let id = *ids.entry(pair).or_insert_with(|| {
                units.push(pair);
                units.len() as u16 - 1 + FIRST
            });
            run.push(id);
        }
        run.push(END);
        runs.push(run);
    }
    let mut full: Vec<BTreeMap<Vec<u16>, u32>> = vec![BTreeMap::new(); ORDER + 1];
    for run in &runs {
        for end in 1..run.len() {
            for n in 1..=ORDER.min(end + 1) {
                *full[n].entry(run[end + 1 - n..=end].to_vec()).or_default() += 1;
            }
        }
    }
    let mut ln: HashMap<Vec<u16>, f64> = HashMap::new();
    let mut weight: HashMap<Vec<u16>, f64> = HashMap::new();
    for n in 1..=ORDER {
        let count: BTreeMap<Vec<u16>, u32> = if n == ORDER {
            full[n].clone()
        } else {
            let mut c: BTreeMap<Vec<u16>, u32> = BTreeMap::new();
            for k in full[n + 1].keys() {
                *c.entry(k[1..].to_vec()).or_default() += 1;
            }
            for (k, v) in full[n].iter().filter(|(k, _)| k[0] == START) {
                c.insert(k.clone(), *v);
            }
            c
        };
        let with = |k: u32| count.values().filter(|v| **v == k).count() as f64;
        let off = with(1) / (with(1) + 2.0 * with(2)).max(1.0);
        let mut of: HashMap<&[u16], (u32, u32)> = HashMap::new();
        for (k, v) in &count {
            let t = of.entry(&k[..n - 1]).or_default();
            *t = (t.0 + v, t.1 + 1);
        }
        let mut new: Vec<(Vec<u16>, f64)> = Vec::new();
        let mut left: HashMap<Vec<u16>, (f64, f64)> = HashMap::new();
        for (k, v) in &count {
            let (all, kinds) = of[&k[..n - 1]];
            let shorter = if n == 1 {
                1.0 / count.len() as f64
            } else {
                likelihood(&ln, &weight, &k[1..])
            };
            let p = ((f64::from(*v) - off).max(0.0) + off * f64::from(kinds) * shorter)
                / f64::from(all);
            if full[n][k] >= LEAST[n] {
                new.push((k.clone(), p.ln()));
                let l = left.entry(k[..n - 1].to_vec()).or_insert((1.0, 1.0));
                *l = (l.0 - p, l.1 - if n == 1 { 0.0 } else { shorter });
            }
        }
        if n > 1 {
            weight.extend(
                left.into_iter()
                    .map(|(k, (a, b))| (k, (a.max(1e-6) / b.max(1e-6)).ln())),
            );
        }
        ln.extend(new);
    }
    write_guesser(&units, &ln, &weight)
}

fn likelihood(ln: &HashMap<Vec<u16>, f64>, weight: &HashMap<Vec<u16>, f64>, run: &[u16]) -> f64 {
    let mut sum = 0.0;
    for from in 0..run.len() {
        if let Some(p) = ln.get(&run[from..]) {
            return (sum + p).exp();
        }
        sum += weight
            .get(&run[from..run.len() - 1])
            .copied()
            .unwrap_or(0.0);
    }
    1e-7
}

fn write_guesser(
    units: &[Pair],
    ln: &HashMap<Vec<u16>, f64>,
    weight: &HashMap<Vec<u16>, f64>,
) -> Vec<u8> {
    let mut out = ((units.len() + usize::from(FIRST)) as u16)
        .to_le_bytes()
        .to_vec();
    out.extend([0, 0, 0, 0]);
    for unit in units {
        let (letters, sounds) = letters_and_sounds(*unit);
        out.push(letters.len() as u8);
        out.extend(letters);
        out.push(sounds.len() as u8);
        out.extend(sounds);
    }
    let mut runs: Vec<&Vec<u16>> = ln.keys().collect();
    // The start of a word is only ever a context.
    let start = vec![START];
    runs.push(&start);
    runs.sort();
    let slots = runs.len() * 5 / 4;
    out.extend((slots as u32).to_le_bytes());
    let table = out.len();
    out.resize(table + slots * SLOT, 0);
    for run in runs {
        let (mut at, print) = slot_of(run, slots);
        while out[table + at * SLOT..][..3] != [0, 0, 0] {
            at = (at + 1) % slots;
        }
        let s = &mut out[table + at * SLOT..][..SLOT];
        s[..3].copy_from_slice(&print.to_le_bytes()[..3]);
        s[3] = pack_likelihood(ln.get(run).copied().unwrap_or(-99.0) as f32);
        s[4] = pack_weight(weight.get(run).copied().unwrap_or(0.0) as f32);
    }
    out
}

fn measure(accent: &str, g: &Guesser, test: &[Lesson]) {
    let (mut wrong, mut wrong_sounds) = (0, 0);
    let plain = |s: &str| s.replace(is_stress, "");
    for (w, p) in test {
        let word = String::from_utf8_lossy(w);
        let want = stressed_once(&sc_voice::sounds::decoded(&p.concat()));
        let got = g.guess(&word).unwrap_or_default();
        wrong += usize::from(got != want);
        wrong_sounds += usize::from(plain(&got) != plain(&want));
    }
    let share = |n: usize| 100.0 * n as f64 / test.len() as f64;
    println!(
        "{accent}: of {} words it never saw, {:.1}% come out differently, {:.1}% not counting stress",
        test.len(),
        share(wrong),
        share(wrong_sounds)
    );
}
