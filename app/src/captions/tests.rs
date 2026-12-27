//! D7.3 checks with `SC_CAPTIONS_FAKE` (no microphone, model, helper or network): generate,
//! apply, one-step undo, remove, an edited caption keeps its `caption` key and regenerate after a
//! cut. The shared parts are tested in `sc_core::captions` and `sc_decode::speech` (ADR-090).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sc_core::edit::{Doc, EditOp, History, Limits as EditLimits};
use sc_core::project::{ProjectV1, TextItem, TrackKind};
use sc_core::time::{ClockKind, HostTime};
use sc_platform::synthetic::{SctrkDecoder, SctrkWriterFactory};
use sc_platform::{AudioBuffer, AudioData, AudioWriterSpec, WriterFactory};
use serde_json::{Value, json};

use super::*;

const MS: i64 = 1_000_000;
const LEN: i64 = 3_000 * MS;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!(
            "sc-captions-{name}-{}-{}",
            std::process::id(),
            sc_core::ids::new_id()
        ));
        std::fs::create_dir_all(d.join("tracks")).expect("temp dir");
        Temp(d)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Three seconds: one screen segment and, unless `mic` is false, a mic track that is loud from
/// 500 to 1200 ms and quiet elsewhere.
fn project(dir: &Path, mic: bool) -> ProjectV1 {
    let mut p = ProjectV1::new_recording(
        "cap".into(),
        "Captions".into(),
        "2026-12-03T10:00:00+00:00".into(),
        "0.1.0".into(),
        ClockKind::MachHost,
    );
    p.recording.screen.segments.push(
        serde_json::from_value(json!({
            "id": "s0", "track_id": "screen-0", "start_rec_ns": 0, "end_rec_ns": LEN,
            "start_reason": "record_start", "end_reason": "user_switch", "via": "own_chooser",
            "source": { "kind": "display", "display_id": "1", "display_name": null, "scale": 1.0,
                        "frame_pt": null },
            "frame_px": { "w": 320, "h": 180 }, "content_px": { "x": 0, "y": 0, "w": 320, "h": 180 }
        }))
        .expect("segment"),
    );
    if mic {
        let rate = 48_000u32;
        let samples: Vec<f32> = (0..(rate as i64 * LEN / 1_000_000_000))
            .map(|i| {
                let ms = i * 1000 / i64::from(rate);
                let amp = if (500..1200).contains(&ms) { 0.8 } else { 0.01 };
                amp * ((i as f32) * 0.05).sin()
            })
            .collect();
        let file = "tracks/mic.sctrk";
        let mut w = SctrkWriterFactory
            .audio(
                &dir.join(file),
                &AudioWriterSpec {
                    sample_rate: rate,
                    channels: 1,
                    bitrate: 128_000,
                    fragment_interval_s: 1.0,
                },
            )
            .expect("audio writer");
        w.append_audio(
            &AudioBuffer {
                pts: HostTime(0),
                sample_rate: rate,
                channels: 1,
                frames: samples.len() as u32,
                data: AudioData::F32Interleaved(samples.into()),
            },
            0,
            0,
        )
        .expect("append");
        w.finish(None).expect("finish");
        p.recording.tracks.push(
            serde_json::from_value(json!({
                "id": "mic", "kind": "mic", "file": file, "container": "sctrk", "codec": "sctrk",
                "first_sample_offset_ns": 0, "duration_ns": null, "fragment_interval_s": 1.0,
                "health": { "frames": 0, "dropped": 0, "writer_not_ready": 0, "gaps": [] }
            }))
            .expect("mic track"),
        );
    }
    p
}

/// Recording-time words in the G.6 shape `sc-companion transcribe` writes.
fn fake_transcript(dir: &Path) -> PathBuf {
    let path = dir.join("fake-transcript.json");
    let t = json!({
        "v": 1,
        "locale": "en-US",
        "words": [
            { "start_ns": 100 * MS, "end_ns": 400 * MS, "text": "Hello" },
            { "start_ns": 450 * MS, "end_ns": 800 * MS, "text": "there," },
            { "start_ns": 850 * MS, "end_ns": 1_100 * MS, "text": "friend." },
            { "start_ns": 1_600 * MS, "end_ns": 1_900 * MS, "text": "How" },
            { "start_ns": 1_950 * MS, "end_ns": 2_200 * MS, "text": "are" },
            { "start_ns": 2_250 * MS, "end_ns": 2_600 * MS, "text": "you?" },
        ],
    });
    std::fs::write(&path, serde_json::to_vec(&t).expect("json")).expect("fake transcript");
    path
}

