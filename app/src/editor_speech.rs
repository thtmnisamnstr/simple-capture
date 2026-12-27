//! Text to speech in the editor (ADR-135). While the Speech sheet is open the voice model stays
//! open too, and each sentence is made when it is first listened to; adding the speech then makes
//! only what is missing.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use sc_core::captions::{caption_speech, speech_status, uncaption_speech};
use sc_core::edit::markers_on_timeline;
use sc_core::speech::Speech;
use sc_core::takes::{SpeechPlace, join_speech};
use sc_export::sound;
use sc_platform::Error;
use sc_voice::{Asked, Talker};
use serde_json::{Value, json};

use crate::commands::{arg, opt_arg as opt};
use crate::core::{Core, Reply, lock};
use crate::editor::{Gone, Session};
use crate::editor_add::{PROGRESS_EVERY, STOPPED};

/// How many sentences the page can still ask for the sound of.
const HEARD_KEPT: usize = 64;

#[derive(Default)]
pub struct SpeechHost {
    talker: Mutex<Option<Talker>>,
    /// What is being listened to; another in its place stops it.
    listening: Mutex<Gone>,
    heard: Mutex<VecDeque<(u64, Vec<u8>)>>,
    next: AtomicU64,
}

impl SpeechHost {
    fn with_talker<T>(&self, f: impl FnOnce(&mut Talker) -> T) -> T {
        let mut t = lock(&self.talker);
        f(t.get_or_insert_with(|| Talker::new(&sc_voice::files_dir())))
    }

    fn close(&self) {
        *lock(&self.listening) = Gone::default();
        if let Some(t) = lock(&self.talker).as_mut() {
            t.rest();
        }
        lock(&self.heard).clear();
    }
}

/// The times of the markers from `at` on.
fn markers_from(s: &Session, at: i64) -> Vec<i64> {
    let doc = s.history.doc();
    let shown = markers_on_timeline(&doc.edl, &doc.markers);
    let mut at: Vec<i64> = shown.iter().map(|m| m.tl_ns).filter(|t| *t >= at).collect();
    at.sort_unstable();
    at
}

impl Core {
    pub fn editor_speech(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        let host = &self.editor.speech;
        match action {
            "speech_voices" => {
                let ready = host.with_talker(|t| t.is_ready());
                Ok(json!({ "ready": ready, "voices": sc_voice::voices() }))
            }
            "speech_look" => Ok(json!(arg::<Asked>(args, "asked")?.look()?)),
            "speech_listen" => self.speech_listen(&arg(args, "asked")?, arg(args, "line")?),
            "speech_stop" => {
                *lock(&host.listening) = Gone::default();
                Ok(Value::Null)
            }
            "speech_close" => {
                host.close();
                Ok(Value::Null)
            }
            "speech_add" => {
                let added = self.speech_add(args);
                host.close();
                if added.is_err() {
                    self.emit("editor-add", json!({ "state": "stopped" }));
                }
                match added {
                    Err(e) if e == STOPPED => Ok(Value::Null),
                    other => other,
                }
            }
            "speech_status" => {
                self.with_session(|s| Ok(speech_status(&s.project, s.history.doc())))
            }
            "speech_caption" => {
                self.speech_captions(|s| caption_speech(&mut s.history, &s.limits, &s.project))
            }
            "speech_uncaption" => {
                self.speech_captions(|s| uncaption_speech(&mut s.history, &s.limits))
            }
            other => Err(format!("unknown editor action {other:?}")),
        }
    }

    /// The sound of a sentence [`Core::speech_listen`] made.
    pub fn heard_speech(&self, n: u64) -> Option<Vec<u8>> {
        let heard = lock(&self.editor.speech.heard);
        let one = heard.iter().find(|(of, _)| *of == n)?;
        Some(one.1.clone())
    }

    /// The number the page asks for the sentence's sound with; null when it was stopped.
    fn speech_listen(&self, asked: &Asked, line: usize) -> Reply {
        let host = &self.editor.speech;
        let stop = {
            let mut l = lock(&host.listening);
            *l = Gone::default();
            l.0.clone()
        };
        let stopped = || stop.load(Ordering::SeqCst);
        let Some(wav) = host.with_talker(|t| t.listen(asked, line, &stopped))? else {
            return Ok(Value::Null);
        };
        let n = host.next.fetch_add(1, Ordering::Relaxed);
        let mut heard = lock(&host.heard);
        heard.push_back((n, wav));
        while heard.len() > HEARD_KEPT {
            heard.pop_front();
        }
        Ok(json!(n))
    }

    /// Adds the speech at the playhead, its first sentences at the markers from there on with
    /// `at_markers`, or in place of the speech `instead`.
    fn speech_add(self: &Arc<Self>, args: &Value) -> Reply {
        let asked: Asked = arg(args, "asked")?;
        let instead: Option<String> = opt(args, "instead")?;
        let at_markers = opt(args, "at_markers")?.unwrap_or(false);
        let captions = opt(args, "captions")?.unwrap_or(false);
        *lock(&self.editor.speech.listening) = Gone::default();
        let (at, starts) = self.with_session(|s| {
            let starts = if at_markers {
                markers_from(s, s.playhead)
            } else {
                Vec::new()
            };
            Ok((s.playhead, starts))
        })?;
        if at_markers && starts.is_empty() {
            return Err("There is no marker at the playhead or after it.".into());
        }
        let made: Mutex<Option<Speech>> = Mutex::new(None);
        let mut told = Instant::now();
        let mut progress = |fraction: f64| {
            if told.elapsed() >= PROGRESS_EVERY {
                told = Instant::now();
                let v = json!({ "state": "adding", "name": "Speech", "fraction": fraction });
                self.emit("editor-add", v);
            }
        };
        let added = self.add_made(
            sc_core::speech::SPEECH_NAME,
            Some(at),
            |out, stop| {
                let stopped = || stop.load(Ordering::SeqCst);
                let host = &self.editor.speech;
                let said = host.with_talker(|t| t.speech(&asked, &mut progress, &stopped));
                let (speech, samples) = said
                    .map_err(Error::Other)?
                    .ok_or_else(|| Error::Other(STOPPED.into()))?;
                *lock(&made) = Some(speech);
                sound::from_samples(&*self.platform.writers(), &samples, out, stop)
            },
            |s, dir, sound, at| {
                let speech = lock(&made).take();
                let speech = speech.ok_or_else(|| {
                    sc_core::Error::Invalid("There is nothing to say in this text.".into())
                })?;
                let place = match &instead {
                    Some(track) => SpeechPlace::Instead(track),
                    None => SpeechPlace::At {
                        at_tl_ns: at,
                        starts: &starts,
                    },
                };
                let (doc, len) = (s.history.doc(), s.limits.rec_len_ns);
                join_speech(&s.project, doc, len, dir, sound, &speech, place)
            },
        )?;
        let captioned = self.with_session(|s| {
            let state = speech_status(&s.project, s.history.doc());
            Ok(state["count"] != json!(0))
        })?;
        if captions || captioned {
            self.speech_captions(|s| caption_speech(&mut s.history, &s.limits, &s.project))?;
        }
        Ok(added)
    }

    fn speech_captions(
        self: &Arc<Self>,
        change: impl FnOnce(&mut Session) -> Result<(usize, bool), String>,
    ) -> Reply {
        self.with_session(|s| {
            let (count, changed) = change(s)?;
            let mut v = self.doc_update(s, changed);
            v["count"] = json!(count);
            Ok(v)
        })
    }
}
