//! Captions in the Mac editor (docs/IOS_PLAN.md D7.3 and G.7, ADR-079). `captions_generate`
//! writes one track's sound in recording time to `thumbs/speech-<track>.wav` (16 kHz mono
//! 16-bit), has `sc-companion transcribe` recognize it on this Mac, caches the transcript in
//! `thumbs/transcript-v1-<track>-<locale>.json` and deletes the WAV. `captions_apply` places a
//! cached transcript through the clips with `sc_core::captions` and swaps every caption item for
//! new ones in one undo step; `captions_remove` deletes them. The speech model is fetched only by
//! `captions_download` (the "Download from Apple" button). Windows and Linux answer
//! `{"available": false}`. The iPhone and iPad app does the same in `sc-mobile`'s captions.rs.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sc_core::captions::{
    Limits, MARKER_VERSION, OUTPUT_KEY, OutputCaptions, Transcript, Word, caption_ids, fingerprint,
    group, to_timeline,
};
use sc_core::edit::{Doc, EditOp, History};
use sc_core::project::{
    Anim, Extra, ProjectV1, Rgba, TextAnim, TextBackground, TextBackgroundKind, TextItem,
    TextStyle, TextTransform, TrackKind,
};
use sc_decode::TrackAudio;
use sc_geometry::PointF;
use sc_helpers::wav::{WavFormat, WavWriter};
use sc_platform::Decoder;
use serde_json::{Value, json};

use crate::editor_media::thumbs_dir;

pub const SAMPLE_RATE: u32 = 16_000;
/// The order G.7 prefers.
pub const TRACK_ORDER: [TrackKind; 3] = [
    TrackKind::Mic,
    TrackKind::DeviceAudio,
    TrackKind::SystemAudio,
];
/// Test hook (G.7): a transcript file that stands in for the recognizer. Debug builds only.
pub const FAKE_ENV: &str = "SC_CAPTIONS_FAKE";
pub const UNSUPPORTED: &str = "Captions need macOS 26 or later.";
/// A WAV's sizes are 32-bit: about 37 hours at 16 kHz mono 16-bit.
const MAX_WAV_DATA: u64 = u32::MAX as u64 - 64;
static BUSY: AtomicBool = AtomicBool::new(false);

struct Busy;

impl Busy {
    fn take() -> Result<Busy, String> {
        if BUSY.swap(true, Ordering::SeqCst) {
            return Err("Captions are already being made. Wait for them to finish.".into());
        }
        Ok(Busy)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

pub fn track_name(k: TrackKind) -> &'static str {
    match k {
        TrackKind::Screen => "screen",
        TrackKind::Camera => "camera",
        TrackKind::Mic => "mic",
        TrackKind::SystemAudio => "system_audio",
        TrackKind::DeviceAudio => "device_audio",
    }
}

fn parse_track(s: &str) -> Result<TrackKind, String> {
    TRACK_ORDER
        .into_iter()
        .find(|k| track_name(*k) == s)
        .ok_or_else(|| format!("captions can't be made from the {s:?} track"))
}

pub fn choose_track(p: &ProjectV1) -> Option<TrackKind> {
    TRACK_ORDER.into_iter().find(|k| {
        p.recording
            .tracks
            .iter()
            .any(|t| t.kind == *k && t.take.is_none())
    })
}

fn resolve_track(p: &ProjectV1, asked: Option<&str>) -> Result<TrackKind, String> {
    match asked {
        Some(t) => parse_track(t),
        None => choose_track(p).ok_or_else(|| "This recording has no sound to caption.".into()),
    }
}

/// A BCP 47 identifier; it also names the cached transcript's file.
fn check_locale(l: &str) -> Result<&str, String> {
    let ok = !l.is_empty()
        && l.len() <= 64
        && l.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(l)
    } else {
        Err(format!("{l:?} is not a language identifier"))
    }
}

pub fn wav_path(dir: &Path, track: TrackKind) -> PathBuf {
    thumbs_dir(dir).join(format!("speech-{}.wav", track_name(track)))
}

pub fn transcript_path(dir: &Path, track: TrackKind, locale: &str) -> PathBuf {
    thumbs_dir(dir).join(format!("transcript-v1-{}-{locale}.json", track_name(track)))
}

fn cached_locales(dir: &Path, track: TrackKind) -> Vec<String> {
    let prefix = format!("transcript-v1-{}-", track_name(track));
    let mut out: Vec<String> = std::fs::read_dir(thumbs_dir(dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let l = name.strip_prefix(&prefix)?.strip_suffix(".json")?;
            check_locale(l).ok().map(str::to_string)
        })
        .collect();
    out.sort();
    out
}