fn captions(d: &Doc) -> Vec<&TextItem> {
    d.text
        .iter()
        .filter(|t| t.extra.contains_key("caption"))
        .collect()
}

const LIM: EditLimits = EditLimits {
    rec_len_ns: LEN,
    takes: std::collections::BTreeMap::new(),
    sounds: std::collections::BTreeMap::new(),
    films: std::collections::BTreeMap::new(),
    joined: Vec::new(),
    own_mic: false,
    original: None,
    only: None,
};

fn generate(dir: &Path, p: &ProjectV1, fake: &Path) -> (Transcript, Vec<String>) {
    let rec = Recognizer::choose(Some(fake.into())).expect("the fake recognizer");
    assert!(matches!(rec, Recognizer::Fake(_)), "{FAKE_ENV} stands in");
    let mut stages = Vec::new();
    let t = transcribe_track(
        Arc::new(SctrkDecoder),
        dir,
        p,
        TrackKind::Mic,
        LEN,
        "en-US",
        &rec,
        &mut |s| stages.push(s.to_string()),
    )
    .expect("generate");
    (t, stages)
}

#[test]
fn generate_apply_undo_edit_and_remove() {
    let tmp = Temp::new("flow");
    let dir = &tmp.0;
    let p = project(dir, true);
    let mut h = History::new(sc_player::timeline_doc(&p));
    let mut title = TextItem::new(0, 1_000 * MS, "Title");
    title.id = "title".into();
    h.apply(&EditOp::UpsertText { item: title }, &LIM, None)
        .expect("plain text");
    let before = h.doc().clone();

    let st = status(dir, &p, h.doc());
    assert_eq!(st["available"], true);
    assert_eq!(st["track"], "mic");
    assert_eq!(st["cached"], json!([]));
    assert_eq!(st["count"], 0);
    assert_eq!(st["captions"], Value::Null);
    assert_eq!(
        st["busy"], false,
        "the Mac adds whether captions are being made"
    );

    let (t, stages) = generate(dir, &p, &fake_transcript(dir));
    assert_eq!(stages, ["reading", "recognizing"]);
    assert_eq!(t.words.len(), 6);
    assert!(dir.join("thumbs/transcript-v1-mic-en-US.json").is_file());
    assert!(
        !dir.join("thumbs/speech-mic.wav").exists(),
        "the WAV goes once the transcript is in"
    );
    assert_eq!(status(dir, &p, h.doc())["cached"], json!(["en-US"]));

    let (count, changed) = apply_cached(&mut h, &LIM, dir, TrackKind::Mic, "en-US").expect("apply");
    assert!(changed);
    assert_eq!(count, 2);
    let d = h.doc().clone();
    let caps = captions(&d);
    assert_eq!(caps.len(), 2);
    assert_eq!(caps[0].content, "Hello there, friend.");
    assert_eq!(caps[1].content, "How are you?");
    assert_eq!(caps[0].start_tl_ns, 100 * MS);
    assert_eq!(caps[0].extra["caption"]["track"], "mic");
    assert_eq!(caps[0].extra["caption"]["locale"], "en-US");
    assert_eq!(
        caps[0].extra["caption"]["words"][0],
        json!([0, 300 * MS, "Hello"])
    );
    assert_eq!(
        caps[0].anim.in_.as_ref().map(|a| a.kind.as_str()),
        Some("words")
    );
    assert!(caps[0].transform.center_norm.y > 0.75, "bottom centre");
    assert!(d.text.iter().any(|t| t.id == "title"), "plain text stays");
    let st = status(dir, &p, h.doc());
    assert_eq!(st["count"], 2);
    assert_eq!(st["regenerate"], false);
    assert_eq!(st["captions"]["fingerprint"], st["fingerprint"]);
    assert_eq!(st["captions"]["track"], "mic");
    assert_eq!(st["captions"]["locale"], "en-US");

    apply_cached(&mut h, &LIM, dir, TrackKind::Mic, "en-US").expect("again");
    assert_eq!(captions(h.doc()).len(), 2, "replaced, not added");

    assert!(h.undo());
    assert!(h.undo());
    assert_eq!(*h.doc(), before, "one undo step per apply");
    assert!(h.redo());
    assert_eq!(captions(h.doc()).len(), 2);

    let mut item = captions(h.doc())[0].clone();
    item.content = "Hello there, my friend.".into();
    h.apply(&EditOp::UpsertText { item }, &LIM, None)
        .expect("edit");
    let fixed = h
        .doc()
        .text
        .iter()
        .find(|t| t.content == "Hello there, my friend.")
        .expect("edited caption");
    assert_eq!(fixed.extra["caption"]["locale"], "en-US", "the key stays");
    assert_eq!(captions(h.doc()).len(), 2);

    let with_caps = h.doc().clone();
    let (removed, changed) = remove_all(&mut h, &LIM).expect("remove");
    assert!(changed);
    assert_eq!(removed, 2);
    assert!(captions(h.doc()).is_empty());
    assert!(
        h.doc().text.iter().any(|t| t.id == "title"),
        "plain text stays"
    );
    assert!(!h.doc().output.extra.contains_key("captions"));
    assert!(h.undo());
    assert_eq!(*h.doc(), with_caps, "one undo step brings them back");
    assert_eq!(remove_all(&mut h, &LIM).expect("remove").0, 2);
    assert_eq!(remove_all(&mut h, &LIM).expect("nothing left"), (0, false));
}

