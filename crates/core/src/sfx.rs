//! The sound effects that come with the app (ADR-131), each made by a formula rather than a file.

use std::f64::consts::{PI, TAU};

pub const RATE: u32 = 48_000;
const R: f64 = RATE as f64;
const PEAK: f32 = 0.7;

/// Their ids and names, in the order they are offered.
pub const ALL: [(&str, &str); 20] = [
    ("whoosh", "Whoosh"),
    ("swipe", "Swipe"),
    ("pop", "Pop"),
    ("click", "Click"),
    ("ding", "Ding"),
    ("success", "Success"),
    ("error", "Error"),
    ("coin", "Coin"),
    ("sparkle", "Sparkle"),
    ("boom", "Boom"),
    ("riser", "Riser"),
    ("drum-roll", "Drum Roll"),
    ("applause", "Applause"),
    ("sad-trombone", "Sad Trombone"),
    ("scratch", "Record Scratch"),
    ("shutter", "Camera Shutter"),
    ("typing", "Typing"),
    ("heartbeat", "Heartbeat"),
    ("glitch", "Glitch"),
    ("bleep", "Bleep"),
];

pub fn name(id: &str) -> Option<&'static str> {
    ALL.iter().find(|(i, _)| *i == id).map(|(_, name)| *name)
}

/// [`make`] as a WAV file.
pub fn wav(id: &str) -> Option<Vec<u8>> {
    Some(wav_of(&make(id)?, RATE))
}

/// One channel of sound as a 16-bit WAV file.
pub fn wav_of(v: &[f32], rate: u32) -> Vec<u8> {
    let bytes = 2 * v.len() as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    let (pcm, channels) = (1u16.to_le_bytes(), 1u16.to_le_bytes());
    out.extend(pcm.into_iter().chain(channels));
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(v.iter().flat_map(|v| ((v * 32_767.0) as i16).to_le_bytes()));
    out
}

