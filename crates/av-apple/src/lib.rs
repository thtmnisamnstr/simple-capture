//! AVFoundation track writers, readers and Core Media helpers shared by the macOS app and the
//! iPhone and iPad app. Nothing here touches a TCC-protected API.
#![cfg(any(target_os = "macos", target_os = "ios"))]

pub mod frames;
pub mod icloud;
pub mod import;
pub mod pcm;
pub mod people;
pub mod reader;
pub mod text;
pub mod util;
pub mod writer;

use std::path::Path;
use std::sync::Arc;

use sc_geometry::SizePx;
use sc_platform::{
    AudioReader, AudioWriterSpec, Decoder, PeopleFinder, Result, TrackProbe, TrackWriter,
    VideoCodec, VideoReader, VideoWriterSpec, WriterFactory,
};

pub use frames::{MacAudioSample, MacPixelFrame, PIX_420F, PIX_420V};

/// Spike 3 `encbench` default (0.05 bits per pixel per frame).
pub const DEFAULT_BITS_PER_PIXEL: f64 = VideoWriterSpec::BITS_PER_PIXEL;

#[derive(Debug, Default)]
pub struct MacWriterFactory {
    _priv: (),
}

impl MacWriterFactory {
    pub fn new() -> MacWriterFactory {
        MacWriterFactory::default()
    }
}

impl WriterFactory for MacWriterFactory {
    fn extension(&self) -> &'static str {
        "mov"
    }
    fn video(&self, path: &Path, spec: &VideoWriterSpec) -> Result<Box<dyn TrackWriter>> {
        Ok(Box::new(writer::VideoWriter::create(path, spec)?))
    }
    fn audio(&self, path: &Path, spec: &AudioWriterSpec) -> Result<Box<dyn TrackWriter>> {
        Ok(Box::new(writer::AudioWriter::create(path, spec)?))
    }
    fn encode_benchmark(
        &self,
        size: SizePx,
        fps: u32,
        frames: u32,
        codec: VideoCodec,
    ) -> Result<f64> {
        writer::encode_benchmark(size, fps, frames, codec)
    }
}

#[derive(Debug, Default)]
pub struct MacDecoder {
    _priv: (),
}

impl MacDecoder {
    pub fn new() -> MacDecoder {
        MacDecoder::default()
    }
}

impl Decoder for MacDecoder {
    fn open_video(&self, path: &Path) -> Result<Box<dyn VideoReader>> {
        Ok(Box::new(reader::MacVideoReader::open(path, None)?))
    }
    fn open_audio(&self, path: &Path, rate: u32, channels: u16) -> Result<Box<dyn AudioReader>> {
        Ok(Box::new(reader::MacAudioReader::open(
            path, rate, channels, None,
        )?))
    }
    fn open_video_at(&self, path: &Path, from_file_ns: i64) -> Result<Box<dyn VideoReader>> {
        Ok(Box::new(reader::MacVideoReader::open(
            path,
            Some(from_file_ns),
        )?))
    }
    fn open_audio_at(
        &self,
        path: &Path,
        rate: u32,
        channels: u16,
        from_file_ns: i64,
    ) -> Result<Box<dyn AudioReader>> {
        Ok(Box::new(reader::MacAudioReader::open(
            path,
            rate,
            channels,
            Some(from_file_ns),
        )?))
    }
    fn probe(&self, path: &Path) -> Result<TrackProbe> {
        reader::probe(path)
    }
    fn people(&self) -> Option<Arc<dyn PeopleFinder>> {
        Some(Arc::new(people::VisionPeople))
    }
}

/// AVAssetWriter-backed track writers; no TCC.
pub fn writers() -> Arc<dyn WriterFactory> {
    Arc::new(MacWriterFactory::new())
}

/// AVAssetReader-backed decoder; no TCC.
pub fn decoder() -> Arc<dyn Decoder> {
    Arc::new(MacDecoder::new())
}
