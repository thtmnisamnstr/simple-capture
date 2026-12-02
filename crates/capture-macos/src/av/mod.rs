//! AVFoundation devices, writers and readers. Camera and mic opens call `crate::tcc::guard`
//! first; writers, readers and VideoToolbox are not TCC-touching.

mod devices;
pub(crate) use sc_av_apple::{frames, pcm, writer};
#[cfg(test)]
mod tests;

use std::sync::Arc;

use objc2_av_foundation::AVCaptureSystemUserInterface;
use sc_platform::{
    AudioSource, CameraLimit, CameraSource, CaptureDevice, DeviceKind, DeviceStream, FrameSink,
    Result,
};

pub use devices::CAMERA_TAG_BASE;
pub(crate) use devices::allow_screen_devices;
pub(crate) use frames::asbd_of;
pub use frames::{MacAudioSample, MacPixelFrame, PIX_420F, PIX_420V};
pub use sc_av_apple::{DEFAULT_BITS_PER_PIXEL, MacDecoder, MacWriterFactory};

#[derive(Debug, Default)]
pub struct MacMic {
    _priv: (),
}

impl MacMic {
    pub fn new() -> MacMic {
        MacMic::default()
    }
}

impl AudioSource for MacMic {
    fn devices(&self) -> Result<Vec<CaptureDevice>> {
        devices::list(DeviceKind::Mic)
    }
    fn start(&self, device_id: &str, sink: Arc<dyn FrameSink>) -> Result<Box<dyn DeviceStream>> {
        devices::start(DeviceKind::Mic, device_id, None, sink)
    }
    fn show_mic_modes(&self) -> Result<()> {
        devices::show_mic_modes()
    }
}

#[derive(Debug, Default)]
pub struct MacCamera {
    _priv: (),
}

impl MacCamera {
    pub fn new() -> MacCamera {
        MacCamera::default()
    }
}

impl CameraSource for MacCamera {
    fn devices(&self) -> Result<Vec<CaptureDevice>> {
        devices::list(DeviceKind::Camera)
    }
    fn start(
        &self,
        device_id: &str,
        limit: CameraLimit,
        sink: Arc<dyn FrameSink>,
    ) -> Result<Box<dyn DeviceStream>> {
        devices::start(DeviceKind::Camera, device_id, Some(limit), sink)
    }
    fn show_video_effects(&self) -> Result<()> {
        devices::show_system_ui(AVCaptureSystemUserInterface::VideoEffects)
    }
}

/// Camera and mic hot-plug: `DevicesChanged` on connect/disconnect, plus `DeviceLost` when a
/// device this process is capturing from disconnects.
pub fn watch_devices(sink: Arc<dyn FrameSink>) -> Result<Box<dyn DeviceStream>> {
    devices::watch(sink)
}