#[test]
fn a_cut_offers_regenerate_and_the_cache_needs_no_recognizer() {
    let tmp = Temp::new("regen");
    let dir = &tmp.0;
    let p = project(dir, true);
    let mut h = History::new(sc_player::timeline_doc(&p));
    generate(dir, &p, &fake_transcript(dir));
    apply_cached(&mut h, &LIM, dir, TrackKind::Mic, "en-US").expect("apply");
    h.apply(
        &EditOp::DeleteRange {
            a_tl_ns: 0,
            b_tl_ns: 1_200 * MS,
        },
        &LIM,
        None,
    )
    .expect("cut");
    assert_eq!(status(dir, &p, h.doc())["regenerate"], true);
    apply_cached(&mut h, &LIM, dir, TrackKind::Mic, "en-US").expect("regenerate");
    let st = status(dir, &p, h.doc());
    assert_eq!(st["regenerate"], false);
    let caps = captions(h.doc());
    assert_eq!(caps.len(), 1, "the cut words are gone");
    assert_eq!(caps[0].content, "How are you?");
    assert_eq!(caps[0].start_tl_ns, 400 * MS);
}

#[cfg(target_os = "macos")]
#[test]
fn a_new_recording_is_recognized_unless_it_is_silent_or_captioned() {
    let tmp = Temp::new("auto");
    let dir = &tmp.0;
    let rec = Recognizer::Fake(fake_transcript(dir));
    let new = |dir: &Path| auto::recognize_new(Arc::new(SctrkDecoder), dir, "en-US", &rec);
    let p = project(dir, true);
    p.save(dir).expect("save");
    let (track, t) = new(dir).expect("recognized").expect("speech");
    assert_eq!(track, TrackKind::Mic);
    assert_eq!(
        sc_core::captions::caption_closed(dir, track, &t),
        Ok(2),
        "the same captions the panel makes"
    );
    assert_eq!(new(dir).expect("captioned").map(|t| t.0), None);
    project(dir, false).save(dir).expect("save");
    assert_eq!(new(dir).expect("silent").map(|t| t.0), None);
}

#[test]
fn recognizer_failures() {
    let tmp = Temp::new("fail");
    let dir = &tmp.0;
    let p = project(dir, true);
    let rec = Recognizer::Fake(dir.join("missing.json"));
    let e = transcribe_track(
        Arc::new(SctrkDecoder),
        dir,
        &p,
        TrackKind::Mic,
        LEN,
        "en-US",
        &rec,
        &mut |_| {},
    )
    .expect_err("no transcript");
    assert!(e.contains("missing.json"), "{e}");
    assert!(
        !dir.join("thumbs/speech-mic.wav").exists(),
        "the WAV goes on failure too"
    );
    let fake = Recognizer::Fake(fake_transcript(dir));
    assert_eq!(
        fake.locales().expect("locales"),
        json!({ "supported": true, "locales": [{ "id": "en-US", "installed": true }] })
    );
    let mut heard = Vec::new();
    fake.download("en-US", |f| heard.push(f)).expect("download");
    assert_eq!(heard, [1.0]);
    assert_eq!(
        helper_ok(
            json!({"ok": false, "code": "unsupported", "message": "x"}),
            "en-US"
        ),
        Err(UNSUPPORTED.to_string())
    );
    assert_eq!(
        helper_ok(json!({"ok": false, "code": "model_not_installed"}), "en-US"),
        Err("The speech model for en-US isn't on this Mac. Download it from Apple first.".into())
    );
}
