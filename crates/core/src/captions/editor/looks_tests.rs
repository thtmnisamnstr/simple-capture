use super::tests::{LIM, MS, captioned, captions, set_aspect};
use super::*;
use crate::captions::spoken::{now, said};
use crate::project::SpokenKind;

fn dress(h: &mut History, id: &str) {
    let op = EditOp::SetCaptionLook {
        id: Some(id.into()),
        like: None,
    };
    h.apply(&op, &LIM, None).expect("look");
}

#[test]
fn a_look_dresses_every_caption_and_captions_made_again_keep_it() {
    let mut h = captioned(Aspect::Original);
    let classic = h.doc().clone();
    let words = |d: &Doc| -> String {
        let all: Vec<_> = captions(d).iter().map(|t| t.content.clone()).collect();
        all.join(" ")
    };
    for (_, look) in CaptionLook::all() {
        dress(&mut h, &look.id);
        assert_eq!(CaptionLook::read(&h.doc().output), look);
        assert_eq!(words(h.doc()), words(&classic), "{}", look.id);
        for t in captions(h.doc()) {
            assert_eq!(t.style, look.style);
            assert_eq!(t.anim.in_.is_some(), look.reveals);
        }
    }
    dress(&mut h, "classic");
    assert_eq!(h.doc().output, classic.output);

    dress(&mut h, "pop");
    let longest = |d: &Doc| captions(d).iter().map(|t| t.content.len()).max();
    assert!(longest(h.doc()) < longest(&classic));
    set_aspect(&mut h, Aspect::R9x16);
    let pop = CaptionLook::by_id("pop").expect("pop").style;
    assert!(captions(h.doc()).iter().all(|t| t.style == pop));
    assert!(captions(h.doc())[0].transform.center_norm.y < 0.7);
}

#[test]
fn a_captions_own_look_goes_to_the_others_and_edits_stay() {
    let mut h = captioned(Aspect::Original);
    let mut mine = captions(h.doc())[1].clone();
    mine.style.italic = true;
    mine.content = "Reworded by hand".into();
    let id = mine.id.clone();
    h.apply(&EditOp::UpsertText { item: mine.clone() }, &LIM, None)
        .expect("edit");
    let before = captions(h.doc()).len();
    let op = EditOp::SetCaptionLook {
        id: None,
        like: Some(id.clone()),
    };
    h.apply(&op, &LIM, None).expect("look");
    let after = captions(h.doc());
    assert_eq!(after.len(), before);
    assert!(after.iter().all(|t| t.style == mine.style));
    let kept = after.iter().find(|t| t.id == id).expect("kept");
    assert_eq!(kept.content, "Reworded by hand");
    assert_eq!(CaptionLook::read(&h.doc().output).id, "own");

    for (id, like) in [
        (Some("nothing"), None),
        (None, Some("nobody")),
        (None, None),
    ] {
        let op = EditOp::SetCaptionLook {
            id: id.map(Into::into),
            like: like.map(Into::into),
        };
        assert!(h.apply(&op, &LIM, None).is_err());
    }
}

#[test]
fn words_keep_their_times_when_the_text_is_corrected() {
    let marker = |words: &[(i64, i64, &str)]| CaptionMarker {
        v: MARKER_VERSION,
        track: TrackKind::Mic,
        locale: "en-US".into(),
        words: words
            .iter()
            .map(|(a, b, t)| (a * MS, b * MS, (*t).to_string()))
            .collect(),
        extra: Extra::new(),
    };
    let mut item = TextItem::new(0, 2_000 * MS, "So, the café opens");
    marker(&[
        (100, 200, "So,"),
        (300, 400, "the"),
        (500, 900, "café"),
        (1_000, 1_500, "opens"),
    ])
    .write(&mut item.extra);
    let at = |item: &TextItem| -> Vec<(String, i64)> {
        let words = said(item).into_iter();
        words
            .map(|w| (item.content[w.at].to_string(), w.from_ns / MS))
            .collect()
    };
    let is = |found: Vec<(String, i64)>, want: &[(&str, i64)]| {
        let want: Vec<_> = want.iter().map(|(w, t)| ((*w).to_string(), *t)).collect();
        assert_eq!(found, want);
    };
    is(
        at(&item),
        &[("So,", 100), ("the", 300), ("café", 500), ("opens", 1_000)],
    );
    item.content = "So  a CAFÉ opened".into();
    is(
        at(&item),
        &[("So", 100), ("a", 300), ("CAFÉ", 500), ("opened", 1_000)],
    );
    item.content = "It opens".into();
    is(at(&item), &[("It", 100), ("opens", 566)]);
    let words = said(&item);
    assert_eq!(now(&words, 50 * MS), None);
    assert_eq!(now(&words, 100 * MS), Some((0, 0)));
    assert_eq!(now(&words, 1_900 * MS).map(|n| n.0), Some(1));

    let mut chinese = TextItem::new(0, 1_000 * MS, "你好世界");
    marker(&[(0, 300, "你好"), (400, 900, "世界")]).write(&mut chinese.extra);
    is(at(&chinese), &[("你好", 0), ("世界", 400)]);
    let plain = TextItem::new(0, 1_000 * MS, "one two");
    is(at(&plain), &[("one", 0), ("two", 500)]);
    assert!(at(&TextItem::new(0, MS, " ")).is_empty());
}

#[test]
fn the_apps_mock_offers_the_same_looks() {
    let all = crate::captions::looks();
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../ui/src/lib/captionlooks.json"
    );
    if std::env::var_os("SC_BLESS").is_some() {
        std::fs::write(
            file,
            serde_json::to_string_pretty(&all).expect("json") + "\n",
        )
        .expect("written");
    }
    let text = std::fs::read_to_string(file).expect("captionlooks.json");
    assert_eq!(serde_json::from_str::<Value>(&text).expect("json"), all);
    let kinds = CaptionLook::all().into_iter();
    let kinds: Vec<_> = kinds
        .filter_map(|(_, l)| Some(l.style.spoken?.kind))
        .collect();
    for k in [
        SpokenKind::Color,
        SpokenKind::Said,
        SpokenKind::Box,
        SpokenKind::Grow,
        SpokenKind::Alone,
    ] {
        assert!(kinds.contains(&k), "{k:?}");
    }
}
