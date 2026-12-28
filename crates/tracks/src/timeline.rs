//! Where sound goes in a track that is written as one run of frames: a hole becomes silence, what
//! overlaps is left out, and the channels are made the track's.

use sc_platform::{AudioBuffer, AudioData, Error, Result};

const NS: f64 = 1e9;
const SILENCE_CHUNK: u64 = 4_800;

pub struct AudioTimeline {
    rate: u32,
    channels: u16,
    written: u64,
    samples: Vec<f32>,
}

/// Each method hands `out` the frame that samples start at, and the samples.
impl AudioTimeline {
    pub fn new(rate: u32, channels: u16) -> AudioTimeline {
        AudioTimeline {
            rate,
            channels,
            written: 0,
            samples: Vec::new(),
        }
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    pub fn duration_ns(&self) -> i64 {
        (self.written as f64 * NS / f64::from(self.rate)) as i64
    }

    fn frame_at(&self, file_ns: i64) -> i64 {
        (file_ns as f64 * f64::from(self.rate) / NS).round() as i64
    }

    pub fn append(
        &mut self,
        a: &AudioBuffer,
        file_ns: i64,
        skip_frames: u32,
        mut out: impl FnMut(u64, &[f32]) -> Result<()>,
    ) -> Result<()> {
        let AudioData::F32Interleaved(samples) = &a.data else {
            return Err(Error::Unsupported("native audio buffers in this track"));
        };
        if a.sample_rate != self.rate {
            return Err(Error::Other(format!(
                "audio at {} Hz into a {} Hz track",
                a.sample_rate, self.rate
            )));
        }
        let start = self.frame_at(file_ns) + i64::from(skip_frames);
        let expected = self.written as i64;
        let tolerance = i64::from(self.rate) / 500;
        let mut skip = skip_frames as usize;
        if start > expected + tolerance {
            self.silence_to(start, &mut out)?;
        } else if start < expected - tolerance {
            skip += (expected - start) as usize;
        }
        let ch = usize::from(a.channels.max(1));
        let total = samples.len() / ch;
        if skip < total {
            self.write(&samples[skip * ch..total * ch], ch, out)?;
        }
        Ok(())
    }

    pub fn silence(
        &mut self,
        file_ns: i64,
        frames: u32,
        mut out: impl FnMut(u64, &[f32]) -> Result<()>,
    ) -> Result<()> {
        self.silence_to(self.frame_at(file_ns) + i64::from(frames), &mut out)
    }

    fn silence_to(
        &mut self,
        frame: i64,
        out: &mut impl FnMut(u64, &[f32]) -> Result<()>,
    ) -> Result<()> {
        let mut left = u64::try_from(frame - self.written as i64).unwrap_or(0);
        while left > 0 {
            let n = left.min(SILENCE_CHUNK);
            self.samples.clear();
            self.samples
                .resize(n as usize * usize::from(self.channels), 0.0);
            out(self.written, &self.samples)?;
            self.written += n;
            left -= n;
        }
        Ok(())
    }

    fn write(
        &mut self,
        samples: &[f32],
        from: usize,
        mut out: impl FnMut(u64, &[f32]) -> Result<()>,
    ) -> Result<()> {
        let to = usize::from(self.channels);
        self.samples.clear();
        for f in samples.chunks_exact(from) {
            if to == 1 {
                self.samples.push(f.iter().sum::<f32>() / from as f32);
            } else {
                self.samples.extend((0..to).map(|c| f[c.min(from - 1)]));
            }
        }
        out(self.written, &self.samples)?;
        self.written += (samples.len() / from) as u64;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_platform::HostTime;

    fn buffer(channels: u16, samples: &[f32]) -> AudioBuffer {
        AudioBuffer {
            pts: HostTime(0),
            sample_rate: 48_000,
            channels,
            frames: (samples.len() / usize::from(channels)) as u32,
            data: AudioData::F32Interleaved(samples.into()),
        }
    }

    #[derive(Default)]
    struct Track(Vec<f32>, usize);

    impl Track {
        fn put(&mut self, channels: usize, at: u64, s: &[f32]) -> Result<()> {
            assert_eq!(self.0.len(), at as usize * channels, "no hole");
            self.0.extend_from_slice(s);
            self.1 += 1;
            Ok(())
        }
    }

    #[test]
    fn a_hole_is_silence_and_an_overlap_is_left_out() {
        let (mut t, mut f) = (AudioTimeline::new(48_000, 1), Track::default());
        let one = buffer(1, &[0.5; 480]);
        t.append(&one, 0, 0, |at, s| f.put(1, at, s)).expect("a");
        t.append(&one, 11_000_000, 0, |at, s| f.put(1, at, s))
            .expect("1 ms late is no hole");
        assert_eq!((t.written(), f.0.contains(&0.0)), (960, false));
        t.append(&one, 230_000_000, 0, |at, s| f.put(1, at, s))
            .expect("a hole");
        assert_eq!(t.written(), 11_520);
        assert_eq!(f.1, 6, "10 080 frames of silence in three pieces");
        assert!(f.0[960..11_040].iter().all(|v| *v == 0.0));
        t.append(&one, 235_000_000, 0, |at, s| f.put(1, at, s))
            .expect("half of it is there");
        assert_eq!(t.written(), 11_760);
        t.append(&one, 0, 0, |at, s| f.put(1, at, s)).expect("old");
        assert_eq!(t.written(), 11_760);
        assert_eq!(t.duration_ns(), 245_000_000);
    }

    #[test]
    fn frames_already_written_are_skipped() {
        let (mut t, mut f) = (AudioTimeline::new(48_000, 1), Track::default());
        let ramp: Vec<f32> = (0..480u16).map(f32::from).collect();
        t.append(&buffer(1, &ramp), 0, 100, |at, s| f.put(1, at, s))
            .expect("append");
        assert_eq!(f.0[..101].iter().sum::<f32>(), 100.0);
        assert_eq!((f.0[100], t.written()), (100.0, 480));
    }

    #[test]
    fn channels_become_the_tracks() {
        let put = |channels: u16, b: &AudioBuffer| {
            let (mut t, mut f) = (AudioTimeline::new(48_000, channels), Track::default());
            t.append(b, 0, 0, |at, s| f.put(usize::from(channels), at, s))
                .expect("append");
            assert_eq!(t.written(), 2);
            f.0
        };
        let stereo = buffer(2, &[0.2, 0.4, 0.0, 1.0]);
        assert_eq!(put(1, &stereo), [0.3, 0.5]);
        assert_eq!(put(2, &stereo), [0.2, 0.4, 0.0, 1.0]);
        assert_eq!(put(2, &buffer(1, &[0.2, 0.4])), [0.2, 0.2, 0.4, 0.4]);
        let four = buffer(4, &[0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8]);
        assert_eq!(put(2, &four), [0.1, 0.2, 0.5, 0.6]);
    }

    #[test]
    fn silence_goes_up_to_its_end_and_nothing_counts_that_was_not_written() {
        let (mut t, mut f) = (AudioTimeline::new(48_000, 2), Track::default());
        t.silence(0, 48_000, |at, s| f.put(2, at, s)).expect("pad");
        t.silence(500_000_000, 100, |at, s| f.put(2, at, s))
            .expect("there already");
        assert_eq!((t.written(), f.0.len(), f.1), (48_000, 96_000, 10));
        let full = |_: u64, _: &[f32]| Err(Error::Other("full".into()));
        assert!(t.silence(1_000_000_000, 10, full).is_err());
        assert_eq!(t.written(), 48_000);
        let mut other = buffer(1, &[0.0; 4]);
        other.sample_rate = 44_100;
        assert!(
            t.append(&other, 0, 0, |at, s| f.put(2, at, s)).is_err(),
            "another rate"
        );
    }
}
