use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::project::ProjectV1;
use sc_geometry::{RectPx, SizePx};
use sc_platform::{DecodedFrame, Decoder, Error, FrameBuffer, Result, VideoReader};

/// Sequential frames across screen segments (ARCHITECTURE §7). Only the active segment keeps a
/// reader open; a request earlier than the previous one restarts from the first segment.
pub struct SegmentFrameSource {
    decoder: Arc<dyn Decoder>,
    segs: Vec<Seg>,
    active: Option<Active>,
    carry: Option<(usize, FrameBuffer)>,
    carry_known: bool,
    last_t: Option<i64>,
}

/// A request further ahead than this reopens the reader at the new time instead of decoding
/// every frame in between.
pub const SEEK_AHEAD_NS: i64 = 1_500_000_000;

struct Seg {
    id: String,
    start: i64,
    end: Option<i64>,
    frame_px: SizePx,
    content_px: RectPx,
    path: PathBuf,
}

impl Seg {
    fn limit(&self) -> Option<i64> {
        self.end.map(|e| e - self.start)
    }

    fn err(&self, e: Error) -> Error {
        Error::Other(format!(
            "sc_decode: reading segment {} ({}): {e}",
            self.id,
            self.path.display()
        ))
    }
}

type Reader = Box<dyn VideoReader>;

/// A place in a video file: `current` is the newest frame at or before the time last asked for,
/// `pending` the one after it once it has been read.
struct Cursor {
    reader: Option<Reader>,
    current: Option<DecodedFrame>,
    pending: Option<DecodedFrame>,
}

impl Cursor {
    fn new(reader: Reader) -> Cursor {
        Cursor {
            reader: Some(reader),
            current: None,
            pending: None,
        }
    }

    /// At `rel`, opened there. A request past the last frame finds that frame.
    fn at(open: &dyn Fn(i64) -> Result<Reader>, rel: i64, limit: Option<i64>) -> Result<Cursor> {
        let near = limit.map_or(rel, |l| rel.min(l - 1));
        let mut from = near;
        let mut back = SEEK_AHEAD_NS;
        loop {
            let mut c = Cursor::new(open(from.max(0))?);
            c.advance(rel, limit)?;
            if from <= 0 || c.current.is_some() || c.pending.is_some() {
                return Ok(c);
            }
            from = near.saturating_sub(back);
            back = back.saturating_mul(4);
        }
    }

    /// Frames from `limit` on are not there.
    fn advance(&mut self, rel: i64, limit: Option<i64>) -> Result<()> {
        loop {
            let next = match self.pending.take() {
                Some(f) => Some(f),
                None => match self.reader.as_mut() {
                    Some(r) => r.next_frame()?,
                    None => return Ok(()),
                },
            };
            let Some(next) = next.filter(|f| limit.is_none_or(|l| f.file_ns < l)) else {
                self.reader = None;
                return Ok(());
            };
            if next.file_ns > rel {
                self.pending = Some(next);
                return Ok(());
            }
            self.current = Some(next);
        }
    }
}

struct Active {
    seg: usize,
    at: Cursor,
}

impl SegmentFrameSource {
    pub fn open(
        project: &ProjectV1,
        dir: &Path,
        decoder: Arc<dyn Decoder>,
    ) -> Result<SegmentFrameSource> {
        let mut segments: Vec<_> = project.recording.screen.segments.iter().collect();
        segments.sort_by_key(|s| s.start_rec_ns);
        let mut segs = Vec::with_capacity(segments.len());
        for (i, s) in segments.iter().enumerate() {
            let track = project
                .recording
                .tracks
                .iter()
                .find(|t| t.id == s.track_id)
                .ok_or_else(|| {
                    Error::NotFound(format!(
                        "sc_decode: track {} of segment {} is not in project.json",
                        s.track_id, s.id
                    ))
                })?;
            let next_start = segments.get(i + 1).map(|n| n.start_rec_ns);
            let end = match (s.end_rec_ns, next_start) {
                (Some(e), Some(n)) => Some(e.min(n)),
                (e, n) => e.or(n),
            };
            segs.push(Seg {
                id: s.id.clone(),
                start: s.start_rec_ns,
                end,
                frame_px: s.frame_px,
                content_px: s.content_px,
                path: track.path_in(dir)?,
            });
        }
        Ok(SegmentFrameSource {
            decoder,
            segs,
            active: None,
            carry: None,
            carry_known: false,
            last_t: None,
        })
    }

