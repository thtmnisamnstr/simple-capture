use std::collections::BTreeMap;

use super::*;
use crate::edit::{EditOp, apply};
use crate::project::{Clip, Speed};
use crate::time::ClockKind;

const S: i64 = 1_000_000_000;

fn project() -> ProjectV1 {
    ProjectV1::new_recording(
        "p".into(),
        "t".into(),
        "now".into(),
        "0".into(),
        ClockKind::MachHost,
    )
}

fn sound(id: &str, start: i64, len: i64) -> Sound {
    Sound {
        id: id.into(),
        track_id: "voice-1".into(),
        start_tl_ns: start,
        src_in_ns: 0,
        src_out_ns: len,
        extra: Extra::new(),
    }
}

fn doc(sounds: Vec<Sound>) -> Doc {
    let mut d = Doc::of(&project());
    d.edl.clips.push(Clip {
        id: "c".into(),
        src_in_rec_ns: 0,
        src_out_rec_ns: 20 * S,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        extra: Extra::new(),
    });
    d.sounds = sounds;
    d
}

fn lim() -> Limits {
    Limits {
        rec_len_ns: 20 * S,
        sounds: BTreeMap::from([("voice-1".to_string(), 6 * S)]),
        ..Limits::default()
    }
}

fn run(d: &Doc, op: EditOp) -> Doc {
    apply(d, &op, &lim()).expect("edit")
}

fn spans(d: &Doc) -> Vec<(i64, i64)> {
    d.sounds
        .iter()
        .map(|s| (s.start_tl_ns, s.end_tl_ns()))
        .collect()
}

#[test]
fn a_cut_under_a_voice_over_leaves_it_whole() {
    let d = doc(vec![
        sound("before", S, 5 * S),
        sound("inside", 5 * S, S),
        sound("across", 7 * S, 4 * S),
        sound("after", 15 * S, S),
    ]);
    let d = run(
        &d,
        EditOp::DeleteRange {
            a_tl_ns: 4 * S,
            b_tl_ns: 8 * S,
        },
    );
    assert_eq!(
        spans(&d),
        [(S, 6 * S), (4 * S, 8 * S), (11 * S, 12 * S)],
        "one inside the cut goes, one that starts in it starts at the cut"
    );
}

#[test]
fn time_added_moves_only_what_starts_after_it() {
    let d = doc(vec![sound("a", S, 5 * S), sound("b", 9 * S, S)]);
    let d = run(
        &d,
        EditOp::Hold {
            at_tl_ns: 3 * S,
            len_ns: 2 * S,
        },
    );
    assert_eq!(spans(&d), [(S, 6 * S), (11 * S, 12 * S)]);
}

#[test]
fn a_speed_change_moves_the_start_and_keeps_the_length() {
    let d = doc(vec![sound("a", 10 * S, 3 * S)]);
    let d = run(
        &d,
        EditOp::SetSpeed {
            ids: vec!["c".into()],
            speed: Speed { num: 2, den: 1 },
        },
    );
    assert_eq!(spans(&d), [(5 * S, 8 * S)]);
}

#[test]
fn a_voice_over_is_kept_on_the_timeline_and_inside_its_file() {
    let d = doc(Vec::new());
    let mut far = sound("a", 99 * S, 99 * S);
    let d = run(&d, EditOp::UpsertSound { item: far.clone() });
    assert_eq!(d.sounds[0].start_tl_ns, 20 * S - MIN_SOUND_NS);
    assert_eq!(d.sounds[0].src_out_ns, 6 * S);
    far.src_in_ns = 6 * S;
    assert!(apply(&d, &EditOp::UpsertSound { item: far.clone() }, &lim()).is_err());
    far.track_id = "other".into();
    assert!(apply(&d, &EditOp::UpsertSound { item: far }, &lim()).is_err());
    let d = run(
        &d,
        EditOp::DeleteSounds {
            ids: vec!["a".into()],
        },
    );
    assert!(d.sounds.is_empty());
}

