//! The edited timeline: its audio mix, its pictures and (with the `output` feature) playback.

pub mod audio;
mod cutout;
mod effect;
mod laid;
#[cfg(feature = "output")]
pub mod output;
mod spectrum;
mod stretch;
pub mod video;
pub mod voice;

use sc_core::edit::Doc;
use sc_core::project::ProjectV1;

/// The project's edits; a project without clips plays its whole recording as one clip.
pub fn timeline_doc(project: &ProjectV1) -> Doc {
    sc_core::takes::timeline_doc(project)
}
