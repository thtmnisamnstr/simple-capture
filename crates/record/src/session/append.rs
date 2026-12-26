//! Appending sound to a track whose writer may have no room for a moment.

use std::time::{Duration, Instant};

use sc_platform::{Append, Result, TrackWriter};

use super::gapfill::{GapFiller, frames_to_ns};

/// While sound still arrives: what is not taken now is made up for at the next buffer.
pub(crate) const LIVE_WAIT: Duration = Duration::from_millis(20);
/// At the end of a track, where nothing makes up for it.
pub(crate) const TAIL_WAIT: Duration = Duration::from_secs(2);

pub(crate) fn append_retry(
    w: &mut dyn TrackWriter,
    wait: Duration,
    mut f: impl FnMut(&mut dyn TrackWriter) -> Result<Append>,
) -> Result<Append> {
    let deadline = Instant::now() + wait;
    loop {
        match f(w)? {
            Append::NotReady if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(1));
            }
            done => return Ok(done),
        }
    }
}

/// `frames` of silence after what is written, a few seconds at a time: a microphone can be gone
/// for hours, and the macOS writer builds each piece in memory.
pub(crate) fn append_silence(
    w: &mut dyn TrackWriter,
    fill: &mut GapFiller,
    frames: u64,
    wait: Duration,
) -> Result<Append> {
    let piece = fill.rate().saturating_mul(4);
    let mut left = frames;
    while left > 0 {
        let n = u32::try_from(left).unwrap_or(u32::MAX).min(piece);
        let at = frames_to_ns(fill.written_frames(), fill.rate());
        if append_retry(w, wait, |w| w.append_silence(at, n))? == Append::NotReady {
            return Ok(Append::NotReady);
        }
        fill.commit_silence(n);
        left -= u64::from(n);
    }
    Ok(Append::Written)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};

    use sc_platform::{AudioBuffer, Error, FinishedTrack, VideoFrame};

    use super::*;

    #[derive(Debug, Default)]
    pub(crate) struct Tape {
        /// File time and frames.
        pub silence: Vec<(i64, u32)>,
        pub sound: Vec<AudioBuffer>,
        pub end: Option<i64>,
        /// Refusals before each silence is taken.
        pub busy: u32,
        pub full: bool,
    }

    pub(crate) struct TapeWriter {
        pub tape: Arc<Mutex<Tape>>,
        pub refused: u32,
    }

    impl TrackWriter for TapeWriter {
        fn append_video(&mut self, _: &VideoFrame, _: i64) -> Result<Append> {
            Err(Error::Unsupported("video"))
        }
        fn append_audio(&mut self, a: &AudioBuffer, _: i64, _: u32) -> Result<Append> {
            self.tape.lock().expect("tape").sound.push(a.clone());
            Ok(Append::Written)
        }
        fn append_silence(&mut self, at: i64, frames: u32) -> Result<Append> {
            let mut t = self.tape.lock().expect("tape");
            if t.full || self.refused < t.busy {
                self.refused += 1;
                return Ok(Append::NotReady);
            }
            self.refused = 0;
            t.silence.push((at, frames));
            Ok(Append::Written)
        }
        fn is_ready(&self) -> bool {
            true
        }
        fn finish(self: Box<Self>, end: Option<i64>) -> Result<FinishedTrack> {
            self.tape.lock().expect("tape").end = end;
            Ok(FinishedTrack {
                path: "tape".into(),
                duration_ns: end,
                samples: 0,
            })
        }
    }

    const RATE: u32 = 48_000;

    #[test]
    fn an_hour_of_silence_is_written_in_small_pieces_without_a_hole() {
        let tape = Arc::new(Mutex::new(Tape {
            busy: 2,
            ..Tape::default()
        }));
        let mut w = TapeWriter {
            tape: tape.clone(),
            refused: 0,
        };
        let mut fill = GapFiller::new(RATE, 2_000_000);
        fill.feed(7_000_000_000, 480);
        let hour = 3_600 * u64::from(RATE) + 7;
        let r = append_silence(&mut w, &mut fill, hour, TAIL_WAIT).expect("append");
        assert_eq!(r, Append::Written);
        let t = tape.lock().expect("tape");
        let mut at = 480;
        for &(file_ns, frames) in &t.silence {
            assert!(frames <= 4 * RATE);
            assert_eq!(file_ns, frames_to_ns(at, RATE));
            at += u64::from(frames);
        }
        assert_eq!(at, hour + 480);
        assert_eq!(fill.written_frames(), at);
    }

    #[test]
    fn a_writer_that_stays_full_leaves_the_rest_for_the_next_buffer() {
        let tape = Arc::new(Mutex::new(Tape {
            full: true,
            ..Tape::default()
        }));
        let mut w = TapeWriter {
            tape: tape.clone(),
            refused: 0,
        };
        let mut fill = GapFiller::new(RATE, 2_000_000);
        let r = append_silence(&mut w, &mut fill, 10, Duration::ZERO).expect("append");
        assert_eq!((r, fill.written_frames()), (Append::NotReady, 0));
    }
}
