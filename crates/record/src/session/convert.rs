//! Another microphone or camera into the file its track began with (ADR-117).

use std::sync::Arc;

use sc_core::time::HostTime;
use sc_geometry::SizePx;
use sc_platform::{
    AudioBuffer, AudioData, CpuNv12Frame, Error, FrameBuffer, Nv12View, Result, VideoFrame,
};

/// `f` filling `size`: scaled, and cut evenly on the two sides that are too long.
pub fn fill(f: &VideoFrame, size: SizePx) -> Result<VideoFrame> {
    let mut out = CpuNv12Frame::black(size, false);
    f.buffer.0.with_nv12(&mut |v: Nv12View<'_>| {
        out.full_range = v.full_range;
        let from = (f64::from(v.size.w), f64::from(v.size.h));
        let to = (f64::from(size.w), f64::from(size.h));
        let scale = (from.0 / to.0).min(from.1 / to.1);
        let first = |from: f64, to: f64| (from - to * scale) / 2.0;
        let (x0, y0) = (first(from.0, to.0), first(from.1, to.1));
        let (sw, sh) = (v.size.w as usize, v.size.h as usize);
        let (w, h) = (size.w as usize, size.h as usize);
        plane::<1>(
            (v.y, v.y_stride),
            (&steps(w, sw, x0, scale), &steps(h, sh, y0, scale)),
            (&mut out.y, w),
        );
        let stride = CpuNv12Frame::uv_stride_for(size);
        plane::<2>(
            (v.uv, v.uv_stride),
            (
                &steps(w.div_ceil(2), sw.div_ceil(2), x0 / 2.0, scale),
                &steps(h.div_ceil(2), sh.div_ceil(2), y0 / 2.0, scale),
            ),
            (&mut out.uv, stride),
        );
    })?;
    Ok(VideoFrame {
        size,
        buffer: FrameBuffer(Arc::new(out)),
        ..f.clone()
    })
}

/// For each of `n` pixels, the two source pixels it lies between and how far along, in 1/256.
fn steps(n: usize, src: usize, first: f64, scale: f64) -> Vec<Step> {
    let last = src.saturating_sub(1);
    (0..n)
        .map(|i| {
            let at = (first + (i as f64 + 0.5) * scale - 0.5).clamp(0.0, last as f64);
            let a = at as usize;
            (a, (a + 1).min(last), ((at - a as f64) * 256.0) as u32)
        })
        .collect()
}

type Step = (usize, usize, u32);

fn plane<const N: usize>(
    (src, src_stride): (&[u8], usize),
    (xs, ys): (&[Step], &[Step]),
    (dst, dst_stride): (&mut [u8], usize),
) {
    for (row, &(ya, yb, fy)) in dst.chunks_mut(dst_stride).zip(ys) {
        let (a, b) = (&src[ya * src_stride..], &src[yb * src_stride..]);
        for (px, &(xa, xb, fx)) in row.as_chunks_mut::<N>().0.iter_mut().zip(xs) {
            for (c, v) in px.iter_mut().enumerate() {
                let mix = |r: &[u8]| {
                    u32::from(r[xa * N + c]) * (256 - fx) + u32::from(r[xb * N + c]) * fx
                };
                *v = ((mix(a) * (256 - fy) + mix(b) * fy + (1 << 15)) >> 16) as u8;
            }
        }
    }
}

const HALF: f64 = 16.0;
const JUMP_NS: i64 = 5_000_000;

/// The channels a microphone's track gets. An audio interface gives all its inputs, and any of
/// them can be the one with the microphone in it, so more than two are mixed into one.
pub fn mic_channels(given: u16) -> u16 {
    if given > 2 { 1 } else { given.max(1) }
}

/// Sound as its file takes it: untouched while the device gives just that.
pub struct Fit {
    rate: u32,
    channels: u16,
    mic: bool,
    by: Option<Resampler>,
}

impl Fit {
    pub fn new(rate: u32, channels: u16, mic: bool) -> Fit {
        Fit {
            rate,
            channels,
            mic,
            by: None,
        }
    }

    /// What follows comes from another device.
    pub fn switched(&mut self) {
        self.by = Some(Resampler::new(self.rate, self.channels, self.mic));
    }

    /// `None` until enough has come for a first sample.
    pub fn fit(&mut self, a: &AudioBuffer) -> Result<Option<AudioBuffer>> {
        if self.by.is_none() && (a.sample_rate, a.channels) != (self.rate, self.channels) {
            self.switched();
        }
        match &mut self.by {
            None => Ok(Some(a.clone())),
            Some(r) => r.convert(a),
        }
    }
}

