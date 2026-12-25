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
use crate::session::append::{LIVE_WAIT, TAIL_WAIT, append_retry, append_silence};
use crate::session::convert::{Fit, mic_channels};
use crate::session::gapfill::GapFiller;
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
    fit: Fit,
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
        let channels = mic_channels(a.channels);
        let voice = VoiceFile {
            file: format!("voice.{}", self.writers.extension()),
            first_host_ns: a.pts.0,
            sample_rate: a.sample_rate,
            channels,
            duration_ns: None,
            device: self.device.clone(),
        };
        let spec = AudioWriterSpec {
            sample_rate: a.sample_rate,
            channels,
            bitrate: AudioWriterSpec::aac_bitrate(a.sample_rate, channels),
            fragment_interval_s: self.tuning.fragment_interval_s,
        };
        let w = self
            .writers
            .audio(&self.dir.join(&voice.file), &spec)
            .map_err(|e| e.to_string())?;
        voice.save(&self.dir).map_err(|e| e.to_string())?;
        self.out = Some(Open {
            w,
            fit: Fit::new(a.sample_rate, channels, true),
            fill: GapFiller::new(a.sample_rate, self.tuning.gap_threshold_ns),
            voice,
        });
        Ok(())
    }

    fn append(&mut self, a: &AudioBuffer) {
        let Some(o) = self.out.as_mut() else { return };
        let a = match o.fit.fit(a) {
            Ok(Some(b)) => b,
            Ok(None) => return,
            Err(e) => return tracing::warn!("voice-over: {e}"),
        };
        let step = o.fill.plan(a.pts.0, a.frames);
        let silence = u64::from(step.silence_frames);
        if !written(append_silence(
            o.w.as_mut(),
            &mut o.fill,
            silence,
            LIVE_WAIT,
        )) {
            return;
        }
        if step.drop
            || written(append_retry(o.w.as_mut(), LIVE_WAIT, |w| {
                w.append_audio(&a, step.buffer_file_ns, step.skip_frames)
            }))
        {
            o.fill.commit_buffer(&step);
        }
    }

    fn finish(self, end: Option<i64>) -> std::result::Result<VoiceFile, String> {
        let Some(mut o) = self.out else {
            return Err("the microphone delivered no sound".into());
        };
        let (Some(first), Some(so_far)) = (o.fill.anchor(), o.fill.expected_host()) else {
            return Err("the microphone delivered no sound".into());
        };
        let mut end = end.unwrap_or(so_far).max(first);
        let missing = o.fill.missing(end);
        if !written(append_silence(
            o.w.as_mut(),
            &mut o.fill,
            missing,
            TAIL_WAIT,
        )) {
            end = o.fill.expected_host().unwrap_or(so_far);
        }
        let done = o.w.finish(Some(end - first)).map_err(|e| e.to_string())?;
        o.voice.duration_ns = done.duration_ns.or(Some(end - first));
        o.voice.save(&self.dir).map_err(|e| e.to_string())?;
        Ok(o.voice)
    }
}

fn written(r: sc_platform::Result<Append>) -> bool {
    match r {
        Ok(a) => a == Append::Written,
        Err(e) => {
            tracing::warn!("voice-over: {e}");
            false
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::append::tests::{Tape, TapeWriter};
    use sc_geometry::SizePx;
    use sc_platform::{AudioData, HostTime, VideoCodec, VideoWriterSpec};

    struct Tapes(Arc<Mutex<Tape>>);

    impl WriterFactory for Tapes {
        fn extension(&self) -> &'static str {
            "tape"
        }
        fn video(
            &self,
            _: &Path,
            _: &VideoWriterSpec,
        ) -> sc_platform::Result<Box<dyn TrackWriter>> {
            Err(sc_platform::Error::Unsupported("video"))
        }
        fn audio(
            &self,
            _: &Path,
            _: &AudioWriterSpec,
        ) -> sc_platform::Result<Box<dyn TrackWriter>> {
            Ok(Box::new(TapeWriter {
                tape: self.0.clone(),
                refused: 0,
            }))
        }
        fn encode_benchmark(
            &self,
            _: SizePx,
            _: u32,
            _: u32,
            _: VideoCodec,
        ) -> sc_platform::Result<f64> {
            Err(sc_platform::Error::Unsupported("benchmark"))
        }
    }

    fn third_input(at_ns: i64) -> AudioBuffer {
        AudioBuffer {
            pts: HostTime(at_ns),
            sample_rate: 48_000,
            channels: 4,
            frames: 480,
            data: AudioData::F32Interleaved([0.0, 0.0, 0.5, 0.0].repeat(480).into()),
        }
    }

    #[test]
    fn any_input_is_heard_and_an_hour_without_sound_is_written_in_pieces() {
        let dir = std::env::temp_dir().join(format!("sc-voice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let tape = Arc::new(Mutex::new(Tape::default()));
        let mut w = Writing {
            dir: dir.clone(),
            writers: Arc::new(Tapes(tape.clone())),
            device: None,
            tuning: Tuning::default(),
            started: Arc::default(),
            out: None,
        };
        const HOUR: i64 = 3_600_000_000_000;
        let first = third_input(1_000);
        w.open(&first).expect("open");
        w.append(&first);
        w.append(&third_input(1_000 + HOUR));
        let v = w.finish(Some(1_000 + 2 * HOUR)).expect("finish");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!((v.channels, v.duration_ns), (1, Some(2 * HOUR)));
        let t = tape.lock().expect("tape");
        assert_eq!((t.sound.len(), t.end), (2, Some(2 * HOUR)));
        for a in &t.sound {
            assert_eq!(a.channels, 1);
            assert!(a.data.samples().expect("samples").iter().all(|s| *s == 0.5));
        }
        assert!(t.silence.iter().all(|(_, frames)| *frames <= 4 * 48_000));
        let silence: u64 = t.silence.iter().map(|(_, n)| u64::from(*n)).sum();
        assert_eq!(silence, 2 * 3_600 * 48_000 - 2 * 480);
    }
}