fn read_cached(dir: &Path, track: TrackKind, locale: &str) -> Result<Transcript, String> {
    let path = transcript_path(dir, track, check_locale(locale)?);
    let bytes = std::fs::read(&path).map_err(|_| {
        format!(
            "There is no saved transcript in {locale} for this recording; generate captions first."
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn check_transcript(t: &Transcript) -> Result<(), String> {
    if t.v != MARKER_VERSION {
        return Err(format!("transcript version {} is not supported", t.v));
    }
    check_locale(&t.locale).map(|_| ())
}

/// The caption look (G.7): bottom centre, the existing `words` in-animation.
pub fn caption_style() -> TextStyle {
    TextStyle {
        font_family: "Inter".into(),
        size_1080: 60.0,
        weight: 700,
        line_height: 1.15,
        background: Some(TextBackground {
            kind: TextBackgroundKind::PerLine,
            color: Rgba([0.0, 0.0, 0.0, 0.6]),
            radius_1080: 10.0,
            padding_1080: PointF { x: 18.0, y: 6.0 },
            extra: Extra::new(),
        }),
        ..TextStyle::default()
    }
}

/// `words` reveals word k of n at k/n of its duration, so the last word shows when it is said.
fn words_anim(item_ns: i64, last_word_rel_ns: i64, n: usize) -> TextAnim {
    let len_s = item_ns as f64 / 1e9;
    let d = if n > 1 {
        last_word_rel_ns as f64 / 1e9 * n as f64 / (n - 1) as f64
    } else {
        0.1
    };
    TextAnim {
        in_: Some(Anim {
            kind: "words".into(),
            duration_s: d.clamp(0.1, len_s.max(0.1)),
            easing: "linear".into(),
            extra: Extra::new(),
        }),
        out: None,
        emphasis: None,
        extra: Extra::new(),
    }
}

/// The caption items for `words` (recording time of `track`) on `doc`.
pub fn caption_items(doc: &Doc, words: &[Word], track: TrackKind, locale: &str) -> Vec<TextItem> {
    group(&to_timeline(words, doc, track), Limits::default())
        .iter()
        .map(|c| {
            let mut item = c.to_item(track, locale);
            item.style = caption_style();
            item.transform = TextTransform {
                center_norm: PointF { x: 0.5, y: 0.86 },
                ..TextTransform::default()
            };
            let last = c.words.last().map_or(0, |w| w.start_ns - c.start_ns);
            item.anim = words_anim(c.end_ns - c.start_ns, last, c.words.len());
            item
        })
        .collect()
}

/// `doc` with its caption items swapped for `items` and the output's marker set, by sequential
/// `sc_core::edit::apply` calls (G.7: there is no caption `EditOp`).
pub fn with_captions(
    doc: &Doc,
    items: &[TextItem],
    marker: Option<&OutputCaptions>,
    lim: &sc_core::edit::Limits,
) -> Result<Doc, String> {
    let mut next = doc.clone();
    let old = caption_ids(doc);
    if !old.is_empty() {
        next = sc_core::edit::apply(&next, &EditOp::DeleteText { ids: old }, lim)
            .map_err(|e| e.to_string())?;
    }
    for item in items {
        next = sc_core::edit::apply(&next, &EditOp::UpsertText { item: item.clone() }, lim)
            .map_err(|e| e.to_string())?;
    }
    match marker {
        Some(m) => m.write(&mut next.output),
        None => OutputCaptions::clear(&mut next.output),
    }
    Ok(next)
}

/// Sealed on both sides so it is its own undo step.
fn commit(h: &mut History, next: Doc) -> bool {
    h.seal();
    let changed = h.commit(next, None);
    h.seal();
    changed
}

/// Places the transcript cached for `locale` through the current clips: the number of captions
/// and whether the document changed.
pub fn apply_cached(
    h: &mut History,
    lim: &sc_core::edit::Limits,
    dir: &Path,
    track: TrackKind,
    locale: &str,
) -> Result<(usize, bool), String> {
    let t = read_cached(dir, track, locale)?;
    check_transcript(&t)?;
    let doc = h.doc().clone();
    let items = caption_items(&doc, &t.words, track, &t.locale);
    let marker = OutputCaptions::new(track, &t.locale, &doc);
    let next = with_captions(&doc, &items, Some(&marker), lim)?;
    Ok((items.len(), commit(h, next)))
}

pub fn remove_all(h: &mut History, lim: &sc_core::edit::Limits) -> Result<(usize, bool), String> {
    let doc = h.doc().clone();
    let removed = caption_ids(&doc).len();
    let next = with_captions(&doc, &[], None, lim)?;
    Ok((removed, commit(h, next)))
}

/// What the Captions panel shows; a project captioned on an iPhone or iPad reads the same keys.
pub fn status(dir: &Path, project: &ProjectV1, doc: &Doc) -> Value {
    let track = choose_track(project);
    let stored = OutputCaptions::read(&doc.output);
    let current = fingerprint(doc);
    let count = caption_ids(doc).len();
    json!({
        "available": true,
        "track": track.map(track_name),
        "cached": track.map(|t| cached_locales(dir, t)).unwrap_or_default(),
        "count": count,
        "captions": doc.output.extra.get(OUTPUT_KEY),
        "fingerprint": current,
        "regenerate": count > 0 && stored.is_some_and(|c| c.fingerprint != current),
        "busy": BUSY.load(Ordering::SeqCst),
    })
}

/// Every track of that kind mixed, from recording time 0 to `len_ns` (G.7 and trap 32: one track
/// in recording time, never the timeline mix).
pub fn write_wav(
    decoder: Arc<dyn Decoder>,
    dir: &Path,
    project: &ProjectV1,
    track: TrackKind,
    len_ns: i64,
) -> Result<PathBuf, String> {
    let ids: Vec<&str> = project
        .recording
        .tracks
        .iter()
        .filter(|t| t.kind == track && t.take.is_none())
        .map(|t| t.id.as_str())
        .collect();
    if ids.is_empty() {
        return Err(format!(
            "This recording has no {} track.",
            track_name(track)
        ));
    }
    let frames = u64::try_from(i128::from(len_ns.max(0)) * i128::from(SAMPLE_RATE) / 1_000_000_000)
        .unwrap_or(u64::MAX);
    if frames.saturating_mul(2) > MAX_WAV_DATA {
        return Err("This recording is too long to caption.".into());
    }
    let mut readers = ids
        .iter()
        .map(|id| {
            TrackAudio::open(project, dir, id, decoder.clone(), SAMPLE_RATE, 1)
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    std::fs::create_dir_all(thumbs_dir(dir)).map_err(|e| e.to_string())?;
    let path = wav_path(dir, track);
    let tmp = path.with_extension("wav.part");
    let written = (|| -> Result<(), String> {
        let mut w =
            WavWriter::create(&tmp, SAMPLE_RATE, 1, WavFormat::S16).map_err(|e| e.to_string())?;
        let mut mix = vec![0f32; SAMPLE_RATE as usize];
        let mut buf = vec![0f32; SAMPLE_RATE as usize];
        let mut left = frames as usize;
        while left > 0 {
            let n = left.min(mix.len());
            mix[..n].fill(0.0);
            for r in &mut readers {
                r.read(&mut buf[..n]).map_err(|e| e.to_string())?;
                for (m, s) in mix[..n].iter_mut().zip(&buf[..n]) {
                    *m += *s;
                }
            }
            w.write_f32(&mix[..n]).map_err(|e| e.to_string())?;
            left -= n;
        }
        w.finish().map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("writing {}: {e}", path.display()));
    }
    Ok(path)
}

pub enum Recognizer {
    Fake(PathBuf),
    #[cfg(target_os = "macos")]
    Helper(PathBuf),
}

impl Recognizer {
    /// `fake` is the value of [`FAKE_ENV`]; release builds never honour it.
    pub fn choose(fake: Option<std::ffi::OsString>) -> Result<Recognizer, String> {
        if cfg!(debug_assertions)
            && let Some(f) = fake.filter(|f| !f.is_empty())
        {
            return Ok(Recognizer::Fake(PathBuf::from(f)));
        }
        #[cfg(target_os = "macos")]
        return sc_helpers::locate(sc_helpers::HelperKind::Companion)
            .map(Recognizer::Helper)
            .map_err(|e| {
                tracing::warn!("sc-companion: {e}");
                "The captions helper is missing.".to_string()
            });
        #[cfg(not(target_os = "macos"))]
        Err(UNSUPPORTED.into())
    }

    fn from_env() -> Result<Recognizer, String> {
        Recognizer::choose(std::env::var_os(FAKE_ENV))
    }

    fn fake(path: &Path) -> Result<Transcript, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The helper writes its transcript to `out`.
    pub fn transcribe(&self, wav: &Path, locale: &str, out: &Path) -> Result<Transcript, String> {
        match self {
            Recognizer::Fake(f) => {
                let _ = (wav, out);
                let mut t = Recognizer::fake(f)?;
                t.locale = locale.replace('_', "-");
                Ok(t)
            }
            #[cfg(target_os = "macos")]
            Recognizer::Helper(bin) => {
                let (wav_s, out_s) = (wav.to_string_lossy(), out.to_string_lossy());
                let args = [
                    "transcribe",
                    "--wav",
                    &wav_s,
                    "--locale",
                    locale,
                    "--out",
                    &out_s,
                ];
                helper_ok(run_helper(bin, &args, |_| {})?, locale)?;
                let bytes = std::fs::read(out).map_err(|e| format!("{}: {e}", out.display()));
                let _ = std::fs::remove_file(out);
                serde_json::from_slice(&bytes?).map_err(|e| format!("the transcript: {e}"))
            }
        }
    }

    /// `{"supported": true, "locales": [{"id","installed"}]}`, or `supported: false` with the
    /// sentence the panel shows before macOS 26.
    pub fn locales(&self) -> Result<Value, String> {
        match self {
            Recognizer::Fake(f) => {
                let t = Recognizer::fake(f)?;
                Ok(json!({ "supported": true, "locales": [{ "id": t.locale, "installed": true }] }))
            }
            #[cfg(target_os = "macos")]
            Recognizer::Helper(bin) => {
                let line = run_helper(bin, &["locales"], |_| {})?;
                if line.get("code").and_then(Value::as_str) == Some("unsupported") {
                    return Ok(json!({ "supported": false, "message": UNSUPPORTED }));
                }
                let line = helper_ok(line, "")?;
                Ok(
                    json!({ "supported": true, "locales": line.get("locales").cloned().unwrap_or(json!([])) }),
                )
            }
        }
    }

    /// macOS fetches the model from Apple; `progress` hears 0 to 1.
    pub fn download(&self, locale: &str, progress: impl FnMut(f64)) -> Result<(), String> {
        let mut p = progress;
        match self {
            Recognizer::Fake(_) => {
                let _ = locale;
                p(1.0);
                Ok(())
            }
            #[cfg(target_os = "macos")]
            Recognizer::Helper(bin) => {
                let line = run_helper(bin, &["download", "--locale", locale], |v| {
                    if let Some(f) = v.get("progress").and_then(Value::as_f64) {
                        p(f.clamp(0.0, 1.0));
                    }
                })?;
                helper_ok(line, locale).map(|_| ())
            }
        }
    }
}

/// The helper's last line with an `ok` key; every other line goes to `each`.
#[cfg(target_os = "macos")]
fn run_helper(bin: &Path, args: &[&str], mut each: impl FnMut(&Value)) -> Result<Value, String> {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            tracing::warn!("sc-companion {}: {e}", args[0]);
            "The captions helper could not start.".to_string()
        })?;
    let mut last = None;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("ok").is_some() {
                last = Some(v);
            } else {
                each(&v);
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    last.ok_or_else(|| format!("The captions helper stopped without an answer ({status})."))
}

/// The sentence for each failure code of ADR-073.
fn helper_ok(line: Value, locale: &str) -> Result<Value, String> {
    if line.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(line);
    }
    let code = line.get("code").and_then(Value::as_str).unwrap_or("");
    let msg = line.get("message").and_then(Value::as_str).unwrap_or("");
    Err(match code {
        "unsupported" => UNSUPPORTED.to_string(),
        "unsupported_locale" => format!("Captions aren't available in {locale}."),
        "model_not_installed" => format!(
            "The speech model for {locale} isn't on this Mac. Download it from Apple first."
        ),
        "bad_wav" => format!("The sound couldn't be read for captions ({msg})."),
        "recognition" => format!("Speech recognition failed: {msg}"),
        _ => format!("Captions failed: {msg}"),
    })
}

/// Writes the WAV, recognizes it, caches the transcript and deletes the WAV, also on failure.
/// `stage` hears `reading`, then `recognizing`.
#[allow(clippy::too_many_arguments)]
pub fn transcribe_track(
    decoder: Arc<dyn Decoder>,
    dir: &Path,
    project: &ProjectV1,
    track: TrackKind,
    len_ns: i64,
    locale: &str,
    rec: &Recognizer,
    stage: &mut dyn FnMut(&str),
) -> Result<Transcript, String> {
    let locale = check_locale(locale)?;
    stage("reading");
    let wav = write_wav(decoder, dir, project, track, len_ns)?;
    stage("recognizing");
    let out = thumbs_dir(dir).join(format!(
        "transcript-v1-{}-{locale}.json.part",
        track_name(track)
    ));
    let t = rec.transcribe(&wav, locale, &out);
    let _ = std::fs::remove_file(&wav);
    let _ = std::fs::remove_file(&out);
    let t = t?;
    check_transcript(&t)?;
    let bytes = serde_json::to_vec(&t).map_err(|e| e.to_string())?;
    sc_core::fsio::atomic_write(&transcript_path(dir, track, &t.locale), &bytes)
        .map_err(|e| e.to_string())?;
    Ok(t)
}

impl crate::core::Core {
    pub fn editor_captions(&self, action: &str, args: &Value) -> crate::core::Reply {
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (action, args);
            Ok(json!({ "available": false }))
        }
        #[cfg(target_os = "macos")]
        {
            use crate::commands::{arg, opt_arg as opt};
            match action {
                "captions_status" => self.captions_status(),
                "captions_locales" => Recognizer::from_env()?.locales(),
                "captions_download" => self.captions_download(&arg::<String>(args, "locale")?),
                "captions_generate" => self.captions_generate(
                    &arg::<String>(args, "locale")?,
                    opt::<String>(args, "track")?.as_deref(),
                ),
                "captions_apply" => self.captions_apply(
                    &arg::<String>(args, "locale")?,
                    opt::<String>(args, "track")?.as_deref(),
                ),
                "captions_remove" => self.captions_remove(),
                other => Err(format!("unknown editor action {other:?}")),
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn captions_status(&self) -> crate::core::Reply {
        self.with_session(|s| Ok(status(&s.dir, &s.project, s.history.doc())))
    }

    #[cfg(target_os = "macos")]
    fn captions_download(&self, locale: &str) -> crate::core::Reply {
        let locale = check_locale(locale)?.to_string();
        let _busy = Busy::take()?;
        let rec = Recognizer::from_env()?;
        let done = rec.download(&locale, |f| {
            self.emit(
                "captions-progress",
                json!({ "stage": "downloading", "fraction": f }),
            );
        });
        let v = match &done {
            Ok(()) => json!({ "kind": "download", "ok": true, "locale": locale }),
            Err(e) => json!({ "kind": "download", "ok": false, "locale": locale, "error": e }),
        };
        self.emit("captions-ready", v.clone());
        done.map(|()| v)
    }

    /// Recognizes and caches; the panel then calls `captions_apply`.
    #[cfg(target_os = "macos")]
    fn captions_generate(&self, locale: &str, track: Option<&str>) -> crate::core::Reply {
        let _busy = Busy::take()?;
        let (dir, project, len) =
            self.with_session(|s| Ok((s.dir.clone(), s.project.clone(), s.limits.rec_len_ns)))?;
        let track = resolve_track(&project, track)?;
        let done = Recognizer::from_env().and_then(|rec| {
            transcribe_track(
                self.platform.decoder(),
                &dir,
                &project,
                track,
                len,
                locale,
                &rec,
                &mut |stage| self.emit("captions-progress", json!({ "stage": stage })),
            )
        });
        let v = match &done {
            Ok(t) => json!({
                "kind": "generate", "ok": true, "locale": t.locale, "track": track_name(track),
                "words": t.words.len(),
            }),
            Err(e) => json!({ "kind": "generate", "ok": false, "locale": locale, "error": e }),
        };
        self.emit("captions-ready", v.clone());
        done.map(|_| v)
    }

    #[cfg(target_os = "macos")]
    fn captions_apply(&self, locale: &str, track: Option<&str>) -> crate::core::Reply {
        self.with_session(|s| {
            let track = resolve_track(&s.project, track)?;
            let dir = s.dir.clone();
            let (count, changed) = apply_cached(&mut s.history, &s.limits, &dir, track, locale)?;
            let mut v = self.doc_update(s, changed);
            v["count"] = json!(count);
            v["locale"] = json!(locale.replace('_', "-"));
            v["track"] = json!(track_name(track));
            Ok(v)
        })
    }

    #[cfg(target_os = "macos")]
    fn captions_remove(&self) -> crate::core::Reply {
        self.with_session(|s| {
            let (removed, changed) = remove_all(&mut s.history, &s.limits)?;
            let mut v = self.doc_update(s, changed);
            v["removed"] = json!(removed);
            Ok(v)
        })
    }

    #[cfg(target_os = "macos")]
    fn doc_update(&self, s: &mut crate::editor::Session, changed: bool) -> Value {
        if changed {
            self.doc_changed(s)
        } else {
            json!({ "revision": s.history.revision() })
        }
    }
}

#[cfg(test)]
mod tests;
