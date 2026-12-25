//! Looks through a recording's screen for text that looks private (ADR-113).

use std::path::Path;
use std::sync::Arc;

use sc_core::edit::Doc;
use sc_core::project::{ProjectV1, RectNorm};
use sc_core::sensitive::{Follow, Suggestion, TextLine, TextWord};
use sc_platform::{Decoder, FrameBuffer, TextReader};

use crate::{SegmentFrame, SegmentFrameSource};

const STEP_NS: i64 = 500_000_000;
const CELLS: (usize, usize) = (96, 54);
/// How far a cell's mean brightness moves before the picture counts as changed, in 1/16 levels.
const CHANGED: u32 = 24;

/// The recorded times the video shows the screen at, in order and without overlaps.
fn shown(doc: &Doc) -> Vec<(i64, i64)> {
    let mut spans: Vec<(i64, i64)> = doc
        .edl
        .clips
        .iter()
        .filter(|c| !c.hidden && c.src_out_rec_ns > c.src_in_rec_ns)
        .map(|c| (c.src_in_rec_ns, c.src_out_rec_ns))
        .collect();
    spans.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (a, b) in spans {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// What was found, in the order it shows. `keep_on` hears how far it is, 0 to 1, and stops the
/// search by returning false; the answer is then `None`.
pub fn scan(
    project: &ProjectV1,
    doc: &Doc,
    dir: &Path,
    decoder: Arc<dyn Decoder>,
    reader: &dyn TextReader,
    keep_on: &mut dyn FnMut(f64) -> bool,
) -> Result<Option<Vec<Suggestion>>, String> {
    let spans = shown(doc);
    let total: i64 = spans.iter().map(|(a, b)| b - a).sum();
    let open = || SegmentFrameSource::open(project, dir, decoder.clone());
    let mut frames = open().map_err(|e| e.to_string())?;
    let mut follow = Follow::default();
    let mut end = 0;
    let mut done = 0;
    for (a, b) in spans {
        follow.cut(end);
        end = b;
        let mut last: Option<(String, Vec<u32>)> = None;
        let mut t = a;
        while t < b {
            if !keep_on((done + t - a) as f64 / total.max(1) as f64) {
                return Ok(None);
            }
            // iOS ends the decoders of an app that was in the background.
            let shown = frames.frame_at(t).or_else(|_| {
                frames = open()?;
                frames.frame_at(t)
            });
            if let Some(f) = shown.map_err(|e| e.to_string())? {
                let look = brightness(&f.frame)?;
                let source_changed = last.as_ref().is_some_and(|(s, _)| *s != f.segment_id);
                if source_changed {
                    let from = project
                        .recording
                        .screen
                        .segments
                        .iter()
                        .find(|s| s.id == f.segment_id)
                        .map_or(t, |s| s.start_rec_ns);
                    follow.cut(from);
                    follow.same(from);
                }
                let same = !source_changed
                    && last.as_ref().is_some_and(|(_, l)| {
                        l.iter().zip(&look).all(|(a, b)| a.abs_diff(*b) < CHANGED)
                    });
                if same {
                    follow.same(t);
                } else {
                    let lines = reader.read(&f.frame).map_err(|e| e.to_string())?;
                    follow.saw(t, &on_content(lines, &f));
                    last = Some((f.segment_id, look));
                }
            }
            t += STEP_NS;
        }
        done += b - a;
    }
    keep_on(1.0);
    Ok(Some(follow.finish(end)))
}

fn brightness(f: &FrameBuffer) -> Result<Vec<u32>, String> {
    let (cols, rows) = CELLS;
    let mut sum = vec![(0u32, 0u32); cols * rows];
    f.0.with_nv12(&mut |v| {
        let (w, h) = (v.size.w as usize, v.size.h as usize);
        for y in (0..h).step_by(2) {
            let row = &v.y[y * v.y_stride..][..w];
            let first = y * rows / h * cols;
            for (x, p) in row.iter().enumerate().step_by(2) {
                let c = &mut sum[first + x * cols / w];
                *c = (c.0 + u32::from(*p), c.1 + 1);
            }
        }
    })
    .map_err(|e| e.to_string())?;
    Ok(sum.iter().map(|(s, n)| s * 16 / n.max(&1)).collect())
}

/// Moves what was read from fractions of the frame to fractions of the picture inside it, where a
/// blur box is measured.
fn on_content(lines: Vec<TextLine>, f: &SegmentFrame) -> Vec<TextLine> {
    let (fw, fh) = (f64::from(f.frame_px.w), f64::from(f.frame_px.h));
    let c = f.content_px;
    let (cw, ch) = (f64::from(c.w.max(1)), f64::from(c.h.max(1)));
    let moved = |w: TextWord| {
        let r = w.rect;
        let (x, y) = (
            (r.x * fw - f64::from(c.x)) / cw,
            (r.y * fh - f64::from(c.y)) / ch,
        );
        let rect = RectNorm {
            x,
            y,
            w: r.w * fw / cw,
            h: r.h * fh / ch,
        };
        let inside = x < 1.0 && y < 1.0 && x + rect.w > 0.0 && y + rect.h > 0.0;
        inside.then_some(TextWord { rect, ..w })
    };
    lines
        .into_iter()
        .map(|l| l.into_iter().filter_map(moved).collect())
        .collect()
}
