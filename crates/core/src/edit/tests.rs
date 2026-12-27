use super::*;
use crate::project::{CameraOverlay, Clip, Edl, ProjectV1, Rgba};
use crate::time::ClockKind;
use sc_geometry::PointF;

const S: i64 = 1_000_000_000;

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

fn doc(clips: Vec<Clip>) -> Doc {
    let mut p = ProjectV1::new_recording(
        "p".into(),
        "t".into(),
        "now".into(),
        "0".into(),
        ClockKind::MachHost,
    );
    p.edl = Edl {
        clips,
        extra: Extra::new(),
    };
    p.camera_layout.overlays.push(CameraOverlay {
        quarter_turns: 0,
        look: None,
        cutout: None,
        id: "cam".into(),
        track_id: "camera".into(),
        keyframes: vec![CameraKey::default_placement()],
        extra: Extra::new(),
    });
    Doc::of(&p)
}

const LIM: Limits = Limits {
    rec_len_ns: 60 * S,
    takes: BTreeMap::new(),
    sounds: BTreeMap::new(),
    films: BTreeMap::new(),
    joined: Vec::new(),
    own_mic: false,
    original: None,
    only: None,
};

fn ranges(d: &Doc) -> Vec<(i64, i64)> {
    d.edl
        .clips
        .iter()
        .map(|c| (c.src_in_rec_ns, c.src_out_rec_ns))
        .collect()
}

fn spans(d: &Doc) -> Vec<(i64, i64)> {
    let mut v: Vec<_> = d
        .text
        .iter()
        .map(|t| (t.start_tl_ns, t.end_tl_ns))
        .collect();
    v.sort_unstable();
    v
}

fn ids(d: &Doc, idx: &[usize]) -> Vec<String> {
    idx.iter().map(|i| d.edl.clips[*i].id.clone()).collect()
}

#[test]
fn locate_maps_timeline_to_recording_across_cuts_and_speed() {
    let mut d = doc(vec![clip(0, 4 * S), clip(10 * S, 14 * S)]);
    d.edl.clips[1].speed = Speed { num: 2, den: 1 };
    assert_eq!(d.duration(), 6 * S);
    assert_eq!(locate(&d.edl, 3 * S).map(|l| l.rec_ns), Some(3 * S));
    let l = locate(&d.edl, 5 * S).expect("inside");
    assert_eq!((l.index, l.rec_ns), (1, 12 * S));
    assert_eq!(locate(&d.edl, 6 * S), None);
    assert_eq!(locate(&d.edl, -1), None);
}

#[test]
fn split_makes_two_clips_and_snaps_near_edges() {
    let d = doc(vec![clip(0, 10 * S)]);
    let d1 = apply(
        &d,
        &EditOp::Split {
            at_tl_ns: 4 * S,
            track: None,
        },
        &LIM,
    )
    .expect("split");
    assert_eq!(ranges(&d1), vec![(0, 4 * S), (4 * S, 10 * S)]);
    assert_ne!(d1.edl.clips[0].id, d1.edl.clips[1].id);
    let near = apply(
        &d1,
        &EditOp::Split {
            at_tl_ns: 4 * S + 5_000_000,
            track: None,
        },
        &LIM,
    )
    .expect("snap");
    assert_eq!(ranges(&near), ranges(&d1));
}

#[test]
fn ripple_delete_closes_the_gap_and_moves_text() {
    let mut d = doc(vec![clip(0, 10 * S)]);
    d.text = vec![
        TextItem::new(S, 2 * S, "before"),
        TextItem::new(4 * S, 5 * S, "inside"),
        TextItem::new(5 * S, 8 * S, "across"),
        TextItem::new(8 * S, 9 * S, "after"),
    ];
    let d1 = apply(
        &d,
        &EditOp::DeleteRange {
            a_tl_ns: 3 * S,
            b_tl_ns: 6 * S,
        },
        &LIM,
    )
    .expect("delete");
    assert_eq!(ranges(&d1), vec![(0, 3 * S), (6 * S, 10 * S)]);
    assert_eq!(d1.duration(), 7 * S);
    assert_eq!(spans(&d1), vec![(S, 2 * S), (3 * S, 5 * S), (5 * S, 6 * S)]);
}

#[test]
fn deleting_clips_removes_them_in_any_order() {
    let d = doc(vec![clip(0, S), clip(S, 2 * S), clip(2 * S, 3 * S)]);
    let gone = ids(&d, &[2, 0]);
    let d1 = apply(&d, &EditOp::DeleteClips { ids: gone }, &LIM).expect("delete");
    assert_eq!(ranges(&d1), vec![(S, 2 * S)]);
}

#[test]
fn cut_and_paste_moves_a_piece_with_its_text() {
    let mut d = doc(vec![clip(0, 10 * S)]);
    d.text = vec![TextItem::new(2 * S + S / 2, 3 * S, "moves")];
    let cb = copy_range(&d, 2 * S, 4 * S);
    assert_eq!(cb.len(), 2 * S);
    assert_eq!(cb.text.len(), 1);
    let cut = apply(
        &d,
        &EditOp::DeleteRange {
            a_tl_ns: 2 * S,
            b_tl_ns: 4 * S,
        },
        &LIM,
    )
    .expect("cut");
    assert!(cut.text.is_empty());
    let pasted = apply(
        &cut,
        &EditOp::Paste {
            at_tl_ns: 6 * S,
            clipboard: cb,
        },
        &LIM,
    )
    .expect("paste");
    assert_eq!(
        ranges(&pasted),
        vec![(0, 2 * S), (4 * S, 8 * S), (2 * S, 4 * S), (8 * S, 10 * S)]
    );
    assert_eq!(spans(&pasted), vec![(6 * S + S / 2, 7 * S)]);
}

#[test]
fn paste_shifts_text_that_starts_at_or_after_the_playhead() {
    let mut d = doc(vec![clip(0, 10 * S)]);
    d.text = vec![
        TextItem::new(S, 3 * S, "a"),
        TextItem::new(5 * S, 6 * S, "b"),
    ];
    let cb = copy_range(&d, 7 * S, 9 * S);
    let d1 = apply(
        &d,
        &EditOp::Paste {
            at_tl_ns: 2 * S,
            clipboard: cb,
        },
        &LIM,
    )
    .expect("paste");
    assert_eq!(spans(&d1), vec![(S, 3 * S), (7 * S, 8 * S)]);
    assert_eq!(d1.duration(), 12 * S);
}

#[test]
fn duplicate_inserts_a_copy_after_the_clip() {
    let d = doc(vec![clip(0, 2 * S), clip(5 * S, 6 * S)]);
    let d1 = apply(&d, &EditOp::Duplicate { ids: ids(&d, &[0]) }, &LIM).expect("dup");
    assert_eq!(ranges(&d1), vec![(0, 2 * S), (0, 2 * S), (5 * S, 6 * S)]);
    let all: std::collections::HashSet<_> = d1.edl.clips.iter().map(|c| &c.id).collect();
    assert_eq!(all.len(), 3);
}

