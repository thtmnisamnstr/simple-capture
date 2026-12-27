use std::collections::BTreeMap;

use super::*;
use crate::edit::{Edge, History, Track as Lane, duration, locate, starts};
use crate::project::{CameraKey, CameraOverlay, Edl};
use crate::time::ClockKind;

const S: i64 = 1_000_000_000;
const EXAMPLE: &str = include_str!("../../tests/data/architecture_example.json");

fn clip(a: i64, b: i64) -> Clip {
    Clip {
        fx: Default::default(),
        id: crate::ids::new_id(),
        src_in_rec_ns: a,
        src_out_rec_ns: b,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Extra::new(),
    }
}

/// A 20 s timeline; with `camera`, the recording's own camera (overlay `cam0`) placed bottom
/// left.
fn doc(camera: bool) -> Doc {
    let mut p = ProjectV1::new_recording(
        "p".into(),
        "t".into(),
        "now".into(),
        "0".into(),
        ClockKind::MachHost,
    );
    p.edl = Edl {
        clips: vec![clip(0, 20 * S)],
        extra: Extra::new(),
    };
    if camera {
        let mut key = CameraKey::default_placement();
        key.center_norm.x = 0.1;
        p.camera_layout.overlays.push(CameraOverlay {
            quarter_turns: 0,
            look: None,
            cutout: None,
            id: "cam0".into(),
            track_id: "camera".into(),
            keyframes: vec![key],
            extra: Extra::new(),
        });
    }
    Doc::of(&p)
}

fn lim(takes: &[(&str, i64)]) -> Limits {
    Limits {
        rec_len_ns: 20 * S,
        takes: takes
            .iter()
            .map(|(k, v)| ((*k).to_string(), *v))
            .collect::<BTreeMap<_, _>>(),
        sounds: BTreeMap::new(),
        films: BTreeMap::new(),
        joined: Vec::new(),
        own_mic: false,
        original: None,
        only: None,
    }
}

fn add(d: &Doc, take: &str, at: i64, a: i64, b: i64, l: &Limits) -> Result<Doc> {
    apply(
        d,
        &EditOp::AddCameraTake {
            fx: Default::default(),
            track_id: take.into(),
            at_tl_ns: at,
            src_in_rec_ns: a,
            src_out_rec_ns: b,
            key: None,
            speed: None,
            muted: false,
        },
        l,
    )
}

/// The camera lane as `(timeline start, timeline end, source, src_in, src_out)` for each
/// visible clip.
fn lane(d: &Doc) -> Vec<(i64, i64, Option<&str>, i64, i64)> {
    let cam = d.camera_clips();
    let st = starts(cam);
    cam.clips
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.hidden)
        .map(|(i, c)| {
            (
                st[i],
                st[i + 1],
                c.source.as_deref(),
                c.src_in_rec_ns,
                c.src_out_rec_ns,
            )
        })
        .collect()
}

fn id_at(d: &Doc, tl: i64) -> String {
    let l = locate(d.camera_clips(), tl).expect("a clip");
    d.camera_clips().clips[l.index].id.clone()
}

#[test]
fn a_take_over_the_middle_cuts_the_recorded_camera_around_it() {
    let l = lim(&[("camera-2", 30 * S)]);
    let d = add(&doc(true), "camera-2", 5 * S, S, 7 * S, &l).expect("add");
    assert!(!d.linked());
    assert_eq!(d.duration(), 20 * S);
    assert_eq!(
        lane(&d),
        vec![
            (0, 5 * S, None, 0, 5 * S),
            (5 * S, 11 * S, Some("camera-2"), S, 7 * S),
            (11 * S, 20 * S, None, 11 * S, 20 * S),
        ]
    );
    let o = &d.camera_layout.overlays[1];
    assert_eq!(
        (o.id.as_str(), o.track_id.as_str()),
        ("camera-2", "camera-2")
    );
    assert_eq!(o.keyframes.len(), 1);
    assert_eq!(o.keyframes[0].t_rec_ns, 0);
    assert_eq!(
        o.keyframes[0].center_norm.x, 0.1,
        "placed like the camera it covers"
    );
}

