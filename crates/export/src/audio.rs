//! Mixes every audio track to one WAV for the export.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sc_core::project::ProjectV1;
use sc_helpers::wav::{WavFormat, WavWriter};
use sc_platform::{Decoder, Error, Result};

use sc_player::audio::{TimelineAudio, has_audio};

use crate::recipe::{MIX_CHANNELS, MIX_RATE};

const BLOCK_FRAMES: usize = 4800;

/// `floor(frames·48000/fps)`: frame N ends at sample `floor((N+1)·48000/fps)`.
pub fn mix_samples(fps: u32, frames: u64) -> u64 {
    if fps == 0 {
        return 0;
    }
    let n = u128::from(frames) * u128::from(MIX_RATE) / u128::from(fps);
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// The edited timeline's mix (track gains, clip mute and speed, cut fades), 48 kHz stereo f32. `false` = the project has no
/// audio tracks and no WAV was written.
pub fn mix_to_wav(
    project: &ProjectV1,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    fps: u32,
    frames: u64,
    wav: &Path,
) -> Result<bool> {
    mix_to_wav_cancelable(
        project,
        dir,
        decoder,
        (0, mix_samples(fps, frames)),
        wav,
        &AtomicBool::new(false),
    )
}

/// `samples` of the mix from timeline time `start_ns`.
pub(crate) fn mix_to_wav_cancelable(
    project: &ProjectV1,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    (start_ns, samples): (i64, u64),
    wav: &Path,
    cancel: &AtomicBool,
) -> Result<bool> {
    if !has_audio(project) {
        return Ok(false);
    }
    let doc = sc_player::timeline_doc(project);
    let canceled = || cancel.load(Ordering::Relaxed);
    sc_player::voice::prepare_unless(project, dir, &decoder, &doc, &canceled)?;
    let mut tl = TimelineAudio::new(Arc::new(project.clone()), dir, decoder, doc, MIX_RATE);
    tl.seek(start_ns);
    let mut w = WavWriter::create(wav, MIX_RATE, MIX_CHANNELS, WavFormat::F32)
        .map_err(|e| Error::Other(format!("sc_export: mix wav: {e}")))?;
    let ch = usize::from(MIX_CHANNELS);
    let mut mix = vec![0f32; BLOCK_FRAMES * ch];
    let mut left = samples;
    while left > 0 {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Other("sc_export: audio mix canceled".into()));
        }
        let n = usize::try_from(left)
            .unwrap_or(usize::MAX)
            .min(BLOCK_FRAMES)
            * ch;
        tl.read(&mut mix[..n])?;
        w.write_f32(&mix[..n])
            .map_err(|e| Error::Other(format!("sc_export: mix wav: {e}")))?;
        left -= (n / ch) as u64;
    }
    w.finish()
        .map_err(|e| Error::Other(format!("sc_export: mix wav: {e}")))?;
    Ok(true)
}