#[test]
fn the_last_clip_cannot_be_deleted() {
    let d = doc(vec![clip(0, S)]);
    let all = EditOp::DeleteRange {
        a_tl_ns: 0,
        b_tl_ns: S,
    };
    assert!(apply(&d, &all, &LIM).is_err());
    assert!(apply(&d, &EditOp::DeleteClips { ids: ids(&d, &[0]) }, &LIM).is_err());
}

#[test]
fn move_clip_reorders() {
    let d = doc(vec![clip(0, S), clip(S, 2 * S), clip(2 * S, 3 * S)]);
    let id = d.edl.clips[0].id.clone();
    let d1 = apply(&d, &EditOp::MoveClip { id, to_index: 2 }, &LIM).expect("move");
    assert_eq!(ranges(&d1), vec![(S, 2 * S), (2 * S, 3 * S), (0, S)]);
}

#[test]
fn trimming_a_clip_shorter_than_the_shortest_does_not_panic() {
    let short = 3_000_000;
    let d = doc(vec![clip(0, short), clip(60 * S - short, 60 * S)]);
    let trim = |i: usize, edge, rec_ns| {
        let op = EditOp::Trim {
            clip_id: d.edl.clips[i].id.clone(),
            edge,
            rec_ns,
        };
        ranges(&apply(&d, &op, &LIM).unwrap())[i]
    };
    assert_eq!(trim(0, Edge::Start, 1_000_000), (0, short));
    assert_eq!(trim(1, Edge::End, 60 * S).0, 60 * S - short);
}

