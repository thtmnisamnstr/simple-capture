use super::*;
use crate::project::{Clip, Speed};

const MS: i64 = 1_000_000;

fn clip(id: &str, a_ms: i64, b_ms: i64, speed: Speed) -> Clip {
    Clip {
        fx: Default::default(),
        id: id.into(),
        src_in_rec_ns: a_ms * MS,
        src_out_rec_ns: b_ms * MS,
        speed,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Default::default(),
    }
}

fn doc(clips: Vec<Clip>) -> Doc {
    let mut p = crate::project::ProjectV1::new_recording(
        "p".into(),
        "t".into(),
        "now".into(),
        "0".into(),
        crate::time::ClockKind::MachHost,
    );
    p.edl.clips = clips;
    Doc::of(&p)
}

fn w(a_ms: i64, b_ms: i64, text: &str) -> Word {
    Word {
        start_ns: a_ms * MS,
        end_ns: b_ms * MS,
        text: text.into(),
    }
}

fn ms(words: &[Word]) -> Vec<(i64, i64, &str)> {
    words
        .iter()
        .map(|w| (w.start_ns / MS, w.end_ns / MS, w.text.as_str()))
        .collect()
}

fn spans(caps: &[Caption]) -> Vec<(i64, i64, &str)> {
    caps.iter()
        .map(|c| (c.start_ns / MS, c.end_ns / MS, c.text.as_str()))
        .collect()
}

const TWO: Speed = Speed { num: 2, den: 1 };

#[test]
fn words_follow_the_clips_through_cuts_speed_and_duplicates() {
    let words = [
        w(100, 400, "one"),
        w(500, 900, "two"),
        w(1_000, 1_400, "three"),
        w(2_000, 2_400, "four"),
        w(3_000, 3_200, "five"),
    ];
    type Case = (&'static str, Vec<Clip>, Vec<(i64, i64, &'static str)>);
    let cases: Vec<Case> = vec![
        (
            "uncut",
            vec![clip("a", 0, 4_000, Speed::ONE)],
            vec![
                (100, 400, "one"),
                (500, 900, "two"),
                (1_000, 1_400, "three"),
                (2_000, 2_400, "four"),
                (3_000, 3_200, "five"),
            ],
        ),
        (
            "cut 0.95-2.5 s",
            vec![
                clip("a", 0, 950, Speed::ONE),
                clip("b", 2_500, 4_000, Speed::ONE),
            ],
            vec![(100, 400, "one"), (500, 900, "two"), (1_450, 1_650, "five")],
        ),
        (
            "word straddling a cut goes to the side holding its midpoint",
            vec![
                clip("a", 0, 1_300, Speed::ONE),
                clip("b", 1_900, 4_000, Speed::ONE),
            ],
            vec![
                (100, 400, "one"),
                (500, 900, "two"),
                (1_000, 1_300, "three"),
                (1_400, 1_800, "four"),
                (2_400, 2_600, "five"),
            ],
        ),
        (
            "speed 2x",
            vec![clip("a", 0, 4_000, TWO)],
            vec![
                (50, 200, "one"),
                (250, 450, "two"),
                (500, 700, "three"),
                (1_000, 1_200, "four"),
                (1_500, 1_600, "five"),
            ],
        ),
        (
            "half speed then normal",
            vec![
                clip("a", 0, 1_000, Speed { num: 1, den: 2 }),
                clip("b", 3_000, 4_000, Speed::ONE),
            ],
            vec![
                (200, 800, "one"),
                (1_000, 1_800, "two"),
                (2_000, 2_200, "five"),
            ],
        ),
        (
            "duplicated clip",
            vec![
                clip("a", 1_900, 2_500, Speed::ONE),
                clip("b", 1_900, 2_500, Speed::ONE),
            ],
            vec![(100, 500, "four"), (700, 1_100, "four")],
        ),
        (
            "reordered",
            vec![
                clip("a", 2_900, 4_000, Speed::ONE),
                clip("b", 0, 1_000, Speed::ONE),
            ],
            vec![
                (100, 300, "five"),
                (1_200, 1_500, "one"),
                (1_600, 2_000, "two"),
            ],
        ),
    ];
    for (name, clips, want) in cases {
        let d = doc(clips);
        assert_eq!(ms(&to_timeline(&words, &d, TrackKind::Mic)), want, "{name}");
    }
}

