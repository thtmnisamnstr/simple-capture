use serde_json::json;

use super::*;
use crate::captions::{
    Transcript, apply_transcript, caption_added_speech, caption_ids, caption_speech,
    is_from_speech, remove_all, status, uncaption_speech,
};
use crate::edit::{EditOp, History, Limits, apply};
use crate::project::{Clip, ProjectState, TrackKind};
use crate::sounds::VoiceFile;
use crate::takes::{SpeechPlace, join_speech, timeline_doc};
use crate::time::ClockKind;

const S: i64 = 1_000_000_000;

/// Every word lasts 0.4 s with 0.1 s after it, every sentence is followed by 0.5 s.
fn speech(sentences: &[&str]) -> Speech {
    let mut at = 0;
    let lines = sentences.iter().map(|s| {
        let start = at;
        let words: Vec<Word> = s
            .split_whitespace()
            .map(|w| {
                at += S / 2;
                Word {
                    start_ns: at - S / 2,
                    end_ns: at - S / 10,
                    text: w.into(),
                }
            })
            .collect();
        let end = at - S / 10;
        at += S / 2;
        SpeechLine {
            start_ns: start,
            end_ns: end,
            ends_paragraph: false,
            words,
            extra: Extra::new(),
        }
    });
    let lines = lines.collect();
    Speech {
        v: SPEECH_VERSION,
        text: sentences.join(" "),
        voice: "af_heart".into(),
        speed: 1.0,
        say_as: Vec::new(),
        lines,
        extra: Extra::new(),
    }
}

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Open {
    dir: Dir,
    project: ProjectV1,
    limits: Limits,
    history: History,
}