#[test]
fn a_mix_change_keeps_what_a_later_version_wrote() {
    let mut d = doc(vec![clip(0, S)]);
    let mut entry: AudioMixEntry =
        serde_json::from_str(r#"{"gain_db":0.0,"muted":false,"pan":0.5}"#).unwrap();
    d.audio_mix.insert("mic".into(), entry.clone());
    let op = EditOp::SetTrackMix {
        track_id: "mic".into(),
        gain_db: -3.0,
        muted: true,
    };
    (entry.gain_db, entry.muted) = (-3.0, true);
    assert_eq!(apply(&d, &op, &LIM).unwrap().audio_mix["mic"], entry);
}

#[test]
fn trim_start_and_end_ripple_text() {
    let mut d = doc(vec![clip(2 * S, 8 * S), clip(20 * S, 22 * S)]);
    d.text = vec![TextItem::new(7 * S, 8 * S, "late")];
    let id = d.edl.clips[0].id.clone();
    let d1 = apply(
        &d,
        &EditOp::Trim {
            clip_id: id.clone(),
            edge: Edge::Start,
            rec_ns: 3 * S,
        },
        &LIM,
    )
    .expect("trim start");
    assert_eq!(ranges(&d1)[0], (3 * S, 8 * S));
    assert_eq!(spans(&d1), vec![(6 * S, 7 * S)]);
    let d2 = apply(
        &d1,
        &EditOp::Trim {
            clip_id: id.clone(),
            edge: Edge::End,
            rec_ns: 10 * S,
        },
        &LIM,
    )
    .expect("trim end out");
    assert_eq!(ranges(&d2)[0], (3 * S, 10 * S));
    assert_eq!(spans(&d2), vec![(8 * S, 9 * S)]);
    let d3 = apply(
        &d2,
        &EditOp::Trim {
            clip_id: id,
            edge: Edge::Start,
            rec_ns: -5 * S,
        },
        &LIM,
    )
    .expect("clamp");
    assert_eq!(ranges(&d3)[0], (0, 10 * S));
    let past_end = apply(
        &d3,
        &EditOp::Trim {
            clip_id: d3.edl.clips[1].id.clone(),
            edge: Edge::End,
            rec_ns: 99 * S,
        },
        &LIM,
    )
    .expect("clamp end");
    assert_eq!(ranges(&past_end)[1], (20 * S, LIM.rec_len_ns));
}

#[test]
fn speed_changes_length_and_retimes_text() {
    let mut d = doc(vec![clip(0, 4 * S), clip(4 * S, 8 * S)]);
    d.text = vec![
        TextItem::new(2 * S, 3 * S, "in"),
        TextItem::new(6 * S, 7 * S, "after"),
    ];
    let d1 = apply(
        &d,
        &EditOp::SetSpeed {
            ids: ids(&d, &[0]),
            speed: Speed { num: 2, den: 1 },
        },
        &LIM,
    )
    .expect("speed");
    assert_eq!(d1.duration(), 6 * S);
    assert_eq!(spans(&d1), vec![(S, S + S / 2), (4 * S, 5 * S)]);
    let half = apply(
        &d,
        &EditOp::SetSpeed {
            ids: ids(&d, &[1]),
            speed: Speed { num: 1, den: 2 },
        },
        &LIM,
    )
    .expect("slow");
    assert_eq!(half.duration(), 12 * S);
    assert_eq!(locate(&half.edl, 6 * S).map(|l| l.rec_ns), Some(5 * S));
    assert!(
        apply(
            &d,
            &EditOp::SetSpeed {
                ids: ids(&d, &[1]),
                speed: Speed { num: 0, den: 1 },
            },
            &LIM
        )
        .is_err()
    );
}

#[test]
fn camera_keys_are_set_deleted_and_flattened() {
    let d = doc(vec![clip(0, 10 * S)]);
    let mut k = CameraKey::default_placement();
    k.t_rec_ns = 5 * S;
    k.size_norm = 0.5;
    let d1 = apply(
        &d,
        &EditOp::SetCameraKey {
            overlay_id: "cam".into(),
            key: k.clone(),
        },
        &LIM,
    )
    .expect("key");
    assert_eq!(d1.camera_layout.overlays[0].keyframes.len(), 2);
    let d2 = apply(
        &d1,
        &EditOp::DeleteCameraKey {
            overlay_id: "cam".into(),
            t_rec_ns: 5 * S,
        },
        &LIM,
    )
    .expect("delete key");
    assert_eq!(d2.camera_layout.overlays[0].keyframes.len(), 1);
    let flat = apply(
        &d1,
        &EditOp::SetCameraStatic {
            overlay_id: "cam".into(),
            key: k,
        },
        &LIM,
    )
    .expect("static");
    let keys = &flat.camera_layout.overlays[0].keyframes;
    assert_eq!(
        (keys.len(), keys[0].t_rec_ns, keys[0].size_norm),
        (1, 0, 0.5)
    );
    let last = apply(
        &flat,
        &EditOp::DeleteCameraKey {
            overlay_id: "cam".into(),
            t_rec_ns: 0,
        },
        &LIM,
    )
    .expect("keeps one");
    assert_eq!(last.camera_layout.overlays[0].keyframes.len(), 1);
}

#[test]
fn history_undoes_redoes_and_coalesces() {
    let d = doc(vec![clip(0, 10 * S)]);
    let mut h = History::new(d.clone());
    assert!(
        h.apply(
            &EditOp::Split {
                at_tl_ns: 5 * S,
                track: None
            },
            &LIM,
            None
        )
        .expect("split")
    );
    let after_split = h.doc().clone();
    for g in [-6.0, -3.0, -1.0] {
        h.apply(
            &EditOp::SetTrackMix {
                track_id: "mic".into(),
                gain_db: g,
                muted: false,
            },
            &LIM,
            Some("mic-gain"),
        )
        .expect("gain");
    }
    assert_eq!(h.doc().audio_mix["mic"].gain_db, -1.0);
    assert!(h.undo());
    assert_eq!(h.doc(), &after_split);
    assert!(h.undo());
    assert_eq!(h.doc(), &d);
    assert!(!h.undo());
    assert!(h.redo());
    assert!(h.redo());
    assert_eq!(h.doc().audio_mix["mic"].gain_db, -1.0);
    assert!(!h.redo());
    assert!(
        !h.apply(
            &EditOp::Split {
                at_tl_ns: 0,
                track: None
            },
            &LIM,
            None
        )
        .expect("no-op")
    );
}

#[test]
fn history_steps_end_on_a_new_key_or_a_seal() {
    let d = doc(vec![clip(0, 10 * S)]);
    let mut h = History::new(d.clone());
    let gain = |h: &mut History, track: &str, g: f64, key: &str| {
        h.apply(
            &EditOp::SetTrackMix {
                track_id: track.into(),
                gain_db: g,
                muted: false,
            },
            &LIM,
            Some(key),
        )
        .expect("gain")
    };
    gain(&mut h, "mic", -6.0, "gain-mic");
    gain(&mut h, "mic", -3.0, "gain-mic");
    let after_mic = h.doc().clone();
    gain(&mut h, "system", -6.0, "gain-system");
    let after_system = h.doc().clone();
    h.seal();
    gain(&mut h, "system", -9.0, "gain-system");
    gain(&mut h, "system", -12.0, "gain-system");
    assert!(h.undo());
    assert_eq!(h.doc(), &after_system);
    assert!(h.undo());
    assert_eq!(h.doc(), &after_mic);
    assert!(h.undo());
    assert_eq!(h.doc(), &d);
    assert!(!h.undo());
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    fn time(&mut self, d: &Doc) -> i64 {
        self.below(d.duration().max(1) as u64) as i64
    }
}

fn random_op(r: &mut Rng, d: &Doc, clipboard: &Clipboard) -> EditOp {
    let n = d.edl.clips.len().max(1) as u64;
    let some_id = |r: &mut Rng| {
        d.edl.clips[r.below(n) as usize % d.edl.clips.len().max(1)]
            .id
            .clone()
    };
    match r.below(11) {
        0 | 1 => EditOp::Split {
            at_tl_ns: r.time(d),
            track: None,
        },
        2 => {
            let a = r.time(d);
            EditOp::DeleteRange {
                a_tl_ns: a,
                b_tl_ns: a + r.below(3 * S as u64) as i64,
            }
        }
        3 if d.edl.clips.len() > 1 => EditOp::DeleteClips {
            ids: vec![some_id(r)],
        },
        4 => EditOp::Paste {
            at_tl_ns: r.time(d),
            clipboard: clipboard.clone(),
        },
        5 => EditOp::Duplicate {
            ids: vec![some_id(r)],
        },
        6 => EditOp::MoveClip {
            id: some_id(r),
            to_index: r.below(n + 1) as usize,
        },
        7 => EditOp::SetSpeed {
            ids: vec![some_id(r)],
            speed: [(1, 2), (1, 1), (3, 2), (2, 1), (4, 1)].map(|(num, den)| Speed { num, den })
                [r.below(5) as usize],
        },
        8 => EditOp::Trim {
            clip_id: some_id(r),
            edge: if r.below(2) == 0 {
                Edge::Start
            } else {
                Edge::End
            },
            rec_ns: r.below(LIM.rec_len_ns as u64) as i64,
        },
        9 => EditOp::SetMuted {
            ids: vec![some_id(r)],
            muted: r.below(2) == 0,
        },
        _ => {
            let s = r.time(d);
            EditOp::UpsertText {
                item: TextItem::new(s, s + S, "t"),
            }
        }
    }
}

fn check_invariants(d: &Doc) {
    for c in &d.edl.clips {
        assert!(c.src_in_rec_ns >= 0, "{c:?}");
        assert!(c.src_out_rec_ns <= LIM.rec_len_ns, "{c:?}");
        assert!(c.tl_len() > 0, "{c:?}");
        assert!(c.speed.num > 0 && c.speed.den > 0);
    }
    let ids: std::collections::HashSet<_> = d.edl.clips.iter().map(|c| &c.id).collect();
    assert_eq!(ids.len(), d.edl.clips.len(), "clip ids are unique");
    for t in &d.text {
        assert!(t.end_tl_ns - t.start_tl_ns >= MIN_TEXT_NS, "{t:?}");
    }
    let st = starts(&d.edl);
    for w in st.windows(2) {
        assert!(w[0] <= w[1]);
    }
}

#[test]
fn random_edits_keep_invariants_and_undo_back_to_every_state() {
    for seed in 1..=40u64 {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ seed);
        let start = doc(vec![clip(0, 30 * S)]);
        let mut h = History::new(start.clone());
        let mut seen = vec![start];
        let mut cb = copy_range(h.doc(), 0, 2 * S);
        for _ in 0..60 {
            if r.below(5) == 0 && !h.doc().edl.clips.is_empty() {
                let a = r.time(h.doc());
                cb = copy_range(h.doc(), a, a + S);
            }
            let op = random_op(&mut r, h.doc(), &cb);
            if let Ok(true) = h.apply(&op, &LIM, None) {
                check_invariants(h.doc());
                seen.push(h.doc().clone());
            }
        }
        for want in seen.iter().rev().skip(1) {
            assert!(h.undo());
            assert_eq!(h.doc(), want);
        }
        assert!(!h.undo());
        for want in seen.iter().skip(1) {
            assert!(h.redo());
            assert_eq!(h.doc(), want);
        }
    }
}

#[test]
fn every_timeline_instant_maps_inside_its_clip() {
    let mut r = Rng(7);
    let mut d = doc(vec![clip(0, 30 * S)]);
    let cb = copy_range(&d, 0, 3 * S);
    for _ in 0..40 {
        let op = random_op(&mut r, &d, &cb);
        if let Ok(next) = apply(&d, &op, &LIM) {
            d = next;
        }
    }
    let st = starts(&d.edl);
    for k in 0..500 {
        let t = d.duration() * k / 500;
        let l = locate_in(&d.edl, &st, t).expect("inside");
        let c = &d.edl.clips[l.index];
        assert!(st[l.index] <= t && t < st[l.index + 1]);
        assert!(c.src_in_rec_ns <= l.rec_ns && l.rec_ns <= c.src_out_rec_ns);
    }
}

#[test]
fn pauses_become_cuts() {
    let s = 1_000_000_000;
    let edl = edl_between_pauses(
        10 * s,
        &[(2 * s, 3 * s), (6 * s, 6 * s + 5_000_000), (9 * s, 12 * s)],
    );
    let spans: Vec<(i64, i64)> = edl
        .clips
        .iter()
        .map(|c| (c.src_in_rec_ns, c.src_out_rec_ns))
        .collect();
    assert_eq!(
        spans,
        vec![(0, 2 * s), (3 * s, 6 * s), (6 * s + 5_000_000, 9 * s)]
    );
    assert_eq!(duration(&edl), 8 * s - 5_000_000);
    assert_eq!(edl_between_pauses(4 * s, &[]).clips.len(), 1);
}

