//! Microphones and system audio through cpal. System audio opens an input stream on the
//! default output device: WASAPI loopback on Windows, a PipeWire sink capture on Linux.

use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Data, SampleFormat};
use sc_core::project::SystemAudioMode;
use sc_platform::{
    AppRef, AudioBuffer, AudioData, AudioSource, AudioTrackKind, CaptureDevice, DeviceKind,
    DeviceStream, Error, FrameSink, HostTime, Result, SourceEvent, SystemAudioSource,
    SystemAudioStream, WindowId,
};

pub type Clock = fn() -> HostTime;

pub const DEFAULT_DEVICE: &str = "default";

fn host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    if let Ok(h) = cpal::host_from_id(cpal::HostId::PipeWire) {
        return h;
    }
    cpal::default_host()
}

fn device_id(d: &cpal::Device) -> String {
    d.id()
        .map(|i| i.to_string())
        .unwrap_or_else(|_| d.to_string())
}

fn device_name(d: &cpal::Device) -> String {
    d.description()
        .map(|desc| desc.name().to_string())
        .unwrap_or_else(|_| d.to_string())
}

fn is_mic(d: &cpal::Device) -> bool {
    d.description()
        .map(|desc| desc.direction() == cpal::DeviceDirection::Input)
        .unwrap_or_else(|_| d.supports_input())
}

pub fn mic_devices() -> Result<Vec<CaptureDevice>> {
    let host = host();
    let default = host.default_input_device().map(|d| device_id(&d));
    let devices = host
        .input_devices()
        .map_err(|e| Error::Other(format!("list microphones: {e}")))?;
    Ok(devices
        .filter(is_mic)
        .map(|d| {
            let id = device_id(&d);
            CaptureDevice {
                is_default: default.as_deref() == Some(id.as_str()),
                name: device_name(&d),
                id,
                model_id: None,
                kind_hint: None,
                unavailable: None,
            }
        })
        .collect())
}

fn find_input(id: &str) -> Result<cpal::Device> {
    let host = host();
    if id == DEFAULT_DEVICE || id.is_empty() {
        return host
            .default_input_device()
            .ok_or_else(|| Error::NotFound("no default microphone".into()));
    }
    host.input_devices()
        .map_err(|e| Error::Other(format!("list microphones: {e}")))?
        .find(|d| device_id(d) == id)
        .ok_or_else(|| Error::NotFound(format!("microphone {id}")))
}

fn to_f32(data: &Data) -> Option<Arc<[f32]>> {
    Some(match data.sample_format() {
        SampleFormat::F32 => Arc::from(data.as_slice::<f32>()?),
        SampleFormat::F64 => data.as_slice::<f64>()?.iter().map(|v| *v as f32).collect(),
        SampleFormat::I16 => data
            .as_slice::<i16>()?
            .iter()
            .map(|v| f32::from(*v) / 32_768.0)
            .collect(),
        SampleFormat::I32 => data
            .as_slice::<i32>()?
            .iter()
            .map(|v| *v as f32 / 2_147_483_648.0)
            .collect(),
        SampleFormat::U16 => data
            .as_slice::<u16>()?
            .iter()
            .map(|v| (f32::from(*v) - 32_768.0) / 32_768.0)
            .collect(),
        SampleFormat::U8 => data
            .as_slice::<u8>()?
            .iter()
            .map(|v| (f32::from(*v) - 128.0) / 128.0)
            .collect(),
        SampleFormat::I8 => data
            .as_slice::<i8>()?
            .iter()
            .map(|v| f32::from(*v) / 128.0)
            .collect(),
        _ => return None,
    })
}

/// Reports from a stream that keeps running: a moment of sound was lost at most.
fn goes_on(e: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    matches!(e, Xrun | DeviceChanged | RealtimeDenied)
}

enum Wake {
    Stop,
    /// `opened` counts the streams: a late report of one that was let go says nothing.
    Failed {
        opened: u32,
        error: String,
    },
}

/// What to do with a stream that failed.
#[derive(Clone, Copy, PartialEq)]
enum Failed {
    Report,
    /// Report only when that keeps failing.
    OpenAgain {
        every: Duration,
    },
}

const REOPEN: Failed = Failed::OpenAgain {
    every: Duration::from_millis(500),
};
const TRIES_BEFORE_REPORT: u32 = 4;
/// A stream that ran this long worked.
const WORKED: Duration = Duration::from_secs(5);

/// Holds `stream` until stopped.
fn keep<S>(
    stream: S,
    wakes: &mpsc::Receiver<Wake>,
    then: Failed,
    mut open: impl FnMut(u32) -> Result<S>,
    on_error: impl Fn(String),
) {
    let mut held = Some(stream);
    let (mut opened, mut since) = (0, Instant::now());
    let mut tries = 0;
    while let Ok(wake) = wakes.recv() {
        let mut why = match wake {
            Wake::Stop => return,
            Wake::Failed { opened: n, .. } if n != opened => continue,
            Wake::Failed { error, .. } => error,
        };
        let Failed::OpenAgain { every } = then else {
            on_error(why);
            continue;
        };
        drop(held.take());
        if since.elapsed() >= WORKED {
            tries = 0;
        }
        held = loop {
            tracing::warn!(tries, "a sound stream failed, opening it again: {why}");
            if tries == TRIES_BEFORE_REPORT {
                on_error(why.clone());
            }
            if tries > 0 && stopped_within(wakes, every) {
                return;
            }
            tries += 1;
            opened += 1;
            match open(opened) {
                Ok(s) => break Some(s),
                Err(e) => why = e.to_string(),
            }
        };
        since = Instant::now();
    }
}