#[test]
fn splitting_a_voice_over_loses_nothing() {
    let d = doc(vec![sound("a", 2 * S, 5 * S)]);
    let split = |at| EditOp::SplitSound {
        id: "a".into(),
        at_tl_ns: at,
    };
    let two = run(&d, split(4 * S));
    assert_eq!(spans(&two), [(2 * S, 4 * S), (4 * S, 7 * S)]);
    assert_eq!(two.sounds[1].src_in_ns, two.sounds[0].src_out_ns);
    assert!(apply(&d, &split(9 * S), &lim()).is_err());
}

#[test]
fn a_quiet_stretch_under_a_voice_over_is_not_silence() {
    let d = doc(vec![sound("a", 4 * S, 3 * S)]);
    assert_eq!(
        crate::silence::on_doc(&d, &[(2 * S, 10 * S)]),
        [(2 * S, 4 * S), (7 * S, 10 * S)]
    );
}

#[test]
fn a_project_says_it_has_a_voice_over_only_while_it_has_one() {
    let mut p = project();
    doc(vec![sound("a", 0, S)]).apply_to(&mut p);
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(v["uses"][0]["id"], "voice-over");
    assert_eq!(crate::uses::newer_notice(&p), None);
    let back: ProjectV1 = serde_json::from_value(v).unwrap();
    assert_eq!(back, p);
    doc(Vec::new()).apply_to(&mut p);
    let v = serde_json::to_value(&p).unwrap();
    assert!(v.get("uses").is_none() && v.get("sounds").is_none());
}

#[test]
fn a_recorded_voice_over_moves_into_the_project() {
    let dir = std::env::temp_dir().join(format!("sc-voice-{}", crate::ids::new_id()));
    let rec = dir.join(".takes/voice");
    std::fs::create_dir_all(&rec).unwrap();
    std::fs::write(rec.join("voice.mov"), b"sound").unwrap();
    let mut v = VoiceFile {
        file: "voice.mov".into(),
        first_host_ns: 5,
        sample_rate: 48_000,
        channels: 1,
        duration_ns: None,
        device: None,
    };
    v.save(&rec).unwrap();
    assert_eq!(VoiceFile::load(&rec), Some(v.clone()));
    let mut p = project();
    let from = v.path_in(&rec).unwrap();
    assert!(import_voice(&mut p, &dir, &v, &from).is_err());
    v.duration_ns = Some(3 * S);
    let (id, files) = import_voice(&mut p, &dir, &v, &from).unwrap();
    assert_eq!(id, "voice-1");
    files.save(&p, &dir).unwrap();
    assert!(p.missing_files(&dir).is_empty() && !from.exists());
    let s = placed(&p, "voice-1", 7 * S, S / 2).unwrap();
    assert_eq!(
        (s.start_tl_ns, s.src_in_ns, s.src_out_ns),
        (7 * S, S / 2, 3 * S)
    );
    assert_eq!(VoiceFile::load(&rec), None, "its file is gone");
    std::fs::remove_file(dir.join("tracks/voice-1.mov")).unwrap();
    assert_eq!(p.missing_files(&dir), ["tracks/voice-1.mov"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_voice_switches_are_saved_and_named_for_older_versions() {
    let mut p = crate::project::ProjectV1::new_recording(
        "id".into(),
        "Title".into(),
        "2026-12-24T10:00:00+00:00".into(),
        "0.2.0".into(),
        crate::ClockKind::MachHost,
    );
    let off = serde_json::to_value(&p).expect("json");
    assert!(off.get("sound_fix").is_none());
    let mut d = Doc::of(&p);
    d.sound_fix.even_loudness = true;
    d.sound_fix.less_noise = true;
    d.apply_to(&mut p);
    let v = serde_json::to_value(&p).expect("json");
    assert_eq!(v["sound_fix"]["even_loudness"], true);
    let ids: Vec<&str> = v["uses"]
        .as_array()
        .expect("uses")
        .iter()
        .filter_map(|u| u["id"].as_str())
        .collect();
    assert_eq!(ids, ["even-loudness", "less-noise"]);
    d.sound_fix = Default::default();
    d.apply_to(&mut p);
    assert_eq!(serde_json::to_value(&p).expect("json"), off);
}
