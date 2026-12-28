use std::ptr::{self, NonNull};

use objc2_core_audio_types::{
    AudioBuffer as CaBuffer, AudioBufferList, AudioStreamBasicDescription,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMAudioSampleBufferCreateWithPacketDescriptions,
    CMFormatDescription, CMSampleBuffer, CMTime,
};
use sc_platform::{Error, Result};

use super::frames::{LPCM, asbd_of_desc};

pub const FLAG_FLOAT: u32 = 1;
pub const FLAG_SIGNED_INT: u32 = 4;
pub const FLAG_PACKED: u32 = 8;
const FLAG_BIG_ENDIAN: u32 = 2;
const FLAG_ALIGNED_HIGH: u32 = 1 << 4;
pub const FLAG_NON_INTERLEAVED: u32 = 1 << 5;
const MAX_BUFFERS: usize = 64;

#[repr(C)]
struct AblN {
    n: u32,
    bufs: [CaBuffer; MAX_BUFFERS],
}

fn os(code: i32, what: &str) -> Error {
    Error::Os {
        code: i64::from(code),
        message: what.to_string(),
    }
}

/// An LPCM format: its description plus the ASBD it holds.
#[derive(Clone)]
pub struct PcmFormat {
    pub desc: CFRetained<CMFormatDescription>,
    pub asbd: AudioStreamBasicDescription,
}

// SAFETY: format descriptions are immutable and atomically reference counted.
unsafe impl Send for PcmFormat {}

impl PcmFormat {
    pub fn from_desc(desc: CFRetained<CMFormatDescription>) -> Result<PcmFormat> {
        let asbd = asbd_of_desc(&desc)
            .ok_or_else(|| Error::Other("audio buffer has no stream description".into()))?;
        if asbd.mFormatID != LPCM || asbd.mBytesPerFrame == 0 || asbd.mChannelsPerFrame == 0 {
            return Err(Error::Other(format!(
                "audio buffer is not packed LPCM (format {}, {} bytes/frame)",
                crate::util::fourcc(asbd.mFormatID),
                asbd.mBytesPerFrame
            )));
        }
        Ok(PcmFormat { desc, asbd })
    }

    pub fn f32_interleaved(rate: u32, channels: u16) -> Result<PcmFormat> {
        let ch = u32::from(channels.max(1));
        Self::from_asbd(AudioStreamBasicDescription {
            mSampleRate: f64::from(rate),
            mFormatID: LPCM,
            mFormatFlags: FLAG_FLOAT | FLAG_PACKED,
            mBytesPerPacket: 4 * ch,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4 * ch,
            mChannelsPerFrame: ch,
            mBitsPerChannel: 32,
            mReserved: 0,
        })
    }

    pub fn from_asbd(asbd: AudioStreamBasicDescription) -> Result<PcmFormat> {
        let mut out: *const CMFormatDescription = ptr::null();
        // SAFETY: valid ASBD; no layout, cookie or extensions; `out` receives a +1 reference.
        let rc = unsafe {
            CMAudioFormatDescriptionCreate(
                None,
                NonNull::from(&asbd),
                0,
                ptr::null(),
                0,
                ptr::null(),
                None,
                NonNull::from(&mut out),
            )
        };
        let desc = NonNull::new(out.cast_mut())
            .filter(|_| rc == 0)
            .ok_or_else(|| os(rc, "CMAudioFormatDescriptionCreate"))?;
        // SAFETY: created above with +1.
        let desc = unsafe { CFRetained::from_raw(desc) };
        Ok(PcmFormat { desc, asbd })
    }

    pub fn rate(&self) -> f64 {
        self.asbd.mSampleRate
    }

    pub fn non_interleaved(&self) -> bool {
        self.asbd.mFormatFlags & FLAG_NON_INTERLEAVED != 0
    }

    pub fn buffers(&self) -> usize {
        if self.non_interleaved() {
            self.asbd.mChannelsPerFrame as usize
        } else {
            1
        }
    }

    /// Bytes per frame in each buffer.
    pub fn buffer_stride(&self) -> usize {
        self.asbd.mBytesPerFrame as usize
    }

    /// Bytes one sample takes, and how far an integer is shifted up in them. `None` for formats
    /// [`PcmFormat::read`] and [`PcmFormat::encode`] don't know.
    fn sample(&self) -> Option<(usize, u32)> {
        let a = &self.asbd;
        let per_frame = if self.non_interleaved() {
            1
        } else {
            a.mChannelsPerFrame as usize
        };
        let bytes = self.buffer_stride() / per_frame.max(1);
        let bits = a.mBitsPerChannel;
        let known = if a.mFormatFlags & FLAG_FLOAT != 0 {
            bits == 32 && bytes == 4
        } else {
            a.mFormatFlags & FLAG_SIGNED_INT != 0
                && (8..=32).contains(&bits)
                && (bits as usize).div_ceil(8) <= bytes
                && bytes <= 4
        };
        let shift = if a.mFormatFlags & FLAG_ALIGNED_HIGH != 0 {
            (bytes as u32 * 8).saturating_sub(bits)
        } else {
            0
        };
        (known && a.mFormatFlags & FLAG_BIG_ENDIAN == 0).then_some((bytes, shift))
    }

