mod camera;
mod cursor;
mod desktop;
mod gst;
mod mjpeg;
mod nodes;
mod parent;
pub(crate) mod portal;
mod pw;
pub(crate) mod shortcuts;
mod sys;

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use sc_capture_common::audio::{CpalMic, CpalSystemAudio};
use sc_capture_common::watch::Watcher;
use sc_core::image::RgbaImage;
use sc_core::project::SourceDescriptor;
use sc_geometry::SizePx;
use sc_platform::{
    AudioSource, AudioWriterSpec, CameraLimit, CameraSource, Capabilities, CaptureDevice,
    ClockKind, Decoder, Desktop, DeviceStream, DisplayInfo, Error, ExclusionKind, FrameSink,
    HostTime, LocalDateTime, OverlayRole, OverlayWindows, PermissionKind, PermissionStatus,
    Permissions, Platform, Result, ScreenSource, ScreenStream, ScreenStreamConfig, SourceList,
    SourcePicker, SourceSpec, StreamTag, SystemAudioSource, TrackWriter, VideoCodec,
    VideoWriterSpec, WindowId, WriterFactory,
};
use sc_tracks::{HelperDecoder, HelperWriters};

struct Screen {
    writers: Arc<ProbedWriters>,
}

/// The biggest picture recorded while H.264 is encoded on the CPU (openh264, or x264 in the
/// FFmpeg helper). A 3072×1920 GNOME screen at 30 fps takes every core of a laptop that way;
/// this size leaves most of them free. Hardware encoders (VA-API, NVENC) record native size.
const SOFTWARE_MAX: SizePx = SizePx { w: 1920, h: 1200 };

/// `s` scaled down to fit inside `max`, aspect kept, even sides.
fn fit_within(s: SizePx, max: SizePx) -> SizePx {
    if s.w <= max.w && s.h <= max.h {
        return s;
    }
    let k = (f64::from(max.w) / f64::from(s.w)).min(f64::from(max.h) / f64::from(s.h));
    SizePx {
        w: ((f64::from(s.w) * k) as u32).max(2) & !1,
        h: ((f64::from(s.h) * k) as u32).max(2) & !1,
    }
}

impl Screen {
    fn record_size(&self, c: &portal::Cast, resolution: sc_core::project::Resolution) -> SizePx {
        let size = c.size_for(resolution);
        if self.writers.hardware() {
            size
        } else {
            fit_within(size, SOFTWARE_MAX)
        }
    }
}

struct Mic(CpalMic);

impl AudioSource for Mic {
    fn devices(&self) -> Result<Vec<CaptureDevice>> {
        nodes::mics()
    }

    fn start(&self, device_id: &str, sink: Arc<dyn FrameSink>) -> Result<Box<dyn DeviceStream>> {
        self.0.start(device_id, sink)
    }

    fn show_mic_modes(&self) -> Result<()> {
        self.0.show_mic_modes()
    }
}

impl ScreenSource for Screen {
    fn displays(&self) -> Result<Vec<DisplayInfo>> {
        Ok(Vec::new())
    }

    fn list(&self, _hide: &[WindowId]) -> Result<SourceList> {
        Ok(SourceList::default())
    }

    fn describe(
        &self,
        spec: &SourceSpec,
        cfg: &ScreenStreamConfig,
    ) -> Result<(SourceDescriptor, SizePx)> {
        let c = portal::cast_of(spec)?;
        Ok((portal::descriptor(&c), self.record_size(&c, cfg.resolution)))
    }

    fn start(
        &self,
        tag: StreamTag,
        spec: &SourceSpec,
        cfg: &ScreenStreamConfig,
        sink: Arc<dyn FrameSink>,
    ) -> Result<Box<dyn ScreenStream>> {
        let c = portal::cast_of(spec)?;
        let t = std::time::Instant::now();
        let size = self.record_size(&c, cfg.resolution);
        let stream = c
            .connection()?
            .start(c.node, tag, size, cfg.fps, c.apart, sink)?;
        tracing::info!(
            ms = t.elapsed().as_millis(),
            w = size.w,
            h = size.h,
            "screen stream started"
        );
        Ok(Box::new(stream))
    }

    fn pointer_apart(&self, spec: &SourceSpec, _asked: bool) -> bool {
        portal::cast_of(spec).is_ok_and(|c| c.apart)
    }

    fn picture_rect(&self, source: &SourceDescriptor) -> Option<sc_geometry::RectPt> {
        let node = match source {
            SourceDescriptor::Display { display_id, .. } => {
                display_id.strip_prefix("portal:")?.parse().ok()?
            }
            SourceDescriptor::Window { window_id, .. } => *window_id,
            _ => return None,
        };
        cursor::picture_of(node)
    }