impl Open {
    fn new() -> Open {
        let dir = std::env::temp_dir().join(format!("sc-speech-{}", crate::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut project = ProjectV1::new_recording(
            "p".into(),
            "t".into(),
            "now".into(),
            "0".into(),
            ClockKind::MachHost,
        );
        project.state = ProjectState::Finalized;
        project.edl.clips.push(Clip {
            fx: Default::default(),
            id: "c".into(),
            src_in_rec_ns: 0,
            src_out_rec_ns: 60 * S,
            speed: Speed::ONE,
            muted: false,
            hidden: false,
            source: None,
            transition: None,
            extra: Extra::new(),
        });
        let doc = timeline_doc(&project);
        Open {
            limits: Limits::of(&project, 60 * S),
            history: History::new(doc),
            project,
            dir: Dir(dir),
        }
    }

    fn join(&mut self, s: &Speech, place: SpeechPlace<'_>) -> String {
        let from = self.dir.0.join("made.wav");
        std::fs::write(&from, s.text.as_bytes()).unwrap();
        let len = s.lines.last().unwrap().end_ns;
        let voice = VoiceFile {
            file: "made.wav".into(),
            first_host_ns: 0,
            sample_rate: 48_000,
            channels: 2,
            duration_ns: Some(len),
            device: None,
        };
        let doc = self.history.doc().clone();
        let sound = (&voice, from.as_path());
        let j = join_speech(&self.project, &doc, 60 * S, &self.dir.0, sound, s, place).unwrap();
        self.project = j.project;
        self.limits = j.limits;
        self.history.apply(&j.op, &self.limits, None).unwrap();
        self.history.seal();
        self.project.sound_tracks.last().unwrap().id.clone()
    }

    fn add(&mut self, s: &Speech, at: i64) -> String {
        let place = SpeechPlace::At {
            at_tl_ns: at,
            starts: &[],
        };
        self.join(s, place)
    }

    fn op(&mut self, op: EditOp) -> crate::Result<bool> {
        self.history.apply(&op, &self.limits, None)
    }

    fn sounds(&self) -> Vec<Sound> {
        let mut s = self.history.doc().sounds.clone();
        s.sort_by_key(|s| s.start_tl_ns);
        s
    }

    fn starts(&self) -> Vec<f64> {
        let s = self.sounds();
        s.iter().map(|s| s.start_tl_ns as f64 / 1e9).collect()
    }
}

#[test]
fn sentences_are_laid_out_one_after_another() {
    let mut o = Open::new();
    let mut s = speech(&["One two.", "Three four.", "Five."]);
    s.lines[1].ends_paragraph = true;
    o.add(&s, 2 * S);
    assert_eq!(o.starts(), [2.0, 3.2, 4.8]);
    let track = o.project.sound_tracks.last().unwrap();
    assert_eq!(Speech::read(track), Some(s));
    assert_eq!(track.kind, TrackKind::Mic);
}

#[test]
fn sentences_start_at_the_times_given_unless_one_is_still_heard() {
    let mut o = Open::new();
    let s = speech(&["One two.", "Three four.", "Five.", "Six."]);
    let starts = [S, 10 * S, 10 * S + 1];
    o.join(
        &s,
        SpeechPlace::At {
            at_tl_ns: 0,
            starts: &starts,
        },
    );
    assert_eq!(o.starts(), [1.0, 10.0, 11.0, 11.7]);
}

#[test]
fn a_changed_text_keeps_the_places_of_what_stayed() {
    let mut o = Open::new();
    let old = speech(&["One two.", "Three four.", "Five six.", "Seven."]);
    let track = o.add(&old, S);
    let mut moved = o.sounds()[2].clone();
    moved.start_tl_ns = 20 * S;
    o.op(EditOp::UpsertSound { item: moved }).unwrap();
    let last = |s: &Sound| s.src_in_ns == old.lines[3].start_ns;
    let gone = o.sounds().into_iter().find(last).unwrap().id;
    o.op(EditOp::DeleteSounds { ids: vec![gone] }).unwrap();
    o.op(EditOp::SetTrackMix {
        track_id: track.clone(),
        gain_db: -6.0,
        muted: false,
    })
    .unwrap();
    let before = o.sounds();

    let new = speech(&[
        "One two.",
        "Three and four.",
        "New one.",
        "Five six.",
        "Seven.",
    ]);
    let new_track = o.join(&new, SpeechPlace::Instead(&track));
    let after = o.sounds();
    assert_eq!(after.len(), 4);
    assert!(after.iter().all(|s| s.track_id == new_track));
    assert_eq!(after[0].id, before[0].id);
    assert_eq!(after[0].start_tl_ns, before[0].start_tl_ns);
    // The changed sentence is where the old one was; the new one follows it.
    assert_eq!(after[1].start_tl_ns, before[1].start_tl_ns);
    assert_eq!(after[2].start_tl_ns, after[1].end_tl_ns() + SENTENCE_GAP_NS);
    assert_eq!(
        (after[3].id.as_str(), after[3].start_tl_ns),
        (before[2].id.as_str(), 20 * S)
    );
    assert_eq!(after[3].src_in_ns, new.lines[3].start_ns);
    assert_eq!(o.history.doc().audio_mix[&new_track].gain_db, -6.0);

    assert!(o.history.undo());
    assert_eq!(o.sounds(), before);
}

#[test]
fn a_word_is_said_at_the_playhead() {
    let mut o = Open::new();
    let s = speech(&["One two three four.", "Five."]);
    let track = o.add(&s, 2 * S);
    let first = o.sounds()[0].clone();
    let three = s.lines[0].cut_before(2);
    let op = |src_ns, at_tl_ns| EditOp::SyncSound {
        id: first.id.clone(),
        src_ns,
        at_tl_ns,
    };
    // Later than it was: there is a pause, and the next sentence moves on.
    o.op(op(three, 5 * S)).unwrap();
    let after = o.sounds();
    assert_eq!(after.len(), 3);
    assert_eq!((after[0].start_tl_ns, after[1].start_tl_ns), (2 * S, 5 * S));
    assert_eq!((after[0].src_out_ns, after[1].src_in_ns), (three, three));
    assert_eq!(after[2].start_tl_ns, after[1].end_tl_ns() + 100_000_000);
    o.history.undo();

    // A little earlier: what is before it is said faster, from where it was.
    o.op(op(three, 2 * S + 800_000_000)).unwrap();
    let after = o.sounds();
    assert_eq!(after[0].start_tl_ns, 2 * S);
    assert!(after[0].end_tl_ns() <= after[1].start_tl_ns);
    assert!((1.1..1.3).contains(&after[0].speed.factor()));
    assert!(after[1].speed.is_one());
    o.history.undo();

    // Much earlier: it starts earlier too.
    o.op(op(three, S)).unwrap();
    let after = o.sounds();
    assert!(after[0].start_tl_ns < S);
    assert_eq!(after[0].speed.factor(), 1.5);
    o.history.undo();
    assert!(o.op(op(three, S / 10)).is_err());

    // The first word takes the whole sentence with it.
    o.op(op(s.lines[0].cut_before(0), 9 * S)).unwrap();
    let after = o.sounds();
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].start_tl_ns, 9 * S);
    assert!(after[1].start_tl_ns > after[0].end_tl_ns());

