//! Captions in the Mac editor (docs/IOS_PLAN.md D7.3 and G.7, ADR-079). `captions_generate`
//! writes one track's sound in recording time to `thumbs/speech-<track>.wav` (16 kHz mono
//! 16-bit), has `sc-companion transcribe` recognize it on this Mac, caches the transcript in
//! `thumbs/transcript-v1-<track>-<locale>.json` and deletes the WAV. `captions_apply` places a
//! cached transcript through the clips with `sc_core::captions` and swaps every caption item it
//! made before for new ones in one undo step; `captions_remove` deletes all captions. The speech
//! model is fetched only by `captions_download` (the "Download from Apple" button). Windows and
//! Linux answer `"available": false`: only the text of speech can be captioned there
//! (`editor_speech`). The track choice, the WAV, the cache and the caption items are shared with
//! the iPhone and iPad app: `sc_core::captions` and `sc_decode::speech` (ADR-090).

#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sc_core::captions::{
    Transcript, apply_cached, check_locale, remove_all, resolve_track, track_name,
};
use sc_core::project::{ProjectV1, TrackKind};
use sc_decode::speech::write_wav;
use sc_platform::Decoder;
use serde_json::{Value, json};

use crate::editor_media::thumbs_dir;

#[cfg(target_os = "macos")]
mod auto;

/// Test hook (G.7): a transcript file that stands in for the recognizer. Debug builds only.
pub const FAKE_ENV: &str = "SC_CAPTIONS_FAKE";
pub const UNSUPPORTED: &str = "Captions need macOS 26 or later.";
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

/// What the Captions panel shows ([`sc_core::captions::status`]) and whether captions are being
/// made.
pub fn status(dir: &Path, project: &ProjectV1, doc: &sc_core::edit::Doc) -> Value {
    let mut v = sc_core::captions::status(dir, project, doc);
    v["busy"] = json!(BUSY.load(Ordering::SeqCst));
    v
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
    sc_core::captions::save_transcript(dir, track, &t)?;
    Ok(t)
}

impl crate::core::Core {
    pub fn editor_captions(&self, action: &str, args: &Value) -> crate::core::Reply {
        #[cfg(not(target_os = "macos"))]
        {
            let _ = args;
            match action {
                "captions_status" => {
                    let mut v = self.captions_status()?;
                    v["available"] = json!(false);
                    Ok(v)
                }
                "captions_remove" => self.captions_remove(),
                _ => Ok(json!({ "available": false })),
            }
        }
        #[cfg(target_os = "macos")]
        {
            use crate::commands::{arg, opt_arg as opt};
            match action {
                "captions_status" => self.captions_status(),
                "captions_locales" => {
                    let mut v = Recognizer::from_env()?.locales()?;
                    v["auto"] = json!(self.settings.load().auto_captions);
                    Ok(v)
                }
                "captions_auto" => {
                    let locale = opt::<String>(args, "locale")?;
                    if let Some(l) = &locale {
                        check_locale(l)?;
                    }
                    self.edit_settings_pub(|s| s.auto_captions = locale)?;
                    Ok(Value::Null)
                }
                "captions_download" => self.captions_download(&arg::<String>(args, "locale")?),
                "captions_generate" => self.captions_generate(
                    &arg::<String>(args, "locale")?,
                    opt::<String>(args, "track")?.as_deref(),
                ),
                "captions_apply" => self.captions_apply(
                    &arg::<String>(args, "locale")?,
                    opt::<String>(args, "track")?.as_deref(),
                    opt::<PathBuf>(args, "project_dir")?.as_deref(),
                ),
                "captions_remove" => self.captions_remove(),
                other => Err(format!("unknown editor action {other:?}")),
            }
        }
    }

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
                "words": t.words.len(), "project_dir": dir,
            }),
            Err(e) => json!({ "kind": "generate", "ok": false, "locale": locale, "error": e }),
        };
        self.emit("captions-ready", v.clone());
        done.map(|_| v)
    }

    #[cfg(target_os = "macos")]
    fn captions_apply(
        &self,
        locale: &str,
        track: Option<&str>,
        made_for: Option<&Path>,
    ) -> crate::core::Reply {
        self.with_session(|s| {
            if made_for.is_some_and(|d| d != s.dir) {
                return Err("The captions are ready. To add them, open that recording again and generate its captions.".into());
            }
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

    fn captions_remove(&self) -> crate::core::Reply {
        self.with_session(|s| {
            let (removed, changed) = remove_all(&mut s.history, &s.limits)?;
            let mut v = self.doc_update(s, changed);
            v["removed"] = json!(removed);
            Ok(v)
        })
    }

    pub(crate) fn doc_update(&self, s: &mut crate::editor::Session, changed: bool) -> Value {
        if changed {
            self.doc_changed(s)
        } else {
            json!({ "revision": s.history.revision() })
        }
    }
}

#[cfg(test)]
mod tests;
