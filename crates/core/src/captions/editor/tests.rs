use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;
use crate::edit::{EditOp, History, Limits as EditLimits};
use crate::project::{ProjectV1, TextItem, TrackKind};
use crate::time::ClockKind;

pub(super) const MS: i64 = 1_000_000;
const LEN: i64 = 3_000 * MS;
pub(super) const LIM: EditLimits = EditLimits {
    rec_len_ns: LEN,
    takes: std::collections::BTreeMap::new(),
    sounds: std::collections::BTreeMap::new(),
    films: std::collections::BTreeMap::new(),
    joined: Vec::new(),
    own_mic: false,
    original: None,
    only: None,
};

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!(
            "sc-core-captions-{name}-{}-{}",
            std::process::id(),
            crate::ids::new_id()
        ));
        std::fs::create_dir_all(&d).expect("temp dir");
        Temp(d)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mic_track(take: Option<&str>) -> crate::project::Track {
    serde_json::from_value(json!({
        "id": "mic", "kind": "mic", "file": "tracks/mic.sctrk", "container": "sctrk",
        "codec": "sctrk", "first_sample_offset_ns": 0, "duration_ns": null,
        "fragment_interval_s": 1.0, "take": take,
        "health": { "frames": 0, "dropped": 0, "writer_not_ready": 0, "gaps": [] }
    }))
    .expect("mic track")
}

/// Three seconds of screen and, when `mic`, a microphone track (its file is never read here).
fn project(mic: bool) -> ProjectV1 {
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
        p.recording.tracks.push(mic_track(None));
    }
    p
}

fn transcript() -> Transcript {
    serde_json::from_value(json!({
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
    }))
    .expect("transcript")
}

pub(super) fn captions(d: &Doc) -> Vec<&TextItem> {
    d.text
        .iter()
        .filter(|t| t.extra.contains_key("caption"))
        .collect()
}

fn cache(dir: &Path) {
    save_transcript(dir, TrackKind::Mic, &transcript()).expect("cache");
}