#[test]
fn a_take_in_a_project_without_a_camera_starts_the_camera_lane() {
    let l = lim(&[("camera-2", 30 * S)]);
    let d0 = doc(false);
    assert!(
        apply(&d0, &EditOp::SetLinked { linked: false }, &l).is_err(),
        "nothing to unlink without a camera"
    );
    let d = add(&d0, "camera-2", 2 * S, 0, 3 * S, &l).expect("add");
    assert_eq!(lane(&d), vec![(2 * S, 5 * S, Some("camera-2"), 0, 3 * S)]);
    assert!(d.camera_clips().clips[0].hidden, "a gap before the take");
    assert_eq!(d.camera_layout.overlays.len(), 1);
    assert_eq!(
        d.camera_layout.overlays[0].keyframes[0].center_norm,
        CameraKey::default_placement().center_norm
    );
}

#[test]
fn a_take_is_cut_at_the_end_of_the_timeline_and_refused_past_it() {
    let l = lim(&[("camera-2", 30 * S)]);
    let d = add(&doc(true), "camera-2", 15 * S, 0, 30 * S, &l).expect("add");
    assert_eq!(
        lane(&d).last(),
        Some(&(15 * S, 20 * S, Some("camera-2"), 0, 5 * S))
    );
    assert!(add(&doc(true), "camera-2", 20 * S, 0, 3 * S, &l).is_err());
    assert!(
        add(&doc(true), "camera-9", 0, 0, 3 * S, &l).is_err(),
        "not a take"
    );
    assert!(
        add(&doc(true), "camera-2", 0, 0, S / 1000, &l).is_err(),
        "too short"
    );
}

#[test]
fn a_later_take_overwrites_an_earlier_one_where_they_meet() {
    let l = lim(&[("camera-2", 30 * S), ("camera-3", 30 * S)]);
    let d = add(&doc(true), "camera-2", 2 * S, 0, 10 * S, &l).expect("first");
    let d = add(&d, "camera-3", 6 * S, 0, 2 * S, &l).expect("second");
    assert_eq!(
        lane(&d),
        vec![
            (0, 2 * S, None, 0, 2 * S),
            (2 * S, 6 * S, Some("camera-2"), 0, 4 * S),
            (6 * S, 8 * S, Some("camera-3"), 0, 2 * S),
            (8 * S, 12 * S, Some("camera-2"), 6 * S, 10 * S),
            (12 * S, 20 * S, None, 12 * S, 20 * S),
        ]
    );
    assert_eq!(d.camera_layout.overlays.len(), 3);
}

#[test]
fn take_clips_split_slide_trim_speed_duplicate_and_delete_like_camera_clips() {
    let l = lim(&[("camera-2", 6 * S)]);
    let d = add(&doc(false), "camera-2", 2 * S, 0, 4 * S, &l).expect("add");
    let d = apply(
        &d,
        &EditOp::Split {
            at_tl_ns: 4 * S,
            track: Some(Lane::Camera),
        },
        &l,
    )
    .expect("split");
    assert_eq!(
        lane(&d),
        vec![
            (2 * S, 4 * S, Some("camera-2"), 0, 2 * S),
            (4 * S, 6 * S, Some("camera-2"), 2 * S, 4 * S),
        ]
    );
    let right = id_at(&d, 5 * S);
    let d = apply(
        &d,
        &EditOp::SlideClip {
            id: right.clone(),
            by_tl_ns: 3 * S,
        },
        &l,
    )
    .expect("slide");
    assert_eq!(lane(&d)[1], (7 * S, 9 * S, Some("camera-2"), 2 * S, 4 * S));
    let d = apply(
        &d,
        &EditOp::Trim {
            clip_id: right.clone(),
            edge: Edge::End,
            rec_ns: 50 * S,
        },
        &l,
    )
    .expect("trim");
    assert_eq!(
        lane(&d)[1],
        (7 * S, 11 * S, Some("camera-2"), 2 * S, 6 * S),
        "a take's clip ends where the take does, not where the recording does"
    );
    let d = apply(
        &d,
        &EditOp::Duplicate {
            ids: vec![right.clone()],
        },
        &l,
    )
    .expect("duplicate");
    assert_eq!(
        lane(&d)[2],
        (11 * S, 15 * S, Some("camera-2"), 2 * S, 6 * S)
    );
    let d = apply(
        &d,
        &EditOp::SetSpeed {
            ids: vec![right.clone()],
            speed: Speed { num: 2, den: 1 },
        },
        &l,
    )
    .expect("speed");
    assert_eq!(lane(&d)[1], (7 * S, 9 * S, Some("camera-2"), 2 * S, 6 * S));
    let d = apply(&d, &EditOp::DeleteClips { ids: vec![right] }, &l).expect("delete");
    assert_eq!(lane(&d).len(), 2);
    assert_eq!(d.duration(), 20 * S, "the screen keeps its length");
}

