//! One camera session shared by the live preview (bubble, stage) and a recording (M2_PLAN §3.1,
//! ADR-041). `SharedCamera` is a `CameraSource`, so a recording session that asks for the camera
//! attaches to the session the preview already holds instead of opening the device again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::Duration;

use sc_core::ClockKind;
use sc_core::folder::LocalDateTime;
use sc_core::time::HostTime;

use crate::{
    AudioBuffer, AudioSource, AudioTrackKind, CameraLimit, CameraSource, Capabilities,
    CaptureDevice, Decoder, Desktop, DeviceStream, Error, FrameSink, OverlayWindows, Permissions,
    Platform, Result, ScreenSource, SourceEvent, SourcePicker, SystemAudioSource, VideoFrame,
    WriterFactory,
};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Default)]
struct View {
    latest: Mutex<Option<VideoFrame>>,
    fresh: Condvar,
    frames: AtomicU64,
}

/// What one open camera sends: to the recorders attached to it, and to the preview while it is
/// the camera shown there.
struct Fanout {
    view: Arc<View>,
    shown: AtomicBool,
    recorders: Mutex<Vec<(u64, Arc<dyn FrameSink>)>>,
}

impl FrameSink for Fanout {
    fn on_screen(&self, _f: VideoFrame) {}

    fn on_camera(&self, f: VideoFrame) {
        let recorders = lock(&self.recorders).clone();
        for (_, r) in &recorders {
            r.on_camera(f.clone());
        }
        {
            let mut latest = lock(&self.view.latest);
            if !self.shown.load(Ordering::Relaxed) {
                return;
            }
            *latest = Some(f);
            self.view.frames.fetch_add(1, Ordering::Relaxed);
        }
        self.view.fresh.notify_all();
    }

    fn on_audio(&self, t: AudioTrackKind, a: AudioBuffer) {
        let recorders = lock(&self.recorders).clone();
        for (_, r) in &recorders {
            r.on_audio(t, a.clone());
        }
    }

    fn on_event(&self, e: SourceEvent) {
        let recorders = lock(&self.recorders).clone();
        for (_, r) in &recorders {
            r.on_event(e.clone());
        }
    }
}

struct Open {
    device: String,
    stream: Box<dyn DeviceStream>,
    format: String,
    limit: CameraLimit,
    fan: Arc<Fanout>,
    /// It was unplugged: its stream delivers nothing more.
    lost: bool,
}

impl Open {
    /// Recorder sinks attached (the corner camera and a camera as the main picture can share).
    fn recording(&self) -> bool {
        !lock(&self.fan.recorders).is_empty()
    }
}

#[derive(Default)]
struct State {
    /// The camera the preview shows, and the one a recording is moving away from or to.
    open: Option<Open>,
    beside: Option<Open>,
    /// The next camera is being opened, without the lock: a recording can stop meanwhile.
    changing: bool,
    preview: Option<String>,
    next_sink: u64,
}

impl State {
    fn recording(&self) -> bool {
        self.open.as_ref().is_some_and(Open::recording)
    }
}

pub struct SharedCamera {
    platform: Arc<dyn Platform>,
    limit: Mutex<CameraLimit>,
    me: Weak<SharedCamera>,
    state: Mutex<State>,
    view: Arc<View>,
}

impl SharedCamera {
    pub fn new(platform: Arc<dyn Platform>) -> Arc<SharedCamera> {
        SharedCamera::with_limit(platform, CameraLimit::default())
    }

    pub fn with_limit(platform: Arc<dyn Platform>, limit: CameraLimit) -> Arc<SharedCamera> {
        Arc::new_cyclic(|me| SharedCamera {
            platform,
            limit: Mutex::new(limit),
            me: me.clone(),
            state: Mutex::new(State::default()),
            view: Arc::new(View::default()),
        })
    }

    /// The device the preview wants open, or `None` to release it. While a recording holds the
    /// camera, the device cannot change.
    pub fn set_preview(&self, device: Option<String>) -> Result<()> {
        let mut st = lock(&self.state);
        if st.recording()
            && device.is_some()
            && st.open.as_ref().map(|o| &o.device) != device.as_ref()
        {
            return Err(Error::Busy("the recording is using another camera".into()));
        }
        st.preview = device;
        self.settle(&mut st)
    }

