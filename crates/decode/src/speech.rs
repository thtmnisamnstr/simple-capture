//! The sound a speech recognizer reads for captions (G.7): one track kind in recording time,
//! 16 kHz mono 16-bit, at `sc_core::captions::wav_path`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::captions::{track_name, wav_path};
use sc_core::project::{ProjectV1, TrackKind};
use sc_helpers::wav::{WavFormat, WavWriter};
use sc_platform::Decoder;

use crate::TrackAudio;

pub const SAMPLE_RATE: u32 = 16_000;
/// A WAV's sizes are 32-bit: about 37 hours at 16 kHz mono 16-bit.
const MAX_WAV_DATA: u64 = u32::MAX as u64 - 64;

/// Every `track` of the recording that is not a camera take's, mixed, from recording time 0 to
/// `len_ns` (G.7 and trap 32: one track in recording time, never the timeline mix).
pub fn write_wav(
    decoder: Arc<dyn Decoder>,
    dir: &Path,
    project: &ProjectV1,
    track: TrackKind,
    len_ns: i64,
) -> Result<PathBuf, String> {
    let ids: Vec<&str> = project
        .recording
        .tracks
        .iter()
        .filter(|t| t.kind == track && t.take.is_none())
        .map(|t| t.id.as_str())
        .collect();
    if ids.is_empty() {
        return Err(format!(
            "This recording has no {} track.",
            track_name(track)
        ));
    }
    let frames = u64::try_from(i128::from(len_ns.max(0)) * i128::from(SAMPLE_RATE) / 1_000_000_000)
        .unwrap_or(u64::MAX);
    if frames.saturating_mul(2) > MAX_WAV_DATA {
        return Err("This recording is too long to caption.".into());
    }
    let mut readers = ids
        .iter()
        .map(|id| {
            TrackAudio::open(project, dir, id, decoder.clone(), SAMPLE_RATE, 1)
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let path = wav_path(dir, track);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("wav.part");
    let written = (|| -> Result<(), String> {
        let mut w =
            WavWriter::create(&tmp, SAMPLE_RATE, 1, WavFormat::S16).map_err(|e| e.to_string())?;
        let mut mix = vec![0f32; SAMPLE_RATE as usize];
        let mut buf = vec![0f32; SAMPLE_RATE as usize];
        let mut left = frames as usize;
        while left > 0 {
            let n = left.min(mix.len());
            mix[..n].fill(0.0);
            for r in &mut readers {
                r.read(&mut buf[..n]).map_err(|e| e.to_string())?;
                for (m, s) in mix[..n].iter_mut().zip(&buf[..n]) {
                    *m += *s;
                }
            }
            w.write_f32(&mix[..n]).map_err(|e| e.to_string())?;
            left -= n;
        }
        w.finish().map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("writing {}: {e}", path.display()));
    }
    Ok(path)
}