#[test]
fn a_range_cut_takes_the_take_with_it() {
    let l = lim(&[("camera-2", 30 * S)]);
    let d = add(&doc(true), "camera-2", 4 * S, 0, 8 * S, &l).expect("add");
    let d = apply(
        &d,
        &EditOp::DeleteRange {
            a_tl_ns: 6 * S,
            b_tl_ns: 8 * S,
        },
        &l,
    )
    .expect("cut");
    assert_eq!(d.duration(), 18 * S);
    assert_eq!(
        lane(&d),
        vec![
            (0, 4 * S, None, 0, 4 * S),
            (4 * S, 6 * S, Some("camera-2"), 0, 2 * S),
            (6 * S, 10 * S, Some("camera-2"), 4 * S, 8 * S),
            (10 * S, 18 * S, None, 12 * S, 20 * S),
        ]
    );
}

#[test]
fn linking_again_waits_until_the_takes_are_gone() {
    let l = lim(&[("camera-2", 30 * S)]);
    let d = add(&doc(true), "camera-2", 4 * S, 0, 2 * S, &l).expect("add");
    assert!(apply(&d, &EditOp::SetLinked { linked: true }, &l).is_err());
    let take = id_at(&d, 5 * S);
    let d = apply(&d, &EditOp::DeleteClips { ids: vec![take] }, &l).expect("delete");
    let d = apply(&d, &EditOp::SetLinked { linked: true }, &l).expect("link");
    assert!(d.linked());
    let d = apply(&d, &EditOp::SetLinked { linked: false }, &l).expect("unlink");
    assert_eq!(lane(&d), vec![(0, 20 * S, None, 0, 20 * S)]);
}

#[test]
fn adding_a_take_is_one_undo_step() {
    let l = lim(&[("camera-2", 30 * S)]);
    let d0 = doc(true);
    let mut h = History::new(d0.clone());
    let op = EditOp::AddCameraTake {
        fx: Default::default(),
        track_id: "camera-2".into(),
        at_tl_ns: 3 * S,
        src_in_rec_ns: 0,
        src_out_rec_ns: 2 * S,
        key: None,
        speed: None,
        muted: false,
    };
    assert!(h.apply(&op, &l, None).expect("add"));
    let added = h.doc().clone();
    assert!(h.undo());
    assert_eq!(h.doc(), &d0);
    assert!(h.redo());
    assert_eq!(h.doc(), &added);
}