    fn read(&self, b: &[u8], (bytes, shift): (usize, u32)) -> f32 {
        let mut raw = [0u8; 4];
        raw[..bytes].copy_from_slice(b);
        if self.asbd.mFormatFlags & FLAG_FLOAT != 0 {
            return f32::from_le_bytes(raw);
        }
        let bits = self.asbd.mBitsPerChannel;
        let v = (i32::from_le_bytes(raw) >> shift) << (32 - bits);
        (f64::from(v) / 2_147_483_648.0) as f32
    }

    /// Interleaved samples of this format's channel count as this format's buffers.
    pub fn encode(&self, samples: &[f32]) -> Option<Vec<Vec<u8>>> {
        let (bytes, shift) = self.sample()?;
        let mut out = vec![Vec::with_capacity(samples.len() * bytes); self.buffers()];
        let float = self.asbd.mFormatFlags & FLAG_FLOAT != 0;
        let top = f64::from(1u32 << (self.asbd.mBitsPerChannel - 1));
        let n = out.len();
        for (i, s) in samples.iter().enumerate() {
            let raw = if float {
                s.to_le_bytes()
            } else {
                let v = (f64::from(*s) * top).round().clamp(-top, top - 1.0) as i32;
                (v << shift).to_le_bytes()
            };
            out[i % n].extend_from_slice(&raw[..bytes]);
        }
        Some(out)
    }

    pub fn same_as(&self, other: &PcmFormat) -> bool {
        let (a, b) = (&self.asbd, &other.asbd);
        a.mSampleRate == b.mSampleRate
            && a.mFormatFlags == b.mFormatFlags
            && a.mBytesPerFrame == b.mBytesPerFrame
            && a.mChannelsPerFrame == b.mChannelsPerFrame
            && a.mBitsPerChannel == b.mBitsPerChannel
    }
}

fn abl(fmt: &PcmFormat, bufs: &mut [Vec<u8>]) -> Result<AblN> {
    if bufs.len() > MAX_BUFFERS || bufs.len() != fmt.buffers() {
        return Err(Error::Other(format!(
            "audio: {} buffers for a {}-buffer format",
            bufs.len(),
            fmt.buffers()
        )));
    }
    let empty = CaBuffer {
        mNumberChannels: 0,
        mDataByteSize: 0,
        mData: ptr::null_mut(),
    };
    let mut list = AblN {
        n: bufs.len() as u32,
        bufs: [empty; MAX_BUFFERS],
    };
    let per_buffer_ch = if fmt.non_interleaved() {
        1
    } else {
        fmt.asbd.mChannelsPerFrame
    };
    for (slot, b) in list.bufs.iter_mut().zip(bufs.iter_mut()) {
        *slot = CaBuffer {
            mNumberChannels: per_buffer_ch,
            mDataByteSize: u32::try_from(b.len())
                .map_err(|_| Error::Other("audio buffer over 4 GiB".into()))?,
            mData: b.as_mut_ptr().cast(),
        };
    }
    Ok(list)
}

/// Copies `frames` frames starting at `offset` out of an LPCM sample buffer, in its own format.
pub fn copy_frames(
    sb: &CMSampleBuffer,
    fmt: &PcmFormat,
    offset: u32,
    frames: u32,
) -> Result<Vec<Vec<u8>>> {
    let mut bufs = vec![vec![0u8; frames as usize * fmt.buffer_stride()]; fmt.buffers()];
    let mut list = abl(fmt, &mut bufs)?;
    // SAFETY: `list` describes `bufs`, sized for `frames` frames, and outlives the call.
    let rc = unsafe {
        sb.copy_pcm_data_into_audio_buffer_list(
            i32::try_from(offset).unwrap_or(i32::MAX),
            i32::try_from(frames).unwrap_or(i32::MAX),
            NonNull::from(&mut list).cast::<AudioBufferList>(),
        )
    };
    if rc != 0 {
        return Err(os(rc, "CMSampleBufferCopyPCMDataIntoAudioBufferList"));
    }
    Ok(bufs)
}

