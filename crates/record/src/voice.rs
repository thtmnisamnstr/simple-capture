//! Recording a microphone by itself, for a voice-over (ADR-106).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sc_core::project::{DeviceInfo, Extra};
use sc_core::sounds::VoiceFile;
use sc_platform::{
    Append, AudioBuffer, AudioTrackKind, AudioWriterSpec, DeviceKind, DeviceStream, FrameSink,
    Platform, SourceEvent, TrackWriter, VideoFrame, WriterFactory,
};

use crate::session::Tuning;
use crate::session::gapfill::{GapFiller, ns_to_frames};
use crate::{Error, Result};

const FIRST_SOUND: Duration = Duration::from_secs(5);
const QUEUE: usize = 256;

enum Msg {
    Audio(AudioBuffer),
    Finish(i64),
}

struct MicSink {
    tx: SyncSender<Msg>,
    lost: Arc<AtomicBool>,
    device: String,
    on_lost: Box<dyn Fn() + Send + Sync>,
}

impl FrameSink for MicSink {
    fn on_screen(&self, _: VideoFrame) {}
    fn on_camera(&self, _: VideoFrame) {}
    fn on_audio(&self, track: AudioTrackKind, a: AudioBuffer) {
        if track == AudioTrackKind::Mic
            && let Err(TrySendError::Full(_)) = self.tx.try_send(Msg::Audio(a))
        {
            tracing::warn!("voice-over: the writer fell behind; silence fills the gap");
        }
    }
    fn on_event(&self, e: SourceEvent) {
        if let SourceEvent::DeviceLost { kind, device_id } = e
            && kind == DeviceKind::Mic
            && device_id == self.device
            && !self.lost.swap(true, Ordering::AcqRel)
        {
            (self.on_lost)();
        }
    }
}

struct Writing {
    dir: PathBuf,
    writers: Arc<dyn WriterFactory>,
    device: Option<DeviceInfo>,
    tuning: Tuning,
    started: Arc<Mutex<Option<std::result::Result<(), String>>>>,
    out: Option<Open>,
}

struct Open {
    w: Box<dyn TrackWriter>,
    fill: GapFiller,
    voice: VoiceFile,
}

impl Writing {
    fn run(mut self, rx: &Receiver<Msg>) -> std::result::Result<VoiceFile, String> {
        let mut end = None;
        while let Ok(m) = rx.recv() {
            match m {
                Msg::Audio(a) => {
                    if self.out.is_none() {
                        let opened = self.open(&a);
                        *self.started.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(opened.clone());
                        opened?;
                    }
                    self.append(&a);
                }
                Msg::Finish(at) => {
                    end = Some(at);
                    break;
                }
            }
        }
        self.finish(end)
    }

    fn open(&mut self, a: &AudioBuffer) -> std::result::Result<(), String> {
        let voice = VoiceFile {
            file: format!("voice.{}", self.writers.extension()),
            first_host_ns: a.pts.0,
            sample_rate: a.sample_rate,
            channels: a.channels,
            duration_ns: None,
            device: self.device.clone(),
        };
        let spec = AudioWriterSpec {
            sample_rate: a.sample_rate,
            channels: a.channels,
            bitrate: AudioWriterSpec::aac_bitrate(a.sample_rate, a.channels),
            fragment_interval_s: self.tuning.fragment_interval_s,
        };
        let w = self
            .writers
            .audio(&self.dir.join(&voice.file), &spec)
            .map_err(|e| e.to_string())?;
        voice.save(&self.dir).map_err(|e| e.to_string())?;
        self.out = Some(Open {
            w,
            fill: GapFiller::new(a.sample_rate, self.tuning.gap_threshold_ns),
            voice,
        });
        Ok(())
    }

    fn append(&mut self, a: &AudioBuffer) {
        let Some(o) = self.out.as_mut() else { return };
        let step = o.fill.plan(a.pts.0, a.frames);
        if step.silence_frames > 0 {
            if !write(|| {
                o.w.append_silence(step.silence_file_ns, step.silence_frames)
            }) {
                return;
            }
            o.fill.commit_silence(step.silence_frames);
        }
        if step.drop || write(|| o.w.append_audio(a, step.buffer_file_ns, step.skip_frames)) {
            o.fill.commit_buffer(&step);
        }
    }