fn stopped_within(wakes: &mpsc::Receiver<Wake>, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    loop {
        match wakes.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Wake::Failed { .. }) => {}
            Ok(Wake::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return true,
            Err(mpsc::RecvTimeoutError::Timeout) => return false,
        }
    }
}

struct Running {
    stop: mpsc::Sender<Wake>,
    thread: Option<std::thread::JoinHandle<()>>,
    format: String,
}

impl Running {
    fn stop(mut self) {
        let _ = self.stop.send(Wake::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.stop.send(Wake::Stop);
    }
}

type Deliver = Arc<dyn Fn(AudioBuffer) + Send + Sync>;

/// Builds and plays the stream on its own thread (a cpal stream is not `Send` everywhere) and
/// keeps it until stopped.
fn run(
    label: &'static str,
    open: impl Fn() -> Result<cpal::Device> + Send + 'static,
    clock: Clock,
    deliver: Deliver,
    then: Failed,
    on_error: impl Fn(String) + Send + 'static,
) -> Result<Running> {
    let (ready_tx, ready_rx) = mpsc::channel::<Result<String>>();
    let (stop_tx, wakes) = mpsc::channel::<Wake>();
    let failed_tx = stop_tx.clone();
    let thread = std::thread::Builder::new()
        .name(format!("audio-{label}"))
        .spawn(move || {
            let build = |opened: u32| -> Result<(cpal::Stream, String)> {
                let device = open()?;
                let cfg = device
                    .default_input_config()
                    .or_else(|_| device.default_output_config())
                    .map_err(|e| Error::Other(format!("{label}: no input format: {e}")))?;
                let format = cfg.sample_format();
                let config: cpal::StreamConfig = cfg.into();
                let rate = config.sample_rate;
                let channels = config.channels.max(1);
                let deliver = deliver.clone();
                let failed = failed_tx.clone();
                let stream = device
                    .build_input_stream_raw(
                        config,
                        format,
                        move |data: &Data, _| {
                            let Some(samples) = to_f32(data) else {
                                return;
                            };
                            let frames = (samples.len() / usize::from(channels)) as u32;
                            let dur = i64::from(frames) * 1_000_000_000 / i64::from(rate.max(1));
                            deliver(AudioBuffer {
                                pts: HostTime(clock().0 - dur),
                                sample_rate: rate,
                                channels,
                                frames,
                                data: AudioData::F32Interleaved(samples),
                            });
                        },
                        move |e| {
                            if goes_on(e.kind()) {
                                tracing::warn!("{label}: {e}");
                            } else {
                                let error = e.to_string();
                                let _ = failed.send(Wake::Failed { opened, error });
                            }
                        },
                        None,
                    )
                    .map_err(|e| Error::Other(format!("{label}: open stream: {e}")))?;
                stream
                    .play()
                    .map_err(|e| Error::Other(format!("{label}: start: {e}")))?;
                Ok((
                    stream,
                    format!(
                        "{} {rate} Hz {channels} ch {format:?}",
                        device_name(&device)
                    ),
                ))
            };
            match build(0) {
                Ok((stream, format)) => {
                    let _ = ready_tx.send(Ok(format));
                    let again = |opened| {
                        let (stream, format) = build(opened)?;
                        tracing::info!("{label}: goes on with {format}");
                        Ok(stream)
                    };
                    keep(stream, &wakes, then, again, on_error);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })?;
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(format)) => Ok(Running {
            stop: stop_tx,
            thread: Some(thread),
            format,
        }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            let _ = stop_tx.send(Wake::Stop);
            Err(Error::Timeout(format!("{label}: the stream did not start")))
        }
    }
}

pub struct AudioStream(Option<Running>);

impl DeviceStream for AudioStream {
    fn format(&self) -> String {
        self.0
            .as_ref()
            .map(|r| r.format.clone())
            .unwrap_or_default()
    }

    fn stop(mut self: Box<Self>) -> Result<()> {
        if let Some(r) = self.0.take() {
            r.stop();
        }
        Ok(())
    }
}

impl SystemAudioStream for AudioStream {
    fn follow_app(&self, app: Option<&AppRef>) -> Result<()> {
        match app {
            None => Ok(()),
            Some(_) => Err(Error::Unsupported("system audio from one app")),
        }
    }

    fn stop(mut self: Box<Self>) -> Result<()> {
        if let Some(r) = self.0.take() {
            r.stop();
        }
        Ok(())
    }
}

pub struct CpalMic {
    pub clock: Clock,
}

impl AudioSource for CpalMic {
    fn devices(&self) -> Result<Vec<CaptureDevice>> {
        mic_devices()
    }