#[test]
fn a_split_through_a_word_changes_nothing() {
    let words = [
        w(0, 200, "Hi"),
        w(900, 1_100, "there"),
        w(1_500, 1_700, "now"),
    ];
    let whole = doc(vec![clip("a", 0, 2_000, Speed::ONE)]);
    let split = doc(vec![
        clip("a1", 0, 1_000, Speed::ONE),
        clip("a2", 1_000, 2_000, Speed::ONE),
    ]);
    let fast = doc(vec![clip("a", 0, 2_000, TWO)]);
    let fast_split = doc(vec![
        clip("a1", 0, 1_000, TWO),
        clip("a2", 1_000, 1_500, Speed { num: 4, den: 2 }),
        clip("a3", 1_500, 2_000, TWO),
    ]);
    for (a, b) in [(&whole, &split), (&fast, &fast_split)] {
        assert_eq!(fingerprint(a), fingerprint(b));
        let (ta, tb) = (
            to_timeline(&words, a, TrackKind::Mic),
            to_timeline(&words, b, TrackKind::Mic),
        );
        assert_eq!(ms(&ta), ms(&tb));
        assert_eq!(
            spans(&group(&ta, Limits::default())),
            spans(&group(&tb, Limits::default()))
        );
    }
    assert_eq!(
        ms(&to_timeline(&words, &split, TrackKind::Mic)),
        vec![(0, 200, "Hi"), (900, 1_100, "there"), (1_500, 1_700, "now")]
    );

    let gap = doc(vec![
        clip("a1", 0, 1_000, Speed::ONE),
        clip("a2", 1_000, 2_000, TWO),
    ]);
    assert_eq!(
        ms(&to_timeline(&words, &gap, TrackKind::Mic)),
        vec![
            (0, 200, "Hi"),
            (1_000, 1_050, "there"),
            (1_250, 1_350, "now")
        ],
        "a speed change is a real boundary"
    );
}

#[test]
fn hidden_and_muted_clips_have_no_words() {
    let words = [
        w(100, 400, "one"),
        w(1_100, 1_400, "two"),
        w(2_100, 2_400, "three"),
    ];
    let mut gap = clip("b", 1_000, 2_000, Speed::ONE);
    gap.hidden = true;
    let mut quiet = clip("c", 2_000, 3_000, Speed::ONE);
    quiet.muted = true;
    let d = doc(vec![clip("a", 0, 1_000, Speed::ONE), gap, quiet]);
    assert_eq!(
        ms(&to_timeline(&words, &d, TrackKind::Mic)),
        vec![(100, 400, "one")]
    );
}

#[test]
fn the_mic_follows_the_camera_clips_and_system_audio_the_screen() {
    let words = [w(100, 400, "one"), w(2_100, 2_400, "two")];
    let mut d = doc(vec![clip("a", 0, 3_000, Speed::ONE)]);
    d.camera_edl = Some(Edl {
        clips: vec![clip("c", 2_000, 3_000, Speed::ONE)],
        extra: Default::default(),
    });
    assert_eq!(
        ms(&to_timeline(&words, &d, TrackKind::Mic)),
        vec![(100, 400, "two")]
    );
    assert_eq!(
        ms(&to_timeline(&words, &d, TrackKind::SystemAudio)),
        vec![(100, 400, "one"), (2_100, 2_400, "two")]
    );
}