    /// The format to aim for from the next open. An open camera reopens with it unless a
    /// recording holds it.
    pub fn set_limit(&self, limit: CameraLimit) -> Result<()> {
        if std::mem::replace(&mut *lock(&self.limit), limit) == limit {
            return Ok(());
        }
        let mut st = lock(&self.state);
        if !st.recording() {
            return self.settle(&mut st);
        }
        Ok(())
    }

    pub fn latest(&self) -> Option<VideoFrame> {
        lock(&self.view.latest).clone()
    }

    pub fn frames_seen(&self) -> u64 {
        self.view.frames.load(Ordering::Relaxed)
    }

    /// Returns once more than `seen` frames have arrived, or after `timeout`.
    pub fn wait_newer(&self, seen: u64, timeout: Duration) {
        let latest = lock(&self.view.latest);
        if self.view.frames.load(Ordering::Relaxed) == seen {
            let _ = self.view.fresh.wait_timeout(latest, timeout);
        }
    }

    pub fn open_device(&self) -> Option<String> {
        lock(&self.state).open.as_ref().map(|o| o.device.clone())
    }

    /// `device` went away. Its stream is closed now unless a recording holds it, in which case it
    /// is closed when the recording lets go; the next `set_preview` opens it again.
    pub fn device_lost(&self, device: &str) {
        let mut st = lock(&self.state);
        let State { open, beside, .. } = &mut *st;
        for o in [open, beside].into_iter().flatten() {
            o.lost |= o.device == device;
        }
        if !st.recording() && st.open.as_ref().is_some_and(|o| o.lost) {
            self.close(&mut st);
        }
    }

    fn settle(&self, st: &mut State) -> Result<()> {
        if st.recording() {
            return Ok(());
        }
        let want = st.preview.clone();
        let limit = *lock(&self.limit);
        if st.open.as_ref().is_some_and(|o| o.lost || o.limit != limit) {
            self.close(st);
        }
        if st.open.as_ref().map(|o| &o.device) == want.as_ref() {
            return Ok(());
        }
        self.close(st);
        if let Some(device) = want {
            st.open = Some(self.open(&device, limit)?);
        }
        Ok(())
    }

    fn close(&self, st: &mut State) {
        if let Some(old) = st.open.take() {
            {
                let mut latest = lock(&self.view.latest);
                old.fan.shown.store(false, Ordering::Relaxed);
                *latest = None;
            }
            stop(old);
        }
    }

    fn open(&self, device: &str, limit: CameraLimit) -> Result<Open> {
        let fan = Arc::new(Fanout {
            view: self.view.clone(),
            shown: AtomicBool::new(true),
            recorders: Mutex::default(),
        });
        let stream = self
            .platform
            .camera()
            .start(device, limit, fan.clone())
            .inspect_err(|_| fan.shown.store(false, Ordering::Relaxed))?;
        let format = stream.format();
        tracing::info!(device, format, "camera opened");
        Ok(Open {
            device: device.to_string(),
            stream,
            format,
            limit,
            fan,
            lost: false,
        })
    }

    fn attach(&self, st: &mut State, sink: Arc<dyn FrameSink>) -> Result<Box<dyn DeviceStream>> {
        let cam = self
            .me
            .upgrade()
            .ok_or_else(|| Error::Other("shared camera dropped".into()))?;
        let open = st
            .open
            .as_ref()
            .ok_or_else(|| Error::Other("no camera is open".into()))?;
        st.next_sink += 1;
        lock(&open.fan.recorders).push((st.next_sink, sink));
        Ok(Box::new(Attachment {
            cam,
            sink: st.next_sink,
            format: open.format.clone(),
        }))
    }

    fn detach(&self, sink: u64) {
        let mut st = lock(&self.state);
        let State { open, beside, .. } = &mut *st;
        for o in [&*open, &*beside].into_iter().flatten() {
            lock(&o.fan.recorders).retain(|(id, _)| *id != sink);
        }
        if beside.as_ref().is_some_and(Open::recording) {
            if open.as_ref().is_some_and(Open::recording) {
                return;
            }
            std::mem::swap(open, beside);
            show(open.as_ref(), beside.as_ref());
        }
        if let Some(o) = beside.take() {
            stop(o);
        }
        if st.recording() {
            return;
        }
        if let Err(e) = self.settle(&mut st) {
            tracing::warn!("camera after recording: {e}");
        }
    }
}

