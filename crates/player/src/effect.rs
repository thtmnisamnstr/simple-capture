//! Voice effects (ADR-131). What plays at a moment of a track depends only on the sound shortly
//! before it, so it is the same wherever playback starts.

use std::f32::consts::{SQRT_2, TAU};

use sc_core::voice_effect::VoiceEffect;
use sc_platform::Result;

use crate::audio::CHANNELS;
use crate::spectrum::Spectrum;
use crate::stretch::Stretched;

const CH: usize = CHANNELS as usize;

type Pull<'a> = &'a mut dyn FnMut(&mut [f32]) -> Result<()>;

/// The pitch a robot speaks at, in Hz.
const ROBOT: u32 = 110;

/// What makes an effect: a change of pitch and of the voice's colour, in semitones, or a robot's
/// voice; then the stages the sound goes through.
struct Recipe {
    pitch: Option<(f32, f32)>,
    robot: bool,
    stages: Vec<Box<dyn Stage>>,
    /// How long a sound goes on in it.
    tail_s: f64,
}

trait Stage: Send {
    /// Changes the frames from the track's own frame `at` on.
    fn run(&mut self, frames: &mut [[f32; CH]], at: i64);
}

fn recipe(effect: &VoiceEffect, rate: u32) -> Option<Recipe> {
    let r = rate as f32;
    let shift = |pitch: f32, size: f32| Recipe {
        pitch: Some((pitch, size)),
        robot: false,
        stages: Vec::new(),
        tail_s: 0.0,
    };
    let through = |stages: Vec<Box<dyn Stage>>, tail_s: f64| Recipe {
        pitch: None,
        robot: false,
        stages,
        tail_s,
    };
    let low = |hz: f32| Box::new(Filter::low_pass(hz / r)) as Box<dyn Stage>;
    let high = |hz: f32| Box::new(Filter::high_pass(hz / r)) as Box<dyn Stage>;
    let drive = |by: f32, gain: f32| Box::new(Drive { by, gain }) as Box<dyn Stage>;
    Some(match effect {
        VoiceEffect::Deep => shift(-4.0, -2.5),
        VoiceEffect::High => shift(4.0, 2.5),
        VoiceEffect::Helium => shift(9.0, 6.0),
        VoiceEffect::Giant => Recipe {
            stages: vec![drive(1.6, 0.8), low(5_000.0)],
            tail_s: 0.05,
            ..shift(-8.0, -6.0)
        },
        VoiceEffect::Robot => Recipe {
            robot: true,
            stages: vec![Box::new(Echo::new(r * 0.012, 0.35, 0.4, 0.9))],
            tail_s: 0.1,
            ..through(Vec::new(), 0.0)
        },
        VoiceEffect::Telephone => through(
            vec![
                high(350.0),
                high(350.0),
                low(3_000.0),
                low(3_000.0),
                drive(2.0, 0.9),
            ],
            0.05,
        ),
        VoiceEffect::Megaphone => through(
            vec![
                high(500.0),
                high(500.0),
                drive(8.0, 0.4),
                low(4_000.0),
                Box::new(Echo::new(r * 0.09, 0.2, 0.25, 1.0)),
            ],
            0.6,
        ),
        VoiceEffect::Echo => through(vec![Box::new(Echo::new(r * 0.28, 0.45, 0.5, 0.9))], 2.0),
        VoiceEffect::Hall => through(vec![Box::new(Hall::new(r))], 2.5),
        VoiceEffect::Underwater => through(
            vec![
                Box::new(Wobble::new(r)),
                low(500.0),
                low(500.0),
                drive(1.0, 1.6),
            ],
            0.1,
        ),
        VoiceEffect::Other(_) => return None,
    })
}

pub(crate) struct Changer {
    source: Source,
    stages: Vec<Box<dyn Stage>>,
    /// The track's own frame that comes next.
    at: i64,
}

enum Source {
    AsIs,
    Shifted(Box<Stretched>),
    Robot(Box<Robot>),
}

impl Changer {
    /// `None` for an effect this version doesn't have. Otherwise it, the track's own frame to
    /// start it at to have it running at `from_ns`, and how many frames come before that.
    pub fn warm_up(
        effect: &VoiceEffect,
        rate: u32,
        from_ns: i64,
    ) -> Option<(&VoiceEffect, i64, u64)> {
        let tail = (recipe(effect, rate)?.tail_s * f64::from(rate)) as i64;
        let from = (i128::from(from_ns) * i128::from(rate)).div_euclid(1_000_000_000) as i64;
        let pulse = i64::from((rate / ROBOT).max(1));
        let start = (from - tail).div_euclid(pulse) * pulse;
        Some((effect, start, (from - start) as u64))
    }

