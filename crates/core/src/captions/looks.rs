//! How captions look (ADR-132): some come with the app, and any caption's own can become the look
//! of all of them. The one in use is in the output's `captions` entry, so captions made again
//! keep it.

use sc_geometry::PointF;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Limits, OutputCaptions, caption_style};
use crate::project::{
    Extra, Output, Rgba, SpokenKind, SpokenWord, TextBackground, TextBackgroundKind, TextFill,
    TextGlow, TextItem, TextOutline, TextShadow, TextStyle,
};

const KEY: &str = "look";
const OWN: &str = "own";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptionLook {
    /// `own` for one taken from a caption.
    pub id: String,
    pub style: TextStyle,
    /// Each word appears when it is said.
    pub reveals: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for CaptionLook {
    fn default() -> CaptionLook {
        CaptionLook::new("classic", caption_style(), true)
    }
}

const WHITE: Rgba = Rgba([1.0, 1.0, 1.0, 1.0]);
const BLACK: Rgba = Rgba([0.0, 0.0, 0.0, 1.0]);
const YELLOW: Rgba = Rgba([1.0, 0.84, 0.04, 1.0]);

fn spoken(kind: SpokenKind, color: Rgba, ink: Option<Rgba>) -> Option<SpokenWord> {
    Some(SpokenWord {
        kind,
        color,
        ink,
        extra: Extra::new(),
    })
}

fn outline(width_1080: f64) -> Option<TextOutline> {
    Some(TextOutline {
        width_1080,
        color: BLACK,
        extra: Extra::new(),
    })
}

fn shadow() -> Option<TextShadow> {
    Some(TextShadow {
        blur_1080: 6.0,
        offset_1080: PointF { x: 0.0, y: 3.0 },
        color: Rgba([0.0, 0.0, 0.0, 0.55]),
        extra: Extra::new(),
    })
}

impl CaptionLook {
    fn new(id: &str, style: TextStyle, reveals: bool) -> CaptionLook {
        CaptionLook {
            id: id.into(),
            style,
            reveals,
            extra: Extra::new(),
        }
    }

    /// Their names and the looks, in the order they are offered.
    pub fn all() -> Vec<(&'static str, CaptionLook)> {
        let bold = |size_1080: f64| TextStyle {
            size_1080,
            weight: 800,
            line_height: 1.15,
            ..TextStyle::default()
        };
        let montserrat = |size_1080: f64| TextStyle {
            font_family: "Montserrat".into(),
            weight: 900,
            ..bold(size_1080)
        };
        let look = CaptionLook::new;
        vec![
            ("Classic", CaptionLook::default()),
            (
                "Clean",
                look(
                    "clean",
                    TextStyle {
                        weight: 600,
                        shadow: shadow(),
                        ..bold(56.0)
                    },
                    false,
                ),
            ),
            (
                "Highlight",
                look(
                    "highlight",
                    TextStyle {
                        outline: outline(5.0),
                        spoken: spoken(SpokenKind::Color, YELLOW, None),
                        ..montserrat(64.0)
                    },
                    false,
                ),
            ),
            (
                "Block",
                look(
                    "block",
                    TextStyle {
                        shadow: shadow(),
                        spoken: spoken(SpokenKind::Box, Rgba([0.37, 0.36, 0.9, 1.0]), Some(WHITE)),
                        ..bold(64.0)
                    },
                    false,
                ),
            ),
            (
                "Karaoke",
                look(
                    "karaoke",
                    TextStyle {
                        fill: TextFill::Solid(Rgba([1.0, 1.0, 1.0, 0.55])),
                        shadow: shadow(),
                        spoken: spoken(SpokenKind::Said, WHITE, None),
                        ..bold(64.0)
                    },
                    false,
                ),
            ),
            (
                "Pop",
                look(
                    "pop",
                    TextStyle {
                        uppercase: true,
                        outline: outline(6.0),
                        spoken: spoken(SpokenKind::Grow, Rgba([0.2, 0.95, 0.4, 1.0]), None),
                        ..montserrat(68.0)
                    },
                    false,
                ),
            ),
            (
                "One Word",
                look(
                    "one-word",
                    TextStyle {
                        font_family: "Bebas Neue".into(),
                        weight: 400,
                        uppercase: true,
                        outline: outline(5.0),
                        spoken: spoken(SpokenKind::Alone, WHITE, None),
                        ..bold(150.0)
                    },
                    false,
                ),
            ),
            (
                "Note",
                look(
                    "note",
                    TextStyle {
                        fill: TextFill::Solid(BLACK),
                        background: Some(TextBackground {
                            kind: TextBackgroundKind::Merged,
                            color: WHITE,
                            radius_1080: 16.0,
                            padding_1080: PointF { x: 22.0, y: 6.0 },
                            extra: Extra::new(),
                        }),
                        spoken: spoken(SpokenKind::Color, Rgba([0.93, 0.16, 0.36, 1.0]), None),
                        ..bold(56.0)
                    },
                    false,
                ),
            ),
            (
                "Neon",
                look(
                    "neon",
                    TextStyle {
                        font_family: "Tilt Neon".into(),
                        weight: 400,
                        glow: Some(TextGlow {
                            radius_1080: 12.0,
                            color: Rgba([1.0, 0.36, 0.85, 1.0]),
                            extra: Extra::new(),
                        }),
                        spoken: spoken(SpokenKind::Color, Rgba([0.35, 0.95, 1.0, 1.0]), None),
                        ..bold(68.0)
                    },
                    false,
                ),
            ),
        ]
    }

    pub fn by_id(id: &str) -> Option<CaptionLook> {
        let mut all = CaptionLook::all().into_iter().map(|(_, l)| l);
        all.find(|l| l.id == id)
    }

    pub fn of_item(item: &TextItem) -> CaptionLook {
        let reveals = item.anim.in_.as_ref().is_some_and(|a| a.kind == "words");
        CaptionLook::new(OWN, item.style.clone(), reveals)
    }

    /// The one `output`'s captions have.
    pub fn read(output: &Output) -> CaptionLook {
        let stored = OutputCaptions::read(output)
            .and_then(|c| serde_json::from_value(c.extra.get(KEY)?.clone()).ok());
        stored.unwrap_or_default()
    }

    pub(super) fn write(&self, marker: &mut OutputCaptions) {
        if *self == CaptionLook::default() {
            marker.extra.remove(KEY);
        } else {
            marker.extra.insert(KEY.into(), super::to_value(self));
        }
    }

    /// As long a line as `lim` allows for text of the usual size.
    pub(super) fn limits(&self, lim: Limits) -> Limits {
        let k = caption_style().size_1080 / self.style.size_1080.max(1.0);
        let one = matches!(&self.style.spoken, Some(s) if s.kind == SpokenKind::Alone);
        let chars = lim.max_chars as f64 * if one { 1.0 } else { k.min(1.0) };
        Limits {
            max_chars: (chars.round() as usize).max(8),
            ..lim
        }
    }
}

/// What the apps offer: `[{ id, name, style, reveals }]`.
pub fn looks() -> Value {
    let all = CaptionLook::all().into_iter();
    all.map(|(name, l)| json!({ "id": l.id, "name": name, "style": l.style, "reveals": l.reveals }))
        .collect()
}
