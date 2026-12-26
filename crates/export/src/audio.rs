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

/// `samples` of the edited timeline's mix (track gains, clip mute and speed, cut fades) from
/// timeline time `start_ns`, 48 kHz stereo f32; with `only`, just those tracks as they sound in
/// it. `false` = the project has no audio tracks and no WAV was written.
pub fn mix_to_wav(
    project: &ProjectV1,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    (start_ns, samples): (i64, u64),
    only: Option<&[String]>,
    wav: &Path,
    cancel: &AtomicBool,
) -> Result<bool> {
    if !has_audio(project) {
        return Ok(false);
    }
    let mut doc = sc_player::timeline_doc(project);
    if only.is_some() {
        doc.fades = Default::default();
    }
    let canceled = || cancel.load(Ordering::Relaxed);
    sc_player::voice::prepare_unless(project, dir, &decoder, &doc, &canceled)?;
    let project = Arc::new(project.clone());
    let only = only.map(<[String]>::to_vec);
    let mut tl = TimelineAudio::with_tracks(project, dir, decoder, doc, MIX_RATE, only);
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