#[test]
fn delete_ranges_removes_several_spans_as_one_edit() {
    let mut d = doc(vec![clip(0, 10 * S)]);
    d.text = vec![TextItem::new(8 * S, 9 * S, "late")];
    let op = EditOp::DeleteRanges {
        ranges: vec![
            (6 * S, 7 * S),
            (S, 2 * S),
            (3 * S, 5 * S),
            (4 * S, 5 * S + S / 2),
        ],
    };
    let d1 = apply(&d, &op, &LIM).expect("delete");
    assert_eq!(
        ranges(&d1),
        vec![(0, S), (2 * S, 3 * S), (11 * S / 2, 6 * S), (7 * S, 10 * S)]
    );
    assert_eq!(d1.duration(), 5 * S + S / 2);
    assert_eq!(spans(&d1), vec![(7 * S / 2, 9 * S / 2)]);
    let all = EditOp::DeleteRanges {
        ranges: vec![(0, 5 * S), (5 * S, 10 * S)],
    };
    assert!(apply(&d, &all, &LIM).is_err());
}

fn blur(id: &str, a: i64, b: i64) -> crate::project::Redaction {
    crate::project::Redaction {
        id: id.into(),
        start_rec_ns: a,
        end_rec_ns: b,
        rect_norm: crate::project::RectNorm {
            x: 0.1,
            y: 0.1,
            w: 0.2,
            h: 0.1,
        },
        style: crate::project::RedactStyle::Pixelate,
        extra: Default::default(),
    }
}

#[test]
fn blur_boxes_keep_their_recording_time_through_edits() {
    let d = doc(vec![clip(0, 10 * S)]);
    let d = apply(
        &d,
        &EditOp::UpsertRedaction {
            item: blur("b", 6 * S, 8 * S),
        },
        &LIM,
    )
    .expect("add");
    let ops = [
        EditOp::DeleteRange {
            a_tl_ns: S,
            b_tl_ns: 3 * S,
        },
        EditOp::Split {
            at_tl_ns: 5 * S,
            track: None,
        },
    ];
    let mut e = d.clone();
    for op in &ops {
        e = apply(&e, op, &LIM).expect("edit");
    }
    let id = e.edl.clips[1].id.clone();
    let e = apply(&e, &EditOp::MoveClip { id, to_index: 0 }, &LIM).expect("move");
    assert_eq!(
        (e.redactions[0].start_rec_ns, e.redactions[0].end_rec_ns),
        (6 * S, 8 * S)
    );
    let gone = apply(
        &e,
        &EditOp::DeleteRedactions {
            ids: vec!["b".into()],
        },
        &LIM,
    )
    .expect("remove");
    assert!(gone.redactions.is_empty());
}

#[test]
fn blur_boxes_are_checked_and_capped_at_eight_at_once() {
    let d = doc(vec![clip(0, 10 * S)]);
    let mut flat = blur("f", 0, S);
    flat.rect_norm.w = 0.0;
    assert!(apply(&d, &EditOp::UpsertRedaction { item: flat }, &LIM).is_err());
    assert!(
        apply(
            &d,
            &EditOp::UpsertRedaction {
                item: blur("s", S, S + S / 20)
            },
            &LIM
        )
        .is_err()
    );
    let mut wide = blur("w", -S, 90 * S);
    wide.rect_norm = crate::project::RectNorm {
        x: 0.8,
        y: -0.5,
        w: 5.0,
        h: 0.9,
    };
    let c = apply(&d, &EditOp::UpsertRedaction { item: wide }, &LIM).expect("clamped");
    let r = &c.redactions[0];
    assert_eq!((r.start_rec_ns, r.end_rec_ns), (0, 60 * S));
    assert!((r.rect_norm.x - 0.8).abs() < 1e-9 && (r.rect_norm.w - 0.2).abs() < 1e-9);
    assert_eq!(r.rect_norm.y, 0.0);
    let mut e = d.clone();
    for k in 0..8 {
        e = apply(
            &e,
            &EditOp::UpsertRedaction {
                item: blur(&format!("b{k}"), k * S / 10, 5 * S),
            },
            &LIM,
        )
        .expect("fits");
    }
    assert!(
        apply(
            &e,
            &EditOp::UpsertRedaction {
                item: blur("ninth", 2 * S, 3 * S)
            },
            &LIM
        )
        .is_err()
    );
    assert!(
        apply(
            &e,
            &EditOp::UpsertRedaction {
                item: blur("later", 5 * S, 6 * S)
            },
            &LIM
        )
        .is_ok()
    );
    let moved = blur("b0", 0, 4 * S);
    assert!(
        apply(&e, &EditOp::UpsertRedaction { item: moved }, &LIM).is_ok(),
        "editing one of the eight"
    );
}

fn shown(edl: &Edl) -> Vec<(i64, i64, i64)> {
    let st = starts(edl);
    edl.clips
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.hidden)
        .map(|(i, c)| (st[i], st[i + 1], c.src_in_rec_ns))
        .collect()
}

fn unlinked() -> Doc {
    let d = doc(vec![clip(0, 4 * S), clip(4 * S, 10 * S)]);
    apply(&d, &EditOp::SetLinked { linked: false }, &LIM).expect("unlink")
}

fn cam_ids(d: &Doc) -> Vec<String> {
    d.camera_clips()
        .clips
        .iter()
        .map(|c| c.id.clone())
        .collect()
}

#[test]
fn unlinking_gives_the_camera_its_own_copy_and_linking_drops_it() {
    let d = unlinked();
    let cam = d.camera_edl.as_ref().expect("camera clips");
    assert_eq!(shown(cam), shown(&d.edl));
    assert!(
        cam.clips
            .iter()
            .all(|c| d.edl.clips.iter().all(|s| s.id != c.id))
    );
    let back = apply(&d, &EditOp::SetLinked { linked: true }, &LIM).expect("link");
    assert!(back.linked());
    assert_eq!(ranges(&back), ranges(&d));
}

#[test]
fn unlinking_needs_a_camera() {
    let mut d = doc(vec![clip(0, 4 * S)]);
    d.camera_layout.overlays.clear();
    assert!(apply(&d, &EditOp::SetLinked { linked: false }, &LIM).is_err());
}

#[test]
fn deleting_a_camera_clip_leaves_a_gap_and_the_screen_alone() {
    let d = unlinked();
    let ids = vec![cam_ids(&d)[0].clone()];
    let d1 = apply(&d, &EditOp::DeleteClips { ids }, &LIM).expect("lift");
    assert_eq!(shown(&d1.edl), shown(&d.edl));
    assert_eq!(shown(d1.camera_clips()), vec![(4 * S, 10 * S, 4 * S)]);
    assert_eq!(d1.duration(), 10 * S);
    let gap = vec![cam_ids(&d1)[0].clone()];
    let d2 = apply(&d1, &EditOp::DeleteClips { ids: gap }, &LIM).expect("close");
    assert_eq!(shown(d2.camera_clips()), vec![(0, 6 * S, 4 * S)]);
    assert_eq!(shown(&d2.edl), shown(&d.edl));
}