#[test]
fn grouping_breaks_on_sentences_pauses_length_and_duration() {
    let lim = Limits::default();
    type Case = (&'static str, Vec<Word>, Vec<(i64, i64, &'static str)>);
    let cases: Vec<Case> = vec![
        (
            "sentence end after three words",
            vec![
                w(0, 300, "This"),
                w(300, 500, "is"),
                w(500, 900, "fine."),
                w(950, 1_300, "Next"),
                w(1_300, 1_700, "one."),
            ],
            vec![(0, 900, "This is fine."), (950, 1_700, "Next one.")],
        ),
        (
            "no sentence break before three words",
            vec![
                w(0, 300, "Hi."),
                w(350, 700, "Yes!"),
                w(750, 1_000, "Go"),
                w(1_000, 1_300, "now?"),
                w(1_350, 1_600, "Ok"),
            ],
            vec![(0, 1_300, "Hi. Yes! Go now?"), (1_350, 1_650, "Ok")],
        ),
        (
            "closing quote still ends the sentence",
            vec![
                w(0, 200, "He"),
                w(200, 400, "said"),
                w(400, 700, "\u{201C}stop.\u{201D}"),
                w(750, 1_100, "Then"),
            ],
            vec![
                (0, 700, "He said \u{201C}stop.\u{201D}"),
                (750, 1_100, "Then"),
            ],
        ),
        (
            "pause longer than 600 ms",
            vec![w(0, 400, "before"), w(1_001, 1_400, "after")],
            vec![(0, 400, "before"), (1_001, 1_400, "after")],
        ),
        (
            "pause of exactly 600 ms keeps the group",
            vec![w(0, 400, "before"), w(1_000, 1_400, "after")],
            vec![(0, 1_400, "before after")],
        ),
        (
            "32 characters",
            vec![
                w(0, 100, "aaaaaaaaaa"),
                w(100, 200, "bbbbbbbbbb"),
                w(200, 300, "cccccccccc"),
                w(300, 400, "d"),
                w(400, 500, "e"),
            ],
            vec![
                (0, 300, "aaaaaaaaaa bbbbbbbbbb cccccccccc"),
                (300, 600, "d e"),
            ],
        ),
        (
            "4 seconds",
            (0..10).map(|i| w(i * 500, i * 500 + 450, "la")).collect(),
            vec![
                (0, 3_950, "la la la la la la la la"),
                (4_000, 4_950, "la la"),
            ],
        ),
        (
            "japanese joins without spaces",
            vec![
                w(0, 300, "\u{3053}\u{3093}"),
                w(300, 600, "\u{306B}\u{3061}\u{306F}"),
            ],
            vec![(0, 600, "\u{3053}\u{3093}\u{306B}\u{3061}\u{306F}")],
        ),
    ];
    for (name, words, want) in cases {
        assert_eq!(spans(&group(&words, lim)), want, "{name}");
    }
    let one_word = group(&[w(0, 100, "x".repeat(40).as_str())], lim);
    assert_eq!(
        one_word.len(),
        1,
        "a word longer than the limit stands alone"
    );
}

