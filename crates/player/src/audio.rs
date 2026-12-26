//! The edited timeline's audio: every audio track read through the clips, at each track's gain,
//! with clip mute and speed (pitch kept by Signalsmith Stretch) and short fades at every cut
//! (ARCHITECTURE §7).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use sc_core::edit::{Doc, starts};
use sc_core::project::{Clip, Edl, Fades, ProjectV1, SoundFix, Track, TrackKind};
use sc_core::sounds::Sound;
use sc_platform::{Decoder, Result};
use signalsmith_stretch::Stretch;

use crate::voice::{Reader, Tracks};

pub const CHANNELS: u16 = 2;
pub const CUT_FADE_NS: i64 = 5_000_000;

/// The recording's own audio tracks (not the microphones of camera takes, which play only where
/// their take's clips are on the camera lane, ADR-080).
pub fn audio_track_ids(project: &ProjectV1) -> Vec<String> {
    project
        .recording
        .tracks
        .iter()
        .filter(|t| t.kind.is_audio() && t.take.is_none())
        .map(|t| t.id.clone())
        .collect()
}

/// Whether any audio at all can play: the recording's own, or the microphone of a camera take or
/// a voice-over that is on the timeline.
pub fn has_audio(project: &ProjectV1) -> bool {
    let doc = sc_core::takes::timeline_doc(project);
    let tracks = &project.recording.tracks;
    tracks.iter().any(|t| t.kind.is_audio() && in_use(t, &doc))
        || project
            .sound_tracks
            .iter()
            .any(|t| doc.sounds.iter().any(|s| s.track_id == t.id))
}

/// The tracks `doc` plays, muted ones left out, and whether each is laid over the timeline.
pub fn heard<'a>(project: &'a ProjectV1, doc: &Doc) -> Vec<(&'a Track, bool)> {
    let muted = |t: &Track| doc.audio_mix.get(&t.id).is_some_and(|m| m.muted);
    let on = |t: &Track| doc.sounds.iter().any(|s| s.track_id == t.id);
    let recorded = project.recording.tracks.iter();
    let recorded = recorded.filter(|t| t.kind.is_audio() && in_use(t, doc));
    let laid_over = project.sound_tracks.iter().filter(|t| on(t));
    recorded
        .map(|t| (t, false))
        .chain(laid_over.map(|t| (t, true)))
        .filter(|(t, _)| !muted(t))
        .collect()
}

/// Not a track of a camera take that is no longer on the timeline.
pub(crate) fn in_use(t: &Track, doc: &Doc) -> bool {
    t.take.as_deref().is_none_or(|take| {
        let clips = doc.camera_clips();
        clips
            .clips
            .iter()
            .any(|c| !c.hidden && c.source.as_deref() == Some(take))
    })
}

fn db_to_gain(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

fn mix_gain(doc: &Doc, track: &str) -> f32 {
    match doc.audio_mix.get(track) {
        Some(m) if m.muted => 0.0,
        Some(m) => db_to_gain(m.gain_db),
        None => 1.0,
    }
}

struct ClipAudio {
    index: usize,
    end_frame: u64,
    /// Each track the clip plays, with its gain.
    readers: Vec<(Reader, f32)>,
    stretch: Option<Stretched>,
}

struct Stretched {
    s: Stretch,
    ratio: f64,
    owed_in: f64,
    drop_out: usize,
}

/// Which audio a lane plays and through which clips: everything through the screen's clips
/// while the camera is linked; otherwise system and device audio with the screen and the microphone with the
/// camera. A camera take's microphone plays only through the camera clips of that take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaneKind {
    All,
    Screen,
    Camera,
}

impl LaneKind {
    fn plays(self, kind: &TrackKind) -> bool {
        match self {
            LaneKind::All => kind.is_audio(),
            LaneKind::Screen => matches!(kind, TrackKind::SystemAudio | TrackKind::DeviceAudio),
            LaneKind::Camera => matches!(kind, TrackKind::Mic),
        }
    }

    fn edl(self, doc: &Doc) -> &Edl {
        match self {
            LaneKind::Camera => doc.camera_clips(),
            _ => &doc.edl,
        }
    }
}

/// Pulls the mixed timeline audio, interleaved stereo f32 at `rate`, from any timeline position.
pub struct TimelineAudio {
    tracks: Arc<Tracks>,
    rate: u32,
    lanes: Vec<Lane>,
    sounds: SoundLane,
    fades: Fades,
    buf: Vec<f32>,
    measuring: Option<Measuring>,
}