    // Its places last when the text changes elsewhere.
    o.history.undo();
    o.op(op(three, 5 * S)).unwrap();
    let new = speech(&["Zero.", "One two three four.", "Five."]);
    o.join(&new, SpeechPlace::Instead(&track));
    let again = o.sounds();
    assert_eq!(again.len(), 4);
    let word = again
        .iter()
        .find(|x| x.src_in_ns == new.lines[1].cut_before(2));
    assert_eq!(word.unwrap().start_tl_ns, 5 * S);
}

#[test]
fn a_sentence_ends_at_the_playhead() {
    let mut o = Open::new();
    o.add(&speech(&["One two three four.", "Five."]), 2 * S);
    let first = o.sounds()[0].clone();
    let op = |end_tl_ns| EditOp::FitSound {
        id: first.id.clone(),
        end_tl_ns,
    };
    for end in [3 * S, 5 * S] {
        o.op(op(end)).unwrap();
        let after = o.sounds();
        assert!(after[0].end_tl_ns().abs_diff(end) < 5_000_000);
        assert!(after[1].start_tl_ns >= after[0].end_tl_ns());
        o.history.undo();
    }
    assert!(o.op(op(2 * S + S / 5)).is_err());
    assert!(o.op(op(30 * S)).is_err());
}

#[test]
fn speech_longer_than_the_video_is_kept_apart() {
    let mut o = Open::new();
    o.add(&speech(&["One two.", "Three four.", "Five six."]), 59 * S);
    let s = o.sounds();
    assert!(s[2].start_tl_ns > 60 * S);
    assert!(s[1].start_tl_ns > s[0].end_tl_ns());
}