#[test]
fn a_screen_gap_deleted_takes_its_time_out_of_every_track() {
    let mut d = unlinked();
    d.text.push(TextItem::new(6 * S, 7 * S, "t"));
    let d1 = apply(&d, &EditOp::DeleteClips { ids: ids(&d, &[0]) }, &LIM).expect("lift");
    assert_eq!(shown(&d1.edl), vec![(4 * S, 10 * S, 4 * S)]);
    assert_eq!(spans(&d1), vec![(6 * S, 7 * S)]);
    let d2 = apply(
        &d1,
        &EditOp::DeleteClips {
            ids: ids(&d1, &[0]),
        },
        &LIM,
    )
    .expect("close");
    assert_eq!(shown(&d2.edl), vec![(0, 6 * S, 4 * S)]);
    assert_eq!(shown(d2.camera_clips()), vec![(0, 6 * S, 4 * S)]);
    assert_eq!(spans(&d2), vec![(2 * S, 3 * S)]);
}

#[test]
fn sliding_stops_at_the_neighbours() {
    let d = unlinked();
    let ids = cam_ids(&d);
    let lifted = apply(
        &d,
        &EditOp::DeleteClips {
            ids: vec![ids[0].clone()],
        },
        &LIM,
    )
    .expect("lift");
    let later = cam_ids(&lifted)[1].clone();
    let back = apply(
        &lifted,
        &EditOp::SlideClip {
            id: later.clone(),
            by_tl_ns: -1_000 * S,
        },
        &LIM,
    )
    .expect("slide");
    assert_eq!(shown(back.camera_clips()), vec![(0, 6 * S, 4 * S)]);
    let fwd = apply(
        &back,
        &EditOp::SlideClip {
            id: later,
            by_tl_ns: 3 * S,
        },
        &LIM,
    )
    .expect("slide");
    assert_eq!(shown(fwd.camera_clips()), vec![(3 * S, 9 * S, 4 * S)]);
    assert_eq!(shown(&fwd.edl), shown(&d.edl));
    assert!(
        apply(
            &d,
            &EditOp::SlideClip {
                id: ids[0].clone(),
                by_tl_ns: S
            },
            &LIM
        )
        .map(|x| shown(x.camera_clips()))
        .expect("blocked")
            == shown(d.camera_clips())
    );
}

#[test]
fn trimming_an_unlinked_clip_moves_nothing_else() {
    let d = unlinked();
    let first = cam_ids(&d)[0].clone();
    let d1 = apply(
        &d,
        &EditOp::Trim {
            clip_id: first.clone(),
            edge: Edge::End,
            rec_ns: 3 * S,
        },
        &LIM,
    )
    .expect("trim");
    assert_eq!(
        shown(d1.camera_clips()),
        vec![(0, 3 * S, 0), (4 * S, 10 * S, 4 * S)]
    );
    let d2 = apply(
        &d1,
        &EditOp::Trim {
            clip_id: first,
            edge: Edge::End,
            rec_ns: 9 * S,
        },
        &LIM,
    )
    .expect("trim");
    assert_eq!(shown(d2.camera_clips()), shown(d.camera_clips()));
    assert_eq!(shown(&d2.edl), shown(&d.edl));
}

#[test]
fn a_range_delete_cuts_both_tracks() {
    let d = unlinked();
    let d1 = apply(
        &d,
        &EditOp::DeleteRange {
            a_tl_ns: 2 * S,
            b_tl_ns: 5 * S,
        },
        &LIM,
    )
    .expect("cut");
    assert_eq!(shown(&d1.edl), vec![(0, 2 * S, 0), (2 * S, 7 * S, 5 * S)]);
    assert_eq!(shown(d1.camera_clips()), shown(&d1.edl));
}

#[test]
fn splitting_one_track_leaves_the_other() {
    let d = unlinked();
    let d1 = apply(
        &d,
        &EditOp::Split {
            at_tl_ns: 2 * S,
            track: Some(Track::Camera),
        },
        &LIM,
    )
    .expect("split");
    assert_eq!(d1.camera_clips().clips.len(), 3);
    assert_eq!(d1.edl.clips.len(), 2);
}

#[test]
fn linking_closes_the_screen_gaps() {
    let d = unlinked();
    let d1 = apply(&d, &EditOp::DeleteClips { ids: ids(&d, &[0]) }, &LIM).expect("lift");
    let d2 = apply(&d1, &EditOp::SetLinked { linked: true }, &LIM).expect("link");
    assert!(d2.linked());
    assert_eq!(ranges(&d2), vec![(4 * S, 10 * S)]);
}

#[test]
fn pasting_camera_clips_keeps_the_screen_in_step_with_a_gap() {
    let d = unlinked();
    let cb = copy_clips(&d, &[cam_ids(&d)[0].clone()]).expect("copy");
    assert_eq!(cb.track, Some(Track::Camera));
    let d1 = apply(
        &d,
        &EditOp::Paste {
            at_tl_ns: 4 * S,
            clipboard: cb,
        },
        &LIM,
    )
    .expect("paste");
    assert_eq!(
        shown(d1.camera_clips()),
        vec![(0, 4 * S, 0), (4 * S, 8 * S, 0), (8 * S, 14 * S, 4 * S)]
    );
    assert_eq!(shown(&d1.edl), vec![(0, 4 * S, 0), (8 * S, 14 * S, 4 * S)]);
}

#[test]
fn unlinked_projects_round_trip_and_old_ones_still_read() {
    let u = unlinked();
    let d = apply(&u, &EditOp::DeleteClips { ids: ids(&u, &[0]) }, &LIM).expect("lift");
    let json = serde_json::to_string(&d).expect("ser");
    assert_eq!(serde_json::from_str::<Doc>(&json).expect("de"), d);
    let linked = doc(vec![clip(0, S)]);
    let old = serde_json::to_value(&linked).expect("ser");
    assert!(
        old.get("camera_edl")
            .is_some_and(serde_json::Value::is_null)
    );
    assert!(old["edl"]["clips"][0].get("hidden").is_none());
}

#[test]
fn a_section_gets_its_own_framing_and_can_go_back_to_the_default() {
    use crate::project::{Fit, SegmentFraming};
    let d = doc(vec![clip(0, 4 * S)]);
    let set = |d: &Doc, framing: Option<SegmentFraming>| {
        apply(
            d,
            &EditOp::SetSegmentFraming {
                segment_id: "s1".into(),
                framing,
            },
            &LIM,
        )
        .expect("framing")
    };
    let fill = SegmentFraming {
        fit: Fit::Cover,
        focus_norm: sc_geometry::PointF {
            x: 7.0,
            y: f64::NAN,
        },
        extra: Extra::new(),
    };
    let d1 = set(&d, Some(fill));
    let f = &d1.output.segment_framing.as_ref().expect("map")["s1"];
    assert_eq!(
        (f.fit, f.focus_norm.x, f.focus_norm.y),
        (Fit::Cover, 1.0, 0.5)
    );
    let d2 = set(&d1, None);
    assert!(d2.output.segment_framing.is_none());
}