#[test]
fn the_json_shapes_are_optional_and_round_trip() {
    let old = r#"{"id":"c","src_in_rec_ns":0,"src_out_rec_ns":5,"speed":{"num":1,"den":1},"muted":false}"#;
    let c: Clip = serde_json::from_str(old).expect("old clip");
    assert_eq!(c.source, None);
    assert_eq!(serde_json::to_string(&c).expect("ser"), old);
    let mut c = c;
    c.source = Some("camera-2".into());
    let v = serde_json::to_value(&c).expect("ser");
    assert_eq!(v["source"], "camera-2");
    assert_eq!(serde_json::from_value::<Clip>(v).expect("back"), c);

    let op: EditOp = serde_json::from_str(
        r#"{"op":"add_camera_take","track_id":"camera-2","at_tl_ns":1,"src_in_rec_ns":2,"src_out_rec_ns":3}"#,
    )
    .expect("op");
    assert_eq!(
        op,
        EditOp::AddCameraTake {
            fx: Default::default(),
            track_id: "camera-2".into(),
            at_tl_ns: 1,
            src_in_rec_ns: 2,
            src_out_rec_ns: 3,
            key: None,
            speed: None,
            muted: false,
        }
    );

    let mut p: ProjectV1 = serde_json::from_str(EXAMPLE).expect("example");
    let before = serde_json::to_value(&p).expect("ser");
    assert!(before["recording"]["tracks"][3].get("take").is_none());
    p.recording.tracks[3].take = Some("camera".into());
    let v = serde_json::to_value(&p).expect("ser");
    assert_eq!(v["recording"]["tracks"][3]["take"], "camera");
    assert_eq!(serde_json::from_value::<ProjectV1>(v).expect("back"), p);
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let dir = std::env::temp_dir().join(format!("sc-takes-{}", crate::ids::new_id()));
        std::fs::create_dir_all(dir.join("tracks")).expect("dir");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn example_in(dir: &Path) -> ProjectV1 {
    let p: ProjectV1 = serde_json::from_str(EXAMPLE).expect("example");
    p.save(dir).expect("save");
    p
}

/// A recorded take in `rec/`: a 4 s camera and its microphone 10 ms later.
fn recorded(scratch: &Path, p: &ProjectV1) -> NewTake {
    let rec = scratch.join("rec");
    std::fs::create_dir_all(&rec).expect("rec");
    let cam_from = rec.join("cam.MOV");
    let mic_from = rec.join("mic.mov");
    std::fs::write(&cam_from, b"camera").expect("cam");
    std::fs::write(&mic_from, b"mic").expect("mic");
    let mut camera = p.recording.tracks[3].clone();
    camera.duration_ns = Some(4 * S);
    let mut mic = p.recording.tracks[4].clone();
    mic.first_sample_offset_ns = 10_000_000;
    NewTake {
        camera,
        camera_from: cam_from,
        mic: Some((mic, mic_from)),
        t0_rec_ns: 50_000_000,
        end_rec_ns: 4 * S,
    }
}

#[test]
fn importing_moves_the_files_under_fresh_ids_and_marks_the_tracks() {
    let s = Scratch::new();
    let mut p = example_in(&s.0);
    std::fs::write(s.0.join("tracks/mic-2.mov"), b"someone else's").expect("taken");
    let take = recorded(&s.0, &p);
    let (camera, files) = import_take(&mut p, &s.0, &take).expect("import");
    files.save(&p, &s.0).expect("save");
    assert_eq!(camera, "camera-2");
    let cam = p
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "camera-2")
        .expect("cam");
    assert_eq!(cam.file, "tracks/camera-2.mov");
    assert_eq!(cam.take.as_deref(), Some("camera-2"));
    let mic = p
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "mic-3")
        .expect("mic");
    assert_eq!(
        (mic.file.as_str(), mic.take.as_deref()),
        ("tracks/mic-3.mov", Some("camera-2"))
    );
    assert_eq!(mic.first_sample_offset_ns, 10_000_000);
    assert_eq!(
        std::fs::read(s.0.join("tracks/camera-2.mov")).expect("moved"),
        b"camera"
    );
    assert!(!take.camera_from.exists());
    let l = Limits::of(&p, 60 * S);
    assert_eq!(l.takes.get("camera-2"), Some(&(4 * S)));
    assert!(!l.is_take("camera"));
}

#[test]
fn a_failed_import_puts_the_files_back() {
    let s = Scratch::new();
    let mut p = example_in(&s.0);
    let mut take = recorded(&s.0, &p);
    if let Some((_, from)) = take.mic.as_mut() {
        *from = s.0.join("rec/missing.mov");
    }
    let before = p.clone();
    assert!(import_take(&mut p, &s.0, &take).is_err());
    assert_eq!(p, before);
    assert!(take.camera_from.exists(), "the camera went back");
}