#[test]
fn speech_is_captioned_from_its_text() {
    let mut o = Open::new();
    o.add(&speech(&["One two.", "Three four."]), 2 * S);
    let mut fast = o.sounds()[1].clone();
    fast.speed = Speed { num: 2, den: 1 };
    o.op(EditOp::UpsertSound { item: fast.clone() }).unwrap();
    let words = words_on(&o.project, o.history.doc());
    let texts: Vec<_> = words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["One", "two.", "Three", "four."]);
    assert_eq!(words[0].start_ns, 2 * S);
    assert_eq!(words[3].start_ns, fast.start_tl_ns + S / 4);

    let heard = Transcript {
        v: 1,
        locale: "en-US".into(),
        words: vec![Word {
            start_ns: 30 * S,
            end_ns: 31 * S,
            text: "Recorded.".into(),
        }],
        extra: Extra::new(),
    };
    apply_transcript(&mut o.history, &o.limits, TrackKind::Mic, &heard).unwrap();
    let (count, did) = caption_speech(&mut o.history, &o.limits, &o.project).unwrap();
    assert!(did && count >= 1);
    let from_speech = |o: &Open| {
        let t = &o.history.doc().text;
        t.iter().filter(|t| is_from_speech(t)).count()
    };
    assert_eq!(from_speech(&o), count);
    assert_eq!(caption_ids(o.history.doc()).len(), count + 1);
    let state = |o: &Open| status(&o.dir.0, &o.project, o.history.doc());
    assert_eq!(
        state(&o)["speech"],
        json!({"words": 4, "count": count, "stale": false})
    );
    assert_eq!(state(&o)["regenerate"], false);

    // Recognizing again leaves them, and a move makes them old.
    apply_transcript(&mut o.history, &o.limits, TrackKind::Mic, &heard).unwrap();
    assert_eq!(from_speech(&o), count);
    fast.start_tl_ns += 5 * S;
    o.op(EditOp::UpsertSound { item: fast }).unwrap();
    assert_eq!(state(&o)["speech"]["stale"], true);
    caption_speech(&mut o.history, &o.limits, &o.project).unwrap();
    assert_eq!(state(&o)["speech"]["stale"], false);

    // Another look keeps knowing where each came from.
    let look = crate::captions::CaptionLook::all()[1].1.id.clone();
    o.op(EditOp::SetCaptionLook {
        id: Some(look),
        like: None,
    })
    .unwrap();
    assert!(from_speech(&o) >= 1);
    assert!(from_speech(&o) < caption_ids(o.history.doc()).len());
    let left = caption_ids(o.history.doc()).len() - from_speech(&o);
    uncaption_speech(&mut o.history, &o.limits).unwrap();
    assert_eq!(caption_ids(o.history.doc()).len(), left);
    remove_all(&mut o.history, &o.limits).unwrap();
    assert!(caption_ids(o.history.doc()).is_empty());
}

#[test]
fn speech_and_its_captions_are_added_in_one_undo_step() {
    let mut o = Open::new();
    let caption = |o: &mut Open, wanted: bool| {
        caption_added_speech(&mut o.history, &o.limits, &o.project, wanted).unwrap()
    };
    let shown = |o: &Open| caption_ids(o.history.doc()).len();
    let before = o.history.doc().clone();
    o.add(&speech(&["One two."]), 2 * S);
    assert!(!caption(&mut o, false));
    assert_eq!(shown(&o), 0);
    assert!(caption(&mut o, true));
    let first = shown(&o);
    assert!(first > 0);
    o.add(&speech(&["Three four."]), 20 * S);
    assert!(
        caption(&mut o, false),
        "there are captions from speech already"
    );
    assert!(shown(&o) > first);
    o.history.undo();
    assert_eq!((shown(&o), o.sounds().len()), (first, 1));
    o.history.undo();
    assert_eq!(o.history.doc(), &before);
    o.history.redo();
    assert_eq!((shown(&o), o.sounds().len()), (first, 1));

    let mut late = Open::new();
    late.add(&speech(&["One two.", "Three four.", "Five six."]), 59 * S);
    let ids = late.sounds()[..2].iter().map(|s| s.id.clone()).collect();
    late.op(EditOp::DeleteSounds { ids }).unwrap();
    assert!(late.sounds()[0].start_tl_ns > 60 * S);
    assert!(!caption(&mut late, true), "nobody hears it");
}

#[test]
fn what_a_newer_version_wrote_is_left_alone() {
    let mut t = {
        let mut o = Open::new();
        o.add(&speech(&["One."]), 0);
        o.project.sound_tracks.pop().unwrap()
    };
    let mut v = serde_json::to_value(speech(&["One."])).unwrap();
    v["mood"] = json!("calm");
    v["lines"][0]["breath"] = json!(1);
    t.extra.insert(SPEECH_KEY.into(), v.clone());
    let s = Speech::read(&t).unwrap();
    s.write(&mut t);
    assert_eq!(t.extra[SPEECH_KEY], v);
    v["v"] = json!(2);
    t.extra.insert(SPEECH_KEY.into(), v);
    assert_eq!(Speech::read(&t), None);
}

#[test]
fn an_empty_place_op_is_nothing() {
    let o = Open::new();
    let op = json!({"op": "place_sounds", "items": []});
    let op: EditOp = serde_json::from_value(op).unwrap();
    let doc = o.history.doc();
    assert_eq!(&apply(doc, &op, &o.limits).unwrap(), doc);
}