#[test]
fn history_keeps_only_the_newest_undo_steps() {
    let mut h = History::new(doc(vec![clip(0, 10 * S)]));
    for k in 0..(MAX_UNDO + 20) {
        let mut next = h.doc().clone();
        next.edl.clips[0].src_out_rec_ns = 9 * S - k as i64;
        assert!(h.commit(next, None));
    }
    let mut undone = 0;
    while h.undo() {
        undone += 1;
    }
    assert_eq!(undone, MAX_UNDO);
}

fn marker(id: &str, t: i64, label: Option<&str>) -> crate::project::Marker {
    crate::project::Marker {
        id: id.into(),
        t_rec_ns: t,
        label: label.map(str::to_string),
        source_device_id: None,
        extra: Extra::new(),
    }
}

fn placed(edl: &Edl, markers: &[crate::project::Marker]) -> Vec<(String, i64)> {
    markers_on_timeline(edl, markers)
        .into_iter()
        .map(|m| (m.id, m.tl_ns))
        .collect()
}

#[test]
fn markers_in_cut_out_ranges_are_dropped() {
    // A pause from 4 s to 6 s, then a cut from 8 s to 9 s.
    let edl = Edl {
        clips: vec![clip(0, 4 * S), clip(6 * S, 8 * S), clip(9 * S, 10 * S)],
        extra: Extra::new(),
    };
    let m = [
        marker("m1", S, Some("Intro done")),
        marker("m2", 5 * S, None),
        marker("m3", 4 * S, None),
        marker("m4", 8 * S + S / 2, None),
        marker("m5", 9 * S + S / 2, None),
        marker("m6", 11 * S, None),
    ];
    assert_eq!(
        placed(&edl, &m),
        [
            ("m1".to_string(), S),
            ("m3".to_string(), 4 * S),
            ("m5".to_string(), 6 * S + S / 2),
        ]
    );
    assert_eq!(
        markers_on_timeline(&edl, &m)[0].label.as_deref(),
        Some("Intro done")
    );
}

#[test]
fn a_marker_at_a_pause_sits_on_the_cut_once() {
    let edl = edl_between_pauses(10 * S, &[(4 * S, 6 * S)]);
    assert_eq!(edl.clips.len(), 2);
    assert_eq!(
        placed(&edl, &[marker("m1", 4 * S, None)]),
        [("m1".to_string(), 4 * S)]
    );
    let mut split = Edl {
        clips: vec![clip(0, 3 * S), clip(3 * S, 5 * S)],
        extra: Extra::new(),
    };
    assert_eq!(
        placed(&split, &[marker("m1", 3 * S, None)]),
        [("m1".to_string(), 3 * S)],
        "a marker on a split shows once"
    );
    split.clips[1].hidden = true;
    assert_eq!(
        placed(&split, &[marker("m1", 4 * S, None)]),
        [],
        "a hidden clip shows no markers"
    );
}

#[test]
fn speed_is_applied_and_copies_show_each_marker() {
    let mut fast = clip(2 * S, 6 * S);
    fast.speed = Speed { num: 2, den: 1 };
    let mut slow = clip(0, 2 * S);
    slow.speed = Speed { num: 1, den: 2 };
    let edl = Edl {
        clips: vec![clip(0, 2 * S), fast, slow],
        extra: Extra::new(),
    };
    // Timeline: [0,2) at 1x, [2,4) holds rec 2..6 at 2x, [4,8) holds rec 0..2 at 0.5x.
    assert_eq!(
        placed(&edl, &[marker("m1", S, None), marker("m2", 4 * S, None)]),
        [
            ("m1".to_string(), S),
            ("m2".to_string(), 3 * S),
            ("m1".to_string(), 6 * S),
        ]
    );
}

#[test]
fn annotations_are_checked_replaced_and_kept_through_cuts() {
    let mark = |from: (f64, f64), to: (f64, f64), kind: AnnotationKind| Annotation {
        id: "a".into(),
        start_rec_ns: 6 * S,
        end_rec_ns: 80 * S,
        kind,
        from_norm: PointF {
            x: from.0,
            y: from.1,
        },
        to_norm: PointF { x: to.0, y: to.1 },
        color: Rgba([1.0, 0.0, 0.0, 1.0]),
        width_1080: 900.0,
        extra: Extra::new(),
    };
    let add = |d: &Doc, item| apply(d, &EditOp::UpsertAnnotation { item }, &LIM);
    let d = doc(vec![clip(0, 10 * S)]);
    let d = add(&d, mark((0.5, 0.5), (1.4, 0.5), AnnotationKind::Arrow)).expect("a flat arrow");
    let a = &d.annotations[0];
    assert_eq!((a.to_norm.x, a.width_1080), (1.0, 60.0));
    assert_eq!(a.end_rec_ns, LIM.rec_len_ns);
    assert!(add(&d, mark((0.5, 0.5), (0.9, 0.5), AnnotationKind::Box)).is_err());
    assert!(add(&d, mark((0.5, 0.5), (0.5, 0.5), AnnotationKind::Arrow)).is_err());
    assert!(add(&d, mark((f64::NAN, 0.5), (0.5, 0.5), AnnotationKind::Arrow)).is_err());
    let d = add(&d, mark((0.9, 0.9), (0.1, 0.1), AnnotationKind::Box)).expect("replaces it");
    assert_eq!(d.annotations.len(), 1);
    let cut = EditOp::DeleteRange {
        a_tl_ns: S,
        b_tl_ns: 3 * S,
    };
    let e = apply(&d, &cut, &LIM).expect("cut");
    assert_eq!(e.annotations, d.annotations);
    let ids = vec!["a".into()];
    let gone = apply(&e, &EditOp::DeleteAnnotations { ids }, &LIM).expect("delete");
    assert!(gone.annotations.is_empty());
}

fn held(d: &Doc) -> Vec<(i64, i64)> {
    let st = starts(&d.edl);
    (0..d.edl.clips.len())
        .filter(|&i| d.edl.clips[i].is_hold())
        .map(|i| (st[i], st[i + 1]))
        .collect()
}

fn hold(d: &Doc, at: i64, len: i64) -> Doc {
    apply(
        d,
        &EditOp::Hold {
            at_tl_ns: at,
            len_ns: len,
        },
        &LIM,
    )
    .expect("hold")
}

#[test]
fn a_held_frame_shows_one_moment_and_moves_the_rest_along() {
    let d = hold(&doc(vec![clip(0, 10 * S)]), 4 * S, 2 * S);
    assert_eq!(d.duration(), 12 * S);
    assert_eq!(held(&d), [(4 * S, 6 * S)]);
    for tl in [4 * S, 5 * S, 6 * S - 1] {
        let rec = locate(&d.edl, tl).unwrap().rec_ns;
        assert!((4 * S..=4 * S + HOLD_SRC_NS).contains(&rec), "{rec}");
    }
    assert_eq!(locate(&d.edl, 6 * S).unwrap().rec_ns, 4 * S);
    assert!(d.edl.clips[1].muted);
}

