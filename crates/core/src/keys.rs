//! The shortcuts pressed while recording (`keys.jsonl`), and the text that shows them.

use std::path::Path;

use serde_json::Value;

use crate::project::{
    Anim, Extra, Marker, ProjectV1, Rgba, TextBackground, TextBackgroundKind, TextItem,
};

pub const FILE_NAME: &str = "keys.jsonl";
const SHOWN_NS: i64 = 2_000_000_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    /// Command on a Mac, the Windows key elsewhere.
    pub meta: bool,
}

/// A key press worth showing. `keys` names physical keys as the app's own shortcuts do
/// (`Control+Shift+KeyS`); `shown` is what a viewer reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub keys: String,
    pub shown: String,
}

impl Shortcut {
    /// `None` for anything that could be typing. `typed` is the character on the key in the
    /// keyboard layout in use, with no modifier held.
    pub fn new(held: Held, code: &str, typed: Option<char>, mac: bool) -> Option<Shortcut> {
        let function = code
            .strip_prefix('F')
            .is_some_and(|n| n.parse::<u8>().is_ok());
        let command = held.control || held.meta || (!mac && held.alt);
        if !command && !function {
            return None;
        }
        let on = [
            (held.control, "Control", "⌃", "Ctrl"),
            (held.alt, "Alt", "⌥", "Alt"),
            (held.shift, "Shift", "⇧", "Shift"),
            (held.meta, "Super", "⌘", "Win"),
        ];
        let on = || on.iter().filter(|m| m.0);
        let name = name(code, typed, mac);
        Some(Shortcut {
            keys: on()
                .map(|m| m.1)
                .chain([code])
                .collect::<Vec<_>>()
                .join("+"),
            shown: if mac {
                on().map(|m| m.2).collect::<String>() + &name
            } else {
                on().map(|m| m.3)
                    .chain([&*name])
                    .collect::<Vec<_>>()
                    .join(" + ")
            },
        })
    }

    pub fn line(&self, t_rec_ns: i64) -> String {
        serde_json::json!({ "t": t_rec_ns, "k": self.keys, "s": self.shown }).to_string()
    }
}

fn name(code: &str, typed: Option<char>, mac: bool) -> String {
    let named = match code {
        "Enter" | "NumpadEnter" => ("↩", "Enter"),
        "Escape" => ("⎋", "Esc"),
        "Tab" => ("⇥", "Tab"),
        "Space" => ("Space", "Space"),
        "Backspace" => ("⌫", "Backspace"),
        "Delete" => ("⌦", "Del"),
        "PageUp" => ("⇞", "Page Up"),
        "PageDown" => ("⇟", "Page Down"),
        "Home" => ("↖", "Home"),
        "End" => ("↘", "End"),
        "ArrowUp" => ("↑", "↑"),
        "ArrowDown" => ("↓", "↓"),
        "ArrowLeft" => ("←", "←"),
        "ArrowRight" => ("→", "→"),
        _ => {
            let digit = code.strip_prefix("Digit").map(str::to_string);
            return match typed.filter(|_| digit.is_none()) {
                Some(c) if !c.is_control() && !c.is_whitespace() => c.to_uppercase().collect(),
                _ => digit.unwrap_or_else(|| code.strip_prefix("Key").unwrap_or(code).to_string()),
            };
        }
    };
    if mac { named.0 } else { named.1 }.to_string()
}

fn read(dir: &Path) -> Vec<(i64, Shortcut)> {
    let text = std::fs::read_to_string(dir.join(FILE_NAME)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let v: Value = serde_json::from_str(l).ok()?;
            Some((
                v["t"].as_i64()?,
                Shortcut {
                    keys: v["k"].as_str()?.to_string(),
                    shown: v["s"].as_str()?.to_string(),
                },
            ))
        })
        .collect()
}

fn item(start: i64, end: i64, shown: &str) -> TextItem {
    let mut t = TextItem::new(start, end, shown);
    t.style.size_1080 = 64.0;
    t.style.weight = 600;
    t.style.background = Some(TextBackground {
        kind: TextBackgroundKind::Merged,
        color: Rgba([0.11, 0.11, 0.12, 0.88]),
        radius_1080: 18.0,
        padding_1080: sc_geometry::PointF { x: 30.0, y: 14.0 },
        extra: Extra::new(),
    });
    t.transform.center_norm.y = 0.86;
    let fade = |duration_s| {
        Some(Anim {
            kind: "fade".into(),
            duration_s,
            easing: "ease_out".into(),
            extra: Extra::new(),
        })
    };
    t.anim.in_ = fade(0.12);
    t.anim.out = fade(0.2);
    t
}

/// One text per shortcut, up to two seconds long and never two at once. The same shortcut again
/// while it shows counts up (`⌘Z ×3`).
fn items(p: &ProjectV1, pressed: &[(i64, Shortcut)]) -> Vec<TextItem> {
    let marks: Vec<Marker> = pressed
        .iter()
        .enumerate()
        .map(|(i, (t, s))| Marker {
            id: format!("{i:08}"),
            t_rec_ns: *t,
            label: Some(s.shown.clone()),
            source_device_id: None,
            extra: Extra::new(),
        })
        .collect();
    let end = crate::edit::starts(&p.edl).last().copied().unwrap_or(0);
    let mut out: Vec<(TextItem, String, u32)> = Vec::new();
    for m in crate::edit::markers_on_timeline(&p.edl, &marks) {
        let shown = m.label.unwrap_or_default();
        let until = (m.tl_ns + SHOWN_NS).min(end);
        if until <= m.tl_ns {
            continue;
        }
        if let Some((last, was, n)) = out.last_mut()
            && last.end_tl_ns > m.tl_ns
        {
            if *was == shown {
                *n += 1;
                last.content = format!("{shown} ×{n}");
                last.end_tl_ns = until;
                continue;
            }
            last.end_tl_ns = m.tl_ns;
        }
        out.push((item(m.tl_ns, until, &shown), shown, 1));
    }
    out.into_iter()
        .map(|(t, ..)| t)
        .filter(|t| t.end_tl_ns > t.start_tl_ns)
        .collect()
}

/// Adds the shortcuts pressed during the new recording in `dir` to its text, except `own` (the
/// recorder's own, as [`Shortcut::keys`]): how many it added.
pub fn show_new(dir: &Path, own: &[String]) -> crate::Result<usize> {
    let mut pressed = read(dir);
    pressed.retain(|(_, s)| !own.contains(&s.keys));
    if pressed.is_empty() {
        return Ok(0);
    }
    let mut p = ProjectV1::load(dir)?;
    let made = items(&p, &pressed);
    let n = made.len();
    if n > 0 {
        p.text.extend(made);
        p.save(dir)?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests;