/// A ready LPCM sample buffer holding `bufs` (one per channel when non-interleaved).
pub fn make_sample(
    fmt: &PcmFormat,
    mut bufs: Vec<Vec<u8>>,
    frames: u32,
    pts: CMTime,
) -> Result<CFRetained<CMSampleBuffer>> {
    let mut out: *mut CMSampleBuffer = ptr::null_mut();
    // SAFETY: no data buffer yet (filled below), no packet descriptions for LPCM.
    let rc = unsafe {
        CMAudioSampleBufferCreateWithPacketDescriptions(
            None,
            None,
            false,
            None,
            ptr::null_mut(),
            &fmt.desc,
            frames as isize,
            pts,
            ptr::null(),
            NonNull::from(&mut out),
        )
    };
    let sb = NonNull::new(out)
        .filter(|_| rc == 0)
        .ok_or_else(|| os(rc, "CMAudioSampleBufferCreateWithPacketDescriptions"))?;
    // SAFETY: created above with +1.
    let sb = unsafe { CFRetained::from_raw(sb) };
    let mut list = abl(fmt, &mut bufs)?;
    // SAFETY: `list` describes `bufs`; the call copies the data into a new block buffer.
    let rc = unsafe {
        sb.set_data_buffer_from_audio_buffer_list(
            None,
            None,
            0,
            NonNull::from(&mut list).cast::<AudioBufferList>(),
        )
    };
    if rc != 0 {
        return Err(os(rc, "CMSampleBufferSetDataBufferFromAudioBufferList"));
    }
    Ok(sb)
}

pub fn f32_bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

/// Every frame of an LPCM sample buffer as interleaved f32. `None` for a format it can't read.
pub fn to_f32(sb: &CMSampleBuffer) -> Option<Vec<f32>> {
    // SAFETY: valid sample buffer.
    let desc = unsafe { sb.format_description() }?;
    let fmt = PcmFormat::from_desc(desc).ok()?;
    // SAFETY: valid sample buffer.
    let frames = u32::try_from(unsafe { sb.num_samples() }).ok()?;
    let bufs = copy_frames(sb, &fmt, 0, frames).ok()?;
    let ch = fmt.asbd.mChannelsPerFrame as usize;
    let kind = fmt.sample()?;
    let sample = |b: &[u8], i: usize| fmt.read(&b[i * kind.0..(i + 1) * kind.0], kind);
    let n = frames as usize;
    let mut out = Vec::with_capacity(n * ch);
    for f in 0..n {
        for c in 0..ch {
            out.push(if fmt.non_interleaved() {
                sample(&bufs[c], f)
            } else {
                sample(&bufs[0], f * ch + c)
            });
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_a_microphone_gives_reads_back() {
        let samples = [0.0, 0.5, -0.5, 0.999, -1.0, 0.25, 0.1, -0.1];
        for (bits, bytes, flags) in [
            (32, 4, FLAG_FLOAT | FLAG_PACKED),
            (32, 4, FLAG_FLOAT | FLAG_PACKED | FLAG_NON_INTERLEAVED),
            (16, 2, FLAG_SIGNED_INT | FLAG_PACKED),
            (16, 2, FLAG_SIGNED_INT | FLAG_PACKED | FLAG_NON_INTERLEAVED),
            (24, 3, FLAG_SIGNED_INT | FLAG_PACKED),
            (24, 4, FLAG_SIGNED_INT),
            (24, 4, FLAG_SIGNED_INT | FLAG_ALIGNED_HIGH),
            (32, 4, FLAG_SIGNED_INT | FLAG_PACKED),
        ] {
            let apart = flags & FLAG_NON_INTERLEAVED != 0;
            let frame = if apart { bytes } else { bytes * 2 };
            let fmt = PcmFormat::from_asbd(AudioStreamBasicDescription {
                mSampleRate: 48_000.0,
                mFormatID: LPCM,
                mFormatFlags: flags,
                mBytesPerPacket: frame,
                mFramesPerPacket: 1,
                mBytesPerFrame: frame,
                mChannelsPerFrame: 2,
                mBitsPerChannel: bits,
                mReserved: 0,
            })
            .expect("format");
            let bufs = fmt.encode(&samples).expect("encode");
            assert_eq!(bufs.len(), if apart { 2 } else { 1 });
            let pts = crate::util::ns_to_cmtime(0);
            let sb = make_sample(&fmt, bufs, 4, pts).expect("sample");
            let back = to_f32(&sb).expect("read");
            assert_eq!(back.len(), samples.len());
            for (a, b) in back.iter().zip(samples) {
                assert!((a - b).abs() < 1e-4, "{bits} bits, flags {flags}: {back:?}");
            }
        }
    }

    #[test]
    fn every_input_of_a_big_audio_interface_reads_back() {
        let fmt = PcmFormat::from_asbd(AudioStreamBasicDescription {
            mSampleRate: 48_000.0,
            mFormatID: LPCM,
            mFormatFlags: FLAG_FLOAT | FLAG_PACKED | FLAG_NON_INTERLEAVED,
            mBytesPerPacket: 4,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4,
            mChannelsPerFrame: 26,
            mBitsPerChannel: 32,
            mReserved: 0,
        })
        .expect("format");
        let samples: Vec<f32> = (0..52u8).map(|v| f32::from(v) / 64.0).collect();
        let bufs = fmt.encode(&samples).expect("encode");
        let sb = make_sample(&fmt, bufs, 2, crate::util::ns_to_cmtime(0)).expect("sample");
        assert_eq!(to_f32(&sb).expect("read"), samples);
    }
}