#[test]
fn a_frame_can_be_held_at_both_ends_and_on_a_cut() {
    let two = doc(vec![clip(0, 5 * S), clip(20 * S, 25 * S)]);
    for (at, rec) in [
        (0, 0),
        (5 * S, 20 * S),
        (10 * S, 25 * S - HOLD_SRC_NS),
        (99 * S, 25 * S - HOLD_SRC_NS),
    ] {
        let d = hold(&two, at, S);
        let i = d.edl.clips.iter().position(Clip::is_hold).unwrap();
        assert_eq!(d.edl.clips[i].src_in_rec_ns, rec, "at {at}");
        assert_eq!((d.edl.clips.len(), d.duration()), (3, 11 * S));
    }
}

#[test]
fn holding_a_held_frame_makes_it_longer() {
    let d = hold(
        &hold(&doc(vec![clip(0, 10 * S)]), 4 * S, 2 * S),
        5 * S,
        3 * S,
    );
    assert_eq!(held(&d), [(4 * S, 9 * S)]);
}

#[test]
fn the_length_of_a_held_frame_changes_what_comes_after_it() {
    let d = hold(&doc(vec![clip(0, 10 * S)]), 4 * S, 2 * S);
    let id = d.edl.clips[1].id.clone();
    for (want, got) in [(5 * S, 5 * S), (S / 2, S / 2), (0, MIN_HOLD_NS)] {
        let op = EditOp::SetHoldLength {
            id: id.clone(),
            len_ns: want,
        };
        let d = apply(&d, &op, &LIM).unwrap();
        assert_eq!(held(&d), [(4 * S, 4 * S + got)]);
        assert_eq!(d.duration(), 10 * S + got);
    }
    let op = EditOp::SetHoldLength {
        id: d.edl.clips[0].id.clone(),
        len_ns: S,
    };
    assert!(apply(&d, &op, &LIM).is_err());
}

#[test]
fn cutting_a_held_frame_keeps_its_length_and_its_moment() {
    let d = hold(&doc(vec![clip(0, 10 * S)]), 4 * S, 60 * S);
    let at = 4 * S + 12_345_678_901;
    let op = EditOp::Split {
        at_tl_ns: at,
        track: None,
    };
    let d = apply(&d, &op, &LIM).unwrap();
    let h = held(&d);
    assert_eq!((h.len(), h[0].0, h[1].1), (2, 4 * S, 64 * S));
    assert!((h[0].1 - at).abs() < HOLD_SRC_NS);
    assert_eq!(d.duration(), 70 * S);
    let op = EditOp::DeleteRange {
        a_tl_ns: 10 * S,
        b_tl_ns: 20 * S,
    };
    assert_eq!(apply(&d, &op, &LIM).unwrap().duration(), 60 * S);
}

#[test]
fn speed_and_mute_leave_a_held_frame_alone() {
    let d = hold(&doc(vec![clip(0, 10 * S)]), 4 * S, 2 * S);
    let ids: Vec<String> = d.edl.clips.iter().map(|c| c.id.clone()).collect();
    let op = EditOp::SetSpeed {
        ids: ids.clone(),
        speed: Speed { num: 2, den: 1 },
    };
    assert_eq!(held(&apply(&d, &op, &LIM).unwrap()), [(2 * S, 4 * S)]);
    let op = EditOp::SetMuted { ids, muted: false };
    assert!(apply(&d, &op, &LIM).unwrap().edl.clips[1].muted);
    let op = EditOp::Trim {
        clip_id: d.edl.clips[1].id.clone(),
        edge: Edge::End,
        rec_ns: 9 * S,
    };
    assert!(apply(&d, &op, &LIM).is_err());
}

#[test]
fn an_unlinked_camera_is_held_with_the_screen_and_stays_in_step() {
    let base = apply(
        &doc(vec![clip(0, 10 * S)]),
        &EditOp::SetLinked { linked: false },
        &LIM,
    )
    .unwrap();
    let d = hold(&base, 4 * S, 2 * S);
    let cam = d.camera_clips();
    assert_eq!(duration(cam), d.duration());
    assert!(cam.clips[1].is_hold());
    let op = EditOp::SetHoldLength {
        id: d.edl.clips[1].id.clone(),
        len_ns: 5 * S,
    };
    let longer = apply(&d, &op, &LIM).unwrap();
    assert_eq!(starts(longer.camera_clips()), starts(&longer.edl));

    let cut = EditOp::DeleteClips {
        ids: vec![cam.clips[1].id.clone()],
    };
    let gap = apply(&d, &cut, &LIM).unwrap();
    for len in [5 * S, S] {
        let op = EditOp::SetHoldLength {
            id: gap.edl.clips[1].id.clone(),
            len_ns: len,
        };
        let d = apply(&gap, &op, &LIM).unwrap();
        assert_eq!(duration(d.camera_clips()), d.duration());
        let tail = d.camera_clips().clips.last().unwrap();
        assert_eq!((tail.src_in_rec_ns, tail.src_out_rec_ns), (4 * S, 10 * S));
    }
}

#[test]
fn a_marker_on_a_held_frame_shows_once() {
    let d = hold(&doc(vec![clip(0, 10 * S)]), 4 * S, 2 * S);
    let m = Marker {
        id: "m".into(),
        t_rec_ns: 4 * S,
        label: None,
        source_device_id: None,
        extra: Extra::new(),
    };
    let at: Vec<i64> = markers_on_timeline(&d.edl, &[m])
        .iter()
        .map(|m| m.tl_ns)
        .collect();
    assert_eq!(at, [4 * S]);
}

#[test]
fn markers_are_added_renamed_and_deleted() {
    let d = doc(vec![clip(0, 10 * S)]);
    let m = |id: &str, t_rec_ns, label: Option<&str>| EditOp::UpsertMarker {
        marker: Marker {
            id: id.into(),
            t_rec_ns,
            label: label.map(Into::into),
            source_device_id: None,
            extra: Extra::new(),
        },
    };
    let d = apply(&d, &m("late", 8 * S, None), &LIM).expect("add");
    let d = apply(&d, &m("early", 2 * S, Some(" First\n part ")), &LIM).expect("add");
    let d = apply(&d, &m("late", 7 * S, Some("  ")), &LIM).expect("move");
    let got: Vec<_> = d
        .markers
        .iter()
        .map(|m| (&*m.id, m.t_rec_ns, m.label.as_deref()))
        .collect();
    assert_eq!(
        got,
        [("early", 2 * S, Some("First part")), ("late", 7 * S, None)]
    );
    assert!(apply(&d, &m("x", 61 * S, None), &LIM).is_err());
    let ids = vec!["early".into()];
    let d = apply(&d, &EditOp::DeleteMarkers { ids }, &LIM).expect("delete");
    assert_eq!(d.markers.len(), 1);
}

fn turn(kind: &str, len_ns: i64) -> Transition {
    Transition {
        kind: kind.into(),
        len_ns,
        extra: Extra::new(),
    }
}