#[test]
fn cache_apply_undo_edit_and_remove() {
    let tmp = Temp::new("flow");
    let dir = &tmp.0;
    let p = project(true);
    let mut h = History::new(crate::takes::timeline_doc(&p));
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
    assert!(st.get("busy").is_none(), "each app adds its own busy flag");

    cache(dir);
    assert!(dir.join("thumbs/transcript-v1-mic-en-US.json").is_file());
    assert_eq!(
        transcript_path(dir, TrackKind::Mic, "en-US"),
        dir.join("thumbs/transcript-v1-mic-en-US.json")
    );
    assert_eq!(
        wav_path(dir, TrackKind::SystemAudio),
        dir.join("thumbs/speech-system_audio.wav")
    );
    assert_eq!(status(dir, &p, h.doc())["cached"], json!(["en-US"]));
    assert_eq!(
        read_cached(dir, TrackKind::Mic, "en-US").expect("read"),
        transcript()
    );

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
    assert_eq!(caps[0].style, caption_style());
    assert!(caps[0].transform.center_norm.y > 0.75, "bottom centre");
    assert!(d.text.iter().any(|t| t.id == "title"), "plain text stays");
    let st = status(dir, &p, h.doc());
    assert_eq!(st["count"], 2);
    assert_eq!(st["regenerate"], false);
    assert_eq!(st["captions"]["fingerprint"], st["fingerprint"]);
    assert_eq!(st["captions"]["track"], "mic");
    assert_eq!(st["captions"]["locale"], "en-US");

    apply_transcript(&mut h, &LIM, TrackKind::Mic, &transcript()).expect("again");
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
fn a_cut_offers_regenerate_and_the_cache_places_the_words_again() {
    let tmp = Temp::new("regen");
    let dir = &tmp.0;
    let p = project(true);
    let mut h = History::new(crate::takes::timeline_doc(&p));
    cache(dir);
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
    assert_eq!(status(dir, &p, h.doc())["regenerate"], false);
    let caps = captions(h.doc());
    assert_eq!(caps.len(), 1, "the cut words are gone");
    assert_eq!(caps[0].content, "How are you?");
    assert_eq!(caps[0].start_tl_ns, 400 * MS);
}

#[test]
fn a_camera_take_microphone_is_not_the_recording_sound() {
    let mut p = project(false);
    p.recording.tracks.push(mic_track(Some("camera-2")));
    assert_eq!(
        choose_track(&p),
        None,
        "a take's microphone runs on its own clock"
    );
    p.recording.tracks[0] = mic_track(None);
    assert_eq!(choose_track(&p), Some(TrackKind::Mic));
}

#[test]
fn no_sound_means_no_track() {
    let tmp = Temp::new("silent");
    let p = project(false);
    let st = status(&tmp.0, &p, &crate::takes::timeline_doc(&p));
    assert_eq!(st["track"], Value::Null);
    assert_eq!(st["cached"], json!([]));
    let e = resolve_track(&p, None).expect_err("no sound");
    assert_eq!(e, "This recording has no sound to caption.");
    assert!(resolve_track(&p, Some("screen")).is_err());
    assert_eq!(
        resolve_track(&p, Some("system_audio")),
        Ok(TrackKind::SystemAudio)
    );
    for k in TRACK_ORDER {
        assert_eq!(parse_track(track_name(k)), Ok(k));
    }
}

#[test]
fn a_project_captioned_on_another_device_reads_as_captioned() {
    let tmp = Temp::new("phone");
    let p = project(true);
    let mut doc = crate::takes::timeline_doc(&p);
    let mut phone = TextItem::new(100 * MS, 1_100 * MS, "Hello there, friend.");
    phone.extra = serde_json::from_value(json!({
        "caption": { "v": 1, "track": "mic", "locale": "en-US",
                     "words": [[0, 300_000_000, "Hello"]], "from_a_newer_phone": true }
    }))
    .expect("marker");
    doc.text.push(phone);
    OutputCaptions::new(TrackKind::Mic, "en-US", &doc).write(&mut doc.output);
    let st = status(&tmp.0, &p, &doc);
    assert_eq!(st["count"], 1);
    assert_eq!(st["captions"]["locale"], "en-US");
    assert_eq!(st["regenerate"], false);
    let mut h = History::new(doc);
    assert_eq!(remove_all(&mut h, &LIM).expect("remove").0, 1);
}

#[test]
fn locales_and_cache_failures() {
    assert!(check_locale("en-US").is_ok());
    assert!(check_locale("zh_Hant_TW").is_ok());
    for bad in ["", "../x", "en US", "a/b"] {
        assert!(check_locale(bad).is_err(), "{bad:?}");
    }
    let tmp = Temp::new("fail");
    let dir = &tmp.0;
    let p = project(true);
    let mut h = History::new(crate::takes::timeline_doc(&p));
    let e = apply_cached(&mut h, &LIM, dir, TrackKind::Mic, "fr-FR").expect_err("nothing cached");
    assert!(e.contains("generate captions first"), "{e}");
    assert!(read_cached(dir, TrackKind::Mic, "../x").is_err());

    let mut newer = transcript();
    newer.v = 2;
    assert_eq!(
        save_transcript(dir, TrackKind::Mic, &newer),
        Err("transcript version 2 is not supported".into())
    );
    let mut bad = transcript();
    bad.locale = "a/b".into();
    assert!(save_transcript(dir, TrackKind::Mic, &bad).is_err());
    assert!(cached_locales(dir, TrackKind::Mic).is_empty());

    std::fs::create_dir_all(dir.join("thumbs")).expect("thumbs");
    std::fs::write(dir.join("thumbs/transcript-v1-mic-en US.json"), b"{}").expect("odd name");
    std::fs::write(dir.join("thumbs/transcript-v1-mic-de-DE.json"), b"{}").expect("de");
    cache(dir);
    assert_eq!(
        cached_locales(dir, TrackKind::Mic),
        ["de-DE", "en-US"],
        "sorted, unsafe names skipped"
    );
    assert!(cached_locales(dir, TrackKind::SystemAudio).is_empty());
}

#[test]
fn the_reveal_lands_the_last_word_when_it_is_said() {
    let a = words_anim(2_000_000_000, 1_500_000_000, 4);
    let d = a.in_.expect("in").duration_s;
    assert!((d - 2.0).abs() < 1e-9, "{d}");
    let one = words_anim(500_000_000, 0, 1);
    assert!((one.in_.expect("in").duration_s - 0.1).abs() < 1e-9);
}

/// The G.7 marker as the first readers parse it, with nothing else allowed.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct G7Marker {
    v: u32,
    track: String,
    locale: String,
    words: Vec<(i64, i64, String)>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct G7Output {
    v: u32,
    track: String,
    locale: String,
    fingerprint: String,
}

#[test]
fn a_captioned_project_saves_in_the_version_1_shape_older_apps_read() {
    let tmp = Temp::new("compat");
    let dir = tmp.0.join("Captioned.sc");
    std::fs::create_dir_all(&dir).expect("project dir");
    let mut p = project(true);
    let mut h = History::new(crate::takes::timeline_doc(&p));
    apply_transcript(&mut h, &LIM, TrackKind::Mic, &transcript()).expect("apply");
    h.doc().apply_to(&mut p);
    p.save(&dir).expect("save");

    let raw: Value =
        serde_json::from_slice(&std::fs::read(dir.join(ProjectV1::FILE_NAME)).expect("read"))
            .expect("json");
    assert_eq!(raw["schema_version"], 1);
    let items = raw["text"].as_array().expect("text");
    assert_eq!(items.len(), 2);
    for item in items {
        let m: G7Marker =
            serde_json::from_value(item["caption"].clone()).expect("the G.7 caption marker");
        assert_eq!((m.v, m.track.as_str()), (1, "mic"));
    }
    let o: G7Output =
        serde_json::from_value(raw["output"]["captions"].clone()).expect("the G.7 output marker");
    assert_eq!(o.locale, "en-US");
    let back = ProjectV1::load(&dir).expect("loads");
    let marks = |d: &Doc| -> Vec<(String, String, Value)> {
        d.text
            .iter()
            .map(|t| (t.id.clone(), t.content.clone(), json!(t.extra)))
            .collect()
    };
    let loaded = crate::edit::Doc::of(&back);
    assert_eq!(
        marks(&loaded),
        marks(h.doc()),
        "the caption items come back"
    );
    assert_eq!(loaded.output.extra, h.doc().output.extra);
    assert_eq!(status(&dir, &back, &loaded)["regenerate"], false);
}

fn said(words: &[(&str, i64, i64)]) -> Transcript {
    Transcript {
        v: 1,
        locale: "en-US".into(),
        words: words
            .iter()
            .map(|(t, a, b)| Word {
                start_ns: a * MS,
                end_ns: b * MS,
                text: (*t).into(),
            })
            .collect(),
        extra: Extra::new(),
    }
}

#[test]
fn a_new_recording_is_captioned_once_and_only_with_speech() {
    let dir = Temp::new("new");
    let mut p = project(true);
    p.state = crate::project::ProjectState::Finalized;
    p.save(&dir.0).expect("save");
    let before = std::fs::read(dir.0.join(ProjectV1::FILE_NAME)).expect("read");
    assert_eq!(uncaptioned_track(&p), Some(TrackKind::Mic));
    assert_eq!(uncaptioned_track(&project(false)), None);

    assert_eq!(caption_closed(&dir.0, TrackKind::Mic, &said(&[])), Ok(0));
    assert_eq!(
        std::fs::read(dir.0.join(ProjectV1::FILE_NAME)).expect("read"),
        before,
        "no speech changes nothing"
    );
    let t = said(&[("Hello", 100, 400), ("there.", 450, 900)]);
    assert_eq!(caption_closed(&dir.0, TrackKind::Mic, &t), Ok(1));
    let p = ProjectV1::load(&dir.0).expect("load");
    assert_eq!(p.text.len(), 1);
    assert_eq!(
        p.edl.clips.len(),
        1,
        "the whole recording, as the editor opens it"
    );
    assert_eq!(uncaptioned_track(&p), None);
    assert_eq!(caption_closed(&dir.0, TrackKind::Mic, &t), Ok(0), "once");
}

fn long_transcript() -> Transcript {
    let text =
        "In this video we will look at how the new settings window works and where to find it";
    Transcript {
        v: 1,
        locale: "en-US".into(),
        words: text
            .split(' ')
            .enumerate()
            .map(|(i, w)| Word {
                start_ns: i as i64 * 150 * MS,
                end_ns: (i as i64 * 150 + 140) * MS,
                text: w.into(),
            })
            .collect(),
        extra: Extra::new(),
    }
}

pub(super) fn captioned(aspect: Aspect) -> History {
    let mut h = History::new(crate::takes::timeline_doc(&project(true)));
    set_aspect(&mut h, aspect);
    apply_transcript(&mut h, &LIM, TrackKind::Mic, &long_transcript()).expect("captions");
    h
}

pub(super) fn set_aspect(h: &mut History, aspect: Aspect) {
    let canvas = crate::project::Canvas {
        aspect,
        ..h.doc().output.canvas.clone()
    };
    h.apply(&EditOp::SetCanvas { canvas }, &LIM, None)
        .expect("canvas");
}

type Shown = (i64, i64, String, f64, serde_json::Value);

fn shown(d: &Doc) -> Vec<Shown> {
    captions(d)
        .iter()
        .map(|t| {
            let marker = t.extra["caption"].clone();
            let y = t.transform.center_norm.y;
            (t.start_tl_ns, t.end_tl_ns, t.content.clone(), y, marker)
        })
        .collect()
}

#[test]
fn captions_in_a_vertical_frame_are_short_and_clear_of_the_buttons() {
    for aspect in Aspect::ALL {
        let h = captioned(aspect);
        let caps = captions(h.doc());
        assert!(!caps.is_empty());
        let longest = caps.iter().map(|t| t.content.chars().count()).max();
        let (x, y, limit) = match aspect {
            Aspect::R9x16 => (0.42, 0.6, 16),
            _ => (0.5, 0.86, 32),
        };
        assert!(longest <= Some(limit), "{aspect:?}: {longest:?}");
        assert!(
            caps.iter()
                .all(|t| t.transform.center_norm == PointF { x, y })
        );
    }
}

#[test]
fn a_new_frame_shape_refits_untouched_captions_in_the_same_step() {
    let mut h = captioned(Aspect::Original);
    let wide = h.doc().clone();
    set_aspect(&mut h, Aspect::R9x16);
    assert_eq!(shown(h.doc()), shown(captioned(Aspect::R9x16).doc()));
    assert_eq!(h.doc().output.extra, wide.output.extra);
    h.undo();
    assert_eq!(h.doc(), &wide);
    h.redo();
    set_aspect(&mut h, Aspect::R16x9);
    assert_eq!(shown(h.doc()), shown(&wide));
}

#[test]
fn a_new_frame_shape_keeps_what_someone_changed() {
    let mut h = captioned(Aspect::Original);
    let mut moved = captions(h.doc())[0].clone();
    moved.transform.center_norm.y = 0.2;
    let mut reworded = captions(h.doc())[1].clone();
    reworded.content = "Corrected".into();
    let mut title = TextItem::new(0, 1_000 * MS, "Title");
    title.transform.center_norm = PointF { x: 0.5, y: 0.86 };
    for item in [&moved, &reworded, &title] {
        h.apply(&EditOp::UpsertText { item: item.clone() }, &LIM, None)
            .expect("edit");
    }
    let before = h.doc().text.clone();
    set_aspect(&mut h, Aspect::R9x16);
    let after = &h.doc().text;
    assert_eq!(after.len(), before.len());
    let y = |id: &str| {
        let t = after.iter().find(|t| t.id == id).expect("kept");
        (t.content.clone(), t.transform.center_norm.y)
    };
    assert_eq!(y(&moved.id), (moved.content.clone(), 0.2));
    assert_eq!(y(&reworded.id), ("Corrected".into(), 0.6));
    assert_eq!(y(&title.id), ("Title".into(), 0.86));
}

#[test]
fn a_vertical_recording_in_its_own_shape_counts_as_vertical() {
    let mut p = project(true);
    p.recording.screen.segments[0].content_px.w = 1080;
    p.recording.screen.segments[0].content_px.h = 1920;
    let doc = crate::takes::timeline_doc(&p);
    let lim = EditLimits::for_project(&p, &doc);
    let mut h = History::new(doc);
    apply_transcript(&mut h, &lim, TrackKind::Mic, &long_transcript()).expect("captions");
    assert_eq!(captions(h.doc())[0].transform.center_norm.y, 0.6);
}

#[test]
fn a_changed_animation_is_kept_and_a_saved_project_still_refits() {
    let mut h = captioned(Aspect::Original);
    let saved = serde_json::to_string(h.doc()).expect("json");
    let mut again = History::new(serde_json::from_str(&saved).expect("doc"));
    set_aspect(&mut again, Aspect::R9x16);
    assert_eq!(shown(again.doc()), shown(captioned(Aspect::R9x16).doc()));

    let mut still = captions(h.doc())[0].clone();
    still.anim.in_ = None;
    h.apply(
        &EditOp::UpsertText {
            item: still.clone(),
        },
        &LIM,
        None,
    )
    .expect("edit");
    let count = captions(h.doc()).len();
    set_aspect(&mut h, Aspect::R9x16);
    let after = captions(h.doc());
    assert_eq!(after.len(), count);
    let kept = after.iter().find(|t| t.id == still.id).expect("kept");
    assert_eq!((&kept.anim.in_, kept.transform.center_norm.y), (&None, 0.6));
}