    fn start(&self, device_id: &str, sink: Arc<dyn FrameSink>) -> Result<Box<dyn DeviceStream>> {
        let id = device_id.to_string();
        let s = sink.clone();
        let lost = id.clone();
        let running = run(
            "mic",
            move || find_input(&id),
            self.clock,
            Arc::new(move |b| s.on_audio(AudioTrackKind::Mic, b)),
            Failed::Report,
            move |e| {
                tracing::warn!("microphone: {e}");
                sink.on_event(SourceEvent::DeviceLost {
                    kind: DeviceKind::Mic,
                    device_id: lost.clone(),
                });
            },
        )?;
        Ok(Box::new(AudioStream(Some(running))))
    }

    fn show_mic_modes(&self) -> Result<()> {
        Err(Error::Unsupported("microphone modes"))
    }
}

pub struct CpalSystemAudio {
    pub clock: Clock,
}

impl SystemAudioSource for CpalSystemAudio {
    fn start(
        &self,
        mode: SystemAudioMode,
        _exclude: &[WindowId],
        sink: Arc<dyn FrameSink>,
    ) -> Result<Box<dyn SystemAudioStream>> {
        if mode == SystemAudioMode::Off {
            return Err(Error::Other("system audio is off".into()));
        }
        let s = sink.clone();
        let running = run(
            "system",
            || {
                host()
                    .default_output_device()
                    .ok_or_else(|| Error::NotFound("no output device to capture".into()))
            },
            self.clock,
            Arc::new(move |b| s.on_audio(AudioTrackKind::SystemAudio, b)),
            REOPEN,
            move |error| sink.on_event(SourceEvent::SystemAudioLost { error }),
        )?;
        Ok(Box::new(AudioStream(Some(running))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Log(Mutex<Vec<String>>);

    impl Log {
        fn add(&self, s: impl Into<String>) {
            self.0.lock().expect("log").push(s.into());
        }

        fn wait(&self, n: usize) -> Vec<String> {
            for _ in 0..500 {
                let v = self.0.lock().expect("log").clone();
                if v.len() >= n {
                    return v;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("{:?}", self.0.lock());
        }
    }

    struct Fake(u32, Arc<Log>);

    impl Drop for Fake {
        fn drop(&mut self) {
            self.1.add(format!("closed {}", self.0));
        }
    }

    /// Holds stream 0 on a thread; opening works from the `works`th try on.
    fn held(then: Failed, works: u32) -> (mpsc::Sender<Wake>, Arc<Log>) {
        let (tx, rx) = mpsc::channel();
        let log = Arc::new(Log::default());
        let l = log.clone();
        std::thread::spawn(move || {
            let open = |n| {
                if n < works {
                    return Err(Error::NotFound(format!("no output {n}")));
                }
                l.add(format!("open {n}"));
                Ok(Fake(n, l.clone()))
            };
            keep(Fake(0, l.clone()), &rx, then, open, |e| {
                l.add(format!("told {e}"));
            });
            l.add("ended");
        });
        (tx, log)
    }

    fn failed(opened: u32) -> Wake {
        Wake::Failed {
            opened,
            error: "changed".into(),
        }
    }

    const SOON: Failed = Failed::OpenAgain {
        every: Duration::from_millis(5),
    };

    #[test]
    fn a_failed_stream_is_opened_again_once_per_failure() {
        let (tx, log) = held(SOON, 1);
        for _ in 0..3 {
            tx.send(failed(0)).expect("send");
        }
        assert_eq!(log.wait(2), ["closed 0", "open 1"]);
        tx.send(failed(1)).expect("send");
        assert_eq!(log.wait(4)[2..], ["closed 1", "open 2"]);
        tx.send(Wake::Stop).expect("send");
        assert_eq!(log.wait(6)[4..], ["closed 2", "ended"]);
    }

    #[test]
    fn one_that_cannot_be_opened_is_told_once_and_goes_on_later() {
        let (tx, log) = held(SOON, 9);
        tx.send(failed(0)).expect("send");
        let all = log.wait(3);
        assert_eq!((all[0].as_str(), all[2].as_str()), ("closed 0", "open 9"));
        assert!(all[1].starts_with("told ") && all[1].contains("no output 4"));
    }

    #[test]
    fn stopping_ends_the_tries() {
        let (tx, log) = held(SOON, u32::MAX);
        tx.send(failed(0)).expect("send");
        log.wait(2);
        tx.send(Wake::Stop).expect("send");
        assert_eq!(log.wait(3)[2], "ended");
    }

    #[test]
    fn a_microphone_is_told_and_kept() {
        let (tx, log) = held(Failed::Report, 1);
        tx.send(failed(0)).expect("send");
        assert_eq!(log.wait(1), ["told changed"]);
        tx.send(Wake::Stop).expect("send");
        assert_eq!(log.wait(3)[1..], ["closed 0", "ended"]);
    }
}