/// Measures what `doc` needs before it can be heard with its sound fixes.
struct Measuring {
    doc: Doc,
    stop: Arc<AtomicBool>,
    job: JoinHandle<Result<()>>,
}

impl Measuring {
    fn start(tracks: Arc<Tracks>, doc: Doc) -> Option<Measuring> {
        let stop = Arc::new(AtomicBool::new(false));
        let (canceled, wanted) = (stop.clone(), doc.clone());
        let job = std::thread::Builder::new()
            .name("sc-measure".into())
            .spawn(move || tracks.measure(&wanted, &|| canceled.load(Ordering::Relaxed)))
            .inspect_err(|e| tracing::warn!("measuring thread: {e}"))
            .ok()?;
        Some(Measuring { doc, stop, job })
    }
}

impl Drop for TimelineAudio {
    fn drop(&mut self) {
        self.stop_measuring();
    }
}

/// `doc` without what needs its tracks measured.
pub(crate) fn unmeasured(doc: &Doc) -> Doc {
    let mut plain = Doc {
        sound_fix: SoundFix::default(),
        ..doc.clone()
    };
    for s in &mut plain.sounds {
        s.duck_db = 0.0;
    }
    plain
}

impl TimelineAudio {
    pub fn new(
        project: Arc<ProjectV1>,
        dir: &Path,
        decoder: Arc<dyn Decoder>,
        doc: Doc,
        rate: u32,
    ) -> TimelineAudio {
        TimelineAudio::with_tracks(project, dir, decoder, doc, rate, None)
    }

    /// Only the tracks named in `only`, each as loud as in the whole mix.
    pub fn with_tracks(
        project: Arc<ProjectV1>,
        dir: &Path,
        decoder: Arc<dyn Decoder>,
        doc: Doc,
        rate: u32,
        only: Option<Vec<String>>,
    ) -> TimelineAudio {
        let mut a = TimelineAudio {
            tracks: Arc::new(Tracks::new(project, dir, decoder, rate, only)),
            rate: rate.max(1),
            lanes: Vec::new(),
            sounds: SoundLane::default(),
            fades: Fades::default(),
            buf: Vec::new(),
            measuring: None,
        };
        a.set_doc(doc);
        a
    }

