//! Green screen (ADR-128): what is taken out of a picture of a person, and what shows there.

use serde::{Deserialize, Serialize};

use crate::project::{Extra, Rgba, is_project_relative};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cutout {
    /// [`Cutout::PERSON`] keeps the people, [`Cutout::COLOR`] takes `color` out; a later
    /// version's is kept and not done.
    pub by: String,
    /// The wall's colour.
    #[serde(default = "green")]
    pub color: Rgba,
    /// How far from `color` still goes, 0 to 1.
    #[serde(default = "Cutout::start_reach")]
    pub reach: f64,
    /// How softly what stays ends, 0 to 1.
    #[serde(default = "Cutout::start_soft")]
    pub soft: f64,
    #[serde(default)]
    pub behind: Behind,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Behind {
    /// Whatever the picture lies over: the screen under a camera, the canvas's background under a
    /// clip.
    #[default]
    Nothing,
    /// The picture itself, out of focus, by `amount` (0 to 1).
    Blur {
        amount: f64,
    },
    Color {
        color: Rgba,
    },
    /// A picture in the project's `assets/`, filling the frame.
    Picture {
        file: String,
    },
    /// A later version's: kept, and drawn like `Nothing`.
    #[serde(untagged)]
    Other(serde_json::Value),
}

fn green() -> Rgba {
    Rgba([0.0, 0.69, 0.25, 1.0])
}

impl Cutout {
    pub const PERSON: &str = "person";
    pub const COLOR: &str = "color";

    fn start_reach() -> f64 {
        0.25
    }

    fn start_soft() -> f64 {
        0.15
    }

    pub fn new(by: &str, behind: Behind) -> Cutout {
        Cutout {
            by: by.into(),
            color: green(),
            reach: Self::start_reach(),
            soft: Self::start_soft(),
            behind,
            extra: Extra::new(),
        }
    }

    pub fn checked(&self) -> Cutout {
        let within = |v: f64, or: f64| {
            if v.is_finite() { v.clamp(0.0, 1.0) } else { or }
        };
        let behind = match &self.behind {
            Behind::Blur { amount } => Behind::Blur {
                amount: within(*amount, 0.5),
            },
            Behind::Picture { file } if !is_project_relative(file) => Behind::Nothing,
            b => b.clone(),
        };
        Cutout {
            color: checked_color(self.color),
            reach: within(self.reach, Self::start_reach()),
            soft: within(self.soft, Self::start_soft()),
            behind,
            ..self.clone()
        }
    }

    /// The picture it needs from the project.
    pub fn file(&self) -> Option<&str> {
        match &self.behind {
            Behind::Picture { file } => Some(file),
            _ => None,
        }
    }
}

fn checked_color(c: Rgba) -> Rgba {
    Rgba(c.0.map(|v| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_cutout_reads_what_is_missing_and_keeps_what_it_does_not_know() {
        let c: Cutout = serde_json::from_value(json!({ "by": "person" })).expect("reads");
        assert_eq!(c, Cutout::new(Cutout::PERSON, Behind::Nothing));
        let v = json!({ "by": "depth", "color": [0.0, 0.0, 1.0, 1.0], "reach": 0.5, "soft": 0.1,
            "behind": { "kind": "video", "file": "x.mov" }, "near_m": 2 });
        let c: Cutout = serde_json::from_value(v.clone()).expect("reads");
        assert_eq!(serde_json::to_value(c.checked()).expect("writes"), v);
    }

    #[test]
    fn a_picture_outside_the_project_is_not_used() {
        let c = Cutout::new(
            Cutout::COLOR,
            Behind::Picture {
                file: "../../secret.png".into(),
            },
        );
        assert_eq!(c.checked().behind, Behind::Nothing);
    }
}
