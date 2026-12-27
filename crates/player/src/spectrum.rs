//! What a sound holds at each frequency, a short piece at a time.

use crate::audio::CHANNELS;

const CH: usize = CHANNELS as usize;

/// Both channels go through one transform, as the real and the imaginary part.
pub(crate) struct Spectrum {
    pub n: usize,
    pub window: Vec<f32>,
    twiddle: Vec<(f32, f32)>,
    pub re: Vec<f32>,
    pub im: Vec<f32>,
}

impl Spectrum {
    pub fn new(n: usize) -> Spectrum {
        use std::f64::consts::PI;
        Spectrum {
            n,
            window: (0..n)
                .map(|i| (PI * i as f64 / n as f64).sin() as f32)
                .collect(),
            twiddle: (0..n / 2)
                .map(|k| {
                    let (s, c) = (-2.0 * PI * k as f64 / n as f64).sin_cos();
                    (c as f32, s as f32)
                })
                .collect(),
            re: vec![0.0; n],
            im: vec![0.0; n],
        }
    }

    pub fn load(&mut self, frames: &[f32]) {
        for (i, f) in frames.as_chunks::<CH>().0.iter().take(self.n).enumerate() {
            self.re[i] = f[0] * self.window[i];
            self.im[i] = f[1] * self.window[i];
        }
    }

    pub fn transform(&mut self) {
        let n = self.n;
        let bits = n.trailing_zeros();
        for i in 0..n {
            let j = i.reverse_bits() >> (usize::BITS - bits);
            if i < j {
                self.re.swap(i, j);
                self.im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            let step = n / (2 * half);
            for start in (0..n).step_by(2 * half) {
                for k in 0..half {
                    let (wr, wi) = self.twiddle[k * step];
                    let (a, b) = (start + k, start + k + half);
                    let tr = self.re[b] * wr - self.im[b] * wi;
                    let ti = self.re[b] * wi + self.im[b] * wr;
                    self.re[b] = self.re[a] - tr;
                    self.im[b] = self.im[a] - ti;
                    self.re[a] += tr;
                    self.im[a] += ti;
                }
            }
            half *= 2;
        }
    }

    /// Swapping the parts before and after turns the transform into its inverse.
    pub fn inverse(&mut self) {
        std::mem::swap(&mut self.re, &mut self.im);
        self.transform();
        std::mem::swap(&mut self.re, &mut self.im);
        let k = 1.0 / self.n as f32;
        for v in self.re.iter_mut().chain(&mut self.im) {
            *v *= k;
        }
    }

    /// The power of both channels together in bin `k`.
    pub fn power(&self, k: usize) -> f32 {
        let m = (self.n - k) % self.n;
        let sq = |i: usize| self.re[i] * self.re[i] + self.im[i] * self.im[i];
        (sq(k) + sq(m)) / 2.0
    }

    pub fn mean_power(&mut self, frames: &[f32]) -> Vec<f32> {
        let mut sum = vec![0f32; self.n / 2 + 1];
        let mut count = 0f32;
        for f in frames.windows(self.n * CH).step_by(self.n / 2 * CH) {
            self.load(f);
            self.transform();
            for (k, s) in sum.iter_mut().enumerate() {
                *s += self.power(k);
            }
            count += 1.0;
        }
        for s in &mut sum {
            *s /= count.max(1.0);
        }
        sum
    }
}