    /// Uses the pick's open PipeWire connection only: asking the portal for a remote just for a
    /// preview could stall it (see `pw::Connection`).
    fn snapshot(&self, spec: &SourceSpec, max: SizePx) -> Result<RgbaImage> {
        let c = portal::cast_of(spec)?;
        let conn = c.open_connection().ok_or(Error::Unsupported(
            "snapshots before the pick's stream is open",
        ))?;
        conn.snapshot(c.node, max)
    }
}

struct Camera;

impl CameraSource for Camera {
    fn devices(&self) -> Result<Vec<CaptureDevice>> {
        camera::devices()
    }

    fn start(
        &self,
        device_id: &str,
        limit: CameraLimit,
        sink: Arc<dyn FrameSink>,
    ) -> Result<Box<dyn DeviceStream>> {
        Ok(Box::new(camera::start(device_id, limit, sink)?))
    }
}

struct Perms;

impl Permissions for Perms {
    fn status(&self, _k: PermissionKind) -> PermissionStatus {
        PermissionStatus::Granted
    }

    fn request(&self, _k: PermissionKind, done: Box<dyn FnOnce(PermissionStatus) + Send>) {
        done(PermissionStatus::Granted);
    }

    fn settings_url(&self, _k: PermissionKind) -> Option<String> {
        None
    }
}

#[derive(Default)]
struct Overlays {
    next: AtomicU32,
    ids: Mutex<Vec<WindowId>>,
}

impl OverlayWindows for Overlays {
    unsafe fn configure(&self, _raw_window: *mut c_void, _role: OverlayRole) -> Result<WindowId> {
        let id = WindowId(0x7000_0000 + self.next.fetch_add(1, Ordering::Relaxed));
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(id);
        Ok(id)
    }

