//! How a picture looks (ADR-126): a filter and adjustments on top of it, all of it done when the
//! picture is drawn. The recorded files stay as they are.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::project::Extra;

/// Every amount is 0 for "as recorded".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// One of [`FILTERS`]; a later version's is kept and not shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// How much of the filter, 0 to 1.
    pub strength: f64,
    #[serde(flatten)]
    pub adjust: Adjust,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            filter: None,
            strength: 1.0,
            adjust: Adjust::default(),
            extra: Extra::new(),
        }
    }
}

/// From -1 to 1, except `fade` and `vignette`, which are from 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Adjust {
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub warmth: f64,
    pub tint: f64,
    pub highlights: f64,
    pub shadows: f64,
    pub fade: f64,
    pub vignette: f64,
}

impl Adjust {
    pub fn map(&self, f: impl Fn(f64) -> f64) -> Adjust {
        Adjust {
            brightness: f(self.brightness),
            contrast: f(self.contrast),
            saturation: f(self.saturation),
            warmth: f(self.warmth),
            tint: f(self.tint),
            highlights: f(self.highlights),
            shadows: f(self.shadows),
            fade: f(self.fade),
            vignette: f(self.vignette),
        }
    }

    fn checked(&self) -> Adjust {
        let a = self.map(|v| {
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        });
        Adjust {
            fade: a.fade.max(0.0),
            vignette: a.vignette.max(0.0),
            ..a
        }
    }
}

pub struct Filter {
    pub id: &'static str,
    pub name: &'static str,
    pub adjust: Adjust,
    /// Added to red, green and blue where the picture is dark, and where it is bright.
    pub dark: [f64; 3],
    pub bright: [f64; 3],
}

const NONE: Adjust = Adjust {
    brightness: 0.0,
    contrast: 0.0,
    saturation: 0.0,
    warmth: 0.0,
    tint: 0.0,
    highlights: 0.0,
    shadows: 0.0,
    fade: 0.0,
    vignette: 0.0,
};

const fn filter(id: &'static str, name: &'static str, adjust: Adjust) -> Filter {
    Filter {
        id,
        name,
        adjust,
        dark: [0.0; 3],
        bright: [0.0; 3],
    }
}

pub const FILTERS: [Filter; 14] = [
    filter(
        "vivid",
        "Vivid",
        Adjust {
            contrast: 0.22,
            saturation: 0.35,
            ..NONE
        },
    ),
    filter(
        "vivid_warm",
        "Vivid Warm",
        Adjust {
            contrast: 0.2,
            saturation: 0.3,
            warmth: 0.35,
            ..NONE
        },
    ),
    filter(
        "vivid_cool",
        "Vivid Cool",
        Adjust {
            contrast: 0.2,
            saturation: 0.3,
            warmth: -0.35,
            ..NONE
        },
    ),
    filter(
        "bright",
        "Bright",
        Adjust {
            brightness: 0.22,
            contrast: 0.05,
            saturation: 0.1,
            shadows: 0.35,
            ..NONE
        },
    ),
    filter(
        "soft",
        "Soft",
        Adjust {
            brightness: 0.1,
            contrast: -0.25,
            saturation: -0.08,
            warmth: 0.12,
            shadows: 0.25,
            ..NONE
        },
    ),
    filter(
        "golden",
        "Golden",
        Adjust {
            brightness: 0.06,
            contrast: 0.08,
            saturation: 0.12,
            warmth: 0.6,
            vignette: 0.15,
            ..NONE
        },
    ),
    Filter {
        dark: [-0.05, 0.01, 0.06],
        bright: [0.06, 0.01, -0.07],
        ..filter(
            "cinema",
            "Cinema",
            Adjust {
                contrast: 0.2,
                saturation: 0.05,
                vignette: 0.2,
                ..NONE
            },
        )
    },
    filter(
        "dramatic",
        "Dramatic",
        Adjust {
            contrast: 0.5,
            saturation: -0.25,
            highlights: -0.3,
            shadows: -0.15,
            vignette: 0.3,
            ..NONE
        },
    ),
    Filter {
        dark: [0.05, 0.02, 0.0],
        bright: [0.02, 0.0, -0.1],
        ..filter(
            "vintage",
            "Vintage",
            Adjust {
                contrast: -0.05,
                saturation: -0.3,
                warmth: 0.25,
                fade: 0.45,
                vignette: 0.3,
                ..NONE
            },
        )
    },
    filter(
        "faded",
        "Faded",
        Adjust {
            contrast: -0.15,
            saturation: -0.2,
            fade: 0.7,
            ..NONE
        },
    ),
    filter(
        "mono",
        "Mono",
        Adjust {
            saturation: -1.0,
            ..NONE
        },
    ),
    filter(
        "silver",
        "Silver",
        Adjust {
            brightness: 0.12,
            contrast: 0.12,
            saturation: -1.0,
            shadows: 0.25,
            ..NONE
        },
    ),
    filter(
        "noir",
        "Noir",
        Adjust {
            contrast: 0.7,
            saturation: -1.0,
            shadows: -0.25,
            vignette: 0.35,
            ..NONE
        },
    ),
    Filter {
        dark: [0.05, 0.02, -0.02],
        bright: [0.06, -0.01, -0.16],
        ..filter(
            "sepia",
            "Sepia",
            Adjust {
                contrast: 0.05,
                saturation: -1.0,
                fade: 0.2,
                ..NONE
            },
        )
    },
];