/// The effect's sound, one channel at [`RATE`].
pub fn make(id: &str) -> Option<Vec<f32>> {
    let mut s = Synth::new(id);
    match id {
        "whoosh" => s.wind(0.65, (300.0, 2_600.0, 500.0), 0.45),
        "swipe" => s.wind(0.26, (900.0, 5_200.0, 2_400.0), 0.6),
        "pop" => {
            s.sweep(0.0, (420.0, 1_250.0), 0.05, 0.022, 1.0);
            s.noise(0.0, 0.004, 0.25);
        }
        "click" => {
            s.ring(0.0, 2_350.0, 0.006, 0.8);
            s.ring(0.0, 4_100.0, 0.003, 0.5);
            s.noise(0.0, 0.0015, 0.5);
        }
        "ding" => s.bell(0.0, 1_318.5, 0.55, 1.0),
        "success" => {
            for (i, hz) in [523.25, 659.25, 783.99, 1_046.5].into_iter().enumerate() {
                s.bell(i as f64 * 0.11, hz, if i == 3 { 0.5 } else { 0.22 }, 0.8);
            }
        }
        "error" => {
            s.buzz(0.0, 0.16, 233.1, 0.9);
            s.buzz(0.2, 0.34, 174.6, 1.0);
        }
        "coin" => {
            s.chip(0.0, 0.08, 987.8, 1.0);
            s.chip(0.08, 0.5, 1_318.5, 0.16);
        }
        "sparkle" => {
            let notes = [2_093.0, 2_349.3, 2_637.0, 3_136.0, 3_520.0, 4_186.0];
            for i in 0..14 {
                let hz = notes[(i * 2 + i / 3) % 6] * if i > 8 { 1.5 } else { 1.0 };
                let at = i as f64 * 0.055 + s.random() * 0.015;
                let loud = 0.35 + 0.3 * s.random();
                s.ring(at, hz, 0.14, loud);
            }
        }
        "boom" => {
            s.sweep(0.0, (120.0, 34.0), 0.35, 0.28, 1.0);
            s.rumble(0.0, 1.7, 0.4, 0.75);
            s.noise(0.0, 0.012, 0.35);
        }
        "riser" => {
            s.wind(2.2, (250.0, 800.0, 7_000.0), 0.97);
            s.rise(2.2, (110.0, 880.0));
        }
        "drum-roll" => {
            let hits = 46;
            for i in 0..hits {
                let u = f64::from(i) / f64::from(hits);
                let loud = (0.22 + 0.5 * u) * (0.85 + 0.15 * s.random());
                let at = f64::from(i) * 0.042 + s.random() * 0.004;
                s.snare(at, 0.035, loud);
            }
            s.snare(1.98, 0.09, 1.2);
            s.sweep(1.98, (150.0, 60.0), 0.06, 0.12, 0.9);
            s.rumble(1.98, 0.9, 0.05, 0.3);
        }
        "applause" => {
            for _ in 0..620 {
                let at = s.random() * 3.0;
                let swell = (at / 0.5).min((3.2 - at) / 1.6).clamp(0.0, 1.0);
                let tone = 900.0 + 1_500.0 * s.random();
                let loud = (0.1 + 0.9 * swell) * (0.2 + 0.8 * s.random());
                s.clap(at, tone, loud);
            }
        }
        "sad-trombone" => {
            for (i, hz) in [293.66, 277.18, 261.63].into_iter().enumerate() {
                s.brass(i as f64 * 0.34, 0.3, hz, 0.0);
            }
            s.brass(1.02, 1.15, 246.94, 0.035);
        }
        "scratch" => {
            s.scrape(0.0, 0.13, (500.0, 2_600.0));
            s.scrape(0.15, 0.1, (2_300.0, 900.0));
            s.scrape(0.27, 0.26, (700.0, 3_400.0));
        }
        "shutter" => {
            for (at, loud) in [(0.0, 0.7), (0.012, 0.5), (0.085, 1.0), (0.097, 0.6)] {
                s.clap(at, 2_800.0, loud);
                s.ring(at, 1_150.0, 0.006, 0.4 * loud);
            }
        }
        "typing" => {
            let mut at = 0.0;
            for _ in 0..11 {
                let tone = 1_700.0 + 900.0 * s.random();
                let loud = 0.6 + 0.4 * s.random();
                let body = 260.0 + 80.0 * s.random();
                s.clap(at, tone, loud);
                s.ring(at, body, 0.012, 0.5 * loud);
                s.clap(at + 0.055, tone * 1.3, 0.3 * loud);
                at += 0.09 + 0.09 * s.random();
            }
        }
        "heartbeat" => {
            for beat in [0.0, 0.95] {
                s.sweep(beat, (78.0, 42.0), 0.05, 0.075, 1.0);
                s.sweep(beat + 0.27, (66.0, 38.0), 0.05, 0.06, 0.7);
            }
        }
        "glitch" => {
            for i in 0..11 {
                let at = f64::from(i) * 0.05;
                let u = s.random();
                let hz = 120.0 * (4.5 * u).exp2();
                match i % 3 {
                    0 => s.chip(at, 0.045, hz, 10.0),
                    1 => s.held_noise(at, 0.03, 40.0 + 200.0 * u),
                    _ => s.buzz(at, 0.025, hz / 2.0, 0.8),
                }
            }
        }
        "bleep" => s.add(0.0, 0.8, |_, t| {
            (TAU * 1_000.0 * t).sin() * edges(t, 0.8, 0.004)
        }),
        _ => return None,
    }
    Some(s.done())
}

struct Synth {
    out: Vec<f32>,
    seed: u32,
}

impl Synth {
    fn new(id: &str) -> Synth {
        let seed = id.bytes().fold(0x811c_9dc5u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        Synth {
            out: Vec::new(),
            seed: seed | 1,
        }
    }

    /// From 0 to 1.
    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        f64::from(self.seed) / f64::from(u32::MAX)
    }

    fn white(&mut self) -> f64 {
        self.random() * 2.0 - 1.0
    }

    /// Adds what `sound` is at each of its own seconds, from `at` on for `len_s`.
    fn add(&mut self, at: f64, len_s: f64, mut sound: impl FnMut(&mut Synth, f64) -> f64) {
        let (from, n) = ((at * R) as usize, (len_s * R) as usize);
        if self.out.len() < from + n {
            self.out.resize(from + n, 0.0);
        }
        for i in 0..n {
            let v = sound(self, i as f64 / R);
            self.out[from + i] += v as f32;
        }
    }

    /// Without what is too low to hear, at the level all of them have.
    fn done(mut self) -> Vec<f32> {
        let mut before = (0.0, 0.0);
        for v in &mut self.out {
            let y = *v - before.0 + 0.997 * before.1;
            before = (*v, y);
            *v = y;
        }
        let peak = self.out.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
        let len = self.out.len();
        for (i, v) in self.out.iter_mut().enumerate() {
            *v *= PEAK / peak * ((len - i) as f32 / 240.0).min(1.0);
        }
        self.out
    }