/// Sound at one rate and channel count, whatever the device gives.
pub struct Resampler {
    rate: u32,
    channels: usize,
    /// Any of the inputs can be the one that matters.
    mic: bool,
    from: u32,
    held: Vec<f32>,
    /// Frames before `held` since the last jump, and frames received and given since then.
    before: i64,
    received: i64,
    given: i64,
    next_pts: i64,
    /// The microphone's channels that have carried a sound, for one that is made of several.
    heard: Vec<bool>,
}

impl Resampler {
    pub fn new(rate: u32, channels: u16, mic: bool) -> Resampler {
        Resampler {
            rate: rate.max(1),
            channels: usize::from(channels.max(1)),
            mic,
            from: 0,
            held: Vec::new(),
            before: 0,
            received: 0,
            given: 0,
            next_pts: 0,
            heard: Vec::new(),
        }
    }

    /// `None` until enough has come for a first sample.
    pub fn convert(&mut self, a: &AudioBuffer) -> Result<Option<AudioBuffer>> {
        let samples = a
            .data
            .samples()
            .ok_or(Error::Unsupported("sound in this format"))?;
        let mixed = self.mix(&samples, usize::from(a.channels.max(1)));
        if a.sample_rate == self.rate {
            return Ok(self.buffer(a.pts.0, mixed));
        }
        let from = a.sample_rate.max(1);
        if from != self.from || (a.pts.0 - self.next_pts).abs() > JUMP_NS {
            self.from = from;
            self.held.clear();
            (self.before, self.received, self.given) = (0, 0, 0);
        }
        let first = self.received;
        self.held.extend(&mixed);
        self.received += (mixed.len() / self.channels) as i64;
        self.next_pts = a.pts.0 + (self.received - first) * 1_000_000_000 / i64::from(from);

        let step = f64::from(from) / f64::from(self.rate);
        let cut = step.recip().min(1.0);
        let reach = HALF / cut;
        let begin = self.given as f64 * step;
        let mut out = Vec::new();
        loop {
            let at = self.given as f64 * step;
            if at + reach >= self.received as f64 {
                break;
            }
            self.sample(at, cut, reach, &mut out);
            self.given += 1;
        }
        let keep = ((self.given as f64 * step - reach).floor() as i64 - 1).max(self.before);
        self.held
            .drain(..(keep - self.before) as usize * self.channels);
        self.before = keep;
        let pts = a.pts.0 + ((begin - first as f64) * 1e9 / f64::from(from)).round() as i64;
        Ok(self.buffer(pts, out))
    }

    fn sample(&self, at: f64, cut: f64, reach: f64, out: &mut Vec<f32>) {
        let from = ((at - reach).ceil() as i64).max(self.before);
        let to = (at + reach).floor() as i64;
        let start = out.len();
        out.resize(start + self.channels, 0.0);
        let mut total = 0.0;
        for i in from..=to {
            let d = i as f64 - at;
            let x = std::f64::consts::PI * d * cut;
            let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
            let w = sinc * (0.5 + 0.5 * (std::f64::consts::PI * d / reach).cos());
            total += w;
            let frame = (i - self.before) as usize * self.channels;
            for c in 0..self.channels {
                out[start + c] += self.held[frame + c] * w as f32;
            }
        }
        for v in &mut out[start..] {
            *v /= total as f32;
        }
    }

    fn mix(&mut self, samples: &[f32], from: usize) -> Vec<f32> {
        // An audio interface gives all its inputs, most of them with nothing plugged in.
        const SOUND: f32 = 0.003;
        let one = self.channels == 1 || (self.mic && from > 2);
        if one {
            self.heard.resize(from, false);
            for f in samples.chunks_exact(from) {
                for (h, v) in self.heard.iter_mut().zip(f) {
                    *h |= v.abs() > SOUND;
                }
            }
        }
        let some = self.heard.contains(&true);
        let count = self.heard.iter().filter(|h| **h || !some).count().max(1);
        let mut out = Vec::with_capacity(samples.len() / from * self.channels);
        for f in samples.chunks_exact(from) {
            if one {
                let used = f.iter().zip(&self.heard).filter(|(_, h)| **h || !some);
                let v = used.map(|(v, _)| v).sum::<f32>() / count as f32;
                out.extend(std::iter::repeat_n(v, self.channels));
            } else {
                out.extend((0..self.channels).map(|c| f[c.min(from - 1)]));
            }
        }
        out
    }