    fn finish(self, end: Option<i64>) -> std::result::Result<VoiceFile, String> {
        let Some(mut o) = self.out else {
            return Err("the microphone delivered no sound".into());
        };
        let (Some(first), Some(written)) = (o.fill.anchor(), o.fill.expected_host()) else {
            return Err("the microphone delivered no sound".into());
        };
        let mut end = end.unwrap_or(written).max(first);
        let missing = ns_to_frames(end - written, o.fill.rate());
        if missing > 0 {
            let frames = u32::try_from(missing).unwrap_or(u32::MAX);
            if !write(|| o.w.append_silence(written - first, frames)) {
                end = written;
            }
        }
        let done = o.w.finish(Some(end - first)).map_err(|e| e.to_string())?;
        o.voice.duration_ns = done.duration_ns.or(Some(end - first));
        o.voice.save(&self.dir).map_err(|e| e.to_string())?;
        Ok(o.voice)
    }
}

fn write(mut f: impl FnMut() -> sc_platform::Result<Append>) -> bool {
    let deadline = Instant::now() + Duration::from_millis(20);
    loop {
        match f() {
            Ok(Append::Written) => return true,
            Ok(Append::NotReady) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(Append::NotReady) => return false,
            Err(e) => {
                tracing::warn!("voice-over: {e}");
                return false;
            }
        }
    }
}

/// A microphone being recorded into `dir`, which holds the sound file and its [`VoiceFile`] note
/// from the first sound on, so one cut off by a crash can still be added.
pub struct VoiceRecorder {
    stream: Option<Box<dyn DeviceStream>>,
    tx: SyncSender<Msg>,
    writer: Option<JoinHandle<std::result::Result<VoiceFile, String>>>,
    platform: Arc<dyn Platform>,
    dir: PathBuf,
}

impl VoiceRecorder {
    /// Returns once the microphone delivers. `on_lost` runs if it is unplugged later.
    pub fn start(
        platform: Arc<dyn Platform>,
        dir: &Path,
        mic: &str,
        on_lost: impl Fn() + Send + Sync + 'static,
    ) -> Result<VoiceRecorder> {
        std::fs::create_dir_all(dir).map_err(|e| Error::State(format!("create folder: {e}")))?;
        let device = platform
            .mic()
            .devices()
            .unwrap_or_default()
            .into_iter()
            .find(|d| d.id == mic)
            .map(|d| DeviceInfo {
                name: d.name,
                unique_id: d.id,
                model_id: None,
                format: None,
                extra: Extra::new(),
            });
        let (tx, rx) = sync_channel(QUEUE);
        let started = Arc::new(Mutex::new(None));
        let writing = Writing {
            dir: dir.to_path_buf(),
            writers: platform.writers(),
            device,
            tuning: Tuning::default(),
            started: started.clone(),
            out: None,
        };
        let writer = std::thread::Builder::new()
            .name("sc-voice-over".into())
            .spawn(move || writing.run(&rx))
            .map_err(|e| Error::State(format!("start a thread: {e}")))?;
        let mut rec = VoiceRecorder {
            stream: None,
            tx: tx.clone(),
            writer: Some(writer),
            platform: platform.clone(),
            dir: dir.to_path_buf(),
        };
        let sink = Arc::new(MicSink {
            tx,
            lost: Arc::new(AtomicBool::new(false)),
            device: mic.to_string(),
            on_lost: Box::new(on_lost),
        });
        rec.stream = Some(platform.mic().start(mic, sink)?);
        let deadline = Instant::now() + FIRST_SOUND;
        loop {
            let state = started
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            match state {
                Some(Ok(())) => return Ok(rec),
                Some(Err(e)) => return Err(Error::State(e)),
                None if Instant::now() >= deadline => {
                    return Err(Error::State("the microphone delivered no sound".into()));
                }
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    pub fn stop(mut self) -> Result<VoiceFile> {
        self.end()
            .unwrap_or_else(|| Err("already stopped".into()))
            .map_err(Error::State)
    }

    /// Stops and deletes what was recorded.
    pub fn discard(mut self) {
        let _ = self.end();
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    fn end(&mut self) -> Option<std::result::Result<VoiceFile, String>> {
        let writer = self.writer.take()?;
        let at = self.platform.host_now().0;
        if let Some(s) = self.stream.take()
            && let Err(e) = s.stop()
        {
            tracing::warn!("voice-over: stop the microphone: {e}");
        }
        let _ = self.tx.send(Msg::Finish(at));
        Some(
            writer
                .join()
                .unwrap_or_else(|_| Err("the recording failed".into())),
        )
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        let _ = self.end();
    }
}