fn stop(o: Open) {
    if let Err(e) = o.stream.stop() {
        tracing::warn!(device = o.device, "camera stop: {e}");
    }
}

fn show(this: Option<&Open>, not: Option<&Open>) {
    if let Some(o) = not {
        o.fan.shown.store(false, Ordering::Relaxed);
    }
    if let Some(o) = this {
        o.fan.shown.store(true, Ordering::Relaxed);
    }
}

/// Detaches when stopped or dropped, so a recording that fails to start never keeps the camera.
struct Attachment {
    cam: Arc<SharedCamera>,
    sink: u64,
    format: String,
}

impl Drop for Attachment {
    fn drop(&mut self) {
        self.cam.detach(self.sink);
    }
}

impl DeviceStream for Attachment {
    fn format(&self) -> String {
        self.format.clone()
    }

    fn stop(self: Box<Self>) -> Result<()> {
        drop(self);
        Ok(())
    }
}

impl CameraSource for SharedCamera {
    fn devices(&self) -> Result<Vec<CaptureDevice>> {
        self.platform.camera().devices()
    }

    fn show_video_effects(&self) -> Result<()> {
        self.platform.camera().show_video_effects()
    }

    fn start(
        &self,
        device_id: &str,
        limit: CameraLimit,
        sink: Arc<dyn FrameSink>,
    ) -> Result<Box<dyn DeviceStream>> {
        let mut st = lock(&self.state);
        let recording = st.recording();
        let same = st.open.as_ref().is_some_and(|o| o.device == device_id);
        let lost = st.open.as_ref().is_some_and(|o| o.lost);
        if recording && !same {
            return Err(Error::Busy("the recording is using another camera".into()));
        }
        if recording && lost {
            return Err(Error::NotFound(format!("camera {device_id}")));
        }
        if lost || !same {
            self.close(&mut st);
            match self.open(device_id, limit) {
                Ok(open) => st.open = Some(open),
                Err(e) => {
                    if let Err(again) = self.settle(&mut st) {
                        tracing::warn!("camera preview after a failed start: {again}");
                    }
                    return Err(e);
                }
            }
        }
        self.attach(&mut st, sink)
    }

    fn start_beside(
        &self,
        device_id: &str,
        limit: CameraLimit,
        sink: Arc<dyn FrameSink>,
    ) -> Result<Box<dyn DeviceStream>> {
        let mut st = lock(&self.state);
        let usable = st
            .open
            .as_ref()
            .is_some_and(|o| o.device == device_id && !o.lost);
        if usable {
            return self.attach(&mut st, sink);
        }
        if !st.recording() {
            drop(st);
            return self.start(device_id, limit, sink);
        }
        if st.beside.as_ref().is_some_and(|o| o.device == device_id) {
            let State { open, beside, .. } = &mut *st;
            std::mem::swap(open, beside);
            show(open.as_ref(), beside.as_ref());
            return self.attach(&mut st, sink);
        }
        if st.beside.is_some() || st.changing {
            return Err(Error::Busy("the camera is already being changed".into()));
        }
        let from = st.open.as_ref().map(|o| Arc::as_ptr(&o.fan));
        st.changing = true;
        drop(st);
        let next = self.open(device_id, limit);
        let mut st = lock(&self.state);
        st.changing = false;
        let next = next?;
        if !st.recording() || st.open.as_ref().map(|o| Arc::as_ptr(&o.fan)) != from {
            next.fan.shown.store(false, Ordering::Relaxed);
            drop(st);
            stop(next);
            return Err(Error::Other("the recording has ended".into()));
        }
        show(Some(&next), st.open.as_ref());
        st.beside = st.open.replace(next);
        self.attach(&mut st, sink)
    }
}

pub struct WithSharedCamera {
    inner: Arc<dyn Platform>,
    camera: Arc<SharedCamera>,
    screens: Arc<SharedCamera>,
}