    /// `pull` gives the track from its frame `start` on, of which `skip` are not wanted.
    pub fn new(
        effect: &VoiceEffect,
        rate: u32,
        start: i64,
        skip: u64,
        pull: Pull,
    ) -> Result<Changer> {
        let r = recipe(effect, rate);
        let (pitch, robot) = r.as_ref().map_or((None, false), |r| (r.pitch, r.robot));
        let mut c = Changer {
            source: match pitch {
                Some(by) => Source::Shifted(Box::new(Stretched::shifted(rate, by, pull)?)),
                None if robot => Source::Robot(Box::new(Robot::new(rate))),
                None => Source::AsIs,
            },
            stages: r.map(|r| r.stages).unwrap_or_default(),
            at: start,
        };
        let mut early = vec![0f32; skip as usize * CH];
        c.read(&mut early, pull)?;
        Ok(c)
    }

    pub fn read(&mut self, out: &mut [f32], pull: Pull) -> Result<()> {
        match &mut self.source {
            Source::AsIs => pull(out)?,
            Source::Shifted(s) => s.read(out, pull)?,
            Source::Robot(r) => r.read(out, pull)?,
        }
        let frames = out.as_chunks_mut::<CH>().0;
        for f in frames.iter_mut().flatten() {
            if !f.is_finite() {
                *f = 0.0;
            }
        }
        for s in &mut self.stages {
            s.run(frames, self.at);
        }
        self.at += frames.len() as i64;
        Ok(())
    }
}

/// Says everything at one pitch: each piece of the sound becomes one pulse with the same
/// frequencies in it, at even distances.
struct Robot {
    spectrum: Spectrum,
    pulse: usize,
    input: Vec<f32>,
    sum: Vec<f32>,
    ready: Vec<f32>,
    given: usize,
    started: bool,
}

impl Robot {
    fn new(rate: u32) -> Robot {
        let n = (rate as usize / 47).next_power_of_two();
        Robot {
            spectrum: Spectrum::new(n),
            pulse: (rate / ROBOT).max(1) as usize,
            input: vec![0.0; n * CH],
            sum: vec![0.0; n * CH],
            ready: Vec::new(),
            given: 0,
            started: false,
        }
    }

    fn read(&mut self, out: &mut [f32], pull: Pull) -> Result<()> {
        let mut filled = 0;
        while filled < out.len() {
            if self.given == self.ready.len() {
                self.step(pull)?;
            }
            let n = (out.len() - filled).min(self.ready.len() - self.given);
            out[filled..filled + n].copy_from_slice(&self.ready[self.given..self.given + n]);
            filled += n;
            self.given += n;
        }
        Ok(())
    }

    fn step(&mut self, pull: Pull) -> Result<()> {
        let (n, hop) = (self.input.len(), self.pulse * CH);
        let new = if self.started { hop } else { n / 2 };
        self.input.copy_within(new.., 0);
        pull(&mut self.input[n - new..])?;
        let s = &mut self.spectrum;
        s.load(&self.input);
        s.transform();
        let power: Vec<f32> = (0..=s.n / 2).map(|k| s.power(k)).collect();
        for i in 0..s.n {
            let middle = if i % 2 == 0 { 1.0 } else { -1.0 };
            s.re[i] = power[i.min(s.n - i)].sqrt() * middle;
            s.im[i] = 0.0;
        }
        s.inverse();
        let gain = (2.0 * self.pulse as f32 / s.n as f32).sqrt();
        for (i, f) in self.sum.as_chunks_mut::<CH>().0.iter_mut().enumerate() {
            let v = s.re[i] * s.window[i] * gain;
            *f = [f[0] + v, f[1] + v];
        }
        self.ready.clear();
        let done = if self.started { 0 } else { n / 2 };
        self.ready.extend_from_slice(&self.sum[done..done + hop]);
        self.given = 0;
        self.sum.copy_within(done + hop.., 0);
        self.sum[n - done - hop..].fill(0.0);
        self.started = true;
        Ok(())
    }
}

/// A second-order filter (the Audio EQ Cookbook's, without a peak).
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; CH],
}

impl Filter {
    /// `of` is the corner as a part of the sample rate.
    fn low_pass(of: f32) -> Filter {
        Filter::new(of, |c| [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0])
    }