fn add_to_saved(dir: &Path, take: &NewTake, at: i64) -> Result<Joined> {
    let p = ProjectV1::load(dir)?;
    let doc = timeline_doc(&p);
    let len = Limits::for_project(&p, &doc).rec_len_ns;
    join_take(&p, &doc, len, dir, take, at)
}

#[test]
fn a_take_joins_the_saved_project_with_a_clip_on_the_lane() {
    let s = Scratch::new();
    let p = example_in(&s.0);
    let take = recorded(&s.0, &p);
    let got = add_to_saved(&s.0, &take, 10 * S).expect("add");
    assert!(got.limits.is_take("camera-2"));
    let back = ProjectV1::load(&s.0).expect("load");
    let cam = back.camera_edl.as_ref().expect("unlinked");
    let shown: Vec<_> = cam.clips.iter().filter(|c| c.source.is_some()).collect();
    assert_eq!(shown.len(), 1);
    assert!(
        cam.clips.iter().all(|c| !c.hidden),
        "the recording's own microphone plays on before and after the take"
    );
    assert_eq!(shown[0].source.as_deref(), Some("camera-2"));
    assert_eq!(
        (shown[0].src_in_rec_ns, shown[0].src_out_rec_ns),
        (50_000_000, 4 * S)
    );
    assert_eq!(starts(cam)[1], 10 * S, "its own sound up to the take");
    assert_eq!(duration(&back.edl), 60_100_000_000);
    assert_eq!(back.camera_layout.overlays.len(), 1);
    assert_eq!(back.recording.tracks.len(), p.recording.tracks.len() + 2);

    let again = recorded(&s.0, &p);
    let second = add_to_saved(&s.0, &again, 12 * S).expect("second");
    let ids: Vec<_> = second
        .project
        .recording
        .tracks
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert!(ids.ends_with(&["camera-3", "mic-3"]), "{ids:?}");
}

#[test]
fn a_take_added_again_after_a_crash_uses_the_files_already_there() {
    let s = Scratch::new();
    let p = example_in(&s.0);
    let take = recorded(&s.0, &p);
    std::fs::hard_link(&take.camera_from, s.0.join("tracks/camera-2.mov")).expect("link");
    std::fs::write(s.0.join("tracks/mic-2.mov"), b"mic").expect("copy");
    let got = add_to_saved(&s.0, &take, 10 * S).expect("add");
    let tracks = &got.project.recording.tracks;
    let files: Vec<&str> = tracks.iter().map(|t| t.file.as_str()).collect();
    assert!(files.ends_with(&["tracks/camera-2.mov", "tracks/mic-2.mov"]));
    let read = |f: &str| std::fs::read(s.0.join(f)).expect("read");
    assert_eq!(read("tracks/camera-2.mov"), b"camera");
    assert_eq!(read("tracks/mic-2.mov"), b"mic");
    for f in [
        "rec/cam.MOV",
        "rec/mic.mov",
        "tracks/camera-3.mov",
        "tracks/mic-3.mov",
    ] {
        assert!(!s.0.join(f).exists(), "{f}");
    }
}

/// What a full disk does: the project can't be written once the files are in.
#[test]
fn a_take_stays_where_it_was_recorded_when_the_project_cannot_be_saved() {
    let s = Scratch::new();
    let p = example_in(&s.0);
    let take = recorded(&s.0, &p);
    let doc = timeline_doc(&p);
    let file = s.0.join(ProjectV1::FILE_NAME);
    std::fs::remove_file(&file).expect("remove");
    std::fs::create_dir_all(file.join("in the way")).expect("block");
    assert!(join_take(&p, &doc, 60 * S, &s.0, &take, 10 * S).is_err());
    assert_eq!(std::fs::read(&take.camera_from).expect("camera"), b"camera");
    assert_eq!(
        std::fs::read(&take.mic.expect("mic").1).expect("mic"),
        b"mic"
    );
    for f in ["tracks/camera-2.mov", "tracks/mic-2.mov"] {
        assert!(!s.0.join(f).exists(), "{f} is left in the project");
    }
}

