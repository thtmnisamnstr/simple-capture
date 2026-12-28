//! One writer thread per continuous track (camera, mic, system audio).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sc_core::journal::{GapKind, JournalEvent};
use sc_core::project::{Extra, GapRecord, TrackKind};
use sc_core::sessionlog::Level;
use sc_geometry::SizePx;
use sc_platform::{Append, AudioBuffer, AudioTrackKind, FinishedTrack, TrackWriter, VideoFrame};

use super::Notice;
use super::append::{LIVE_WAIT, TAIL_WAIT, append_retry, append_silence};
use super::convert::{Fill, Fit};
use super::gapfill::{GapFiller, frames_to_ns};
use super::shared::{Shared, TrackStats, bump};
use super::sink::TrackIn;

pub(crate) struct TrackResult {
    pub track_id: String,
    pub first_host: Option<i64>,
    pub finished: Option<Result<FinishedTrack, String>>,
    pub gaps: Vec<GapRecord>,
    pub stats: Arc<TrackStats>,
}

/// What the file was opened with. Another device is converted to it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Format {
    Video(SizePx),
    Audio(u32, u16),
}

pub(crate) struct TrackCtx {
    pub sh: Arc<Shared>,
    pub track_id: String,
    pub kind: TrackKind,
    pub writer: Box<dyn TrackWriter>,
    pub format: Format,
    pub stats: Arc<TrackStats>,
}

struct Worker {
    c: TrackCtx,
    first: Option<i64>,
    last_video: i64,
    filler: Option<GapFiller>,
    gaps: Vec<GapRecord>,
    errors: u32,
    last_gap_notice: Option<Instant>,
    seen_resumes: u64,
    fit: Option<Fit>,
    fill: Option<Fill>,
    just_switched: bool,
}

pub(crate) fn spawn(
    c: TrackCtx,
    rx: Receiver<TrackIn>,
) -> std::io::Result<JoinHandle<TrackResult>> {
    let name = format!("sc-record-{}", c.track_id);
    let fit = match c.format {
        Format::Audio(rate, channels) => Some(Fit::new(rate, channels, c.kind == TrackKind::Mic)),
        Format::Video(_) => None,
    };
    let mut w = Worker {
        c,
        first: None,
        last_video: -1,
        filler: None,
        gaps: Vec::new(),
        errors: 0,
        last_gap_notice: None,
        seen_resumes: 0,
        fit,
        fill: None,
        just_switched: false,
    };
    std::thread::Builder::new().name(name).spawn(move || {
        while let Ok(m) = rx.recv() {
            match m {
                TrackIn::Video(f) => w.video(&f),
                TrackIn::Audio(a) => w.sound(&a),
                TrackIn::Switched => w.switched(),
                TrackIn::Finish { end_host } => return w.finish(end_host),
            }
        }
        w.finish(None)
    })
}

impl Worker {
    fn error(&mut self, what: &str, e: &sc_platform::Error) {
        bump(&self.c.stats.dropped);
        self.errors += 1;
        if self.errors <= 3 {
            self.c
                .sh
                .rec
                .log(Level::Error, &format!("{}: {what}: {e}", self.c.track_id));
        }
    }

    fn video(&mut self, f: &VideoFrame) {
        if f.pts.0 < self.c.sh.start_host() {
            return;
        }
        let first = *self.first.get_or_insert(f.pts.0);
        let file_ns = f.pts.0 - first;
        if file_ns <= self.last_video {
            bump(&self.c.stats.dropped);
            return;
        }
        let fitted;
        let mut f = f;
        if let Format::Video(size) = self.c.format
            && f.buffer.0.size() != size
        {
            match self.fill.get_or_insert_with(|| Fill::new(size)).frame(f) {
                Ok(x) => fitted = x,
                Err(e) => return self.error("fit frame", &e),
            }
            f = &fitted;
        }
        match self.c.writer.append_video(f, file_ns) {
            Ok(Append::Written) => {
                bump(&self.c.stats.frames);
                self.last_video = file_ns;
            }
            Ok(Append::NotReady) => bump(&self.c.stats.writer_not_ready),
            Err(e) => self.error("append frame", &e),
        }
    }

    /// Audio is never dropped silently: a buffer the writer cannot take is not committed, so the
    /// next one shows up as a gap and is preceded by silence.
    fn written(&mut self, what: &str, r: sc_platform::Result<Append>) -> bool {
        match r {
            Ok(Append::Written) => return true,
            Ok(Append::NotReady) => bump(&self.c.stats.writer_not_ready),
            Err(e) => self.error(what, &e),
        }
        false
    }

    fn switched(&mut self) {
        self.just_switched = true;
        if let Some(f) = &mut self.fit {
            f.switched();
        }
    }

    fn sound(&mut self, a: &AudioBuffer) {
        match self.fit.as_mut().map(|f| f.fit(a)) {
            Some(Ok(Some(b))) => self.audio(&b),
            Some(Err(e)) => self.error("read sound", &e),
            Some(Ok(None)) | None => {}
        }
    }

