//! Playing a sound faster or slower at the same pitch, evenly or by a ramp (ADR-127).

use sc_core::project::Clip;
use sc_platform::Result;
use signalsmith_stretch::Stretch;

use crate::audio::CHANNELS;

const CH: usize = CHANNELS as usize;
/// How much sound is looked at together. A deep voice needs the least of it.
const BLOCK_S: f64 = 0.12;
const LEAST_BLOCK_S: f64 = 0.04;

/// How much of a sound has been taken after so many frames.
pub(crate) enum Pace {
    Even(f64),
    /// By a clip whose speed changes, from a frame of it on.
    Uneven {
        clip: Box<Clip>,
        from: u64,
        rate: u32,
    },
}

impl Pace {
    fn fastest(&self) -> f64 {
        match self {
            Pace::Even(k) => *k,
            Pace::Uneven { clip, .. } => {
                let ramp = clip.fx.ramp.iter();
                let points = ramp.flat_map(|r| &r.points).map(|p| p.speed);
                points.fold(1.0, f64::max)
            }
        }
    }

    fn taken(&self, out: u64) -> f64 {
        match self {
            Pace::Even(k) => out as f64 * k,
            Pace::Uneven { clip, from, rate } => {
                let (len, src) = (clip.tl_len().max(1) as f64, clip.src_len() as f64);
                let per_ns = f64::from(*rate) / 1e9;
                let at = |frame: u64| {
                    let u = frame as f64 / per_ns / len;
                    match &clip.fx.ramp {
                        Some(r) if u < 1.0 => r.done_at(u),
                        // Past the end it goes on as fast as it ended.
                        Some(r) => 1.0 + (u - 1.0) * r.speed_at(1.0) / r.mean(),
                        None => u,
                    }
                };
                (at(from + out) - at(*from)) * src * per_ns
            }
        }
    }
}

pub(crate) struct Stretched {
    s: Stretch,
    pace: Pace,
    /// The stretcher's own step. Fed in smaller ones, a sound comes out twice at high speeds.
    step: usize,
    /// Frames made and taken so far.
    made: u64,
    taken: f64,
    input: Vec<f32>,
    ready: Vec<f32>,
    /// How much of `ready` has been given.
    given: usize,
}

impl Stretched {
    /// `pull` gives the frames to play; the first it is asked for is the first heard.
    pub fn new(
        rate: u32,
        pace: Pace,
        pull: &mut dyn FnMut(&mut [f32]) -> Result<()>,
    ) -> Result<Stretched> {
        // It takes one block in as long as another at any speed, so at high speeds a long one puts
        // a sound at the wrong time, or twice.
        let block_s = (BLOCK_S / pace.fastest().max(1.0)).max(LEAST_BLOCK_S);
        let step = (f64::from(rate) * block_s / 4.0).max(1.0) as usize;
        let s = Stretch::new(u32::from(CHANNELS), 4 * step, step);
        Stretched::with(s, step, pace, pull)
    }

    /// At the same speed, `pitch` semitones higher, and the voice's own colour `size` semitones
    /// higher, as from a smaller throat.
    pub fn shifted(
        rate: u32,
        (pitch, size): (f32, f32),
        pull: &mut dyn FnMut(&mut [f32]) -> Result<()>,
    ) -> Result<Stretched> {
        let mut s = Stretch::preset_default(u32::from(CHANNELS), rate);
        s.set_transpose_factor_semitones(pitch, Some(8000.0 / rate as f32));
        s.set_formant_factor_semitones(size, true);
        let step = (rate as usize * 3 / 100).max(1);
        Stretched::with(s, step, Pace::Even(1.0), pull)
    }

    fn with(
        mut s: Stretch,
        step: usize,
        pace: Pace,
        pull: &mut dyn FnMut(&mut [f32]) -> Result<()>,
    ) -> Result<Stretched> {
        let mut input = vec![0f32; s.input_latency() * CH];
        pull(&mut input)?;
        s.seek(&input, pace.taken(step as u64) / step as f64);
        let mut new = Stretched {
            s,
            pace,
            step,
            made: 0,
            taken: 0.0,
            input,
            ready: Vec::new(),
            given: 0,
        };
        // What it makes first comes before the first frame heard.
        let mut early = new.s.output_latency();
        while early > 0 {
            new.make(pull)?;
            let skipped = early.min(step);
            new.given = skipped * CH;
            early -= skipped;
        }
        Ok(new)
    }

    fn make(&mut self, pull: &mut dyn FnMut(&mut [f32]) -> Result<()>) -> Result<()> {
        self.made += self.step as u64;
        let upto = self.pace.taken(self.made).floor().max(self.taken);
        self.input.resize((upto - self.taken) as usize * CH, 0.0);
        self.taken = upto;
        pull(&mut self.input)?;
        self.ready.resize(self.step * CH, 0.0);
        self.s.process(&self.input, &mut self.ready);
        self.given = 0;
        Ok(())
    }

    pub fn read(
        &mut self,
        out: &mut [f32],
        pull: &mut dyn FnMut(&mut [f32]) -> Result<()>,
    ) -> Result<()> {
        let mut filled = 0;
        while filled < out.len() {
            if self.given == self.ready.len() {
                self.make(pull)?;
            }
            let n = (out.len() - filled).min(self.ready.len() - self.given);
            out[filled..filled + n].copy_from_slice(&self.ready[self.given..self.given + n]);
            filled += n;
            self.given += n;
        }
        Ok(())
    }
}
