//! The search for private text, with a stand-in for the text reader.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{MS, SegSpec, TempDir, every, identify, project, write_segments};
use sc_core::edit::Doc;
use sc_core::project::{Clip, RectNorm, Speed};
use sc_core::sensitive::{TextLine, TextWord};
use sc_decode::sensitive::scan;
use sc_platform::synthetic::SctrkDecoder;
use sc_platform::{FrameBuffer, Result, TextReader};

/// Shows an email address in source 1 between 1 s and 2 s, and another in all of source 2.
struct Stand(AtomicUsize);

impl TextReader for Stand {
    fn read(&self, f: &FrameBuffer) -> Result<Vec<TextLine>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let (seg, ms) = identify(f);
        let text = match seg {
            1 if (1_000..2_000).contains(&ms) => "ana@example.org",
            2 => "bob@example.org",
            _ => return Ok(vec![]),
        };
        let rect = RectNorm {
            x: 0.5,
            y: 0.5,
            w: 0.25,
            h: 0.05,
        };
        let text = text.into();
        Ok(vec![vec![TextWord { text, rect }]])
    }
}

fn clip(a: i64, b: i64) -> Clip {
    Clip {
        id: format!("{a}"),
        src_in_rec_ns: a * MS,
        src_out_rec_ns: b * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        extra: Default::default(),
    }
}

#[test]
fn it_looks_only_at_what_the_video_shows_and_at_each_source_by_itself() {
    let dir = TempDir::new("sensitive");
    let mut p = project();
    let specs = [
        SegSpec::new(1, 0, 3_200, every(100, 0, 3_200)),
        SegSpec::new(2, 3_200, 6_000, every(100, 0, 2_800)),
    ];
    write_segments(dir.path(), &mut p, &specs);
    p.edl.clips = vec![clip(3_000, 4_000), clip(0, 2_500)];
    let doc = Doc::of(&p);
    let reader = Stand(AtomicUsize::new(0));
    let mut heard = Vec::new();
    let found = scan(
        &p,
        &doc,
        dir.path(),
        Arc::new(SctrkDecoder),
        &reader,
        &mut |f| {
            heard.push(f);
            true
        },
    )
    .expect("scan")
    .expect("not stopped");
    let seen: Vec<_> = found
        .iter()
        .map(|s| {
            let at = |p: &sc_core::sensitive::Place| (p.start_rec_ns / MS, p.end_rec_ns / MS);
            (&*s.text, s.places.iter().map(at).collect::<Vec<_>>())
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("ana@example.org", vec![(500, 2_000)]),
            ("bob@example.org", vec![(3_200, 4_000)]),
        ]
    );
    assert!(heard.is_sorted() && heard.last() == Some(&1.0), "{heard:?}");

    let stopped = scan(
        &p,
        &doc,
        dir.path(),
        Arc::new(SctrkDecoder),
        &reader,
        &mut |f| f < 0.5,
    );
    assert_eq!(stopped, Ok(None));
}
