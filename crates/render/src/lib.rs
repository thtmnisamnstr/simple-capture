//! Canvas compositor: background + contain-fit screen layer + camera overlay, BT.709 limited in, RGBA or I420
//! out (plan §4.6, ARCHITECTURE §8).

mod compositor;
mod diff;
mod gpu;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod iosurface;
mod maths;
mod surface;

pub mod cpu;

pub use compositor::{
    AdapterSummary, Backend, CameraLayer, Compositor, FrameJob, MAX_REDACTIONS, Mix, MixKind,
    OutputFormat, Redact, RenderedFrame, ScreenLayer, ScreenStyle, TextLayer, camera_layer,
    camera_panel,
};
pub use diff::{DiffStats, diff};
pub use sc_platform::{Error, Result};
pub use surface::NativeSurface;