    fn high_pass(of: f32) -> Filter {
        Filter::new(of, |c| [(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0])
    }

    fn new(of: f32, b: impl Fn(f32) -> [f32; 3]) -> Filter {
        let (s, c) = (TAU * of.min(0.45)).sin_cos();
        let alpha = s / SQRT_2;
        let a0 = 1.0 + alpha;
        Filter {
            b: b(c).map(|v| v / a0),
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            z: [[0.0; 2]; CH],
        }
    }
}

impl Stage for Filter {
    fn run(&mut self, frames: &mut [[f32; CH]], _: i64) {
        let (b, a) = (self.b, self.a);
        for f in frames {
            for (v, z) in f.iter_mut().zip(&mut self.z) {
                let y = b[0] * *v + z[0];
                z[0] = b[1] * *v - a[0] * y + z[1];
                z[1] = b[2] * *v - a[1] * y;
                *v = y;
            }
        }
    }
}

/// Too loud for what plays it: the peaks flatten.
struct Drive {
    by: f32,
    gain: f32,
}

impl Stage for Drive {
    fn run(&mut self, frames: &mut [[f32; CH]], _: i64) {
        for v in frames.iter_mut().flatten() {
            *v = (*v * self.by).tanh() * self.gain;
        }
    }
}

/// The last frames, to hear them again.
struct Past {
    frames: Vec<[f32; CH]>,
    next: usize,
}

impl Past {
    fn new(len: f32) -> Past {
        Past {
            frames: vec![[0.0; CH]; (len as usize).max(1)],
            next: 0,
        }
    }

    /// The oldest.
    fn last(&self) -> [f32; CH] {
        self.frames[self.next]
    }

    fn push(&mut self, f: [f32; CH]) {
        self.frames[self.next] = f;
        self.next = (self.next + 1) % self.frames.len();
    }

    /// The one `ago` frames back, between two when it isn't a whole number.
    fn back(&self, ago: f32) -> [f32; CH] {
        let n = self.frames.len();
        let i = ago as usize;
        let k = ago - i as f32;
        let at = |i: usize| self.frames[(self.next + n - 1 - i.min(n - 1)) % n];
        let (a, b) = (at(i), at(i + 1));
        [0, 1].map(|c| a[c] + (b[c] - a[c]) * k)
    }
}

struct Echo {
    past: Past,
    again: f32,
    wet: f32,
    dry: f32,
}

impl Echo {
    fn new(frames: f32, again: f32, wet: f32, dry: f32) -> Echo {
        Echo {
            past: Past::new(frames),
            again,
            wet,
            dry,
        }
    }
}

impl Stage for Echo {
    fn run(&mut self, frames: &mut [[f32; CH]], _: i64) {
        for f in frames {
            let e = self.past.last();
            self.past.push([0, 1].map(|c| f[c] + e[c] * self.again));
            *f = [0, 1].map(|c| f[c] * self.dry + e[c] * self.wet);
        }
    }
}

/// A large room (Schroeder's and Moorer's: combs side by side, then all-passes).
struct Hall {
    combs: Vec<(Past, [f32; CH])>,
    passes: Vec<Past>,
}

impl Hall {
    const AGAIN: f32 = 0.86;
    const SOFT: f32 = 0.3;

    fn new(rate: f32) -> Hall {
        let past = |ms: f32| Past::new(rate * ms / 1000.0);
        Hall {
            combs: [25.3, 26.9, 29.0, 30.7, 32.2, 33.8, 35.3, 36.7]
                .map(|ms| (past(ms), [0.0; CH]))
                .into(),
            passes: [12.6, 10.0, 7.7, 5.1].map(past).into(),
        }
    }
}

impl Stage for Hall {
    fn run(&mut self, frames: &mut [[f32; CH]], _: i64) {
        for f in frames {
            let mut wet = [0f32; CH];
            for (i, (past, soft)) in self.combs.iter_mut().enumerate() {
                let e = past.last();
                for c in 0..CH {
                    soft[c] = e[c] * (1.0 - Self::SOFT) + soft[c] * Self::SOFT;
                    let side = if c == 1 && i % 2 == 1 { -1.0 } else { 1.0 };
                    wet[c] += e[c] * side;
                }
                past.push([0, 1].map(|c| f[c] * 0.12 + soft[c] * Self::AGAIN));
            }
            for past in &mut self.passes {
                let e = past.last();
                past.push([0, 1].map(|c| wet[c] + e[c] * 0.5));
                wet = [0, 1].map(|c| e[c] - wet[c] * 0.5);
            }
            *f = [0, 1].map(|c| f[c] * 0.75 + wet[c] * 0.6);
        }
    }
}

/// The pitch goes slowly up and down.
struct Wobble {
    past: Past,
    rate: f32,
}

impl Wobble {
    const HZ: f64 = 1.5;
    const MS: f32 = 4.0;

    fn new(rate: f32) -> Wobble {
        Wobble {
            past: Past::new(rate * Self::MS * 2.5 / 1000.0),
            rate,
        }
    }
}

impl Stage for Wobble {
    fn run(&mut self, frames: &mut [[f32; CH]], at: i64) {
        let deep = self.rate * Self::MS / 1000.0;
        for (i, f) in frames.iter_mut().enumerate() {
            self.past.push(*f);
            let turn = (at + i as i64) as f64 * Self::HZ / f64::from(self.rate);
            let up = (turn.rem_euclid(1.0) as f32 * TAU).sin();
            *f = self.past.back(deep * (1.0 + up));
        }
    }
}

#[cfg(test)]
mod tests;
