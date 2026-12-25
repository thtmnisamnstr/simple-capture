use super::*;
use crate::edit::{EditOp, apply};
use crate::project::{Extra, ProjectV1, RedactStyle};
use crate::time::ClockKind;

const S: i64 = 1_000_000_000;

fn line(s: &str) -> TextLine {
    line_at(s, 0.5)
}

fn line_at(s: &str, y: f64) -> TextLine {
    s.split(' ')
        .enumerate()
        .map(|(i, w)| TextWord {
            text: w.into(),
            rect: RectNorm {
                x: 0.1 * i as f64,
                y,
                w: 0.09,
                h: 0.02,
            },
        })
        .collect()
}

fn hits(s: &str) -> Vec<(Kind, String)> {
    find(&line(s))
        .into_iter()
        .map(|f| (f.kind, f.text))
        .collect()
}

fn one(kind: Kind, text: &str) -> Vec<(Kind, String)> {
    vec![(kind, text.into())]
}

#[test]
fn private_text_is_found() {
    let email = one(Kind::Email, "ana.b+x@mail.example.org");
    assert_eq!(hits("From: <ana.b+x@mail.example.org>, now"), email);
    assert_eq!(hits("to:ana.b+x@mail.example.org."), email);
    let card = one(Kind::Card, "4111111111111111");
    assert_eq!(hits("Visa 4111 1111 1111 1111 12/29"), card);
    assert_eq!(hits("4111-1111-1111-1111"), card);
    assert_eq!(hits("378282246310005"), one(Kind::Card, "378282246310005"));
    let made_up = ["ghp", "_0123456789abcdefABCDEF"].concat();
    assert_eq!(
        hits(&format!("export T=\"{made_up}\"")),
        one(Kind::Key, &made_up)
    );
    let long = "Zx81Kq0PmW3vB7nT5rYhC2dJ9sLa";
    assert_eq!(hits(long), one(Kind::Key, long));
    assert_eq!(hits("Password: hunter22"), one(Kind::Password, "hunter22"));
    assert_eq!(
        hits("db_password=hunter22 x"),
        one(Kind::Password, "hunter22")
    );
}

#[test]
fn ordinary_text_is_left_alone() {
    for s in [
        "Meet @ana at 10:30",
        "user@localhost ~ %",
        "Order 4111 1111 1111 1112",
        "call 0123 456 789",
        "e2d300c9f1a2b3c4d5e6f708192a3b4c5d6e7f80",
        "9b2d6f0e-3c1a-4e57-8f7d-2a6b1c0d9e8f",
        "https://example.org/a/long/path?with=query",
        "Password",
        "Password: ••••••••",
        "sk-learn is a library",
        "crates/core/src/sensitive/tests.rs",
        "AuthenticationServicesViewController",
    ] {
        assert_eq!(hits(s), vec![], "{s}");
    }
}

#[test]
fn text_is_followed_from_before_it_shows_until_it_is_gone() {
    let mail = "ana@example.org";
    let mut f = Follow::default();
    f.saw(0, &[line("hello")]);
    f.saw(S, &[line(mail)]);
    f.same(2 * S);
    f.saw(
        3 * S,
        &[line_at(mail, 0.2), line_at("x bob@example.org", 0.6)],
    );
    f.saw(4 * S, &[line_at("x bob@example.org", 0.6)]);
    f.cut(5 * S);
    f.saw(8 * S, &[line_at(mail, 0.2)]);
    let got = f.finish(9 * S);
    let times = |s: &Suggestion| -> Vec<(i64, i64)> {
        let at = |p: &Place| (p.start_rec_ns / S, p.end_rec_ns / S);
        s.places.iter().map(at).collect()
    };
    assert_eq!(got.len(), 2);
    assert_eq!(
        (&*got[0].text, times(&got[0])),
        (mail, vec![(0, 3), (2, 4), (8, 9)])
    );
    assert_eq!(times(&got[1]), [(2, 5)]);
    let r = got[1].places[0].rect_norm;
    assert!(r.x < 0.1 && r.x + r.w > 0.19 && r.y < 0.6 && r.y + r.h > 0.62);
}

#[test]
fn boxes_beyond_the_limit_join_their_neighbours() {
    let p = ProjectV1::new_recording(
        "p".into(),
        "t".into(),
        "now".into(),
        "0".into(),
        ClockKind::MachHost,
    );
    let lim = Limits {
        rec_len_ns: 10 * S,
        ..Default::default()
    };
    let item = |i: usize| Redaction {
        id: format!("r{i}"),
        start_rec_ns: 0,
        end_rec_ns: 5 * S,
        rect_norm: RectNorm {
            x: 0.1,
            y: 0.05 * (i * i) as f64 / 12.0,
            w: 0.2,
            h: 0.01,
        },
        style: RedactStyle::Pixelate,
        extra: Extra::new(),
    };
    let items: Vec<_> = (0..12).map(item).collect();
    let op = EditOp::AddRedactions {
        items: items.clone(),
    };
    let d = apply(&Doc::of(&p), &op, &lim).expect("add");
    assert_eq!(d.redactions.len(), MAX_REDACTIONS);
    for i in &items {
        let hidden = |r: &Redaction| {
            let u = union(r.rect_norm, i.rect_norm);
            (area(u) - area(r.rect_norm)).abs() < 1e-9
        };
        assert!(d.redactions.iter().any(hidden), "{} is covered", i.id);
    }
    let late = |i: usize| Redaction {
        start_rec_ns: 5 * S,
        end_rec_ns: 9 * S,
        ..item(i)
    };
    let mut p4 = p.clone();
    p4.redactions = (0..4).map(late).collect();
    let long = |i: usize| Redaction {
        id: format!("new{i}"),
        end_rec_ns: 10 * S,
        ..item(i)
    };
    let op = EditOp::AddRedactions {
        items: (4..9).map(long).collect(),
    };
    let d = apply(&Doc::of(&p4), &op, &lim).expect("boxes already there start later");
    assert_eq!(d.redactions.len(), MAX_REDACTIONS);
    let brief = |start, end| Redaction {
        start_rec_ns: start,
        end_rec_ns: end,
        ..item(1)
    };
    for (start, end, want) in [
        (S, S + 10_000, (S, S + 100_000_000)),
        (10 * S - 10_000, 10 * S, (10 * S - 100_000_000, 10 * S)),
    ] {
        let op = EditOp::AddRedactions {
            items: vec![brief(start, end)],
        };
        let d = apply(&Doc::of(&p), &op, &lim).expect("a short one is widened");
        assert_eq!(
            (d.redactions[0].start_rec_ns, d.redactions[0].end_rec_ns),
            want
        );
    }
    let one = EditOp::AddRedactions {
        items: vec![item(20)],
    };
    assert!(apply(&d, &one, &lim).is_err());
}