    fn buffer(&self, pts: i64, data: Vec<f32>) -> Option<AudioBuffer> {
        let frames = (data.len() / self.channels) as u32;
        (frames > 0).then(|| AudioBuffer {
            pts: HostTime(pts),
            sample_rate: self.rate,
            channels: self.channels as u16,
            frames,
            data: AudioData::F32Interleaved(data.into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_inputs_do_not_make_the_voice_quieter() {
        let mut r = Resampler::new(48_000, 1, true);
        let mut say = |frame: [f32; 4]| {
            let a = AudioBuffer {
                pts: HostTime(0),
                sample_rate: 48_000,
                channels: 4,
                frames: 10,
                data: AudioData::F32Interleaved(frame.repeat(10).into()),
            };
            let out = r.convert(&a).unwrap().unwrap();
            out.data.samples().unwrap()[0]
        };
        assert_eq!(say([0.0, 0.5, 0.0001, 0.0]), 0.5);
        assert_eq!(say([0.0, 0.25, 0.0, 0.0]), 0.25);
        assert_eq!(say([0.0, 0.5, 0.0, 0.25]), 0.375);
    }

    #[test]
    fn a_microphone_in_any_input_is_heard() {
        let third = AudioBuffer {
            pts: HostTime(0),
            sample_rate: 48_000,
            channels: 4,
            frames: 10,
            data: AudioData::F32Interleaved([0.0, 0.0, 0.5, 0.0].repeat(10).into()),
        };
        assert_eq!([1, 2, 4].map(mic_channels), [1, 2, 1]);
        for channels in [mic_channels(4), 2] {
            let b = Fit::new(48_000, channels, true).fit(&third).unwrap();
            let b = b.expect("sound");
            assert_eq!((b.channels, b.frames), (channels, 10));
            assert!(b.data.samples().unwrap().iter().all(|v| *v == 0.5));
        }
        let b = Fit::new(48_000, 2, false).fit(&third).unwrap().unwrap();
        assert!(
            b.data.samples().unwrap().iter().all(|v| *v == 0.0),
            "surround sound keeps its front left and right"
        );
    }

    fn tone(rate: u32, channels: u16, at: usize, frames: usize) -> AudioBuffer {
        let data: Vec<f32> = (at..at + frames)
            .flat_map(|i| {
                let v = (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(rate)).sin() as f32;
                std::iter::repeat_n(v * 0.5, usize::from(channels))
            })
            .collect();
        AudioBuffer {
            pts: HostTime(1_000_000_000 + at as i64 * 1_000_000_000 / i64::from(rate)),
            sample_rate: rate,
            channels,
            frames: frames as u32,
            data: AudioData::F32Interleaved(data.into()),
        }
    }

    #[test]
    fn another_rate_keeps_the_sound_and_its_time() {
        for (from, channels) in [(44_100, 2), (16_000, 1), (96_000, 2)] {
            let mut r = Resampler::new(48_000, 1, true);
            let mut frames = 0;
            for k in 0..100 {
                let Some(b) = r
                    .convert(&tone(from, channels, k * 480, 480))
                    .expect("read")
                else {
                    continue;
                };
                assert_eq!((b.sample_rate, b.channels), (48_000, 1));
                let AudioData::F32Interleaved(s) = &b.data else {
                    panic!("samples");
                };
                for (i, v) in s.iter().enumerate() {
                    if frames + i < 100 {
                        continue;
                    }
                    let t = (b.pts.0 - 1_000_000_000) as f64 / 1e9 + i as f64 / 48_000.0;
                    let want = (std::f64::consts::TAU * 440.0 * t).sin() * 0.5;
                    assert!(
                        (f64::from(*v) - want).abs() < 0.01,
                        "{from} at {t}: {v} {want}"
                    );
                }
                frames += s.len();
            }
            let want = 48_000.0 * 48_000.0 / f64::from(from);
            assert!(
                (frames as f64 - want).abs() < 120.0,
                "{from}: {frames} {want}"
            );
        }
    }

    #[test]
    fn a_picture_of_another_shape_fills_the_frame_from_its_middle() {
        let from = SizePx { w: 80, h: 60 };
        let mut src = CpuNv12Frame::filled(from, 50, 100, 160, true);
        src.y[..80 * 6].fill(200);
        src.y[80 * 54..].fill(200);
        let f = VideoFrame {
            stream: sc_platform::StreamTag(0),
            pts: HostTime(7),
            size: from,
            content_rect_pt: None,
            content_scale: None,
            buffer: FrameBuffer(Arc::new(src)),
        };
        let size = SizePx { w: 160, h: 90 };
        let out = fill(&f, size).expect("fill");
        assert_eq!(
            (out.pts, out.size, out.buffer.0.size()),
            (f.pts, size, size)
        );
        out.buffer
            .0
            .with_nv12(&mut |v| {
                assert!(v.full_range);
                assert!(v.y.iter().all(|y| *y == 50));
                assert!(v.uv.as_chunks::<2>().0.iter().all(|c| *c == [100, 160]));
            })
            .expect("read");
    }
}