fn with_turn(d: &Doc, i: usize, t: Transition) -> Doc {
    let op = EditOp::SetTransition {
        ids: vec![d.edl.clips[i].id.clone()],
        transition: Some(t),
    };
    apply(d, &op, &LIM).expect("transition")
}

#[test]
fn a_transition_plays_around_its_cut_and_takes_no_time() {
    let mut d = doc(vec![
        clip(0, 10 * S),
        clip(20 * S, 30 * S),
        clip(40 * S, 41 * S),
    ]);
    let total = d.duration();
    d = with_turn(&d, 1, turn(Transition::DISSOLVE, S));
    d = with_turn(&d, 2, turn(Transition::WIPE, 9 * S));
    assert_eq!(d.duration(), total);
    let st = starts(&d.edl);
    let at = |tl| crossing(&d.edl, &st, tl);
    assert_eq!(at(9 * S), None);
    let before = at(10 * S - S / 4).expect("playing");
    assert_eq!((before.index, before.kind), (1, "dissolve"));
    assert!(before.before_cut && (before.amount - 0.25).abs() < 1e-9);
    let after = at(10 * S + S / 4).expect("playing");
    assert!(!after.before_cut && (after.amount - 0.75).abs() < 1e-9);
    assert_eq!(at(10 * S + S / 2), None);
    assert_eq!(
        crossing_half(&d.edl, 2),
        Some(S / 2),
        "at most to the middle of the shorter clip"
    );
}

#[test]
fn transitions_stay_with_their_cut() {
    let two = doc(vec![clip(0, 10 * S), clip(20 * S, 30 * S)]);
    let d = with_turn(&two, 1, turn(Transition::BLACK, S));
    let has = |d: &Doc| -> Vec<bool> {
        let one = |c: &Clip| c.transition.is_some();
        d.edl.clips.iter().map(one).collect()
    };
    let split = EditOp::Split {
        at_tl_ns: 15 * S,
        track: None,
    };
    assert_eq!(has(&apply(&d, &split, &LIM).unwrap()), [false, true, false]);
    let hold = EditOp::Hold {
        at_tl_ns: 12 * S,
        len_ns: S,
    };
    let held = apply(&d, &hold, &LIM).unwrap();
    assert_eq!(has(&held), [false, true, false, false]);
    let twice = EditOp::Paste {
        at_tl_ns: 20 * S,
        clipboard: copy_clips(&d, &[d.edl.clips[1].id.clone()]).unwrap(),
    };
    assert_eq!(has(&apply(&d, &twice, &LIM).unwrap()), [false, true, false]);
    let apart = apply(&d, &EditOp::SetLinked { linked: false }, &LIM).unwrap();
    assert_eq!(has(&apart), [false, true]);
    let camera = &apart.camera_clips().clips;
    assert!(camera.iter().all(|c| c.transition.is_none()));

    let none = EditOp::SetTransition {
        ids: d.edl.clips.iter().map(|c| c.id.clone()).collect(),
        transition: None,
    };
    assert_eq!(has(&apply(&d, &none, &LIM).unwrap()), [false, false]);
    let first = EditOp::SetTransition {
        ids: vec![d.edl.clips[0].id.clone()],
        transition: Some(turn(Transition::BLACK, S)),
    };
    assert!(apply(&d, &first, &LIM).is_err(), "nothing comes before it");
}

#[test]
fn a_later_versions_transition_is_kept_and_shown_as_a_cut() {
    let mut d = doc(vec![clip(0, 10 * S), clip(20 * S, 30 * S)]);
    let mut t = turn("page_curl", 7);
    t.extra.insert("corner".into(), 3.into());
    d.edl.clips[1].transition = Some(t.clone());
    let back: Doc = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(back.edl.clips[1].transition, Some(t));
    assert_eq!(crossing_half(&d.edl, 1), None);
    let short = with_turn(&d, 1, turn(Transition::WHITE, 7));
    let len = short.edl.clips[1].transition.as_ref().map(|t| t.len_ns);
    assert_eq!(len, Some(S / 10));
}

#[test]
fn the_video_fades_in_and_out() {
    let d = doc(vec![clip(0, 10 * S)]);
    let op = EditOp::SetFades {
        in_ns: S,
        out_ns: 99 * S,
    };
    let f = apply(&d, &op, &LIM).unwrap().fades;
    assert_eq!((f.in_ns, f.out_ns), (S, 5 * S));
    let total = 10 * S;
    assert_eq!((f.at(0, total), f.at(S / 2, total)), (0.0, 0.5));
    assert_eq!((f.at(3 * S, total), f.at(total, total)), (1.0, 0.0));
    assert_eq!(Fades::default().at(0, total), 1.0);
}

#[test]
fn several_edits_are_one_step_or_none() {
    let d = doc(vec![clip(0, 10 * S)]);
    let split = EditOp::Split {
        at_tl_ns: 4 * S,
        track: None,
    };
    let bad = EditOp::DeleteClips {
        ids: vec!["nobody".into()],
    };
    let both = |b| EditOp::Several {
        ops: vec![split.clone(), b],
    };
    assert!(apply(&d, &both(bad), &LIM).is_err());
    let mut h = History::new(d.clone());
    let fades = EditOp::SetFades {
        in_ns: S,
        out_ns: 0,
    };
    h.apply(&both(fades), &LIM, None).unwrap();
    assert_eq!((h.doc().edl.clips.len(), h.doc().fades.in_ns), (2, S));
    h.undo();
    assert_eq!(h.doc(), &d);
}

#[test]
fn the_cover_stays_on_its_moment() {
    let d = doc(vec![clip(0, 10 * S), clip(10 * S, 20 * S)]);
    let cover = |at: i64| Cover {
        at_tl_ns: Some(at),
        ..Default::default()
    };
    let set = |at| EditOp::SetCover {
        cover: Some(cover(at)),
    };
    let at = |d: &Doc| d.output.cover.as_ref().and_then(|c| c.at_tl_ns);
    let d = apply(&d, &set(12 * S), &LIM).expect("set");
    let cut = |a, b| EditOp::DeleteRange {
        a_tl_ns: a,
        b_tl_ns: b,
    };
    let after = |op: &EditOp| at(&apply(&d, op, &LIM).expect("edit"));
    assert_eq!(after(&cut(2 * S, 5 * S)), Some(9 * S));
    assert_eq!(after(&cut(11 * S, 13 * S)), Some(11 * S));
    assert_eq!(after(&cut(15 * S, 18 * S)), Some(12 * S));
    let twice = EditOp::SetSpeed {
        ids: vec![d.edl.clips[0].id.clone()],
        speed: Speed { num: 2, den: 1 },
    };
    assert_eq!(after(&twice), Some(7 * S));
    assert_eq!(after(&set(99 * S)), Some(20 * S - 1));
    assert_eq!(after(&EditOp::SetCover { cover: None }), None);
    let file = Cover {
        file: Some("../elsewhere.png".into()),
        ..Default::default()
    };
    assert!(apply(&d, &EditOp::SetCover { cover: Some(file) }, &LIM).is_err());
}