    /// A tone that dies away, to a third every `fall_s`.
    fn ring(&mut self, at: f64, hz: f64, fall_s: f64, loud: f64) {
        self.add(at, fall_s * 7.0, |_, t| {
            loud * (TAU * hz * t).sin() * (-t / fall_s).exp() * (t / 0.001).min(1.0)
        });
    }

    fn bell(&mut self, at: f64, hz: f64, fall_s: f64, loud: f64) {
        for (times, part) in [
            (1.0, 1.0),
            (2.0, 0.5),
            (3.01, 0.28),
            (4.2, 0.18),
            (5.43, 0.1),
        ] {
            self.ring(at, hz * times, fall_s / f64::sqrt(times), loud * part);
        }
    }

    /// A tone sliding from one pitch to another while it dies away.
    fn sweep(&mut self, at: f64, (from, to): (f64, f64), slide_s: f64, fall_s: f64, loud: f64) {
        let mut turn = 0.0;
        self.add(at, fall_s * 7.0, |_, t| {
            turn += (to + (from - to) * (-t / slide_s).exp()) / R;
            loud * (TAU * turn).sin() * (-t / fall_s).exp() * (t / 0.002).min(1.0)
        });
    }

    fn noise(&mut self, at: f64, fall_s: f64, loud: f64) {
        self.add(at, fall_s * 7.0, |s, t| {
            loud * s.white() * (-t / fall_s).exp()
        });
    }

    /// Noise around a pitch that goes from the first to the second and then to the third; loudest
    /// at `top` of its length, when it is at the second.
    fn wind(&mut self, len_s: f64, (from, mid, to): (f64, f64, f64), top: f64) {
        let mut bands = [Band::default(), Band::default()];
        self.add(0.0, len_s, |s, t| {
            let u = t / len_s;
            let (hz, loud) = if u < top {
                (from * (mid / from).powf(u / top), u / top)
            } else {
                let v = (u - top) / (1.0 - top);
                (mid * (to / mid).powf(v), 1.0 - v)
            };
            let v = s.white();
            let v = bands.iter_mut().fold(v, |v, b| b.next(v, hz, 0.4));
            v * (0.02 + loud * loud)
        });
    }

    fn rumble(&mut self, at: f64, len_s: f64, fall_s: f64, loud: f64) {
        let mut low = [0.0f64; 2];
        self.add(at, len_s, |s, t| {
            low[0] += (s.white() - low[0]) * 0.02;
            low[1] += (low[0] - low[1]) * 0.02;
            loud * 14.0 * low[1] * (-t / fall_s).exp() * (1.0 - t / len_s)
        });
    }

    fn rise(&mut self, len_s: f64, (from, to): (f64, f64)) {
        let (mut a, mut b) = (0.0f64, 0.0f64);
        self.add(0.0, len_s, |_, t| {
            let u = t / len_s;
            let hz = from * (to / from).powf(u);
            a = (a + hz / R).fract();
            b = (b + hz * 1.007 / R).fract();
            (saw(a, hz) + saw(b, hz)) * 0.22 * (0.02 + u * u)
        });
    }

    fn snare(&mut self, at: f64, fall_s: f64, loud: f64) {
        let mut band = Band::default();
        self.add(at, fall_s * 7.0, |s, t| {
            let rattle = band.next(s.white(), 3_200.0, 0.9) * (-t / fall_s).exp();
            let skin = (TAU * 190.0 * t).sin() * (-t / (fall_s * 0.6)).exp() * 0.5;
            loud * (rattle + skin)
        });
    }

    fn clap(&mut self, at: f64, hz: f64, loud: f64) {
        let mut band = Band::default();
        self.add(at, 0.04, |s, t| {
            loud * band.next(s.white(), hz, 0.7) * (-t / 0.006).exp()
        });
    }

    fn buzz(&mut self, at: f64, len_s: f64, hz: f64, loud: f64) {
        self.add(at, len_s, |_, t| {
            let v = square(t * hz, hz) + 0.6 * square(t * hz * 1.012, hz);
            0.5 * loud * v * edges(t, len_s, 0.008)
        });
    }

    /// Like an early game console.
    fn chip(&mut self, at: f64, len_s: f64, hz: f64, fall_s: f64) {
        self.add(at, len_s, |_, t| {
            0.6 * square(t * hz, hz) * (-t / fall_s).exp() * edges(t, len_s, 0.003)
        });
    }

    fn held_noise(&mut self, at: f64, len_s: f64, per_step: f64) {
        let (mut left, mut v) = (0.0, 0.0);
        self.add(at, len_s, |s, t| {
            left -= 1.0;
            if left <= 0.0 {
                left = per_step;
                v = s.white();
            }
            0.7 * v * edges(t, len_s, 0.002)
        });
    }

