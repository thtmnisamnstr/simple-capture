use super::*;
use crate::edit::{Edge, History};
use crate::pointer::{Log, Mode, mode_of};
use crate::project::{CameraKey, StartReason, TrackHealth, Transition, Via};
use crate::time::ClockKind;
use sc_geometry::{RectPt, RectPx, SizePx};

const S: i64 = 1_000_000_000;

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let d = std::env::temp_dir().join(format!("sc-join-{}", crate::ids::new_id()));
        std::fs::create_dir_all(d.join("tracks")).expect("dir");
        Dir(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn track(p: &mut ProjectV1, dir: &Path, id: &str, kind: TrackKind, len: i64) {
    let file = format!("tracks/{id}.mov");
    std::fs::write(dir.join(&file), format!("{} {id}", p.id)).expect("track");
    p.recording.tracks.push(Track {
        id: id.into(),
        kind,
        segment_id: (kind == TrackKind::Screen).then(|| "s1".into()),
        file,
        container: "mov_fragmented".into(),
        codec: "x".into(),
        first_sample_offset_ns: 7,
        duration_ns: Some(len),
        video: None,
        audio: None,
        device: None,
        health: TrackHealth {
            frames: 0,
            dropped: 0,
            writer_not_ready: 0,
            gaps: Vec::new(),
            extra: Extra::new(),
        },
        fragment_interval_s: 1.0,
        take: None,
        extra: Extra::new(),
    });
}

/// A recording `len` long with a screen, a microphone and, with `camera`, a camera, saved in its
/// own folder.
fn recording(name: &str, len: i64, camera: bool) -> (Dir, ProjectV1) {
    let dir = Dir::new();
    let mut p = ProjectV1::new_recording(
        name.into(),
        format!("{name}'s title"),
        "2026-12-26T10:00:00+00:00".into(),
        "0".into(),
        ClockKind::MachHost,
    );
    p.state = ProjectState::Finalized;
    p.recording.start_host_ns = 1_000;
    p.recording.stop_host_ns = Some(1_000 + len);
    p.recording.screen.segments.push(ScreenSegment {
        id: "s1".into(),
        track_id: "screen-1".into(),
        start_rec_ns: 0,
        end_rec_ns: Some(len),
        start_reason: StartReason::RecordStart,
        end_reason: None,
        via: Via::OwnChooser,
        source: SourceDescriptor::Display {
            display_id: "1".into(),
            display_name: None,
            scale: 2.0,
            frame_pt: None,
        },
        frame_px: SizePx { w: 160, h: 90 },
        content_px: RectPx {
            x: 0,
            y: 0,
            w: 160,
            h: 90,
        },
        extra: Extra::new(),
    });
    track(&mut p, &dir.0, "screen-1", TrackKind::Screen, len);
    track(&mut p, &dir.0, "mic", TrackKind::Mic, len);
    if camera {
        track(&mut p, &dir.0, "camera", TrackKind::Camera, len);
        p.camera_layout.overlays.push(CameraOverlay {
            quarter_turns: 0,
            look: None,
            cutout: None,
            id: "cam0".into(),
            track_id: "camera".into(),
            keyframes: vec![CameraKey::default_placement()],
            extra: Extra::new(),
        });
    }
    timeline_doc(&p).apply_to(&mut p);
    p.save(&dir.0).expect("save");
    (dir, p)
}

fn join(a: &(Dir, ProjectV1), b: &Path, only: Option<Only>, at: i64) -> Result<Joined> {
    let doc = timeline_doc(&a.1);
    let len = Limits::for_project(&a.1, &doc).rec_len_ns;
    Incoming::copy(&a.1, &a.0.0, b, only)?.join(&a.1, &doc, len, &a.0.0, at)
}

fn files(dir: &Path) -> Vec<String> {
    names(&dir.join("tracks"))
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .expect("folder")
        .flatten()
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn spans(clips: &[Clip]) -> Vec<(i64, i64)> {
    let span = |c: &Clip| (c.src_in_rec_ns / S, c.src_out_rec_ns / S);
    clips.iter().map(span).collect()
}

#[test]
fn a_recording_joins_with_everything_it_has() {
    let a = recording("a", 10 * S, true);
    let (b_dir, mut b) = recording("b", 6 * S, true);
    b.text.push(TextItem::new(S, 2 * S, "hello"));
    b.redactions.push(Redaction {
        id: "r".into(),
        start_rec_ns: 2 * S,
        end_rec_ns: 3 * S,
        rect_norm: crate::project::RectNorm {
            x: 0.1,
            y: 0.1,
            w: 0.2,
            h: 0.2,
        },
        style: crate::project::RedactStyle::Black,
        extra: Extra::new(),
    });
    b.camera_layout.overlays[0].keyframes[0].t_rec_ns = S;
    b.audio_mix.insert(
        "mic".into(),
        AudioMixEntry {
            gain_db: -3.0,
            muted: false,
            effect: None,
            extra: Extra::new(),
        },
    );
    b.output.segment_framing = Some(BTreeMap::from([(
        "s1".to_string(),
        SegmentFraming {
            fit: crate::project::Fit::Cover,
            focus_norm: sc_geometry::PointF { x: 0.5, y: 0.5 },
            extra: Extra::new(),
        },
    )]));
    b.save(&b_dir.0).expect("save");

    let got = join(&a, &b_dir.0, None, 4 * S).expect("join");
    let p = ProjectV1::load(&a.0.0).expect("load");
    assert_eq!(p, got.project);
    assert_eq!(p.duration_ns(), Some(16 * S));
    assert_eq!(spans(&p.edl.clips), [(0, 4), (10, 16), (4, 10)]);
    assert!(p.camera_edl.is_none(), "both follow the screen");
    assert_eq!(p.text[0].start_tl_ns, 5 * S);
    assert_eq!(p.redactions[0].start_rec_ns, 12 * S);
    assert!(p.missing_files(&a.0.0).is_empty());
    assert_eq!(files(&b_dir.0), ["camera.mov", "mic.mov", "screen-1.mov"]);

    let new = &p.recording.tracks[3..];
    let ids: Vec<&str> = new.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["screen-2", "mic-2", "camera-2"]);
    assert!(new.iter().all(|t| t.first_sample_offset_ns == 10 * S + 7));
    assert_eq!(
        std::fs::read(a.0.0.join("tracks/mic-2.mov")).unwrap(),
        b"b mic"
    );
    let s = &p.recording.screen.segments;
    assert_eq!((s[1].start_rec_ns, s[1].end_rec_ns), (10 * S, Some(16 * S)));
    assert_eq!(s[1].track_id, "screen-2");
    assert_eq!(new[0].segment_id.as_ref(), Some(&s[1].id));
    let framed: Vec<_> = p.output.segment_framing.iter().flatten().collect();
    assert_eq!(framed[0].0, &s[1].id);
    assert_eq!(p.audio_mix["mic-2"].gain_db, -3.0);

    let part = &p.recording.joined[0];
    assert_eq!(
        (part.start_rec_ns, part.title.as_str()),
        (10 * S, "b's title")
    );
    let camera = |rec| p.camera_track_at(&p.camera_layout, rec);
    assert_eq!(camera(9 * S).as_deref(), Some("camera"));
    assert_eq!(camera(10 * S).as_deref(), Some("camera-2"));
    assert_eq!(p.camera_layout.overlays[1].keyframes[0].t_rec_ns, 11 * S);
    assert_eq!(p.first_sections().count(), 1);
    let v = serde_json::to_value(&p).expect("json");
    assert_eq!(v["uses"][0]["id"], "joined-recordings");
}

#[test]
fn what_was_made_from_the_shorter_recording_is_made_again() {
    let a = recording("A", 4 * S, false);
    let (b, _) = recording("B", 2 * S, false);
    let thumbs = a.0.0.join("thumbs");
    std::fs::create_dir_all(&thumbs).expect("thumbs");
    let made = [
        "peaks-v1.bin",
        "peaks-mic-v1.bin",
        "peaks-take-camera-2-v1.bin",
        "t1000-0.png",
        "transcript-v1-mic-en-US.json",
    ];
    for f in made {
        std::fs::write(thumbs.join(f), b"x").expect("write");
    }
    join(&a, &b.0, None, 0).expect("join");
    assert_eq!(
        names(&thumbs),
        ["peaks-take-camera-2-v1.bin", "t1000-0.png"]
    );
}

#[test]
fn joining_is_one_step_and_a_clip_stays_in_its_own_recording() {
    let a = recording("a", 10 * S, false);
    let (b, _) = recording("b", 6 * S, false);
    let doc = timeline_doc(&a.1);
    let got = join(&a, &b.0, None, 20 * S).expect("join");
    let mut h = History::new(doc.clone());
    h.apply(&got.op, &got.limits, None).expect("apply");
    assert_eq!(spans(&h.doc().edl.clips), [(0, 10), (10, 16)]);
    let ids: Vec<String> = h.doc().edl.clips.iter().map(|c| c.id.clone()).collect();
    for (id, edge, rec_ns) in [(&ids[0], Edge::End, 14 * S), (&ids[1], Edge::Start, 0)] {
        let op = EditOp::Trim {
            clip_id: id.clone(),
            edge,
            rec_ns,
        };
        h.apply(&op, &got.limits, None).expect("trim");
    }
    assert_eq!(spans(&h.doc().edl.clips), [(0, 10), (10, 16)]);
    while h.can_undo() {
        h.undo();
    }
    assert_eq!(h.doc(), &doc);
    let mut p = got.project.clone();
    h.doc().apply_to(&mut p);
    assert!(
        p.extra.get("uses").is_none(),
        "nothing of it shows any more"
    );
    assert_eq!(p.recording.joined.len(), 1, "its files stay for a redo");
}

#[test]
fn recordings_that_were_joined_join_again() {
    let b = recording("b", 6 * S, true);
    let (c, _) = recording("c", 3 * S, true);
    join(&b, &c.0, None, 6 * S).expect("c onto b");
    let a = recording("a", 10 * S, false);
    let p = join(&a, &b.0.0, None, 0).expect("b onto a").project;
    assert_eq!(spans(&p.edl.clips), [(10, 16), (16, 19), (0, 10)]);
    let starts: Vec<i64> = p
        .recording
        .joined
        .iter()
        .map(|q| q.start_rec_ns / S)
        .collect();
    assert_eq!(starts, [10, 16]);
    let camera = |rec| p.camera_track_at(&p.camera_layout, rec * S);
    assert_eq!(camera(5), None);
    assert_ne!(camera(12), None);
    assert_ne!(camera(12), camera(17));
    let lim = Limits::of(&p, 19 * S);
    let middle = &p.edl.clips[0];
    assert_eq!(lim.reach(middle), (10 * S, 16 * S));

    let again = (a.0, p);
    let p = join(&again, &b.0.0, None, 0)
        .expect("the same twice")
        .project;
    assert_eq!(p.recording.joined.len(), 4);
    assert!(p.missing_files(&again.0.0).is_empty());
}

#[test]
fn only_the_screen_leaves_camera_and_sound_behind() {
    let a = recording("a", 10 * S, true);
    let (b, _) = recording("b", 6 * S, true);
    let p = join(&a, &b.0, Some(Only::Screen), 10 * S)
        .expect("join")
        .project;
    let new: Vec<&str> = p.recording.tracks[3..]
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(new, ["screen-2"]);
    assert_eq!(p.camera_layout.overlays.len(), 1);
    assert_eq!(p.recording.joined[0].camera, None);
    assert_eq!(p.camera_track_at(&p.camera_layout, 12 * S), None);
    assert_eq!(spans(&p.edl.clips), [(0, 10), (10, 16)]);
}

#[test]
fn only_the_camera_lies_over_what_is_there() {
    let a = recording("a", 10 * S, false);
    let (b_dir, mut b) = recording("b", 6 * S, true);
    b.edl.clips[0].src_in_rec_ns = S;
    let mut second = b.edl.clips[0].clone();
    (second.id, second.src_in_rec_ns) = ("late".into(), 2 * S);
    second.speed = crate::project::Speed { num: 2, den: 1 };
    b.edl.clips.push(second);
    b.save(&b_dir.0).expect("save");
    let got = join(&a, &b_dir.0, Some(Only::Camera), 2 * S).expect("join");
    let p = got.project;
    assert_eq!(p.duration_ns(), Some(10 * S), "nothing gets longer");
    assert_eq!(spans(&p.edl.clips), [(0, 10)]);
    let cam = p.camera_edl.as_ref().expect("unlinked");
    let st = starts(cam);
    let takes: Vec<(i64, i64, i64)> = cam
        .clips
        .iter()
        .zip(&st)
        .filter(|(c, _)| c.source.as_deref() == Some("camera-2"))
        .map(|(c, at)| (at / S, c.src_in_rec_ns / S, c.src_out_rec_ns / S))
        .collect();
    assert_eq!(takes, [(2, 1, 6), (7, 2, 6)]);
    let mic = p.recording.tracks.last().expect("mic");
    assert_eq!(mic.take.as_deref(), Some("camera-2"));
    assert!(got.limits.is_take("camera-2"));
    assert!(p.recording.joined.is_empty());

    let (c, _) = recording("c", S, false);
    let e = join(&a, &c.0, Some(Only::Camera), 0).expect_err("no camera");
    assert!(e.to_string().contains("no camera"), "{e}");
    assert!(join(&a, &b_dir.0, Some(Only::Camera), 10 * S).is_err());
}

#[test]
fn a_recording_of_only_a_camera_joins_as_a_camera() {
    let a = recording("a", 10 * S, false);
    let (b_dir, mut b) = recording("b", 4 * S, false);
    b.recording.screen.segments[0].source = SourceDescriptor::Camera {
        device_id: "x".into(),
        device_name: Some("Desk camera".into()),
    };
    b.save(&b_dir.0).expect("save");
    let p = join(&a, &b_dir.0, Some(Only::Camera), 0)
        .expect("join")
        .project;
    let cam = &p.recording.tracks[2];
    assert_eq!((cam.kind, cam.id.as_str()), (TrackKind::Camera, "camera-2"));
    assert_eq!(
        cam.device.as_ref().map(|d| d.name.as_str()),
        Some("Desk camera")
    );
    assert_eq!(cam.segment_id, None);
}

#[test]
fn an_unlinked_camera_and_gaps_keep_their_places() {
    let a = recording("a", 10 * S, true);
    let (b_dir, b) = recording("b", 6 * S, true);
    let lim = Limits::of(&b, 6 * S);
    let mut b2 = b.clone();
    let mut d = apply(
        &timeline_doc(&b),
        &EditOp::SetLinked { linked: false },
        &lim,
    )
    .unwrap();
    let id = d.edl.clips[0].id.clone();
    d = apply(
        &d,
        &EditOp::Trim {
            clip_id: id,
            edge: Edge::Start,
            rec_ns: 2 * S,
        },
        &lim,
    )
    .unwrap();
    assert!(d.edl.clips[0].hidden);
    d.apply_to(&mut b2);
    b2.save(&b_dir.0).expect("save");

    let p = join(&a, &b_dir.0, None, 10 * S).expect("join").project;
    let cam = p.camera_edl.as_ref().expect("unlinked");
    assert_eq!(starts(cam), starts(&p.camera_edl.clone().unwrap()));
    assert_eq!(crate::edit::duration(cam), 16 * S);
    assert_eq!(crate::edit::duration(&p.edl), 16 * S);
    assert!(p.edl.clips[1].hidden);

    let a = recording("a2", 10 * S, true);
    let only = join(&a, &b_dir.0, Some(Only::Screen), 0)
        .expect("join")
        .project;
    let cam = only.camera_edl.as_ref().expect("a gap needs its own track");
    assert!(cam.clips[0].hidden, "nothing beside the screen");
    assert_eq!(crate::edit::duration(cam), 16 * S);
    assert!(cam.clips[1..].iter().all(|c| !c.hidden));
}

#[test]
fn a_camera_slid_past_the_end_of_its_screen_moves_nothing_after_it() {
    let a = recording("a", 10 * S, true);
    let (b_dir, b) = recording("b", 6 * S, true);
    let lim = Limits::of(&b, 6 * S);
    let mut b2 = b.clone();
    let mut d = timeline_doc(&b);
    for op in [
        EditOp::SetLinked { linked: false },
        EditOp::Trim {
            clip_id: d.edl.clips[0].id.clone(),
            edge: Edge::End,
            rec_ns: 5 * S,
        },
    ] {
        d = apply(&d, &op, &lim).expect("edit");
    }
    d.edl.clips.retain(|c| !c.hidden);
    assert_eq!(crate::edit::duration(&d.edl), 5 * S);
    assert_eq!(crate::edit::duration(d.camera_clips()), 6 * S);
    d.apply_to(&mut b2);
    b2.save(&b_dir.0).expect("save");

    let p = join(&a, &b_dir.0, None, 0).expect("join").project;
    let cam = p.camera_edl.as_ref().expect("unlinked");
    assert_eq!(spans(&p.edl.clips), [(10, 15), (0, 10)]);
    assert_eq!(spans(&cam.clips), [(10, 15), (0, 10)]);
}

#[test]
fn a_joined_piece_starts_with_a_cut_and_keeps_its_own_transitions() {
    let a = recording("a", 10 * S, false);
    let (b_dir, mut b) = recording("b", 6 * S, false);
    let turn = Transition {
        kind: Transition::DISSOLVE.into(),
        len_ns: S / 2,
        extra: Extra::new(),
    };
    let mut second = b.edl.clips[0].clone();
    second.id = "late".into();
    second.transition = Some(turn.clone());
    b.edl.clips[0].transition = Some(turn.clone());
    b.edl.clips.push(second);
    b.save(&b_dir.0).expect("save");
    let p = join(&a, &b_dir.0, None, 10 * S).expect("join").project;
    let kept: Vec<bool> = p.edl.clips.iter().map(|c| c.transition.is_some()).collect();
    assert_eq!(kept, [false, false, true]);
}

#[test]
fn the_pointer_logs_follow_each_other() {
    let mut a = recording("a", 10 * S, false);
    let (b_dir, mut b) = recording("b", 6 * S, false);
    let rect = serde_json::json!({ "x": 0.0, "y": 0.0, "w": 100.0, "h": 50.0 });
    for (p, dir) in [(&mut a.1, &a.0.0), (&mut b, &b_dir.0)] {
        let s = &mut p.recording.screen.segments[0];
        s.extra.insert(pointer::SECTION_KEY.into(), rect.clone());
        p.save(dir).expect("save");
    }
    b.recording
        .screen
        .extra
        .insert(pointer::APART_KEY.into(), true.into());
    b.save(&b_dir.0).expect("save");
    let own =
        "{\"t\":5,\"x\":1.0,\"y\":1.0,\"b\":1}\n{\"t\":10000000001,\"x\":2.0,\"y\":1.0,\"b\":0}\n";
    std::fs::write(a.0.0.join(pointer::FILE_NAME), own).expect("log");
    let theirs = "{\"t\":0,\"c\":{\"n\":0,\"w\":9.0,\"h\":9.0,\"x\":0.0,\"y\":0.0}}\nbroken\n{\"t\":2000000000,\"x\":50.0,\"y\":25.0,\"b\":0}\n{\"t\":3000000000,\"x\":50.0,\"y\":25.0,\"b\":1}\n";
    std::fs::write(b_dir.0.join(pointer::FILE_NAME), theirs).expect("log");
    for dir in [&a.0.0, &b_dir.0] {
        std::fs::create_dir_all(dir.join(pointer::LOOKS_DIR)).expect("looks");
        std::fs::write(dir.join("pointers/0.png"), dir.to_string_lossy().as_bytes()).unwrap();
    }

    let p = join(&a, &b_dir.0, None, 10 * S).expect("join").project;
    let log = Log::read(&a.0.0);
    let presses: Vec<i64> = log.presses.iter().map(|p| p.t_rec_ns).collect();
    assert_eq!(
        presses,
        [5, 13 * S],
        "what came after the end of the first is gone"
    );
    assert_eq!(log.look(11 * S).map(|l| l.n), Some(1), "renumbered");
    let on = RectPt {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: 100.0,
    };
    let x = |t, since| log.at(t, since, on, None).expect("a place").x;
    assert_eq!(x(10 * S - 1, 0), 0.01, "not on its way to the other's");
    assert_eq!(x(10 * S, 10 * S), 0.5, "where it is first known to be");
    assert_eq!(log.look(10 * S - 1), None, "the first has no looks");
    assert_eq!(log.pressed(9 * S), 1.0, "held to the end");
    assert_eq!(log.pressed(10 * S), 0.0);
    assert_eq!(
        std::fs::read(a.0.0.join("pointers/1.png")).expect("copied"),
        b_dir.0.to_string_lossy().as_bytes()
    );
    let modes: Vec<Mode> = p
        .recording
        .screen
        .segments
        .iter()
        .map(|s| mode_of(&p, s))
        .collect();
    assert_eq!(modes, [Mode::InPicture, Mode::Apart]);
    assert!(pointer::is_apart(&p));
}

#[test]
fn each_part_says_for_itself_whether_it_knows_clicks() {
    let rect = serde_json::json!({ "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0 });
    let quiet = "{\"t\":0,\"x\":10.0,\"y\":10.0}\n{\"t\":2000000000,\"x\":70.0,\"y\":70.0}\n";
    let clicks = "{\"t\":0,\"x\":10.0,\"y\":10.0,\"b\":0}\n{\"t\":3000000000,\"x\":40.0,\"y\":40.0,\"b\":1}\n";
    let with_log = |name, log: &str| {
        let (dir, mut p) = recording(name, 10 * S, false);
        let s = &mut p.recording.screen.segments[0];
        s.extra.insert(pointer::SECTION_KEY.into(), rect.clone());
        p.save(&dir.0).expect("save");
        std::fs::write(dir.0.join(pointer::FILE_NAME), log).expect("log");
        (dir, p)
    };
    for (first, second, want) in [
        (quiet, clicks, [2 * S, 13 * S]),
        (clicks, quiet, [3 * S, 12 * S]),
    ] {
        let a = with_log("a", first);
        let b = with_log("b", second);
        let p = join(&a, &b.0.0, None, 10 * S).expect("join").project;
        let at: Vec<i64> = pointer::in_picture(&p, &a.0.0)
            .iter()
            .map(|p| p.t_rec_ns)
            .collect();
        assert_eq!(at, want);
        assert!(pointer::knows_clicks(&a.0.0));
    }
    let (a, b) = (with_log("a", quiet), with_log("b", quiet));
    join(&a, &b.0.0, None, 0).expect("join");
    assert!(!pointer::knows_clicks(&a.0.0));
}

#[test]
fn pauses_come_along_at_their_new_time() {
    let mut a = recording("a", 10 * S, false);
    let (b_dir, mut b) = recording("b", 6 * S, false);
    let pause = |from, to| PauseRecord {
        start_host_ns: from,
        end_host_ns: to,
        extra: Extra::new(),
    };
    a.1.recording.pauses = vec![pause(1_000 + S, 1_000 + 2 * S)];
    b.recording.start_host_ns = 50 * S;
    b.recording.stop_host_ns = Some(56 * S);
    b.recording.pauses = vec![pause(52 * S, 53 * S)];
    b.save(&b_dir.0).expect("save");
    let p = join(&a, &b_dir.0, None, 10 * S).expect("join").project;
    let sections = crate::zoom::sections(&p);
    assert_eq!(
        sections,
        [(0, S), (2 * S, 10 * S), (10 * S, 12 * S), (13 * S, 16 * S)]
    );
}

#[test]
fn a_recording_that_can_not_join_leaves_nothing_behind() {
    let a = recording("a", 10 * S, false);
    let before = (
        files(&a.0.0),
        std::fs::read(a.0.0.join("project.json")).unwrap(),
    );
    let (b_dir, b) = recording("b", 6 * S, true);
    std::fs::remove_file(b_dir.0.join("tracks/camera.mov")).expect("gone");
    assert!(join(&a, &b_dir.0, None, 0).is_err());
    let mut busy = b.clone();
    busy.state = ProjectState::Recording;
    busy.save(&b_dir.0).expect("save");
    assert!(join(&a, &b_dir.0, None, 0).is_err());
    b.save(&b_dir.0).expect("save");
    std::fs::write(b_dir.0.join("tracks/camera.mov"), b"back").expect("back");
    std::fs::write(b_dir.0.join("logo.png"), b"\x89PNG\r\n\x1a\nlogo").expect("logo");
    let mut b = b;
    let file = crate::pictures::copy_asset(&b_dir.0.join("logo.png"), &b_dir.0).expect("asset");
    let size = SizePx { w: 4, h: 4 };
    b.pictures.push(Picture::new(file.clone(), size, 0, 6 * S));
    b.save(&b_dir.0).expect("save");
    std::fs::write(a.0.0.join("tracks/.screen-2.mov.copying"), b"part").expect("a crash");
    let copied = Incoming::copy(&a.1, &a.0.0, &b_dir.0, None).expect("copied, then given up");
    assert!(a.0.0.join(&file).exists());
    drop(copied);
    assert!(!a.0.0.join(&file).exists());
    let after = (
        files(&a.0.0),
        std::fs::read(a.0.0.join("project.json")).unwrap(),
    );
    assert_eq!(before, after);
}

#[test]
fn a_project_without_joined_recordings_reads_and_writes_as_before() {
    let (_dir, p) = recording("a", S, true);
    let v = serde_json::to_value(&p).expect("json");
    assert!(v["recording"].get("joined").is_none());
    assert!(v["edl"]["clips"][0].get("transition").is_none());
    assert_eq!(part_span(&[], 5, 9), (0, 9));
    let op = EditOp::Insert {
        at_tl_ns: 5,
        piece: Box::default(),
    };
    let back: EditOp = serde_json::from_str(&serde_json::to_string(&op).unwrap()).unwrap();
    assert_eq!(back, op);
}