    /// `None` before any frame exists. `held` marks a frame that is not the active segment's own
    /// at `t` (a gap, before its first frame, a dropped segment); the id and sizes are those of
    /// the segment the frame came from.
    pub fn frame_at(&mut self, t_rec_ns: i64) -> Result<Option<SegmentFrame>> {
        let fresh = self.last_t.is_none();
        let first = self.try_frame_at(t_rec_ns);
        if first.is_ok() {
            return first;
        }
        self.start_over();
        if fresh {
            return first;
        }
        // iOS ends the decoders of an app that was in the background.
        let again = self.try_frame_at(t_rec_ns);
        if again.is_err() {
            self.start_over();
        }
        again
    }

    fn start_over(&mut self) {
        self.active = None;
        self.last_t = None;
    }

    fn try_frame_at(&mut self, t_rec_ns: i64) -> Result<Option<SegmentFrame>> {
        let last = self.last_t;
        self.last_t = Some(t_rec_ns);
        let k = self.segs.partition_point(|s| s.start <= t_rec_ns);
        let Some(k) = k.checked_sub(1) else {
            return Ok(None);
        };
        let rel = t_rec_ns - self.segs[k].start;
        let here = self.active.as_ref().filter(|a| a.seg == k);
        let showing = here.and_then(|a| Some(a.at.current.as_ref()?.file_ns));
        if jumps(last, t_rec_ns, showing, rel) {
            self.carry = None;
            self.carry_known = false;
            let at = self.cursor(k, rel)?;
            self.active = Some(Active { seg: k, at });
        } else if here.is_none() {
            self.switch_to(k)?;
        }
        let seg = &self.segs[k];
        let Some(Active { at, .. }) = self.active.as_mut() else {
            return Ok(None);
        };
        at.advance(rel, seg.limit()).map_err(|e| seg.err(e))?;
        let past_end = seg.end.is_some_and(|e| t_rec_ns >= e);
        if let Some(f) = at.current.as_ref().map(|c| c.frame.clone()) {
            return Ok(Some(self.shown(k, f, past_end)));
        }
        if !self.carry_known {
            self.find_carry(k)?;
        }
        Ok(self.carry.clone().map(|(j, f)| self.shown(j, f, true)))
    }

    /// The last frame of the nearest earlier segment that has one.
    fn find_carry(&mut self, k: usize) -> Result<()> {
        self.carry_known = true;
        for j in (0..k).rev() {
            let last = self.segs[j].limit().map_or(0, |l| (l - 1).max(0));
            let mut prev = self.cursor(j, last)?;
            prev.advance(i64::MAX, self.segs[j].limit())
                .map_err(|e| self.segs[j].err(e))?;
            if let Some(f) = prev.current {
                self.carry = Some((j, f.frame));
                break;
            }
        }
        Ok(())
    }

    fn shown(&self, seg: usize, frame: FrameBuffer, held: bool) -> SegmentFrame {
        let s = &self.segs[seg];
        SegmentFrame {
            segment_id: s.id.clone(),
            frame_px: s.frame_px,
            content_px: s.content_px,
            frame,
            held,
        }
    }

    fn switch_to(&mut self, k: usize) -> Result<()> {
        match self.active.take() {
            Some(mut a) if a.seg + 1 == k => {
                let seg = &self.segs[a.seg];
                a.at.advance(i64::MAX, seg.limit())
                    .map_err(|e| seg.err(e))?;
                if let Some(f) = a.at.current {
                    self.carry = Some((a.seg, f.frame));
                }
                self.carry_known = self.carry.is_some();
            }
            _ => {
                self.carry = None;
                self.carry_known = false;
            }
        }
        self.active = Some(Active {
            seg: k,
            at: Cursor::new(self.open_segment(k, 0).map_err(|e| self.segs[k].err(e))?),
        });
        Ok(())
    }

    fn cursor(&self, j: usize, rel: i64) -> Result<Cursor> {
        Cursor::at(
            &|from| self.open_segment(j, from),
            rel,
            self.segs[j].limit(),
        )
        .map_err(|e| self.segs[j].err(e))
    }