/// The filters as both interfaces list them.
pub fn filters() -> Value {
    FILTERS
        .iter()
        .map(|f| json!({ "id": f.id, "name": f.name }))
        .collect()
}

impl Look {
    pub fn is_off(&self) -> bool {
        self.adjust == NONE && (self.the_filter().is_none() || self.strength <= 0.0)
    }

    pub fn the_filter(&self) -> Option<&'static Filter> {
        let id = self.filter.as_deref()?;
        FILTERS.iter().find(|f| f.id == id)
    }

    /// With amounts that can be drawn; `None` for one that says nothing.
    pub fn checked(&self) -> Option<Look> {
        let look = Look {
            strength: if self.strength.is_finite() {
                self.strength.clamp(0.0, 1.0)
            } else {
                1.0
            },
            adjust: self.adjust.checked(),
            ..self.clone()
        };
        let says = look.filter.is_some() || look.adjust != NONE || !look.extra.is_empty();
        says.then_some(look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_keeps_what_it_does_not_know_and_reads_what_is_missing_as_zero() {
        let v = json!({ "filter": "from_later", "contrast": 0.5, "glow": 3 });
        let look: Look = serde_json::from_value(v).expect("reads");
        assert_eq!(look.adjust.contrast, 0.5);
        assert_eq!((look.strength, look.adjust.warmth), (1.0, 0.0));
        assert!(look.the_filter().is_none());
        let back = serde_json::to_value(look.checked().expect("says something")).expect("writes");
        assert_eq!(
            (&back["filter"], &back["glow"]),
            (&json!("from_later"), &json!(3))
        );
    }

    #[test]
    fn a_look_that_changes_nothing_is_not_kept() {
        assert_eq!(Look::default().checked(), None);
        let odd = Look {
            adjust: Adjust {
                fade: -4.0,
                contrast: f64::NAN,
                ..NONE
            },
            ..Look::default()
        };
        assert_eq!(odd.checked(), None);
        let much = Look {
            adjust: Adjust {
                contrast: 9.0,
                ..NONE
            },
            ..Look::default()
        };
        assert_eq!(much.checked().expect("kept").adjust.contrast, 1.0);
    }

    #[test]
    fn every_filter_has_its_own_name_and_does_something() {
        for (i, f) in FILTERS.iter().enumerate() {
            assert!(
                FILTERS[..i]
                    .iter()
                    .all(|o| o.id != f.id && o.name != f.name)
            );
            assert_eq!(f.adjust, f.adjust.checked(), "{}", f.id);
            assert!(f.adjust != NONE);
        }
    }
}
