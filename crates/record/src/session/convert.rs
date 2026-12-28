//! Another microphone or camera into the file its track began with (ADR-117).

use std::sync::Arc;

use sc_core::time::HostTime;
use sc_geometry::SizePx;
use sc_platform::{
    AudioBuffer, AudioData, CpuNv12Frame, Error, FrameBuffer, Nv12View, Result, VideoFrame,
};

/// Frames of any shape filling `size`: scaled, and cut evenly on the two sides that are too long.
pub struct Fill {
    size: SizePx,
    map: Option<Map>,
    line: Vec<u16>,
}

/// Where the pixels of a frame of size `from` go.
struct Map {
    from: SizePx,
    x: Vec<Step>,
    y: Vec<Step>,
    uv_x: Vec<Step>,
    uv_y: Vec<Step>,
}

impl Map {
    fn new(from: SizePx, to: SizePx) -> Map {
        let (fw, fh) = (f64::from(from.w), f64::from(from.h));
        let (tw, th) = (f64::from(to.w), f64::from(to.h));
        let scale = (fw / tw).min(fh / th);
        let (x0, y0) = ((fw - tw * scale) / 2.0, (fh - th * scale) / 2.0);
        let (sw, sh) = (from.w as usize, from.h as usize);
        let (w, h) = (to.w as usize, to.h as usize);
        Map {
            from,
            x: steps(w, sw, x0, scale),
            y: steps(h, sh, y0, scale),
            uv_x: steps(w.div_ceil(2), sw.div_ceil(2), x0 / 2.0, scale),
            uv_y: steps(h.div_ceil(2), sh.div_ceil(2), y0 / 2.0, scale),
        }
    }
}

impl Fill {
    pub fn new(size: SizePx) -> Fill {
        Fill {
            size,
            map: None,
            line: Vec::new(),
        }
    }

    pub fn frame(&mut self, f: &VideoFrame) -> Result<VideoFrame> {
        let size = self.size;
        let mut out = CpuNv12Frame::black(size, false);
        f.buffer.0.with_nv12(&mut |v: Nv12View<'_>| {
            out.full_range = v.full_range;
            if self.map.as_ref().is_none_or(|m| m.from != v.size) {
                self.map = Some(Map::new(v.size, size));
            }
            let Some(m) = &self.map else { return };
            plane::<1>(
                (v.y, v.y_stride),
                (&m.x, &m.y),
                (&mut out.y, size.w as usize),
                &mut self.line,
            );
            plane::<2>(
                (v.uv, v.uv_stride),
                (&m.uv_x, &m.uv_y),
                (&mut out.uv, CpuNv12Frame::uv_stride_for(size)),
                &mut self.line,
            );
        })?;
        Ok(VideoFrame {
            size,
            buffer: FrameBuffer(Arc::new(out)),
            ..f.clone()
        })
    }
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

/// Mixes two source rows into `line` first, then picks each pixel out of that.
fn plane<const N: usize>(
    (src, src_stride): (&[u8], usize),
    (xs, ys): (&[Step], &[Step]),
    (dst, dst_stride): (&mut [u8], usize),
    line: &mut Vec<u16>,
) {
    let wide = xs.iter().map(|x| x.1 + 1).max().unwrap_or(0) * N;
    line.resize(wide, 0);
    for (row, &(ya, yb, fy)) in dst.chunks_mut(dst_stride).zip(ys) {
        let (a, b) = (
            &src[ya * src_stride..][..wide],
            &src[yb * src_stride..][..wide],
        );
        let fy = fy as u16;
        for ((l, a), b) in line.iter_mut().zip(a).zip(b) {
            *l = u16::from(*a) * (256 - fy) + u16::from(*b) * fy;
        }
        let from = line.as_chunks::<N>().0;
        for (px, &(xa, xb, fx)) in row.as_chunks_mut::<N>().0.iter_mut().zip(xs) {
            for ((v, a), b) in px.iter_mut().zip(from[xa]).zip(from[xb]) {
                *v = ((u32::from(a) * (256 - fx) + u32::from(b) * fx + (1 << 15)) >> 16) as u8;
            }
        }
    }
}

const HALF: f64 = 16.0;
const JUMP_NS: i64 = 5_000_000;
/// The most weights kept for one pair of rates; 44.1 to 48 kHz takes 5,280.
const MOST_WEIGHTS: usize = 1 << 16;

/// The filter between two rates whose ratio is `p`/`q`: the weights repeat every `q` samples.
struct Weights {
    p: i64,
    q: i64,
    /// Inputs to each side of a sample.
    side: i64,
    rows: Vec<f32>,
}