#[test]
fn a_take_past_the_end_is_refused_and_nothing_moves() {
    let s = Scratch::new();
    let p = example_in(&s.0);
    let take = recorded(&s.0, &p);
    assert!(add_to_saved(&s.0, &take, 61 * S).is_err());
    assert!(take.camera_from.exists());
    assert_eq!(ProjectV1::load(&s.0).expect("load"), p);
}

#[test]
fn a_camera_only_recording_becomes_a_take() {
    let s = Scratch::new();
    let rec = s.0.join("take.sc");
    std::fs::create_dir_all(rec.join("tracks")).expect("rec");
    let mut p: ProjectV1 = serde_json::from_str(EXAMPLE).expect("example");
    p.recording
        .tracks
        .retain(|t| t.id == "screen-0" || t.id == "mic");
    p.recording.screen.segments.truncate(1);
    p.recording.screen.segments[0].source = SourceDescriptor::Camera {
        device_id: "cam-1".into(),
        device_name: Some("FaceTime HD".into()),
    };
    p.save(&rec).expect("save");
    let take = from_camera_recording(&rec).expect("take");
    assert_eq!(take.camera.kind, TrackKind::Camera);
    assert_eq!(take.camera.segment_id, None);
    assert_eq!(
        take.camera.device.as_ref().map(|d| d.unique_id.as_str()),
        Some("cam-1")
    );
    assert_eq!(take.camera_from, rec.join("tracks/screen-000.mov"));
    assert_eq!(
        take.mic.as_ref().map(|m| m.1.clone()),
        Some(rec.join("tracks/mic.mov"))
    );
    assert_eq!((take.t0_rec_ns, take.end_rec_ns), (0, 60_100_000_000));
}

#[test]
fn silence_and_captions_leave_take_clips_alone() {
    let l = lim(&[("camera-2", 30 * S)]);
    let d = add(&doc(true), "camera-2", 4 * S, 0, 8 * S, &l).expect("add");
    let quiet = [(0, i64::MAX)];
    assert_eq!(
        crate::silence::on_doc(&d, &quiet),
        vec![(0, 4 * S), (12 * S, 20 * S)],
        "the recording is quiet but the take is not known to be"
    );
    let words = vec![crate::captions::Word {
        start_ns: 5 * S,
        end_ns: 6 * S,
        text: "hello".into(),
    }];
    assert!(
        crate::captions::to_timeline(&words, &d, TrackKind::Mic).is_empty(),
        "the recording's words are not heard where a take plays"
    );
    let mut other = d.clone();
    if let Some(cam) = other.camera_edl.as_mut() {
        for c in &mut cam.clips {
            if c.source.is_some() {
                c.source = Some("camera-3".into());
            }
        }
    }
    assert_ne!(
        crate::captions::fingerprint(&d),
        crate::captions::fingerprint(&other)
    );
}

#[test]
fn a_take_that_was_not_added_is_found_again() {
    let s = Scratch::new();
    let rec = s.0.join(TAKES_DIR).join("Take.sc");
    std::fs::create_dir_all(rec.join("tracks")).expect("dir");
    assert_eq!(kept_take(&s.0), None, "no note");
    let mut note = TakeNote {
        at_tl_ns: 3 * S,
        rolled: None,
    };
    note.save(&s.0).expect("note");
    std::fs::write(rec.join("tracks/screen-000.mov"), b"video").expect("file");
    assert_eq!(kept_take(&s.0), None, "it ended during the countdown");
    note.rolled = Some((7, 3 * S));
    note.save(&s.0).expect("note");
    let kept = kept_take(&s.0).expect("kept");
    assert_eq!((kept.note, kept.rec_dir), (note, rec.clone()));
    assert_eq!(kept.duration_ns, None, "cut off, not repaired yet");
    std::fs::write(rec.join("tracks/screen-000.mov"), b"").expect("file");
    assert_eq!(kept_take(&s.0), None, "nothing was written");
}