    fn open_segment(&self, j: usize, from_rel: i64) -> Result<Reader> {
        let seg = &self.segs[j];
        let reader = if from_rel > 0 {
            self.decoder.open_video_at(&seg.path, from_rel)
        } else {
            self.decoder.open_video(&seg.path)
        }?;
        let size = reader.size();
        if size != seg.frame_px {
            tracing::warn!(
                segment = %seg.id,
                "decoded size {}x{} differs from frame_px {}x{}",
                size.w,
                size.h,
                seg.frame_px.w,
                seg.frame_px.h
            );
        }
        Ok(reader)
    }
}

/// Whether the frame at `t` needs the file opened again there. A step back that stays within the
/// frame `showing` (as after a held frame) does not.
fn jumps(last: Option<i64>, t: i64, showing: Option<i64>, rel: i64) -> bool {
    match last {
        None => true,
        Some(l) if t < l => showing.is_none_or(|from| rel < from),
        Some(l) => t - l > SEEK_AHEAD_NS,
    }
}

/// Sequential frames of one continuous video track (the camera), at recording time
/// `first_sample_offset_ns + file time`. Holds the newest frame at or before the requested time;
/// a request before that frame, or far ahead, reopens the file there.
pub struct TrackFrameSource {
    decoder: Arc<dyn Decoder>,
    path: PathBuf,
    offset: i64,
    at: Option<Cursor>,
    last_t: Option<i64>,
}

impl TrackFrameSource {
    /// `None` when the project has no track `track_id`. The decoder opens the file for its first
    /// frame, so one that fails then can be asked again.
    pub fn open(
        project: &ProjectV1,
        dir: &Path,
        decoder: Arc<dyn Decoder>,
        track_id: &str,
    ) -> Result<Option<TrackFrameSource>> {
        let Some(track) = project.recording.tracks.iter().find(|t| t.id == track_id) else {
            return Ok(None);
        };
        let path = track.path_in(dir)?;
        if !path.is_file() {
            return Err(Error::NotFound(path.display().to_string()));
        }
        Ok(Some(TrackFrameSource {
            decoder,
            path,
            offset: track.first_sample_offset_ns,
            at: None,
            last_t: None,
        }))
    }

    pub fn frame_at(&mut self, t_rec_ns: i64) -> Result<Option<FrameBuffer>> {
        let had = self.at.is_some();
        let first = self.try_frame_at(t_rec_ns);
        if first.is_ok() || !had {
            return first;
        }
        self.try_frame_at(t_rec_ns)
    }

    /// An error leaves no cursor, so the next request opens the file again.
    fn try_frame_at(&mut self, t_rec_ns: i64) -> Result<Option<FrameBuffer>> {
        let rel = t_rec_ns - self.offset;
        let last = self.last_t.take();
        let kept = self.at.take().filter(|c| match last {
            None => rel <= SEEK_AHEAD_NS,
            Some(_) => !jumps(last, t_rec_ns, c.current.as_ref().map(|f| f.file_ns), rel),
        });
        let mut at = match kept {
            Some(c) => c,
            None => Cursor::at(
                &|from| self.decoder.open_video_at(&self.path, from),
                rel,
                None,
            )?,
        };
        at.advance(rel, None)?;
        let shown = at.current.as_ref().or(at.pending.as_ref());
        let shown = shown.map(|f| f.frame.clone());
        self.at = Some(at);
        self.last_t = Some(t_rec_ns);
        Ok(shown)
    }
}

#[derive(Debug, Clone)]
pub struct SegmentFrame {
    pub segment_id: String,
    pub frame_px: SizePx,
    pub content_px: RectPx,
    pub frame: FrameBuffer,
    pub held: bool,
}

/// `round(n·1e9/fps)` for every `n` whose time is before `duration_ns`.
pub fn cfr_frame_times(duration_ns: i64, fps: u32) -> impl Iterator<Item = i64> {
    let fps = i128::from(fps);
    (0i128..)
        .map_while(move |n| {
            if fps == 0 {
                return None;
            }
            i64::try_from((2 * n * 1_000_000_000 + fps) / (2 * fps)).ok()
        })
        .take_while(move |&t| t < duration_ns)
}
