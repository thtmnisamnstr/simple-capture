//! What TikTok, YouTube Shorts and Instagram Reels put over a vertical video (ADR-120): the names,
//! captions and buttons at its edges. Shown over the preview as a guide, never in the video.

use crate::project::RectNorm;

/// An app and what it covers of a 1080×1920 video, from its own advertising templates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    top: u32,
    left: u32,
    right: u32,
    bottom: u32,
    /// The column of buttons at the right: its width, and where it starts.
    buttons: Option<(u32, u32)>,
}

const W: u32 = 1080;
const H: u32 = 1920;

pub const APPS: [App; 3] = [
    App {
        id: "tiktok",
        name: "TikTok",
        top: 240,
        left: 120,
        right: 120,
        bottom: 660,
        buttons: Some((300, 840)),
    },
    App {
        id: "reels",
        name: "Instagram Reels",
        top: 269,
        left: 65,
        right: 65,
        bottom: 672,
        buttons: None,
    },
    App {
        id: "shorts",
        name: "YouTube Shorts",
        top: 288,
        left: 48,
        right: 192,
        bottom: 672,
        buttons: None,
    },
];

impl App {
    /// The covered parts as fractions of the video; they don't overlap.
    pub fn covered(&self) -> Vec<RectNorm> {
        let below = H - self.bottom;
        let mut px = vec![
            (0, 0, W, self.top),
            (0, below, W, self.bottom),
            (0, self.top, self.left, below - self.top),
        ];
        match self.buttons {
            Some((w, from)) => {
                px.push((W - self.right, self.top, self.right, from - self.top));
                px.push((W - w, from, w, below - from));
            }
            None => px.push((W - self.right, self.top, self.right, below - self.top)),
        }
        px.into_iter()
            .map(|(x, y, w, h)| RectNorm {
                x: f64::from(x) / f64::from(W),
                y: f64::from(y) / f64::from(H),
                w: f64::from(w) / f64::from(W),
                h: f64::from(h) / f64::from(H),
            })
            .collect()
    }
}

/// `[{id, name, covered}]` for the editors.
pub fn list() -> serde_json::Value {
    let one = |a: &App| serde_json::json!({ "id": a.id, "name": a.name, "covered": a.covered() });
    APPS.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_captions_stay_clear_of_every_app() {
        let (x0, x1, y0, y1) = (
            120.0 / 1080.0,
            780.0 / 1080.0,
            840.0 / 1920.0,
            1248.0 / 1920.0,
        );
        for a in APPS {
            for r in a.covered() {
                let apart = r.x + r.w <= x0 + 1e-9
                    || x1 <= r.x + 1e-9
                    || r.y + r.h <= y0 + 1e-9
                    || y1 <= r.y + 1e-9;
                assert!(apart, "{} covers the captions: {r:?}", a.name);
            }
        }
    }

    #[test]
    fn covered_parts_fill_the_edges_once() {
        for a in APPS {
            let parts = a.covered();
            let at = |x: f64, y: f64| {
                let inside = |r: &&RectNorm| r.x <= x && x < r.x + r.w && r.y <= y && y < r.y + r.h;
                parts.iter().filter(inside).count()
            };
            assert_eq!(at(0.5, 0.5), 0, "{}: the middle is free", a.name);
            for i in 0..100 {
                let v = (f64::from(i) + 0.5) / 100.0;
                for (x, y) in [(v, 0.001), (v, 0.999), (0.001, v), (0.999, v)] {
                    assert_eq!(at(x, y), 1, "{} at {x}, {y}", a.name);
                }
            }
        }
    }
}