impl WithSharedCamera {
    pub fn new(inner: Arc<dyn Platform>) -> (Arc<WithSharedCamera>, Arc<SharedCamera>) {
        let camera = SharedCamera::new(inner.clone());
        (
            Arc::new(WithSharedCamera {
                screens: SharedCamera::with_limit(inner.clone(), CameraLimit::SCREEN),
                inner,
                camera: camera.clone(),
            }),
            camera,
        )
    }

    /// The shared feed for device screens ([`Platform::device_screens`]).
    pub fn screens(&self) -> Arc<SharedCamera> {
        self.screens.clone()
    }
}

impl Platform for WithSharedCamera {
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn clock_kind(&self) -> ClockKind {
        self.inner.clock_kind()
    }
    fn host_now(&self) -> HostTime {
        self.inner.host_now()
    }
    fn host_duration(&self, ns: i64) -> std::time::Duration {
        self.inner.host_duration(ns)
    }
    fn local_now(&self) -> LocalDateTime {
        self.inner.local_now()
    }
    fn screen(&self) -> &dyn ScreenSource {
        self.inner.screen()
    }
    fn system_audio(&self) -> &dyn SystemAudioSource {
        self.inner.system_audio()
    }
    fn mic(&self) -> &dyn AudioSource {
        self.inner.mic()
    }
    fn camera(&self) -> &dyn CameraSource {
        &*self.camera
    }
    fn device_screens(&self) -> &dyn CameraSource {
        &*self.screens
    }
    fn picker(&self) -> &dyn SourcePicker {
        self.inner.picker()
    }
    fn writers(&self) -> Arc<dyn WriterFactory> {
        self.inner.writers()
    }
    fn decoder(&self) -> Arc<dyn Decoder> {
        self.inner.decoder()
    }
    fn permissions(&self) -> &dyn Permissions {
        self.inner.permissions()
    }
    fn overlays(&self) -> &dyn OverlayWindows {
        self.inner.overlays()
    }
    fn desktop(&self) -> &dyn Desktop {
        self.inner.desktop()
    }
    fn watch_system(&self, sink: Arc<dyn FrameSink>) -> Result<Box<dyn DeviceStream>> {
        self.inner.watch_system(sink)
    }
    fn free_disk_bytes(&self, path: &Path) -> Result<u64> {
        self.inner.free_disk_bytes(path)
    }
    fn default_projects_dir(&self) -> Result<PathBuf> {
        self.inner.default_projects_dir()
    }
    fn permission_host(&self) -> Option<String> {
        self.inner.permission_host()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CpuNv12Frame, FrameBuffer, StreamTag};
    use sc_geometry::SizePx;
    use std::time::Instant;

    fn frame() -> VideoFrame {
        let size = SizePx { w: 4, h: 4 };
        VideoFrame {
            stream: StreamTag(1),
            pts: HostTime(1),
            size,
            content_rect_pt: None,
            content_scale: None,
            buffer: FrameBuffer(Arc::new(CpuNv12Frame::black(size, false))),
        }
    }

    #[test]
    fn wait_newer_wakes_on_a_frame_and_times_out_without_one() {
        let view = Arc::new(View::default());
        let fan = Fanout {
            view: view.clone(),
            shown: AtomicBool::new(true),
            recorders: Mutex::default(),
        };
        let cam = SharedCamera {
            platform: crate::synthetic::SyntheticPlatform::new(crate::synthetic::Scenario::new()),
            limit: Mutex::new(CameraLimit::default()),
            me: Weak::new(),
            state: Mutex::new(State::default()),
            view,
        };
        let t = Instant::now();
        cam.wait_newer(0, Duration::from_millis(50));
        assert!(t.elapsed() >= Duration::from_millis(45));

        let seen = cam.frames_seen();
        let producer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            fan.on_camera(frame());
        });
        let t = Instant::now();
        cam.wait_newer(seen, Duration::from_secs(5));
        assert!(t.elapsed() < Duration::from_secs(2));
        assert_eq!(cam.frames_seen(), seen + 1);
        producer.join().unwrap();

        let t = Instant::now();
        cam.wait_newer(0, Duration::from_secs(5));
        assert!(t.elapsed() < Duration::from_millis(100));
    }
}