#[test]
fn every_caption_lasts_300_ms_without_overlapping() {
    let lim = Limits::default();
    type Case = (&'static str, Vec<Word>, Vec<(i64, i64)>);
    let cases: Vec<Case> = vec![
        (
            "short word grows into the pause after it",
            vec![w(1_000, 1_100, "Hi")],
            vec![(1_000, 1_300)],
        ),
        (
            "grows up to the next caption, then back into the pause before it",
            vec![
                w(0, 400, "One"),
                w(400, 600, "two"),
                w(600, 900, "three."),
                w(1_400, 1_500, "Four"),
                w(1_500, 1_550, "five"),
                w(1_550, 1_600, "six."),
                w(1_650, 2_000, "Seven"),
            ],
            vec![(0, 900), (1_350, 1_650), (1_650, 2_000)],
        ),
        (
            "with no room either side the next caption starts later",
            vec![
                w(0, 400, "One"),
                w(400, 600, "two"),
                w(600, 900, "three."),
                w(900, 950, "a"),
                w(950, 1_000, "b"),
                w(1_000, 1_050, "c."),
                w(1_050, 1_500, "Next"),
                w(1_500, 1_900, "words"),
            ],
            vec![(0, 900), (900, 1_200), (1_200, 1_900)],
        ),
        ("at time zero", vec![w(0, 50, "a")], vec![(0, 300)]),
    ];
    for (name, words, want) in cases {
        let caps = group(&words, lim);
        let got: Vec<(i64, i64)> = caps
            .iter()
            .map(|c| (c.start_ns / MS, c.end_ns / MS))
            .collect();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn dense_speech_never_overlaps_and_never_drops_a_word() {
    let lim = Limits::default();
    let mut words = Vec::new();
    let mut t = 0;
    for i in 0..400i64 {
        let len = 20 + (i * 37) % 260;
        let text = match i % 7 {
            0 => "end.",
            3 => "w",
            5 => "longerword",
            _ => "it",
        };
        words.push(Word {
            start_ns: t * MS,
            end_ns: (t + len) * MS,
            text: text.into(),
        });
        t += len + (i * 53) % 700;
    }
    let caps = group(&words, lim);
    assert_eq!(
        caps.iter().map(|c| c.words.len()).sum::<usize>(),
        words.len()
    );
    for c in &caps {
        assert!(c.end_ns - c.start_ns >= MIN_CAPTION_NS, "{c:?}");
        assert!(c.text.chars().count() <= lim.max_chars, "{c:?}");
    }
    for pair in caps.windows(2) {
        assert!(pair[1].start_ns >= pair[0].end_ns, "{pair:?}");
    }
}

#[test]
fn the_fingerprint_follows_the_clip_layout_only() {
    let d = doc(vec![
        clip("a", 0, 1_000, Speed::ONE),
        clip("b", 2_000, 3_000, TWO),
    ]);
    let f = fingerprint(&d);
    assert_eq!(
        f,
        "1b92ced55c6adc4b550e1d32189c95b7d85e8b2001bd4c4a04583bb89fb60ab1"
    );

    let mut renamed = d.clone();
    renamed.edl.clips[0].id = "other".into();
    renamed.text.push(TextItem::new(0, 500_000_000, "hello"));
    assert_eq!(fingerprint(&renamed), f, "ids and text do not matter");

    let split = doc(vec![
        clip("a1", 0, 400, Speed::ONE),
        clip("a2", 400, 1_000, Speed::ONE),
        clip("b", 2_000, 3_000, Speed { num: 4, den: 2 }),
    ]);
    assert_eq!(
        fingerprint(&split),
        f,
        "a split and an unreduced speed do not matter"
    );

    let mut changes: Vec<Doc> = Vec::new();
    let mut cut = d.clone();
    cut.edl.clips[0].src_out_rec_ns = 900 * MS;
    changes.push(cut);
    let mut faster = d.clone();
    faster.edl.clips[0].speed = TWO;
    changes.push(faster);
    let mut muted = d.clone();
    muted.edl.clips[1].muted = true;
    changes.push(muted);
    let mut swapped = d.clone();
    swapped.edl.clips.swap(0, 1);
    changes.push(swapped);
    let mut unlinked = d.clone();
    unlinked.camera_edl = Some(d.edl.clone());
    changes.push(unlinked);
    for (i, c) in changes.iter().enumerate() {
        assert_ne!(fingerprint(c), f, "change {i}");
    }
}

#[test]
fn caption_items_carry_a_marker_with_item_relative_word_times() {
    let caps = group(
        &[w(1_000, 1_200, "Hello"), w(1_250, 1_500, "there")],
        Limits::default(),
    );
    let item = caps[0].to_item(TrackKind::Mic, "en-US");
    assert!(is_caption(&item));
    let json = serde_json::to_value(&item).expect("ser");
    assert_eq!(
        json["caption"],
        serde_json::json!({
            "v": 1,
            "track": "mic",
            "locale": "en-US",
            "words": [[0, 200_000_000, "Hello"], [250_000_000, 500_000_000, "there"]]
        })
    );
    assert_eq!(json["content"], "Hello there");
    assert_eq!(json["start_tl_ns"], 1_000_000_000i64);

    let back: TextItem = serde_json::from_value(json).expect("de");
    assert_eq!(back, item);
    let m = CaptionMarker::read(&back.extra).expect("marker");
    assert_eq!(m.words[1], (250 * MS, 500 * MS, "there".to_string()));

    let plain = TextItem::new(0, MS * 500, "title");
    assert!(!is_caption(&plain));
    assert_eq!(CaptionMarker::read(&plain.extra), None);

    let mut d = doc(vec![clip("a", 0, 3_000, Speed::ONE)]);
    d.text = vec![plain.clone(), item.clone()];
    assert_eq!(caption_ids(&d), vec![item.id.clone()]);
}

#[test]
fn a_newer_marker_keeps_its_unknown_fields_and_still_counts_as_a_caption() {
    let mut item = TextItem::new(0, 500 * MS, "x");
    item.extra.insert(
        ITEM_KEY.into(),
        serde_json::json!({"v": 1, "track": "device_audio", "locale": "fr-FR", "words": [], "speaker": 2}),
    );
    let m = CaptionMarker::read(&item.extra).expect("marker");
    assert_eq!(m.track, TrackKind::DeviceAudio);
    assert_eq!(m.extra["speaker"], 2);
    let mut again = Extra::new();
    m.write(&mut again);
    assert_eq!(again[ITEM_KEY], item.extra[ITEM_KEY]);

    let mut odd = TextItem::new(0, 500 * MS, "x");
    odd.extra.insert(
        ITEM_KEY.into(),
        serde_json::json!({"v": 2, "track": "brain"}),
    );
    assert!(is_caption(&odd));
    assert_eq!(CaptionMarker::read(&odd.extra), None);
}

#[test]
fn the_output_records_track_locale_and_fingerprint() {
    let mut d = doc(vec![clip("a", 0, 3_000, Speed::ONE)]);
    assert_eq!(OutputCaptions::read(&d.output), None);
    let oc = OutputCaptions::new(TrackKind::Mic, "en-US", &d);
    oc.write(&mut d.output);
    let json = serde_json::to_value(&d.output).expect("ser");
    assert_eq!(
        json["captions"],
        serde_json::json!({"v": 1, "track": "mic", "locale": "en-US", "fingerprint": fingerprint(&d)})
    );
    let back: Output = serde_json::from_value(json).expect("de");
    assert_eq!(OutputCaptions::read(&back), Some(oc));
    OutputCaptions::clear(&mut d.output);
    assert_eq!(OutputCaptions::read(&d.output), None);
}

#[test]
fn a_transcript_from_the_helper_parses() {
    let t: Transcript = serde_json::from_str(
        r#"{"v":1,"locale":"en-US","words":[{"start_ns":0,"end_ns":250000000,"text":"Hi"}]}"#,
    )
    .expect("de");
    assert_eq!(t.words, vec![w(0, 250, "Hi")]);
}

#[test]
fn recognized_words_become_caption_items_on_the_edited_timeline() {
    let words = [
        w(0, 300, "Welcome"),
        w(300, 500, "to"),
        w(500, 900, "the"),
        w(900, 1_300, "demo."),
        w(2_000, 2_300, "Um"),
        w(3_000, 3_400, "Here"),
        w(3_400, 3_600, "we"),
        w(3_600, 4_000, "go."),
    ];
    let d = doc(vec![
        clip("a", 0, 1_400, Speed::ONE),
        clip("b", 2_900, 4_100, TWO),
    ]);
    let caps = group(&to_timeline(&words, &d, TrackKind::Mic), Limits::default());
    assert_eq!(
        spans(&caps),
        vec![
            (0, 1_300, "Welcome to the demo."),
            (1_450, 1_950, "Here we go.")
        ]
    );
}
