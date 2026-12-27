//! Even loudness and less noise (ADR-107). A track is measured once from end to end, so what plays
//! at a moment never depends on where playback started and preview and export are the same.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use sc_core::edit::Doc;
use sc_core::project::{Clip, ProjectV1, Track, TrackKind};
use sc_decode::TrackAudio;
use sc_platform::{Decoder, Error, Result};

use crate::audio::{CHANNELS, in_use};

const CH: usize = CHANNELS as usize;
const RATE: u32 = 48_000;
const BLOCK: usize = 4_800;
const BLOCKS_PER_S: f64 = 10.0;
const MAX_BLOCKS: usize = 24 * 3600 * 10;

/// What speech is brought to, in LUFS: the usual level for podcasts and screencasts.
const TARGET: f64 = -16.0;
/// The most a passage may differ from the gain of the whole track, in dB.
const RIDE: f64 = 15.0;
const GAIN_RANGE: (f64, f64) = (-20.0, 24.0);
const PEAK_DB: f64 = -1.5;

const N: usize = 1024;
const QUIET_BLOCKS: usize = 300;
const DIGITAL_SILENCE: f32 = 1e-8;
/// The least the voice must stand out from the quiet parts, or they are not only noise.
const MIN_SNR_DB: f64 = 6.0;
const FLOOR: f32 = 0.14;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Block {
    /// Mean square after K-weighting (ITU-R BS.1770), over both channels.
    loud: f32,
    peak: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Measured {
    blocks: Vec<Block>,
    /// The noise's power in each frequency bin at 48 kHz; empty when there is none to remove.
    noise: Vec<f32>,
}

struct Voice {
    gains_db: Vec<f32>,
    noise: Vec<f32>,
    /// When someone speaks, in the track's own time.
    speech: Vec<(i64, i64)>,
}

/// The tracks `doc.sound_fix` works on: the voices, or everything when nobody speaks into a
/// microphone (an imported video, a screen recording with only system audio).
pub fn fixed_tracks(project: &ProjectV1, doc: &Doc) -> Vec<String> {
    if !(doc.sound_fix.even_loudness || doc.sound_fix.less_noise) {
        return Vec::new();
    }
    let voices = voices(project, doc);
    if !voices.is_empty() {
        return voices;
    }
    let all = project.recording.tracks.iter();
    all.filter(|t| t.kind.is_audio() && in_use(t, doc) && heard(t, doc))
        .map(|t| t.id.clone())
        .collect()
}

fn heard(t: &Track, doc: &Doc) -> bool {
    !doc.audio_mix.get(&t.id).is_some_and(|m| m.muted)
}

/// The tracks someone speaks on: microphones and voice-overs, not music.
fn voices(project: &ProjectV1, doc: &Doc) -> Vec<String> {
    let recorded = project.recording.tracks.iter();
    let laid_over = project.sound_tracks.iter();
    let laid_over = laid_over.filter(|t| doc.sounds.iter().any(|s| s.track_id == t.id));
    recorded
        .filter(|t| in_use(t, doc))
        .chain(laid_over)
        .filter(|t| t.kind == TrackKind::Mic && heard(t, doc))
        .map(|t| t.id.clone())
        .collect()
}

/// The voices some music in `doc` gets quieter for.
fn ducked_for(project: &ProjectV1, doc: &Doc) -> Vec<String> {
    if doc.sounds.iter().any(|s| s.duck_db > 0.0) {
        voices(project, doc)
    } else {
        Vec::new()
    }
}

fn to_measure(project: &ProjectV1, doc: &Doc) -> std::collections::BTreeSet<String> {
    let fixed = fixed_tracks(project, doc).into_iter();
    fixed.chain(ducked_for(project, doc)).collect()
}

/// Measures the tracks `doc` needs and keeps the result, so turning a switch on does not hold up
/// playback.
pub fn prepare(
    project: &ProjectV1,
    dir: &Path,
    decoder: &Arc<dyn Decoder>,
    doc: &Doc,
) -> Result<()> {
    prepare_unless(project, dir, decoder, doc, &|| false)
}

/// [`prepare`] that ends with an error soon after `canceled`.
pub fn prepare_unless(
    project: &ProjectV1,
    dir: &Path,
    decoder: &Arc<dyn Decoder>,
    doc: &Doc,
    canceled: &dyn Fn() -> bool,
) -> Result<()> {
    for id in to_measure(project, doc) {
        measured(project, dir, &id, decoder, canceled)?;
    }
    Ok(())
}

pub(crate) struct Tracks {
    pub project: Arc<ProjectV1>,
    pub dir: PathBuf,
    pub decoder: Arc<dyn Decoder>,
    pub rate: u32,
    /// The only tracks played; the others still count for how these sound.
    pub only: Option<Vec<String>>,
    voices: Mutex<BTreeMap<String, Arc<Voice>>>,
}

impl Tracks {
    pub fn new(
        project: Arc<ProjectV1>,
        dir: &Path,
        decoder: Arc<dyn Decoder>,
        rate: u32,
        only: Option<Vec<String>>,
    ) -> Tracks {
        Tracks {
            only,
            project,
            dir: dir.to_path_buf(),
            decoder,
            rate: rate.max(1),
            voices: Mutex::default(),
        }
    }

    pub fn plays(&self, track: &str) -> bool {
        self.only
            .as_ref()
            .is_none_or(|only| only.iter().any(|t| t == track))
    }

    /// When someone speaks on `doc`'s timeline, in order and apart.
    pub fn speech(&self, doc: &Doc) -> Result<Vec<(i64, i64)>> {
        let mut spans = Vec::new();
        for id in ducked_for(&self.project, doc) {
            let voice = self.voice(&id, &|| false)?;
            for part in played(&self.project, doc, &id) {
                spans.extend(voice.speech.iter().filter_map(|s| part.on_timeline(*s)));
            }
        }
        Ok(near_as_one(spans, SENTENCE_GAP_NS))
    }

    /// Whether playing `doc` needs no measuring first.
    pub fn ready(&self, doc: &Doc) -> bool {
        let known = self.voices.lock().unwrap_or_else(PoisonError::into_inner);
        to_measure(&self.project, doc).iter().all(|id| {
            known.contains_key(id) || cache_path(&self.dir, id).is_some_and(|c| c.exists())
        })
    }

    pub fn measure(&self, doc: &Doc, canceled: &dyn Fn() -> bool) -> Result<()> {
        for id in to_measure(&self.project, doc) {
            self.voice(&id, canceled)?;
        }
        Ok(())
    }

    /// `track` from its own time `from_ns` on, the way `doc` wants it heard.
    pub fn open(&self, doc: &Doc, track: &str, from_ns: i64) -> Result<Reader> {
        let open_at = |ns| {
            TrackAudio::open_at(
                &self.project,
                &self.dir,
                track,
                self.decoder.clone(),
                self.rate,
                CHANNELS,
                ns,
            )
        };
        if !fixed_tracks(&self.project, doc).iter().any(|t| t == track) {
            return Ok(Reader {
                audio: open_at(from_ns)?,
                clean: None,
                level: None,
            });
        }
        let voice = self.voice(track, &|| false)?;
        let clean = (doc.sound_fix.less_noise && !voice.noise.is_empty())
            .then(|| Cleaner::new(&voice.noise, self.rate));
        let warm_up_ns = clean.as_ref().map_or(0, |_| Cleaner::WARM_UP_NS);
        Ok(Reader {
            audio: open_at(from_ns - warm_up_ns)?,
            clean,
            level: doc.sound_fix.even_loudness.then(|| Level {
                at: from_ns as f64 / 1e9 * BLOCKS_PER_S - 0.5,
                step: BLOCKS_PER_S / f64::from(self.rate),
                voice,
            }),
        })
    }

    /// `track` as `clip` plays it from its own time `from_ns` on, or back from there.
    pub fn play(&self, doc: &Doc, track: &str, from_ns: i64, clip: &Clip) -> Result<Playing> {
        if !clip.fx.reversed {
            return Ok(Playing::On(Box::new(self.open(doc, track, from_ns)?)));
        }
        let until = i128::from(from_ns) * i128::from(self.rate) / 1_000_000_000;
        Ok(Playing::Back(Backwards {
            track: track.to_string(),
            until: until as i64,
            ahead: Vec::new(),
        }))
    }

    fn voice(&self, track: &str, canceled: &dyn Fn() -> bool) -> Result<Arc<Voice>> {
        let known = || self.voices.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(v) = known().get(track) {
            return Ok(v.clone());
        }
        let m = measured(&self.project, &self.dir, track, &self.decoder, canceled)?;
        let v = Arc::new(Voice {
            gains_db: gains_db(&m.blocks),
            speech: speech_in(&m.blocks),
            noise: m.noise,
        });
        known().insert(track.to_string(), v.clone());
        Ok(v)
    }
}

/// A track played backwards, read a piece at a time.
pub(crate) struct Backwards {
    track: String,
    /// The first frame, from the track's own start, already read.
    until: i64,
    /// Interleaved, the next frame last.
    ahead: Vec<f32>,
}

impl Backwards {
    const PIECE: i64 = 48_000;

    fn read(&mut self, out: &mut [f32], files: &Tracks, doc: &Doc) -> Result<()> {
        for frame in out.as_chunks_mut::<CH>().0 {
            if self.ahead.is_empty() {
                let from = self.until - Self::PIECE;
                let ns = (i128::from(from) * 1_000_000_000).div_euclid(i128::from(files.rate));
                self.ahead.resize(Self::PIECE as usize * CH, 0.0);
                files
                    .open(doc, &self.track, ns as i64)?
                    .read(&mut self.ahead)?;
                self.until = from;
            }
            let left = self.ahead.len() - CH;
            frame.copy_from_slice(&self.ahead[left..]);
            self.ahead.truncate(left);
        }
        Ok(())
    }
}

/// A track as a clip plays it.
pub(crate) enum Playing {
    On(Box<Reader>),
    Back(Backwards),
}

impl Playing {
    pub fn read(&mut self, out: &mut [f32], files: &Tracks, doc: &Doc) -> Result<()> {
        match self {
            Playing::On(r) => r.read(out),
            Playing::Back(b) => b.read(out, files, doc),
        }
    }
}

pub(crate) struct Reader {
    audio: TrackAudio,
    clean: Option<Cleaner>,
    level: Option<Level>,
}

impl Reader {
    pub fn read(&mut self, out: &mut [f32]) -> Result<()> {
        match &mut self.clean {
            Some(c) => c.read(&mut self.audio, out)?,
            None => {
                self.audio.read(out)?;
            }
        }
        if let Some(l) = &mut self.level {
            l.apply(out);
        }
        Ok(())
    }
}

struct Level {
    voice: Arc<Voice>,
    /// The next frame's place among the middles of the blocks.
    at: f64,
    step: f64,
}

impl Level {
    fn apply(&mut self, out: &mut [f32]) {
        let g = &self.voice.gains_db;
        let Some(last) = g.len().checked_sub(1) else {
            return;
        };
        for f in out.as_chunks_mut::<CH>().0 {
            let at = self.at.clamp(0.0, last as f64);
            let i = at as usize;
            let (a, b) = (g[i], g[(i + 1).min(last)]);
            let db = a + (b - a) * (at - i as f64) as f32;
            let k = 10f32.powf(db / 20.0);
            for s in f {
                *s *= k;
            }
            self.at += self.step;
        }
    }
}

fn lufs(mean_square: f64) -> f64 {
    -0.691 + 10.0 * mean_square.max(1e-12).log10()
}

fn mean(v: impl Iterator<Item = f64>) -> Option<f64> {
    let (n, sum) = v.fold((0u32, 0.0), |(n, s), x| (n + 1, s + x));
    (n > 0).then(|| sum / f64::from(n))
}

/// The loudness of a whole track, leaving out its pauses (BS.1770's two gates).
fn integrated(momentary: &[f64]) -> Option<f64> {
    let over = |gate: f64| mean(momentary.iter().copied().filter(|m| lufs(*m) > gate)).map(lufs);
    over(over(-70.0)? - 10.0)
}

/// Each block with its neighbours, 0.4 s in all.
fn momentary(blocks: &[Block]) -> Vec<f64> {
    (0..blocks.len())
        .map(|i| {
            let near = &blocks[i.saturating_sub(1)..(i + 3).min(blocks.len())];
            mean(near.iter().map(|b| f64::from(b.loud))).unwrap_or(0.0)
        })
        .collect()
}

/// Speech this close together ducks the music once.
const SENTENCE_GAP_NS: i64 = 1_000_000_000;
/// A microphone quieter than this from end to end recorded nobody, in LUFS.
const NOBODY: f64 = -50.0;
/// How far below the whole track's loudness speech still counts.
const SPEECH_RANGE: f64 = 18.0;

fn speech_in(blocks: &[Block]) -> Vec<(i64, i64)> {
    let m = momentary(blocks);
    let Some(whole) = integrated(&m).filter(|w| *w > NOBODY) else {
        return Vec::new();
    };
    let ns = |block: usize| block as i64 * (1_000_000_000 / BLOCKS_PER_S as i64);
    let speaking = (0..m.len()).filter(|i| lufs(m[*i]) > whole - SPEECH_RANGE);
    near_as_one(speaking.map(|i| (ns(i), ns(i + 1))).collect(), 1)
}

/// `spans` in order, those less than `gap` apart as one.
fn near_as_one(mut spans: Vec<(i64, i64)>, gap: i64) -> Vec<(i64, i64)> {
    spans.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (a, b) in spans {
        match out.last_mut() {
            Some(last) if a < last.1 + gap => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// A clip that plays a part of a track, and where it is on the timeline.
struct Played {
    clip: Clip,
    at: i64,
}

impl Played {
    fn on_timeline(&self, (a, b): (i64, i64)) -> Option<(i64, i64)> {
        let (from, to) = self.clip.span_at(a, b)?;
        Some((self.at + from, self.at + to))
    }
}

fn played(project: &ProjectV1, doc: &Doc, id: &str) -> Vec<Played> {
    let Some(t) = project.recording.tracks.iter().find(|t| t.id == id) else {
        let of_track = doc.sounds.iter().filter(|s| s.track_id == id);
        return of_track
            .map(|s| Played {
                clip: s.as_clip(),
                at: s.start_tl_ns,
            })
            .collect();
    };
    let edl = doc.camera_clips();
    let starts = sc_core::edit::starts(edl);
    let heard = |c: &Clip| !(c.hidden || c.muted || c.is_hold()) && c.source == t.take;
    let clips = edl.clips.iter().zip(starts);
    clips
        .filter(|(c, _)| heard(c))
        .map(|(c, at)| Played {
            clip: c.clone(),
            at,
        })
        .collect()
}

/// The gain in dB at the middle of each block. Pauses take the gain of the speech around them.
fn gains_db(blocks: &[Block]) -> Vec<f32> {
    const NEAR: usize = 20;
    const SMOOTH: usize = 5;
    let n = blocks.len();
    let m = momentary(blocks);
    let Some(whole) = integrated(&m) else {
        return vec![0.0; n];
    };
    let base = (TARGET - whole).clamp(GAIN_RANGE.0, GAIN_RANGE.1);
    let mut sums = vec![(0u32, 0.0f64); n + 1];
    for i in 0..n {
        let speaks = lufs(m[i]) > whole - SPEECH_RANGE;
        let (c, s) = sums[i];
        sums[i + 1] = if speaks {
            (c + 1, s + f64::from(blocks[i].loud))
        } else {
            (c, s)
        };
    }
    let known: Vec<(usize, f64)> = (0..n)
        .filter_map(|i| {
            let (a, b) = (sums[i.saturating_sub(NEAR)], sums[(i + NEAR + 1).min(n)]);
            let count = b.0 - a.0;
            (count >= 5).then(|| {
                let near = lufs((b.1 - a.1) / f64::from(count));
                (i, (TARGET - near).clamp(base - RIDE, base + RIDE))
            })
        })
        .collect();
    let mut g = vec![base; n];
    if let (Some(first), Some(last)) = (known.first(), known.last()) {
        g[..first.0].fill(first.1);
        g[last.0..].fill(last.1);
        for w in known.windows(2) {
            let ((a, ga), (b, gb)) = (w[0], w[1]);
            for (k, v) in g[a..b].iter_mut().enumerate() {
                *v = ga + (gb - ga) * k as f64 / (b - a) as f64;
            }
        }
    }
    (0..n)
        .map(|i| {
            let near = &g[i.saturating_sub(SMOOTH)..(i + SMOOTH + 1).min(n)];
            let smooth = near.iter().sum::<f64>() / near.len() as f64;
            let peak = blocks[i.saturating_sub(1)..(i + 2).min(n)]
                .iter()
                .fold(1e-6f32, |p, b| p.max(b.peak));
            smooth.min(PEAK_DB - 20.0 * f64::from(peak).log10()) as f32
        })
        .collect()
}

/// BS.1770's K-weighting at 48 kHz: a lift for high frequencies, then a low cut.
#[derive(Default)]
struct KWeight {
    z: [[f64; 2]; 2],
}

impl KWeight {
    fn next(&mut self, x: f32) -> f64 {
        const STAGES: [([f64; 3], [f64; 2]); 2] = [
            (
                [1.53512485958697, -2.69169618940638, 1.19839281085285],
                [-1.69065929318241, 0.73248077421585],
            ),
            ([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621]),
        ];
        let mut v = f64::from(x);
        for ((b, a), z) in STAGES.iter().zip(&mut self.z) {
            let y = b[0] * v + z[0];
            z[0] = b[1] * v - a[0] * y + z[1];
            z[1] = b[2] * v - a[1] * y;
            v = y;
        }
        v
    }
}

fn measure(audio: &mut TrackAudio, canceled: &dyn Fn() -> bool) -> Result<Measured> {
    let mut buf = vec![0f32; BLOCK * CH];
    let mut weight: [KWeight; CH] = Default::default();
    let mut out = Vec::new();
    let mut quiet: Vec<(f32, Vec<f32>)> = Vec::new();
    let mut spectrum = Spectrum::new(N);
    let mut sounding = 0usize;
    while !audio.ended() && out.len() < MAX_BLOCKS {
        if canceled() {
            return Err(Error::Other("sc_player: measuring canceled".into()));
        }
        audio.read(&mut buf)?;
        let (mut loud, mut power, mut peak) = (0f64, 0f64, 0f32);
        for f in buf.as_chunks::<CH>().0 {
            for (s, w) in f.iter().zip(&mut weight) {
                let s = if s.is_finite() { *s } else { 0.0 };
                let k = w.next(s);
                loud += k * k;
                power += f64::from(s * s);
                peak = peak.max(s.abs());
            }
        }
        out.push(Block {
            loud: (loud / BLOCK as f64) as f32,
            peak,
        });
        let power = (power / BLOCK as f64) as f32;
        if power < DIGITAL_SILENCE {
            continue;
        }
        sounding += 1;
        if quiet.len() < QUIET_BLOCKS {
            quiet.push((power, spectrum.mean_power(&buf)));
        } else if let Some(most) = quiet.iter_mut().max_by(|a, b| a.0.total_cmp(&b.0))
            && power < most.0
        {
            *most = (power, spectrum.mean_power(&buf));
        }
    }
    quiet.sort_by(|a, b| a.0.total_cmp(&b.0));
    quiet.truncate((sounding / 10).max(3));
    let noise = noise_of(&quiet, integrated(&momentary(&out)));
    Ok(Measured { blocks: out, noise })
}

fn noise_of(quiet: &[(f32, Vec<f32>)], voice_lufs: Option<f64>) -> Vec<f32> {
    let Some(voice) = voice_lufs else {
        return Vec::new();
    };
    let level = quiet.iter().map(|q| f64::from(q.0)).sum::<f64>() / quiet.len().max(1) as f64;
    if quiet.is_empty() || voice - lufs(level) < MIN_SNR_DB {
        return Vec::new();
    }
    (0..=N / 2)
        .map(|k| quiet.iter().map(|q| q.1[k]).sum::<f32>() / quiet.len() as f32)
        .collect()
}

fn measured(
    project: &ProjectV1,
    dir: &Path,
    id: &str,
    decoder: &Arc<dyn Decoder>,
    canceled: &dyn Fn() -> bool,
) -> Result<Measured> {
    let track = project
        .recording
        .tracks
        .iter()
        .chain(&project.sound_tracks)
        .find(|t| t.id == id)
        .ok_or_else(|| Error::NotFound(format!("sc_player: track {id} is not in project.json")))?;
    let media = std::fs::metadata(track.path_in(dir)?).map_or(0, |m| m.len());
    let cache = cache_path(dir, id);
    if let Some(m) = cache
        .as_deref()
        .and_then(|c| from_bytes(&std::fs::read(c).ok()?, media))
    {
        return Ok(m);
    }
    let mut audio = TrackAudio::open(project, dir, id, decoder.clone(), RATE, CHANNELS)?;
    let m = measure(&mut audio, canceled)?;
    if let Some(c) = cache {
        let kept = c.parent().map_or(Ok(()), std::fs::create_dir_all).is_ok()
            && sc_core::fsio::atomic_write(&c, &to_bytes(&m, media)).is_ok();
        if !kept {
            tracing::warn!(track = id, "the track's loudness could not be kept");
        }
    }
    Ok(m)
}

/// In `thumbs/`, which is made again when needed and never copied to another device.
fn cache_path(dir: &Path, id: &str) -> Option<PathBuf> {
    let plain = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then(|| dir.join("thumbs").join(format!("voice-{id}-v1.bin")))
}

fn to_bytes(m: &Measured, media: u64) -> Vec<u8> {
    let mut v = media.to_le_bytes().to_vec();
    v.extend((m.blocks.len() as u32).to_le_bytes());
    v.extend((m.noise.len() as u32).to_le_bytes());
    let blocks = m.blocks.iter().flat_map(|b| [b.loud, b.peak]);
    v.extend(
        blocks
            .chain(m.noise.iter().copied())
            .flat_map(f32::to_le_bytes),
    );
    v
}

fn from_bytes(v: &[u8], media: u64) -> Option<Measured> {
    let (head, rest) = v.split_at_checked(16)?;
    let int = |r: std::ops::Range<usize>| Some(u32::from_le_bytes(head[r].try_into().ok()?));
    let (blocks, noise) = (int(8..12)? as usize, int(12..16)? as usize);
    let fits = head[..8] == media.to_le_bytes()
        && blocks <= MAX_BLOCKS
        && (noise == 0 || noise == N / 2 + 1)
        && rest.len() == (blocks * 2 + noise) * 4;
    if !fits {
        return None;
    }
    let all: Vec<f32> = rest
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    if !all.iter().all(|f| f.is_finite() && *f >= 0.0) {
        return None;
    }
    let (b, noise) = all.split_at(blocks * 2);
    Some(Measured {
        blocks: b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[loud, peak]| Block {
                loud: *loud,
                peak: *peak,
            })
            .collect(),
        noise: noise.to_vec(),
    })
}

/// Both channels go through one transform, as the real and the imaginary part.
struct Spectrum {
    n: usize,
    window: Vec<f32>,
    twiddle: Vec<(f32, f32)>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Spectrum {
    fn new(n: usize) -> Spectrum {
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

    fn load(&mut self, frames: &[f32]) {
        for (i, f) in frames.as_chunks::<CH>().0.iter().take(self.n).enumerate() {
            self.re[i] = f[0] * self.window[i];
            self.im[i] = f[1] * self.window[i];
        }
    }

    fn transform(&mut self) {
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
    fn inverse(&mut self) {
        std::mem::swap(&mut self.re, &mut self.im);
        self.transform();
        std::mem::swap(&mut self.re, &mut self.im);
        let k = 1.0 / self.n as f32;
        for v in self.re.iter_mut().chain(&mut self.im) {
            *v *= k;
        }
    }

    /// The power of both channels together in bin `k`.
    fn power(&self, k: usize) -> f32 {
        let m = (self.n - k) % self.n;
        let sq = |i: usize| self.re[i] * self.re[i] + self.im[i] * self.im[i];
        (sq(k) + sq(m)) / 2.0
    }

    fn mean_power(&mut self, frames: &[f32]) -> Vec<f32> {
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

/// Turns down each frequency while it holds no more than the noise (a Wiener filter whose
/// signal-to-noise estimate follows Ephraim and Malah, which avoids tinkling leftovers).
struct Cleaner {
    spectrum: Spectrum,
    hop: usize,
    noise: Vec<f32>,
    /// The speech found in each bin of the frame before, as a multiple of the noise.
    before: Vec<f32>,
    input: Vec<f32>,
    sum: Vec<f32>,
    ready: Vec<f32>,
    taken: usize,
    skip: usize,
}

impl Cleaner {
    const WARM_UP_NS: i64 = 500_000_000;

    fn new(noise_48k: &[f32], rate: u32) -> Cleaner {
        let n = N * (f64::from(rate) / f64::from(RATE)).round().max(1.0) as usize;
        let n = n.next_power_of_two();
        let same = f64::from(rate) / f64::from(RATE) * n as f64 / N as f64;
        let last = noise_48k.len() - 1;
        let noise = (0..=n / 2)
            .map(|k| {
                let at = k as f64 * f64::from(rate) / n as f64 * N as f64 / f64::from(RATE);
                let i = (at as usize).min(last);
                let (a, b) = (noise_48k[i], noise_48k[(i + 1).min(last)]);
                let p = f64::from(a) + f64::from(b - a) * (at - i as f64).clamp(0.0, 1.0);
                (p * same) as f32 * 1.5 + 1e-12
            })
            .collect();
        let hop = n / 4;
        Cleaner {
            hop,
            noise,
            before: vec![0.0; n / 2 + 1],
            input: vec![0.0; n * CH],
            sum: vec![0.0; n * CH],
            ready: Vec::new(),
            taken: 0,
            skip: n - hop + (i64::from(rate) * Cleaner::WARM_UP_NS / 1_000_000_000) as usize,
            spectrum: Spectrum::new(n),
        }
    }

    fn read(&mut self, audio: &mut TrackAudio, out: &mut [f32]) -> Result<()> {
        let mut done = 0;
        while done < out.len() {
            if self.taken == self.ready.len() {
                self.step(audio)?;
                let drop = self.skip.min(self.hop);
                self.skip -= drop;
                self.taken = drop * CH;
                continue;
            }
            let n = (self.ready.len() - self.taken).min(out.len() - done);
            out[done..done + n].copy_from_slice(&self.ready[self.taken..self.taken + n]);
            self.taken += n;
            done += n;
        }
        Ok(())
    }

    fn step(&mut self, audio: &mut TrackAudio) -> Result<()> {
        let hop = self.hop * CH;
        self.input.copy_within(hop.., 0);
        let new = self.input.len() - hop;
        audio.read(&mut self.input[new..])?;
        let s = &mut self.spectrum;
        s.load(&self.input);
        s.transform();
        for k in 0..=s.n / 2 {
            let post = s.power(k) / self.noise[k];
            let prior = 0.97 * self.before[k] + 0.03 * (post - 1.0).max(0.0);
            let g = (prior / (1.0 + prior)).max(FLOOR);
            self.before[k] = if g.is_finite() { g * g * post } else { 0.0 };
            let g = if g.is_finite() { g } else { 1.0 };
            for i in [k, (s.n - k) % s.n] {
                s.re[i] *= g;
                s.im[i] *= g;
                if k == 0 || k == s.n / 2 {
                    break;
                }
            }
        }
        s.inverse();
        for (i, f) in self.sum.as_chunks_mut::<CH>().0.iter_mut().enumerate() {
            f[0] += s.re[i] * s.window[i] * 0.5;
            f[1] += s.im[i] * s.window[i] * 0.5;
        }
        self.ready.clear();
        self.ready.extend_from_slice(&self.sum[..hop]);
        self.taken = 0;
        self.sum.copy_within(hop.., 0);
        self.sum[new..].fill(0.0);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
