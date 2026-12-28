//! How an unknown word is probably said: a model of which sounds letters stand for, given the
//! three before them, learned from the word lists by `examples/learn.rs`. The most likely
//! reading is found with a beam search.
//!
//! ```text
//! u16 units, and for each: u8 letters, the letters, u8 sounds, the sound codes
//! u32 slots, and for each: u24 fingerprint, u8 likelihood, u8 weight of the shorter context
//! ```
//!
//! The slots are a hash table with open addressing of all runs of one to four units.

use std::collections::HashMap;

use crate::sounds::{decoded, stressed_once};

pub const ORDER: usize = 4;
pub const START: u16 = 0;
pub const END: u16 = 1;
/// The first unit that stands for letters.
pub const FIRST: u16 = 2;
pub const SLOT: usize = 5;
const BEAM: usize = 24;
const MAX_LETTERS: usize = 64;
const UNSEEN: f32 = -16.0;

const NONE: u16 = u16::MAX;

/// Where to look for a run of units, and what to recognize it by.
pub fn slot_of(run: &[u16], slots: usize) -> (usize, u32) {
    let mut h = 0x9E37_79B9_7F4A_7C15_u64;
    for u in run {
        h = (h ^ u64::from(*u)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 29;
    }
    let print = (h >> 40) as u32 & 0x00FF_FFFF;
    ((h & 0xFFFF_FFFF) as usize % slots, print.max(1))
}

/// Likelihoods and weights are kept as one byte each.
pub fn pack_likelihood(ln: f32) -> u8 {
    (-ln * 12.0).round().clamp(0.0, 255.0) as u8
}

pub fn pack_weight(ln: f32) -> u8 {
    (ln * 20.0 + 170.0).round().clamp(0.0, 255.0) as u8
}

struct Unit {
    letters: &'static [u8],
    sounds: String,
}

pub struct Guesser {
    units: Vec<Unit>,
    /// The units for one or two letters.
    of: HashMap<&'static [u8], Vec<u16>>,
    table: &'static [u8],
    slots: usize,
}

struct Reading {
    last: [u16; ORDER - 1],
    ln: f32,
    /// Its last unit, and the reading before that: letters read, place there.
    unit: u16,
    from: (usize, usize),
}

impl Guesser {
    pub fn new(data: &'static [u8]) -> Guesser {
        let mut at = 2;
        let n = usize::from(u16::from_le_bytes([data[0], data[1]]));
        let mut take = |len: usize| {
            at += len;
            &data[at - len..at]
        };
        let mut units = Vec::with_capacity(n);
        for _ in 0..n {
            let len = usize::from(take(1)[0]);
            let letters = take(len);
            let len = usize::from(take(1)[0]);
            units.push(Unit {
                letters,
                sounds: decoded(take(len)),
            });
        }
        let slots = take(4);
        let slots = u32::from_le_bytes([slots[0], slots[1], slots[2], slots[3]]) as usize;
        let table = take(slots * SLOT);
        let mut of: HashMap<&[u8], Vec<u16>> = HashMap::new();
        for (i, u) in units.iter().enumerate().skip(usize::from(FIRST)) {
            of.entry(u.letters).or_default().push(i as u16);
        }
        Guesser {
            units,
            of,
            table,
            slots,
        }
    }

    fn look(&self, run: &[u16]) -> Option<(f32, f32)> {
        let (mut at, print) = slot_of(run, self.slots);
        loop {
            let s = &self.table[at * SLOT..(at + 1) * SLOT];
            let have = u32::from_le_bytes([s[0], s[1], s[2], 0]);
            if have == print {
                return Some((f32::from(s[3]) / -12.0, (f32::from(s[4]) - 170.0) / 20.0));
            }
            if have == 0 {
                return None;
            }
            at = (at + 1) % self.slots;
        }
    }

    /// How likely `unit` is after `last`.
    fn ln(&self, last: &[u16; ORDER - 1], unit: u16) -> f32 {
        let run = [last[0], last[1], last[2], unit];
        let known = last.iter().take_while(|u| **u == NONE).count();
        let mut ln = 0.0;
        for from in known..ORDER {
            if let Some((p, _)) = self.look(&run[from..]) {
                return ln + p;
            }
            if let Some((_, w)) = self.look(&run[from..ORDER - 1]) {
                ln += w;
            }
        }
        ln + UNSEEN
    }

    /// The sounds of `word`, or nothing when there are no letters in it.
    pub fn guess(&self, word: &str) -> Option<String> {
        let letters: Vec<u8> = word
            .to_lowercase()
            .bytes()
            .filter(|b| b.is_ascii_lowercase() || *b == b'\'')
            .take(MAX_LETTERS)
            .collect();
        if letters.is_empty() {
            return None;
        }
        let mut steps: Vec<Vec<Reading>> = Vec::new();
        steps.resize_with(letters.len() + 1, Vec::new);
        steps[0].push(Reading {
            last: [NONE, NONE, START],
            ln: 0.0,
            unit: START,
            from: (0, 0),
        });
        for i in 0..letters.len() {
            steps[i].sort_by(|a, b| b.ln.total_cmp(&a.ln));
            steps[i].truncate(BEAM);
            for k in 0..steps[i].len() {
                let (last, ln) = (steps[i][k].last, steps[i][k].ln);
                for len in 1..=2.min(letters.len() - i) {
                    let Some(units) = self.of.get(&letters[i..i + len]) else {
                        continue;
                    };
                    for &unit in units {
                        let next = Reading {
                            last: [last[1], last[2], unit],
                            ln: ln + self.ln(&last, unit),
                            unit,
                            from: (i, k),
                        };
                        let there = &mut steps[i + len];
                        match there.iter_mut().find(|r| r.last == next.last) {
                            Some(r) if r.ln >= next.ln => {}
                            Some(r) => *r = next,
                            None => there.push(next),
                        }
                    }
                }
            }
        }
        let end = steps.last()?;
        let mut at = (0..end.len()).max_by(|a, b| {
            let whole = |k: usize| end[k].ln + self.ln(&end[k].last, END);
            whole(*a).total_cmp(&whole(*b))
        })?;
        let mut path = Vec::new();
        let mut i = letters.len();
        while i > 0 {
            let r = &steps[i][at];
            path.push(r.unit);
            (i, at) = r.from;
        }
        let said: String = path
            .iter()
            .rev()
            .map(|u| self.units[usize::from(*u)].sounds.as_str())
            .collect();
        Some(stressed_once(&said))
    }
}