    fn audio(&mut self, a: &AudioBuffer) {
        let start = self.c.sh.start_host();
        if a.pts.0 < start {
            return;
        }
        let threshold = self.c.sh.tuning.gap_threshold_ns;
        let filler = self
            .filler
            .get_or_insert_with(|| GapFiller::new(a.sample_rate, threshold));
        let step = filler.plan(a.pts.0, a.frames);
        let w = self.c.writer.as_mut();
        let r = append_silence(w, filler, u64::from(step.silence_frames), LIVE_WAIT);
        if !self.written("append silence", r) {
            return;
        }
        if !step.drop {
            let r = append_retry(self.c.writer.as_mut(), LIVE_WAIT, |w| {
                w.append_audio(a, step.buffer_file_ns, step.skip_frames)
            });
            if !self.written("append audio", r) {
                return;
            }
        }
        if let Some(g) = self.filler.as_mut() {
            g.commit_buffer(&step);
            self.c.stats.drift_ns.store(g.drift_ns(), Ordering::Relaxed);
            if self.first.is_none() {
                self.first = g.anchor();
            }
        }
        if !step.drop {
            self.c
                .stats
                .frames
                .fetch_add(u64::from(a.frames - step.skip_frames), Ordering::Relaxed);
        }
        let switched = std::mem::take(&mut self.just_switched);
        let Some(gap) = step.gap else { return };
        let resumes = self.c.sh.resumes.load(Ordering::Acquire);
        let resumed = std::mem::replace(&mut self.seen_resumes, resumes) != resumes;
        if switched || (resumed && gap.kind == GapKind::Gap) {
            return;
        }
        let at_rec_ns = gap.at_host_ns - start;
        self.c.sh.rec.journal(&JournalEvent::AudioGap {
            track: self.c.track_id.clone(),
            kind: gap.kind,
            at_rec_ns,
            dur_ns: gap.dur_ns,
        });
        if gap.kind == GapKind::Overlap {
            self.c.stats.overlaps.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.c.stats.gaps.fetch_add(1, Ordering::Relaxed);
        self.gaps.push(GapRecord {
            at_rec_ns,
            dur_ns: gap.dur_ns,
            extra: Extra::new(),
        });
        let quiet = self
            .last_gap_notice
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if !quiet {
            self.last_gap_notice = Some(Instant::now());
            let track = match self.c.kind {
                TrackKind::Mic => AudioTrackKind::Mic,
                TrackKind::DeviceAudio => AudioTrackKind::DeviceAudio,
                _ => AudioTrackKind::SystemAudio,
            };
            self.c.sh.notice(Notice::AudioGap {
                track,
                dur_ns: gap.dur_ns,
            });
        }
    }

    fn end_file_ns(&self, end_host: Option<i64>) -> Option<i64> {
        let written = self
            .filler
            .as_ref()
            .and_then(|g| Some(g.expected_host()? - g.anchor()?));
        file_end(end_host, self.first, written)
    }

    /// Audio still in flight when the source stops never arrives (system audio ended 40–60 ms
    /// early on the M3 Pro); the tail up to the stop is filled with silence, like any other gap.
    fn pad_tail(&mut self, end_host: Option<i64>) -> bool {
        let (Some(g), Some(end)) = (self.filler.as_mut(), end_host) else {
            return false;
        };
        let missing = g.missing(end);
        if missing == 0 {
            return false;
        }
        let ms = frames_to_ns(missing, g.rate()) as f64 / 1e6;
        let r = append_silence(self.c.writer.as_mut(), g, missing, TAIL_WAIT);
        if !self.written("append tail silence", r) {
            return false;
        }
        self.c.sh.rec.log(
            Level::Info,
            &format!("{}: {ms:.1} ms of silence up to the stop", self.c.track_id),
        );
        true
    }

    fn finish(mut self, end_host: Option<i64>) -> TrackResult {
        let end_file_ns = if self.pad_tail(end_host) {
            file_end(end_host, self.first, None)
        } else {
            self.end_file_ns(end_host)
        };
        let Worker { c, first, gaps, .. } = self;
        let r = c.writer.finish(end_file_ns);
        match &r {
            Ok(t) => {
                c.sh.rec.journal(&JournalEvent::TrackFinished {
                    track_id: c.track_id.clone(),
                    duration_ns: t.duration_ns,
                    samples: t.samples,
                });
            }
            Err(e) => {
                c.sh.rec
                    .log(Level::Error, &format!("{}: finish: {e}", c.track_id))
            }
        }
        TrackResult {
            track_id: c.track_id,
            first_host: first,
            finished: Some(r.map_err(|e| e.to_string())),
            gaps,
            stats: c.stats,
        }
    }
}

/// Devices keep delivering for a moment after the stop request (the mic ran 150 ms past it on
/// the M3 Pro), so a file ends at the stop time, or at the last audio written if that is earlier.
fn file_end(end_host: Option<i64>, first_host: Option<i64>, written: Option<i64>) -> Option<i64> {
    let end = end_host? - first_host?;
    if end <= 0 {
        return None;
    }
    Some(written.map_or(end, |w| end.min(w)))
}

#[cfg(test)]
mod tests {
    use super::file_end;

    /// Regression (wp-e2e-cli): a 4.019 s recording had a 4.171 s mic file because samples
    /// delivered after the stop were kept.
    #[test]
    fn files_end_at_the_stop() {
        let first = 1_000_000_000 + 8_000_000;
        let stop = 1_000_000_000 + 4_018_630_500;
        assert_eq!(
            file_end(Some(stop), Some(first), Some(4_170_666_667)),
            Some(stop - first)
        );
        assert_eq!(
            file_end(Some(stop), Some(first), Some(3_980_000_000)),
            Some(3_980_000_000)
        );
        assert_eq!(file_end(Some(stop), Some(first), None), Some(stop - first));
        assert_eq!(file_end(None, Some(first), Some(5)), None);
        assert_eq!(file_end(Some(stop), None, None), None);
        assert_eq!(file_end(Some(first), Some(stop), None), None);
    }
}