    fn kinds(&self, doc: &Doc) -> Vec<LaneKind> {
        if doc.linked() {
            return vec![LaneKind::All];
        }
        let mic = self
            .tracks
            .project
            .recording
            .tracks
            .iter()
            .any(|t| LaneKind::Camera.plays(&t.kind) && t.take.is_none())
            || doc.camera_clips().clips.iter().any(|c| c.source.is_some());
        let mut v = vec![LaneKind::Screen];
        if mic {
            v.push(LaneKind::Camera);
        }
        v
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn frame_of(&self, tl_ns: i64) -> u64 {
        (i128::from(tl_ns.max(0)) * i128::from(self.rate) / 1_000_000_000) as u64
    }

    pub fn len_frames(&self) -> u64 {
        self.lanes.first().map_or(0, Lane::len_frames)
    }

    pub fn position(&self) -> u64 {
        self.lanes.first().map_or(0, |l| l.pos)
    }

    pub fn set_doc(&mut self, doc: Doc) {
        self.sounds.set_doc(&doc, &self.tracks);
        self.fades = doc.fades.clone();
        let kinds = self.kinds(&doc);
        if kinds != self.lanes.iter().map(|l| l.kind).collect::<Vec<_>>() {
            let pos = self.position();
            self.lanes = kinds
                .into_iter()
                .map(|k| {
                    let mut l = Lane::new(self.tracks.clone(), doc.clone(), k);
                    l.pos = pos;
                    l
                })
                .collect();
            return;
        }
        for l in &mut self.lanes {
            l.set_doc(doc.clone());
        }
    }

    /// [`TimelineAudio::set_doc`] that never waits: `doc` plays without its sound fixes, and its
    /// music doesn't get quieter for speech, until [`TimelineAudio::measured`] says so.
    pub fn set_doc_now(&mut self, doc: Doc) {
        if self.tracks.ready(&doc) {
            self.stop_measuring();
            return self.set_doc(doc);
        }
        self.set_doc(unmeasured(&doc));
        match &mut self.measuring {
            Some(m) => m.doc = doc,
            None => self.measuring = Measuring::start(self.tracks.clone(), doc),
        }
    }

    /// True once after measuring ended and the document took its sound fixes.
    pub fn measured(&mut self) -> bool {
        let Some(m) = self.measuring.take_if(|m| m.job.is_finished()) else {
            return false;
        };
        match m.job.join() {
            Ok(Ok(())) => {
                self.set_doc_now(m.doc);
                true
            }
            Ok(Err(e)) => {
                tracing::warn!("measure the sound: {e}");
                false
            }
            Err(_) => false,
        }
    }

    fn stop_measuring(&mut self) {
        if let Some(m) = self.measuring.take() {
            m.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn seek(&mut self, tl_ns: i64) {
        self.sounds.readers.clear();
        for l in &mut self.lanes {
            l.seek(tl_ns);
        }
    }

    /// Fills all of `out` (whole stereo frames) and moves on; silence past the end.
    pub fn read(&mut self, out: &mut [f32]) -> Result<()> {
        let (from, end) = (self.position(), self.len_frames());
        let Some((first, rest)) = self.lanes.split_first_mut() else {
            out.fill(0.0);
            return Ok(());
        };
        first.read(out)?;
        for l in rest {
            self.buf.resize(out.len(), 0.0);
            l.read(&mut self.buf)?;
            for (o, s) in out.iter_mut().zip(&self.buf) {
                *o = (*o + s).clamp(-1.0, 1.0);
            }
        }
        let left = usize::try_from(end.saturating_sub(from)).unwrap_or(usize::MAX);
        let n = (out.len() / usize::from(CHANNELS)).min(left);
        let heard = &mut out[..n * usize::from(CHANNELS)];
        self.sounds.mix_into(heard, from, &self.tracks)?;
        self.fade(heard, from, end);
        Ok(())
    }

    /// The whole video fading in and out (ADR-123).
    fn fade(&self, out: &mut [f32], from: u64, end: u64) {
        let ns = |frame: u64| (i128::from(frame) * 1_000_000_000 / i128::from(self.rate)) as i64;
        let (total, frames) = (ns(end), (out.len() / usize::from(CHANNELS)) as u64);
        let full = |frame| self.fades.at(ns(frame), total) >= 1.0;
        if self.fades.is_off() || (full(from) && full(from + frames)) {
            return;
        }
        for (k, f) in out.chunks_exact_mut(usize::from(CHANNELS)).enumerate() {
            let x = self.fades.at(ns(from + k as u64), total);
            let g = (0.5 - 0.5 * (std::f64::consts::PI * x).cos()) as f32;
            for v in f {
                *v *= g;
            }
        }
    }
}

/// Sounds laid over the timeline (ADR-106, ADR-122), each at its own speed and time.
#[derive(Default)]
struct SoundLane {
    rate: u32,
    doc: Option<Doc>,
    /// When someone speaks, for the music that gets quieter then.
    speech: Vec<(i64, i64)>,
    items: Vec<SoundItem>,
    /// The sounds playing now, by their place in `items`, and the frame each reads next.
    readers: BTreeMap<usize, (Reader, u64)>,
    buf: Vec<f32>,
}

#[derive(PartialEq)]
struct SoundItem {
    track_id: String,
    start: u64,
    end: u64,
    src_in_ns: i64,
    gain: f32,
    fixes: (bool, bool),
    /// The same recording goes on without a cut before and after.
    joined: (bool, bool),
    /// It fades or gets quieter for speech.
    changes: bool,
    sound: Sound,
}

/// How long music takes to get quieter before someone speaks, and to come back after.
const DUCK_NS: (i64, i64) = (300_000_000, 600_000_000);

/// How far the music is down for `speech` at `tl`, from 0 to 1.
fn ducked(speech: &[(i64, i64)], tl: i64) -> f64 {
    let next = speech.partition_point(|s| s.0 <= tl);
    let before = speech
        .get(next)
        .map_or(0.0, |s| 1.0 - (s.0 - tl) as f64 / DUCK_NS.0 as f64);
    let after = next.checked_sub(1).map_or(0.0, |i| {
        1.0 - (tl - speech[i].1).max(0) as f64 / DUCK_NS.1 as f64
    });
    before.max(after).max(0.0)
}

impl SoundLane {
    fn set_doc(&mut self, doc: &Doc, tracks: &Tracks) {
        let rate = tracks.rate;
        self.speech = tracks.speech(doc).unwrap_or_else(|e| {
            tracing::warn!("the music can't follow the voices: {e}");
            Vec::new()
        });
        let frame = |ns: i64| (i128::from(ns.max(0)) * i128::from(rate) / 1_000_000_000) as u64;
        let mut items: Vec<SoundItem> = doc
            .sounds
            .iter()
            .map(|s| SoundItem {
                track_id: s.track_id.clone(),
                start: frame(s.start_tl_ns),
                end: frame(s.end_tl_ns()),
                src_in_ns: s.src_in_ns,
                gain: if tracks.plays(&s.track_id) {
                    mix_gain(doc, &s.track_id)
                } else {
                    0.0
                },
                changes: s.fade_in_ns > 0 || s.fade_out_ns > 0 || s.duck_db > 0.0,
                sound: s.clone(),
                fixes: (doc.sound_fix.even_loudness, doc.sound_fix.less_noise),
                joined: (false, false),
            })
            .collect();
        for (i, s) in doc.sounds.iter().enumerate() {
            let next = doc.sounds.iter().position(|n| {
                n.track_id == s.track_id
                    && n.start_tl_ns == s.end_tl_ns()
                    && n.src_in_ns == s.src_in_ns + (s.end_tl_ns() - s.start_tl_ns)
            });
            if let Some(n) = next {
                items[i].joined.1 = true;
                items[n].joined.0 = true;
            }
        }
        self.rate = rate;
        self.doc = Some(doc.clone());
        if items != self.items {
            self.items = items;
            self.readers.clear();
        }
    }

    fn mix_into(&mut self, out: &mut [f32], from: u64, tracks: &Tracks) -> Result<()> {
        let Some(doc) = &self.doc else {
            return Ok(());
        };
        let ch = usize::from(CHANNELS);
        let to = from + (out.len() / ch) as u64;
        let fade = (CUT_FADE_NS as f64 * f64::from(self.rate) / 1e9).max(1.0);
        let ns = |frame: u64| (i128::from(frame) * 1_000_000_000 / i128::from(self.rate)) as i64;
        let total = doc.duration();
        for (i, s) in self.items.iter().enumerate() {
            let (a, b) = (s.start.max(from), s.end.min(to));
            if a >= b || s.gain == 0.0 {
                self.readers.remove(&i);
                continue;
            }
            let mut reader = match self.readers.remove(&i) {
                Some((r, next)) if next == a => r,
                _ => {
                    let into = i128::from(a - s.start) * 1_000_000_000 / i128::from(self.rate);
                    tracks.open(doc, &s.track_id, s.src_in_ns + into as i64)?
                }
            };
            self.buf.resize((b - a) as usize * ch, 0.0);
            reader.read(&mut self.buf)?;
            let at = (a - from) as usize * ch;
            let frames = out[at..]
                .chunks_exact_mut(ch)
                .zip(self.buf.chunks_exact(ch));
            for (k, (o, v)) in (a..b).zip(frames) {
                let from_start = if s.joined.0 {
                    f64::MAX
                } else {
                    (k - s.start) as f64 + 0.5
                };
                let to_end = if s.joined.1 {
                    f64::MAX
                } else {
                    (s.end - k) as f64 - 0.5
                };
                let edge = from_start.min(to_end);
                let mut g = s.gain * (edge / fade).min(1.0) as f32;
                if s.changes {
                    let tl = ns(k);
                    g *= s.sound.faded(tl, total) as f32;
                    let down = s.sound.duck_db * ducked(&self.speech, tl);
                    if down > 0.0 {
                        g *= db_to_gain(-down);
                    }
                }
                for (o, v) in o.iter_mut().zip(v) {
                    *o = (*o + v * g).clamp(-1.0, 1.0);
                }
            }
            self.readers.insert(i, (reader, b));
        }
        Ok(())
    }
}

struct Lane {
    kind: LaneKind,
    files: Arc<Tracks>,
    doc: Doc,
    /// The lane's tracks: id, gain, and the camera take they belong to.
    tracks: Vec<(String, f32, Option<String>)>,
    rate: u32,
    starts_frames: Vec<u64>,
    cuts: Vec<u64>,
    pos: u64,
    cur: Option<ClipAudio>,
    scratch: Vec<f32>,
    mix: Vec<f32>,
}

impl Lane {
    fn new(files: Arc<Tracks>, doc: Doc, kind: LaneKind) -> Lane {
        let mut a = Lane {
            kind,
            rate: files.rate,
            files,
            doc: doc.clone(),
            tracks: Vec::new(),
            starts_frames: Vec::new(),
            cuts: Vec::new(),
            pos: 0,
            cur: None,
            scratch: Vec::new(),
            mix: Vec::new(),
        };
        a.set_doc(doc);
        a
    }

    fn frame_of(&self, tl_ns: i64) -> u64 {
        (i128::from(tl_ns.max(0)) * i128::from(self.rate) / 1_000_000_000) as u64
    }

    fn ns_of(&self, frame: u64) -> i64 {
        (i128::from(frame) * 1_000_000_000 / i128::from(self.rate)) as i64
    }

    fn len_frames(&self) -> u64 {
        *self.starts_frames.last().unwrap_or(&0)
    }

    fn set_doc(&mut self, doc: Doc) {
        let kind = self.kind;
        self.tracks = self
            .files
            .project
            .recording
            .tracks
            .iter()
            .filter(|t| kind.plays(&t.kind) && (kind == LaneKind::Camera || t.take.is_none()))
            .filter(|t| self.files.plays(&t.id))
            .map(|t| (t.id.clone(), mix_gain(&doc, &t.id), t.take.clone()))
            .collect();
        let edl = kind.edl(&doc);
        self.starts_frames = starts(edl).into_iter().map(|t| self.frame_of(t)).collect();
        self.cuts = edl
            .clips
            .windows(2)
            .enumerate()
            .filter(|(_, w)| !continues(&w[0], &w[1]))
            .map(|(i, _)| self.starts_frames[i + 1])
            .collect();
        self.doc = doc;
        self.cur = None;
    }

    fn seek(&mut self, tl_ns: i64) {
        self.pos = self.frame_of(tl_ns);
        self.cur = None;
    }

    fn read(&mut self, out: &mut [f32]) -> Result<()> {
        let ch = usize::from(CHANNELS);
        let frames = out.len() / ch;
        let mut done = 0;
        while done < frames {
            if self.cur.as_ref().is_none_or(|c| self.pos >= c.end_frame) {
                self.enter_clip_at_pos()?;
            }
            let Some(end) = self.cur.as_ref().map(|c| c.end_frame) else {
                out[done * ch..frames * ch].fill(0.0);
                self.pos += (frames - done) as u64;
                break;
            };
            let n = ((end - self.pos) as usize).min(frames - done);
            self.render_clip(&mut out[done * ch..(done + n) * ch])?;
            self.apply_fades(&mut out[done * ch..(done + n) * ch], self.pos);
            self.pos += n as u64;
            done += n;
        }
        for s in &mut out[..frames * ch] {
            *s = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        Ok(())
    }

    fn edl(&self) -> &Edl {
        self.kind.edl(&self.doc)
    }

    fn enter_clip_at_pos(&mut self) -> Result<()> {
        let st = &self.starts_frames;
        let total = *st.last().unwrap_or(&0);
        if self.pos >= total || self.edl().clips.is_empty() {
            self.cur = None;
            return Ok(());
        }
        let index = st.partition_point(|s| *s <= self.pos).saturating_sub(1);
        let clip = self.edl().clips[index].clone();
        let into_ns = self.ns_of(self.pos - st[index]);
        let rec = clip.rec_at(into_ns);
        let end_frame = st[index + 1];
        let keep = self.cur.take().filter(|c| {
            c.index + 1 == index
                && c.stretch.is_none()
                && into_ns == 0
                && continues(&self.edl().clips[c.index], &clip)
        });
        let readers = match keep {
            Some(c) => c.readers,
            None => self.open_readers(rec, &clip)?,
        };
        let mut cur = ClipAudio {
            index,
            end_frame,
            readers,
            stretch: None,
        };
        if !clip.speed.is_one() && !clip.is_hold() {
            let mut s = Stretch::preset_default(u32::from(CHANNELS), self.rate);
            let ratio = clip.speed.factor();
            let mut pre_in = vec![0f32; s.input_latency() * usize::from(CHANNELS)];
            self.mix_sources(&mut cur, &mut pre_in)?;
            s.seek(&pre_in, ratio);
            cur.stretch = Some(Stretched {
                drop_out: s.output_latency(),
                s,
                ratio,
                owed_in: 0.0,
            });
        }
        self.cur = Some(cur);
        Ok(())
    }

    /// Readers for the tracks `clip` plays: the recording's own, or its take's microphone.
    fn open_readers(&self, rec: i64, clip: &Clip) -> Result<Vec<(Reader, f32)>> {
        if clip.hidden || clip.is_hold() {
            return Ok(Vec::new());
        }
        self.tracks
            .iter()
            .filter(|(_, _, take)| *take == clip.source)
            .map(|(id, gain, _)| Ok((self.files.open(&self.doc, id, rec)?, *gain)))
            .collect()
    }

    /// Source audio (all tracks at their gains) into `out`, advancing the readers.
    fn mix_sources(&mut self, cur: &mut ClipAudio, out: &mut [f32]) -> Result<()> {
        out.fill(0.0);
        self.scratch.resize(out.len(), 0.0);
        let muted = {
            let c = &self.edl().clips[cur.index];
            c.muted || c.hidden
        };
        for (r, gain) in cur.readers.iter_mut() {
            let gain = *gain;
            r.read(&mut self.scratch[..out.len()])?;
            if muted || gain == 0.0 {
                continue;
            }
            for (o, s) in out.iter_mut().zip(&self.scratch) {
                *o += s * gain;
            }
        }
        Ok(())
    }

    fn render_clip(&mut self, out: &mut [f32]) -> Result<()> {
        let Some(mut cur) = self.cur.take() else {
            out.fill(0.0);
            return Ok(());
        };
        let r = match cur.stretch.take() {
            None => self.mix_sources(&mut cur, out),
            Some(mut st) => {
                let r = self.stretch_into(&mut cur, &mut st, out);
                cur.stretch = Some(st);
                r
            }
        };
        self.cur = Some(cur);
        r
    }

    /// The stretcher's first `output_latency` frames come before the clip's first sample, so
    /// they are produced and dropped.
    fn stretch_into(
        &mut self,
        cur: &mut ClipAudio,
        st: &mut Stretched,
        out: &mut [f32],
    ) -> Result<()> {
        let ch = usize::from(CHANNELS);
        let mut want = out.len() / ch;
        let mut filled = 0;
        let mut sink = Vec::new();
        while want > 0 {
            let dropping = st.drop_out.min(4096);
            let n_out = if dropping > 0 { dropping } else { want };
            st.owed_in += n_out as f64 * st.ratio;
            let n_in = st.owed_in.floor() as usize;
            st.owed_in -= n_in as f64;
            let mut input = std::mem::take(&mut self.mix);
            input.resize(n_in * ch, 0.0);
            self.mix_sources(cur, &mut input)?;
            if dropping > 0 {
                sink.resize(n_out * ch, 0.0);
                st.s.process(&input, &mut sink);
                st.drop_out -= dropping;
            } else {
                st.s.process(&input, &mut out[filled * ch..(filled + n_out) * ch]);
                filled += n_out;
                want -= n_out;
            }
            self.mix = input;
        }
        Ok(())
    }

    fn apply_fades(&self, out: &mut [f32], from: u64) {
        if self.cuts.is_empty() {
            return;
        }
        let ch = usize::from(CHANNELS);
        let f = (i128::from(CUT_FADE_NS) * i128::from(self.rate) / 1_000_000_000) as f64;
        if f < 1.0 {
            return;
        }
        let n = (out.len() / ch) as u64;
        let to = from + n;
        let k = self.cuts.partition_point(|c| (*c as f64) + f < from as f64);
        for &cut in &self.cuts[k..] {
            if (cut as f64) - f > to as f64 {
                break;
            }
            for i in 0..n {
                let p = from + i;
                let d = if p < cut {
                    (cut - p) as f64 - 0.5
                } else {
                    (p - cut) as f64 + 0.5
                };
                if d >= f {
                    continue;
                }
                let g = (0.5 - 0.5 * (std::f64::consts::PI * d / f).cos()) as f32;
                for c in 0..ch {
                    out[i as usize * ch + c] *= g;
                }
            }
        }
    }
}

/// `b` picks up exactly where `a` stops, at normal speed: there is no cut to hear.
fn continues(a: &Clip, b: &Clip) -> bool {
    a.src_out_rec_ns == b.src_in_rec_ns
        && a.speed == b.speed
        && a.speed.is_one()
        && a.source == b.source
        && a.hidden == b.hidden
        && a.muted == b.muted
}
