//! Text to speech (docs/DECISIONS.md ADR-135): English text to the sounds the voice model reads,
//! and those to speech with the time of every word.

mod asked;
mod expand;
pub mod guess;
pub mod model;
mod numbers;
mod said;
pub mod sounds;
mod speak;
pub mod tags;
mod text;
pub mod words;

pub use asked::{Asked, Look, MOST_TEXT, files_dir, set_resource_dir, voices};
pub use said::{Accent, Own, Said, Speller};
pub use speak::{Line, Plan, SPEED, Talker, VOICES, Voice, WordAt, plan, voice_of};
