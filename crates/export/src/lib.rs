//! Quick export, ffprobe validation and the capability probe (plan §4.6, ARCHITECTURE §10–§11).

mod job;

pub mod audio;
pub mod cover;
pub mod dto;
pub mod encode;
pub mod film;
pub mod looks;
pub mod places;
pub mod plan;
pub mod poster;
pub mod probe;
pub mod recipe;
pub mod separate;
pub mod settings;
pub mod sound;
pub mod store;
pub mod validate;

pub use encode::target_kbps;
pub use job::{
    ExportJob, ExportObserver, ExportProgress, ExportSize, ExportState, QuickExportRequest,
};
pub use sc_platform::{Error, Result};
