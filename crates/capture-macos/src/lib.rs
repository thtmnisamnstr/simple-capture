//! macOS backend (M1 plan §4.4). Every TCC-touching call goes through `tcc::guard` first.
#![cfg(target_os = "macos")]

mod platform_impl;
mod tcc;
pub(crate) use sc_av_apple::util;

pub mod av;
pub use sc_av_apple::icloud;
pub use sc_av_apple::import;
pub mod mainloop;
pub mod material;
pub mod preview;
pub mod sck;
pub mod workspace;

use std::sync::Arc;

use sc_platform::{Decoder, Platform, WriterFactory};

/// The macOS platform. Creating it touches no TCC-protected API.
pub fn platform() -> Arc<dyn Platform> {
    Arc::new(platform_impl::MacPlatform::new())
}

/// AVAssetWriter-backed track writers; no TCC.
pub fn writers() -> Arc<dyn WriterFactory> {
    sc_av_apple::writers()
}

/// AVAssetReader-backed decoder; no TCC.
pub fn decoder() -> Arc<dyn Decoder> {
    sc_av_apple::decoder()
}
