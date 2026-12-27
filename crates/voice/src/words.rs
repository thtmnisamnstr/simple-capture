//! A packed list of words with their sounds, made by `examples/learn.rs` from misaki's lists.
//! Blocks of [`BLOCK`] words in byte order; within a block each word is stored as what differs
//! from the one before it.
//!
//! ```text
//! u32 blocks, u32 offset of each block, then the words:
//! u8 letters shared with the last word | SILVER, u8 more letters, the letters,
//! u8 ways to say it, and for each: u8 for which part of speech, u8 sounds, the sound codes
//! ```

use crate::sounds::decoded;
use crate::tags::Tag;

pub const BLOCK: usize = 32;
/// On a word of the second, less certain list.
pub const SILVER: u8 = 0x80;

#[derive(Clone, Copy)]
pub struct Words<'a> {
    data: &'a [u8],
}

/// How a word is said, for each part of speech that has a way of its own. No sounds: it is
/// spelled out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub silver: bool,
    pub ways: Vec<(Tag, String)>,
}

impl Entry {
    /// The way for `tag`, or the usual one.
    pub fn way(&self, tag: Tag) -> &str {
        let of = |t: Tag| self.ways.iter().find(|(w, _)| *w == t);
        of(tag)
            .or_else(|| of(tag.parent()))
            .or_else(|| of(Tag::Any))
            .map_or("", |(_, s)| s.as_str())
    }

    pub fn has(&self, tag: Tag) -> bool {
        self.ways.iter().any(|(t, _)| *t == tag)
    }
}

fn u32_at(d: &[u8], at: usize) -> usize {
    let b: [u8; 4] = d[at..at + 4].try_into().unwrap_or_default();
    u32::from_le_bytes(b) as usize
}

impl<'a> Words<'a> {
    pub const fn new(data: &'a [u8]) -> Words<'a> {
        Words { data }
    }

    fn blocks(&self) -> usize {
        u32_at(self.data, 0)
    }

    fn block(&self, i: usize) -> usize {
        u32_at(self.data, 4 + 4 * i)
    }

    fn first_of(&self, i: usize) -> &'a [u8] {
        let at = self.block(i);
        let n = usize::from(self.data[at + 1]);
        &self.data[at + 2..at + 2 + n]
    }

    /// The entry spelled exactly like this, capitals included.
    pub fn exact(&self, word: &str) -> Option<Entry> {
        let want = word.as_bytes();
        let (mut lo, mut hi) = (0, self.blocks());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.first_of(mid) <= want {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut at = self.block(lo.checked_sub(1)?);
        let mut have: Vec<u8> = Vec::new();
        for _ in 0..BLOCK {
            let [head, more, ..] = *self.data.get(at..)? else {
                return None;
            };
            have.truncate(usize::from(head & !SILVER));
            at += 2;
            have.extend_from_slice(&self.data[at..at + usize::from(more)]);
            at += usize::from(more);
            let ways = usize::from(self.data[at]);
            at += 1;
            let found = have == want;
            let mut entry = Entry {
                silver: head & SILVER != 0,
                ways: Vec::new(),
            };
            for _ in 0..ways {
                let n = usize::from(self.data[at + 1]);
                if found {
                    let sounds = decoded(&self.data[at + 2..at + 2 + n]);
                    entry.ways.push((Tag::from_code(self.data[at]), sounds));
                }
                at += 2 + n;
            }
            if found {
                return Some(entry);
            }
            if have.as_slice() > want {
                return None;
            }
        }
        None
    }

    /// The entry of the word however its first letter is written: `apple` for `Apple`, and
    /// `Paris` for `paris`. The first list goes before the second.
    pub fn find(&self, word: &str) -> Option<Entry> {
        let mut chars = word.chars();
        let first = chars.next()?;
        let rest = chars.as_str();
        let other = if rest.is_empty() || rest != rest.to_lowercase() {
            None
        } else if first.is_uppercase() {
            self.exact(&word.to_lowercase())
        } else {
            self.exact(&(first.to_uppercase().to_string() + rest))
        };
        match (self.exact(word), other) {
            (Some(e), Some(o)) if e.silver && !o.silver => Some(o),
            (Some(e), _) => Some(e),
            (None, o) => o,
        }
    }
}
