//! Sound from outside a project as a file it can take in: any sound file this system plays, for
//! music (ADR-122), or the edited sound of another recording (ADR-124).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sc_core::project::ProjectV1;
use sc_core::sounds::{MIN_SOUND_NS, VoiceFile};
use sc_core::time::HostTime;
use sc_platform::{
    Append, AudioBuffer, AudioData, AudioWriterSpec, Decoder, Error, Result, TrackWriter,
    WriterFactory,
};
use sc_player::audio::{TimelineAudio, has_audio};

use crate::audio::mix_samples;
use crate::job::CANCELED;
use crate::recipe::{MIX_CHANNELS, MIX_RATE};

/// The endings of the files [`from_file`] can read here.
#[cfg(target_vendor = "apple")]
pub const TYPES: &[&str] = &[
    "mp3", "m4a", "aac", "wav", "aif", "aiff", "caf", "flac", "mp4", "mov", "m4v",
];
#[cfg(not(target_vendor = "apple"))]
pub const TYPES: &[&str] = &[
    "mp3", "m4a", "aac", "wav", "aif", "aiff", "flac", "ogg", "opus", "mp4", "mov", "m4v", "mkv",
    "webm",
];

const BLOCK_FRAMES: usize = 4800;
const MAX_FRAMES: u64 = 6 * 60 * 60 * MIX_RATE as u64;
const WRITER_WAIT: Duration = Duration::from_secs(20);

/// Writes the sound of `src` into the folder `out`.
pub fn from_file(
    decoder: &dyn Decoder,
    writers: &dyn WriterFactory,
    src: &Path,
    out: &Path,
    cancel: &AtomicBool,
) -> Result<VoiceFile> {
    let unreadable = |e: Error| {
        tracing::info!(file = %src.display(), "sound: {e}");
        Error::Other("There is no sound in this file that can be read.".into())
    };
    let mut r = decoder
        .open_audio(src, MIX_RATE, MIX_CHANNELS)
        .map_err(unreadable)?;
    write(writers, out, cancel, |buf| r.read(buf).map_err(unreadable))
}

/// Writes a sound effect into the folder `out`.
pub fn from_effect(writers: &dyn WriterFactory, id: &str, out: &Path) -> Result<VoiceFile> {
    const _: () = assert!(sc_core::sfx::RATE == MIX_RATE);
    let mut v = sc_core::sfx::make(id)
        .ok_or_else(|| Error::Other(format!("There is no sound effect {id:?}.")))?;
    let least = (MIN_SOUND_NS * i64::from(MIX_RATE) / 1_000_000_000) as usize;
    v.resize(v.len().max(least), 0.0);
    from_samples(writers, &v, out, &AtomicBool::new(false))
}

/// Writes one channel of sound at [`MIX_RATE`] into the folder `out`.
pub fn from_samples(
    writers: &dyn WriterFactory,
    samples: &[f32],
    out: &Path,
    cancel: &AtomicBool,
) -> Result<VoiceFile> {
    let ch = usize::from(MIX_CHANNELS);
    let mut left = samples;
    write(writers, out, cancel, |buf| {
        let (now, rest) = left.split_at(left.len().min(buf.len() / ch));
        for (to, v) in buf.chunks_exact_mut(ch).zip(now) {
            to.fill(*v);
        }
        left = rest;
        Ok(now.len() * ch)
    })
}

/// Writes the sound of the recording in `dir`, as its edit plays it, into the folder `out`.
pub fn from_recording(
    decoder: Arc<dyn Decoder>,
    writers: &dyn WriterFactory,
    dir: &Path,
    out: &Path,
    cancel: &AtomicBool,
) -> Result<VoiceFile> {
    let mut project = ProjectV1::load(dir)?;
    project.fades = Default::default();
    if !has_audio(&project) {
        return Err(Error::Other("That recording has no sound.".into()));
    }
    let doc = sc_player::timeline_doc(&project);
    let canceled = || cancel.load(Ordering::Relaxed);
    sc_player::voice::prepare_unless(&project, dir, &decoder, &doc, &canceled)?;
    let ms = u64::try_from(doc.duration() / 1_000_000).unwrap_or(0);
    let mut left = usize::try_from(mix_samples(1000, ms)).unwrap_or(0) * usize::from(MIX_CHANNELS);
    let mut mix = TimelineAudio::new(Arc::new(project), dir, decoder, doc, MIX_RATE);
    write(writers, out, cancel, |buf| {
        let n = buf.len().min(left);
        mix.read(&mut buf[..n])?;
        left -= n;
        Ok(n)
    })
}

/// `read` fills what it can and says how many samples; none is the end.
fn write(
    writers: &dyn WriterFactory,
    out: &Path,
    cancel: &AtomicBool,
    mut read: impl FnMut(&mut [f32]) -> Result<usize>,
) -> Result<VoiceFile> {
    std::fs::create_dir_all(out)
        .map_err(|e| Error::Other(format!("create {}: {e}", out.display())))?;
    let file = format!("sound.{}", writers.extension());
    let spec = AudioWriterSpec {
        sample_rate: MIX_RATE,
        channels: MIX_CHANNELS,
        bitrate: AudioWriterSpec::aac_bitrate(MIX_RATE, MIX_CHANNELS),
        fragment_interval_s: 10.0,
    };
    let mut w = writers.audio(&out.join(&file), &spec)?;
    let ch = usize::from(MIX_CHANNELS);
    let ns = |frames: u64| (frames * 1_000_000_000 / u64::from(MIX_RATE)) as i64;
    let mut buf = vec![0f32; BLOCK_FRAMES * ch];
    let mut frames = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Other(CANCELED.into()));
        }
        let n = read(&mut buf)? / ch;
        if n == 0 {
            break;
        }
        let a = AudioBuffer {
            pts: HostTime(ns(frames)),
            sample_rate: MIX_RATE,
            channels: MIX_CHANNELS,
            frames: n as u32,
            data: AudioData::F32Interleaved(buf[..n * ch].to_vec().into()),
        };
        append(w.as_mut(), &a, ns(frames))?;
        frames += n as u64;
        if frames > MAX_FRAMES {
            return Err(Error::Other("A sound can be 6 hours long at most.".into()));
        }
    }
    let len = ns(frames);
    if len < MIN_SOUND_NS {
        return Err(Error::Other("There is no sound in this file.".into()));
    }
    w.finish(Some(len))?;
    Ok(VoiceFile {
        file,
        first_host_ns: 0,
        sample_rate: MIX_RATE,
        channels: MIX_CHANNELS,
        duration_ns: Some(len),
        device: None,
    })
}

fn append(w: &mut dyn TrackWriter, a: &AudioBuffer, at: i64) -> Result<()> {
    until_taken(|| w.append_audio(a, at, 0))
}

/// Tries again while the writer is busy.
pub(crate) fn until_taken(mut give: impl FnMut() -> Result<Append>) -> Result<()> {
    let deadline = Instant::now() + WRITER_WAIT;
    while give()? == Append::NotReady {
        if Instant::now() >= deadline {
            return Err(Error::Other("The file could not be written.".into()));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}