    fn registered(&self) -> Vec<WindowId> {
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

pub struct LinuxPlatform {
    screen: Screen,
    mic: Mic,
    system_audio: CpalSystemAudio,
    camera: Camera,
    picker: portal::PortalPicker,
    perms: Perms,
    overlays: Overlays,
    desktop: desktop::LinuxDesktop,
    writers: Arc<ProbedWriters>,
    decoder: Arc<dyn Decoder>,
}

/// A screen stream from any PipeWire video node on the user's daemon (tests and diagnostics).
pub fn node_stream(
    node: u32,
    tag: StreamTag,
    out: SizePx,
    fps: u32,
    sink: Arc<dyn FrameSink>,
) -> Result<Box<dyn ScreenStream>> {
    Ok(Box::new(pw::start(None, node, tag, out, fps, sink)?))
}

pub fn platform() -> Arc<dyn Platform> {
    let ffmpeg = sc_helpers::locate(sc_helpers::HelperKind::Ffmpeg)
        .unwrap_or_else(|_| sc_helpers::bundled_path(sc_helpers::HelperKind::Ffmpeg));
    let writers = Arc::new(ProbedWriters::start(HelperWriters::new(ffmpeg.clone())));
    Arc::new(LinuxPlatform {
        screen: Screen {
            writers: writers.clone(),
        },
        mic: Mic(CpalMic {
            clock: sys::host_now,
        }),
        system_audio: CpalSystemAudio {
            clock: sys::host_now,
        },
        camera: Camera,
        picker: portal::PortalPicker,
        perms: Perms,
        overlays: Overlays::default(),
        desktop: desktop::LinuxDesktop,
        writers,
        decoder: Arc::new(HelperDecoder::new(ffmpeg)),
    })
}

/// The screen track through GStreamer when it has a hardware or OpenH264 encoder (experimental);
/// `SC_MEDIA=helper`, or no such encoder, records with the FFmpeg helper.
fn media_writers(helper: HelperWriters) -> Chosen {
    let forced = std::env::var("SC_MEDIA").is_ok_and(|v| v.eq_ignore_ascii_case("helper"));
    if !forced && let Some(encoder) = gst::usable_encoder(&helper) {
        tracing::info!(encoder, "tracks: GStreamer (experimental)");
        let hardware = gst::is_hardware(encoder);
        return (Arc::new(gst::GstWriters { encoder, helper }), hardware);
    }
    tracing::info!("tracks: FFmpeg helper");
    (Arc::new(helper), false)
}

/// The track writers, and whether their screen encoder is hardware.
type Chosen = (Arc<dyn WriterFactory>, bool);

/// Chooses the track writers on a thread of its own: trying GStreamer's encoders takes a few
/// hundred milliseconds, which would hold up the app's launch. The first track waits for it.
struct ProbedWriters {
    probe: Mutex<Option<std::thread::JoinHandle<Chosen>>>,
    helper: HelperWriters,
    chosen: OnceLock<Chosen>,
}

impl ProbedWriters {
    fn start(helper: HelperWriters) -> Self {
        let probe = std::thread::Builder::new()
            .name("track-writers".into())
            .spawn({
                let helper = helper.clone();
                move || media_writers(helper)
            })
            .map_err(|e| tracing::warn!("track writers probe: {e}"))
            .ok();
        Self {
            probe: Mutex::new(probe),
            helper,
            chosen: OnceLock::new(),
        }
    }

    fn chosen(&self) -> &Chosen {
        self.chosen.get_or_init(|| {
            let probe = self
                .probe
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            probe
                .and_then(|t| t.join().ok())
                .unwrap_or_else(|| (Arc::new(self.helper.clone()), false))
        })
    }

    fn get(&self) -> &dyn WriterFactory {
        &*self.chosen().0
    }

    fn hardware(&self) -> bool {
        self.chosen().1
    }
}

impl WriterFactory for ProbedWriters {
    fn extension(&self) -> &'static str {
        self.get().extension()
    }

    fn video(&self, path: &Path, spec: &VideoWriterSpec) -> Result<Box<dyn TrackWriter>> {
        self.get().video(path, spec)
    }

    fn audio(&self, path: &Path, spec: &AudioWriterSpec) -> Result<Box<dyn TrackWriter>> {
        self.get().audio(path, spec)
    }

    fn encode_benchmark(
        &self,
        size: SizePx,
        fps: u32,
        frames: u32,
        codec: VideoCodec,
    ) -> Result<f64> {
        self.get().encode_benchmark(size, fps, frames, codec)
    }
}

impl Platform for LinuxPlatform {
    fn name(&self) -> &'static str {
        "linux"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            system_picker: true,
            application_source: false,
            app_audio: false,
            show_clicks: false,
            mic_modes: false,
            switch_source: true,
            exclusion: ExclusionKind::AutoHide,
        }
    }

    fn clock_kind(&self) -> ClockKind {
        ClockKind::ClockMonotonic
    }

    fn host_now(&self) -> HostTime {
        sys::host_now()
    }

    fn host_duration(&self, ns: i64) -> Duration {
        Duration::from_nanos(u64::try_from(ns).unwrap_or(0))
    }

    fn local_now(&self) -> LocalDateTime {
        sys::local_now()
    }

    fn screen(&self) -> &dyn ScreenSource {
        &self.screen
    }

    fn system_audio(&self) -> &dyn SystemAudioSource {
        &self.system_audio
    }

    fn mic(&self) -> &dyn AudioSource {
        &self.mic
    }

    fn camera(&self) -> &dyn CameraSource {
        &self.camera
    }

    fn picker(&self) -> &dyn SourcePicker {
        &self.picker
    }

    fn writers(&self) -> Arc<dyn WriterFactory> {
        self.writers.clone()
    }

    fn decoder(&self) -> Arc<dyn Decoder> {
        self.decoder.clone()
    }

    fn permissions(&self) -> &dyn Permissions {
        &self.perms
    }

    fn overlays(&self) -> &dyn OverlayWindows {
        &self.overlays
    }

    fn desktop(&self) -> &dyn Desktop {
        &self.desktop
    }

    fn watch_system(&self, sink: Arc<dyn FrameSink>) -> Result<Box<dyn DeviceStream>> {
        let mics = nodes::MicIds::default();
        let cameras = || {
            let all = camera::devices().unwrap_or_default();
            all.into_iter().map(|d| d.id).collect()
        };
        Ok(Box::new(Watcher::start(
            sink,
            Box::new(move || mics.now()),
            Box::new(cameras),
        )?))
    }

    fn free_disk_bytes(&self, path: &Path) -> Result<u64> {
        sys::free_disk_bytes(path)
    }

    fn default_projects_dir(&self) -> Result<PathBuf> {
        Ok(sys::videos_dir().join("simple-capture"))
    }

    fn permission_host(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_encoding_fits_big_sources_inside_its_cap() {
        let s = |w, h| SizePx { w, h };
        assert_eq!(fit_within(s(3072, 1920), SOFTWARE_MAX), s(1920, 1200));
        assert_eq!(fit_within(s(3840, 2160), SOFTWARE_MAX), s(1920, 1080));
        assert_eq!(fit_within(s(1600, 1200), SOFTWARE_MAX), s(1600, 1200));
        assert_eq!(fit_within(s(1000, 3000), SOFTWARE_MAX), s(400, 1200));
    }
}