    /// A muted trombone: the mute opening and closing is what says "wah".
    fn brass(&mut self, at: f64, len_s: f64, hz: f64, shake: f64) {
        let mut turn = 0.0f64;
        let mut low = [0.0f64; 2];
        let drop = if shake > 0.0 { 0.05 } else { 0.0 };
        self.add(at, len_s, |_, t| {
            let u = t / len_s;
            let bend = 1.0 - 0.03 * (-t / 0.03).exp() - drop * u * u;
            let bend = bend * (1.0 + shake * (TAU * 5.5 * t).sin() * u.min(0.6));
            turn = (turn + hz * bend / R).fract();
            let open = (PI * u.powf(0.6)).sin();
            let k = 1.0 - (-TAU * (350.0 + 1_900.0 * open) / R).exp();
            low[0] += (saw(turn, hz) - low[0]) * k;
            low[1] += (low[0] - low[1]) * k;
            low[1] * edges(t, len_s, 0.025)
        });
    }

    /// A needle dragged over a record.
    fn scrape(&mut self, at: f64, len_s: f64, (from, to): (f64, f64)) {
        let (mut band, mut turn) = (Band::default(), 0.0f64);
        self.add(at, len_s, |s, t| {
            let arc = (PI * t / len_s).sin().max(0.0);
            let hz = from + (to - from) * arc * arc;
            turn = (turn + hz * 0.35 / R).fract();
            let v = band.next(s.white(), hz, 0.35) + 0.5 * saw(turn, hz * 0.35);
            v * arc.sqrt()
        });
    }
}

/// Fades the first and last `soft_s` of a sound.
fn edges(t: f64, len_s: f64, soft_s: f64) -> f64 {
    (t / soft_s).min((len_s - t) / soft_s).clamp(0.0, 1.0)
}

/// Every `step`th overtone, only as high as can be heard, so none folds back down.
fn overtones(turn: f64, hz: f64, step: usize) -> f64 {
    let most = (14_000.0 / hz).clamp(1.0, 24.0) as usize;
    let parts = (1..=most).step_by(step).map(|h| h as f64);
    parts.map(|h| (TAU * turn * h).sin() / h).sum()
}

fn saw(turn: f64, hz: f64) -> f64 {
    overtones(turn, hz, 1) * 0.6
}

fn square(turn: f64, hz: f64) -> f64 {
    overtones(turn, hz, 2) * 1.2
}

/// Lets through what is near a frequency (a state variable filter).
#[derive(Default)]
struct Band {
    a: f64,
    b: f64,
}

impl Band {
    /// `wide` goes from 0, only that frequency, to 1.
    fn next(&mut self, v: f64, hz: f64, wide: f64) -> f64 {
        let g = (PI * hz.min(R * 0.45) / R).tan();
        let k = 0.1 + 1.6 * wide;
        let v1 = (self.a + g * (v - self.b)) / (1.0 + g * (g + k));
        let v2 = self.b + g * v1;
        self.a = 2.0 * v1 - self.a;
        self.b = 2.0 * v2 - self.b;
        v1 * k
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_a_short_sound_at_the_same_level() {
        for (id, name) in ALL {
            assert_eq!(super::name(id), Some(name));
            let v = make(id).expect(id);
            let secs = v.len() as f64 / R;
            assert!((0.02..=4.5).contains(&secs), "{id}: {secs} s");
            let peak = v.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!((0.68..=0.701).contains(&peak), "{id}: {peak}");
            let (first, last) = (v[0].abs(), v[v.len() - 1].abs());
            assert!(first < 0.45 && last < 0.01, "{id}: {first}, {last}");
            let mean = v.iter().sum::<f32>() / v.len() as f32;
            assert!(mean.abs() < 0.01, "{id}: {mean}");
            assert_eq!(make(id), Some(v), "{id} is the same every time");
        }
        assert!(make("unknown").is_none());
    }

    #[test]
    fn a_file_of_it_says_how_long_it_is() {
        let (file, v) = (wav("pop").expect("a file"), make("pop").expect("a pop"));
        assert_eq!(file.len(), 44 + 2 * v.len());
        let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().expect("four"));
        assert_eq!((number(4), number(24)), (36 + 2 * v.len() as u32, RATE));
        assert_eq!(number(40), 2 * v.len() as u32);
    }

    #[test]
    fn a_note_has_the_pitch_it_is_meant_to_have() {
        let v = make("bleep").expect("a bleep");
        let ups = v.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((798..=801).contains(&ups), "{ups}");
    }
}
