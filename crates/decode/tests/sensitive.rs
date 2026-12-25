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
use sc_platform::{DecodedFrame, Decoder, Error, FrameBuffer, Result, TextReader, VideoReader};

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

/// What iOS does to an app in the background: the readers open then never work again.
#[derive(Default)]
struct Losing(Arc<AtomicUsize>);

struct Lost(Box<dyn VideoReader>, Arc<AtomicUsize>, usize);

impl VideoReader for Lost {
    fn size(&self) -> sc_geometry::SizePx {
        self.0.size()
    }
    fn next_frame(&mut self) -> Result<Option<DecodedFrame>> {
        if self.1.load(Ordering::SeqCst) != self.2 {
            return Err(Error::Other("the decoder is gone".into()));
        }
        self.0.next_frame()
    }
}

impl Decoder for Losing {
    fn open_video(&self, path: &std::path::Path) -> Result<Box<dyn VideoReader>> {
        self.open_video_at(path, 0)
    }
    fn open_video_at(&self, path: &std::path::Path, from: i64) -> Result<Box<dyn VideoReader>> {
        let now = self.0.load(Ordering::SeqCst);
        let r = SctrkDecoder.open_video_at(path, from)?;
        Ok(Box::new(Lost(r, self.0.clone(), now)))
    }
    fn open_audio(
        &self,
        path: &std::path::Path,
        rate: u32,
        channels: u16,
    ) -> sc_platform::Result<Box<dyn sc_platform::AudioReader>> {
        SctrkDecoder.open_audio(path, rate, channels)
    }
    fn probe(&self, path: &std::path::Path) -> sc_platform::Result<sc_platform::TrackProbe> {
        SctrkDecoder.probe(path)
    }
}

#[test]
fn it_goes_on_after_the_decoder_was_taken_away() {
    let dir = TempDir::new("sensitive-lost");
    let mut p = project();
    let spec = SegSpec::new(1, 0, 3_200, every(100, 0, 3_200));
    write_segments(dir.path(), &mut p, &[spec]);
    p.edl.clips = vec![clip(0, 3_000)];
    let doc = Doc::of(&p);
    let run = |lose: bool| {
        let losing = Losing::default();
        let gone = losing.0.clone();
        let reader = Stand(AtomicUsize::new(0));
        scan(&p, &doc, dir.path(), Arc::new(losing), &reader, &mut |f| {
            if lose && f > 0.4 {
                gone.store(1, Ordering::SeqCst);
            }
            true
        })
    };
    let whole = run(false);
    assert_eq!(
        whole.as_ref().map(|f| f.as_ref().map(Vec::len)),
        Ok(Some(1))
    );
    assert_eq!(run(true), whole);
}