impl Weights {
    /// `None` for rates with too little in common.
    fn new(from: u32, to: u32, cut: f64, reach: f64) -> Option<Weights> {
        let (mut a, mut b) = (from, to);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (p, q) = (i64::from(from / a), i64::from(to / a));
        let side = reach.ceil() as i64;
        let wide = 2 * side as usize + 1;
        if q as usize > MOST_WEIGHTS / wide {
            return None;
        }
        let mut rows = Vec::with_capacity(q as usize * wide);
        for r in 0..q {
            let row = (-side..=side).map(|i| weight(i as f64 - r as f64 / q as f64, cut, reach));
            let total: f64 = row.clone().sum();
            rows.extend(row.map(|w| (w / total) as f32));
        }
        Some(Weights { p, q, side, rows })
    }

    /// The first input sample `given` takes in, and the weights from there on.
    fn at(&self, given: i64) -> (i64, &[f32]) {
        let (whole, r) = (given * self.p / self.q, given * self.p % self.q);
        let wide = 2 * self.side as usize + 1;
        (whole - self.side, &self.rows[r as usize * wide..][..wide])
    }
}

/// How much an input `d` samples away counts: a sinc in a Hann window.
fn weight(d: f64, cut: f64, reach: f64) -> f64 {
    use std::f64::consts::PI;
    if d.abs() > reach {
        return 0.0;
    }
    let x = PI * d * cut;
    let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
    sinc * (0.5 + 0.5 * (PI * d / reach).cos())
}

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
    weights: Option<Weights>,
    held: Vec<f32>,
    /// Frames before `held` since the last jump, and frames received and given since then.
    before: i64,
    received: i64,
    given: i64,
    next_pts: i64,
    /// For one channel made of several.
    inputs: Vec<Input>,
    gain: f32,
}

/// What one input of an audio interface has carried.
#[derive(Clone, Copy, Default)]
struct Input {
    /// Samples louder than [`SOUND`], and the sum of their square roots: a mean of those is
    /// hardly moved by a short pop.
    loud: u64,
    roots: f64,
}

/// Quieter than this, nothing is plugged in.
const SOUND: f32 = 0.003;

impl Input {
    fn level(&self) -> f64 {
        (self.roots / self.loud.max(1) as f64).powi(2)
    }
}

impl Resampler {
    pub fn new(rate: u32, channels: u16, mic: bool) -> Resampler {
        Resampler {
            rate: rate.max(1),
            channels: usize::from(channels.max(1)),
            mic,
            from: 0,
            weights: None,
            held: Vec::new(),
            before: 0,
            received: 0,
            given: 0,
            next_pts: 0,
            inputs: Vec::new(),
            gain: 1.0,
        }
    }

    /// `None` until enough has come for a first sample.
    pub fn convert(&mut self, a: &AudioBuffer) -> Result<Option<AudioBuffer>> {
        let samples = a
            .data
            .samples()
            .ok_or(Error::Unsupported("sound in this format"))?;
        let mixed = self.mix(&samples, usize::from(a.channels.max(1)), a.sample_rate);
        if a.sample_rate == self.rate {
            return Ok(self.buffer(a.pts.0, mixed));
        }
        let from = a.sample_rate.max(1);
        let step = f64::from(from) / f64::from(self.rate);
        let cut = step.recip().min(1.0);
        let reach = HALF / cut;
        if from != self.from {
            self.weights = Weights::new(from, self.rate, cut, reach);
        }
        if from != self.from || (a.pts.0 - self.next_pts).abs() > JUMP_NS {
            self.from = from;
            self.held.clear();
            (self.before, self.received, self.given) = (0, 0, 0);
        }
        let first = self.received;
        self.held.extend(&mixed);
        self.received += (mixed.len() / self.channels) as i64;
        self.next_pts = a.pts.0 + (self.received - first) * 1_000_000_000 / i64::from(from);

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
        let start = out.len();
        out.resize(start + self.channels, 0.0);
        let out = &mut out[start..];
        if let Some((from, row)) = self.weights.as_ref().map(|w| w.at(self.given))
            && from >= self.before
        {
            let held = &self.held[(from - self.before) as usize * self.channels..];
            for (frame, w) in held.chunks_exact(self.channels).zip(row) {
                for (o, v) in out.iter_mut().zip(frame) {
                    *o += v * w;
                }
            }
            return;
        }
        let from = ((at - reach).ceil() as i64).max(self.before);
        let to = (at + reach).floor() as i64;
        let mut total = 0.0;
        for i in from..=to {
            let w = weight(i as f64 - at, cut, reach);
            total += w;
            let frame = (i - self.before) as usize * self.channels;
            for (o, v) in out.iter_mut().zip(&self.held[frame..]) {
                *o += v * w as f32;
            }
        }
        for v in out {
            *v /= total as f32;
        }
    }

    fn mix(&mut self, samples: &[f32], from: usize, rate: u32) -> Vec<f32> {
        let mut out = Vec::with_capacity(samples.len() / from * self.channels);
        if self.channels != 1 && !(self.mic && from > 2) {
            for f in samples.chunks_exact(from) {
                out.extend((0..self.channels).map(|c| f[c.min(from - 1)]));
            }
            return out;
        }
        self.inputs.resize(from, Input::default());
        for f in samples.chunks_exact(from) {
            for (i, v) in self.inputs.iter_mut().zip(f) {
                if v.abs() > SOUND {
                    i.loud += 1;
                    i.roots += f64::from(v.abs().sqrt());
                }
            }
        }
        // The inputs share the level. A pop or a hiss on one must not take any from the voice on
        // another: an input counts once it has carried sound for a fifth of a second, not 20 dB
        // below the loudest.
        let lasting = |i: &&Input| i.loud >= u64::from(rate / 5);
        let top = self.inputs.iter().filter(lasting).map(Input::level);
        let top = top.fold(0.0, f64::max);
        let some = self.inputs.iter().any(|i| i.loud > 0);
        let (count, step) = if top > 0.0 {
            let near = |i: &&Input| i.level() * 10.0 >= top;
            let count = self.inputs.iter().filter(lasting).filter(near).count();
            (count, 4.0 / rate as f32)
        } else {
            (
                self.inputs.iter().filter(|i| i.loud > 0 || !some).count(),
                1.0,
            )
        };
        let gain = 1.0 / count.max(1) as f32;
        for f in samples.chunks_exact(from) {
            self.gain += (gain - self.gain).clamp(-step, step);
            let used = f.iter().zip(&self.inputs);
            let used = used.filter(|(_, i)| i.loud > 0 || !some);
            let v = (used.map(|(v, _)| v).sum::<f32>() * self.gain).clamp(-1.0, 1.0);
            out.extend(std::iter::repeat_n(v, self.channels));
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
    fn another_input_takes_level_from_the_voice_only_when_someone_speaks_there() {
        let wave = |i: usize, v: f32| if i.is_multiple_of(2) { v } else { -v };
        let second = |r: &mut Resampler, other: &dyn Fn(usize) -> f32| -> Vec<f32> {
            let data: Vec<f32> = (0..48_000)
                .flat_map(|i| [wave(i, 0.2), 0.0, 0.0, other(i)])
                .collect();
            let out = data.chunks(480 * 4).flat_map(|c| {
                let a = AudioBuffer {
                    pts: HostTime(0),
                    sample_rate: 48_000,
                    channels: 4,
                    frames: 480,
                    data: AudioData::F32Interleaved(c.to_vec().into()),
                };
                let b = r.convert(&a).unwrap().unwrap();
                b.data.samples().unwrap().to_vec()
            });
            out.collect()
        };
        let end = |v: &[f32]| v[47_999].abs();
        let mut r = Resampler::new(48_000, 1, true);
        assert!((end(&second(&mut r, &|_| 0.0)) - 0.2).abs() < 1e-6);

        let popped = second(&mut r, &|i| if i < 240 { 0.9 } else { 0.0 });
        assert!((end(&popped) - 0.2).abs() < 1e-6, "a pop: {}", end(&popped));
        assert!(popped.iter().all(|v| v.abs() <= 1.0));
        let hiss = |i: usize| wave(i, 0.005);
        assert!((end(&second(&mut r, &hiss)) - 0.205).abs() < 1e-6, "a hiss");

        let two = second(&mut r, &|i| wave(i, 0.1));
        assert!((end(&two) - 0.15).abs() < 1e-6, "a guest: {}", end(&two));
        let loudness: Vec<f32> = two.iter().map(|v| v.abs()).collect();
        assert!(
            loudness.windows(2).all(|w| (w[0] - w[1]).abs() < 0.001),
            "it changes without a step"
        );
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

    fn noise(n: usize) -> Vec<f32> {
        let mut x = 1u32;
        std::iter::repeat_with(|| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1 << 23) as f32 - 1.0
        })
        .take(n)
        .collect()
    }

    #[test]
    fn the_kept_weights_give_what_the_formula_gives() {
        const TO: u32 = 48_000;
        for (from, kept) in [
            (44_100, true),
            (32_000, true),
            (16_000, true),
            (96_000, true),
            (192_000, true),
            (47_999, false),
        ] {
            let sound = noise(2 * 6_000);
            let mut r = Resampler::new(TO, 2, false);
            let mut out = Vec::new();
            for (k, piece) in sound.chunks(2 * 480).enumerate() {
                let a = AudioBuffer {
                    pts: HostTime(k as i64 * 480 * 1_000_000_000 / i64::from(from)),
                    sample_rate: from,
                    channels: 2,
                    frames: 480,
                    data: AudioData::F32Interleaved(piece.into()),
                };
                if let Some(b) = r.convert(&a).expect("read") {
                    out.extend_from_slice(&b.data.samples().expect("samples"));
                }
            }
            assert_eq!(r.weights.is_some(), kept, "{from}");

            let step = f64::from(from) / f64::from(TO);
            let cut = step.recip().min(1.0);
            let reach = HALF / cut;
            assert!(out.len() > 2 * 1_000, "{from}: {}", out.len());
            for (n, got) in out.as_chunks::<2>().0.iter().enumerate() {
                let at = n as f64 * step;
                let near = (at - reach).ceil().max(0.0) as usize..=(at + reach).floor() as usize;
                let mut want = [0.0; 2];
                let mut total = 0.0;
                for i in near {
                    let w = weight(i as f64 - at, cut, reach);
                    total += w;
                    want[0] += w * f64::from(sound[2 * i]);
                    want[1] += w * f64::from(sound[2 * i + 1]);
                }
                for c in 0..2 {
                    let off = (f64::from(got[c]) - want[c] / total).abs();
                    assert!(off < 2e-6, "{from} sample {n}: off by {off}");
                }
            }
        }
    }

    #[test]
    fn a_filled_frame_has_the_pixels_of_the_formula() {
        let mut fill = Fill::new(SizePx { w: 96, h: 54 });
        for from in [
            SizePx { w: 80, h: 60 },
            SizePx { w: 81, h: 45 },
            SizePx { w: 200, h: 90 },
            SizePx { w: 200, h: 90 },
        ] {
            let mut src = CpuNv12Frame::black(from, false);
            for (v, n) in src.y.iter_mut().chain(&mut src.uv).zip(noise(1 << 16)) {
                *v = (n.abs() * 255.0) as u8;
            }
            let picture = (src.y.clone(), src.uv.clone());
            let f = VideoFrame {
                stream: sc_platform::StreamTag(0),
                pts: HostTime(7),
                size: from,
                content_rect_pt: None,
                content_scale: None,
                buffer: FrameBuffer(Arc::new(src)),
            };
            let out = fill.frame(&f).expect("fill");
            let (w, h) = (f64::from(from.w), f64::from(from.h));
            let scale = (w / 96.0).min(h / 54.0);
            let (x0, y0) = ((w - 96.0 * scale) / 2.0, (h - 54.0 * scale) / 2.0);
            let step = |to: usize, first: f64, last: usize| {
                let at = (first + (to as f64 + 0.5) * scale - 0.5).clamp(0.0, last as f64);
                let a = at as usize;
                (a, (a + 1).min(last), ((at - a as f64) * 256.0) as u32)
            };
            let check = |got: &[u8], src: &[u8], (w, h): (usize, usize), n: usize| {
                let half = n as f64;
                let (sw, sh) = (from.w as usize, from.h as usize);
                let (sw, sh) = (sw.div_ceil(n), sh.div_ceil(n));
                for (i, v) in got.iter().enumerate() {
                    let (x, y, c) = (i / n % w, i / n / w, i % n);
                    let (xa, xb, fx) = step(x, x0 / half, sw - 1);
                    let (ya, yb, fy) = step(y, y0 / half, sh - 1);
                    let px = |x: usize, y: usize| u32::from(src[(y * sw + x) * n + c]);
                    let mix = |y| px(xa, y) * (256 - fx) + px(xb, y) * fx;
                    let want = (mix(ya) * (256 - fy) + mix(yb) * fy + (1 << 15)) >> 16;
                    assert_eq!(u32::from(*v), want, "{from:?} {n} at {x},{y}");
                }
                assert_eq!(got.len(), w * h * n);
            };
            out.buffer
                .0
                .with_nv12(&mut |v| {
                    check(v.y, &picture.0, (96, 54), 1);
                    check(v.uv, &picture.1, (48, 27), 2);
                })
                .expect("read");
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
        let out = Fill::new(size).frame(&f).expect("fill");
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
