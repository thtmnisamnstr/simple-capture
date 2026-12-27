//! Where an export is going (ADR-120): settings that suit each place, and what the place's own
//! published limits say about a video. The limits were read on 2026-12-26; they inform, and never
//! stop an export, because an app without a network connection can't know when one changes.

use sc_geometry::{Aspect, SizePx};
use serde_json::{Value, json};

use crate::settings::{ExportSettings, Format, Quality, SizeChoice};

#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub id: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    settings: fn(&mut ExportSettings),
}

const S: i64 = 1_000_000_000;
const MIN: i64 = 60 * S;

fn vertical(st: &mut ExportSettings) {
    st.quality = Quality::High;
    st.frame = Some(Aspect::R9x16);
    st.size = SizeChoice::Long(1920);
    st.upscale = true;
    st.fps = 60;
}

pub const PLACES: [Place; 7] = [
    Place {
        id: "tiktok",
        name: "TikTok",
        hint: "Vertical 1080 × 1920 MP4, high quality, your recording's frame rate up to 60",
        settings: |st| {
            vertical(st);
            st.audio_kbps = Some(192);
        },
    },
    Place {
        id: "reels",
        name: "Instagram Reels",
        hint: "Vertical 1080 × 1920 MP4 within Instagram's limits: 25 Mbps video, 128 kbps sound",
        settings: |st| {
            vertical(st);
            st.audio_kbps = Some(128);
            // With the second an encoder may keep in hand, 25 Mbps even for a 3-second reel.
            st.max_kbps = Some(18_000);
        },
    },
    Place {
        id: "shorts",
        name: "YouTube Shorts",
        hint: "Vertical 1080 × 1920 MP4, high quality, your recording's frame rate up to 60",
        settings: |st| {
            vertical(st);
            st.audio_kbps = Some(384);
        },
    },
    Place {
        id: "youtube",
        name: "YouTube",
        hint: "MP4 at full size (up to 4K), high quality, your recording's frame rate up to 60",
        settings: |st| {
            st.quality = Quality::High;
            st.fps = 60;
            st.audio_kbps = Some(384);
        },
    },
    Place {
        id: "email",
        name: "Email",
        hint: "MP4 under 18 MB, so it attaches in Gmail and Outlook (their 25 MB limit counts encoding overhead)",
        settings: |st| {
            st.quality = Quality::TargetSize { mb: 18.0 };
            st.size = SizeChoice::Class(1080);
        },
    },
    Place {
        id: "slack",
        name: "Slack & Teams",
        hint: "MP4 at 1080p, compact, plays inline in chat",
        settings: |st| {
            st.quality = Quality::Small;
            st.size = SizeChoice::Class(1080);
        },
    },
    Place {
        id: "gif",
        name: "GIF",
        hint: "For docs and chat: 15 fps, 960 wide, loops forever",
        settings: |st| *st = ExportSettings::for_format(Format::Gif),
    },
];

impl Place {
    pub fn find(id: &str) -> Option<&'static Place> {
        PLACES.iter().find(|p| p.id == id)
    }

    pub fn settings(&self) -> ExportSettings {
        let mut st = ExportSettings::for_format(Format::Mp4);
        (self.settings)(&mut st);
        st.made_for = Some(self.id.into());
        st
    }
}

/// `[{id, name, hint, settings}]` for the export sheets.
pub fn list() -> Value {
    let one =
        |p: &Place| json!({ "id": p.id, "name": p.name, "hint": p.hint, "settings": p.settings() });
    PLACES.iter().map(one).collect()
}

fn clock(ns: i64) -> String {
    let s = ns / S;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// What to know before posting a video of this shape, rate and length to the place it is for.
pub fn notes(st: &ExportSettings, canvas: SizePx, fps: u32, duration_ns: i64) -> Vec<String> {
    let mut out = Vec::new();
    let len = clock(duration_ns);
    let (wide, tall) = (canvas.w > canvas.h, canvas.w * 16 == canvas.h * 9);
    let place = st.made_for.as_deref().unwrap_or_default();
    if matches!(place, "tiktok" | "reels") && !tall {
        let name = Place::find(place).map_or("", |p| p.name);
        out.push(format!("{name} fills the phone only with a 9:16 video."));
    }
    match place {
        "tiktok" if duration_ns > 10 * MIN => out.push(format!(
            "TikTok's published limit is 10 minutes; this video is {len}."
        )),
        "reels" if duration_ns > 15 * MIN => out.push(format!(
            "Instagram's published limit is 15 minutes; this video is {len}."
        )),
        "reels" if duration_ns > 3 * MIN => out.push(format!(
            "Instagram doesn't recommend reels over 3 minutes to new people; this one is {len}."
        )),
        "reels" if duration_ns < 3 * S => {
            out.push("Instagram asks for at least 3 seconds.".into());
        }
        "shorts" if wide => out.push(
            "Shorts are vertical or square, so YouTube shows this as a regular video.".into(),
        ),
        "shorts" if duration_ns > 3 * MIN => out.push(format!(
            "Shorts are up to 3 minutes. YouTube shows this one, {len}, as a regular video."
        )),
        "youtube" if !wide && duration_ns <= 3 * MIN => out.push(
            "YouTube shows this as a Short, because it isn't wide and lasts 3 minutes or less."
                .into(),
        ),
        "youtube" if duration_ns > 15 * MIN => out.push(format!(
            "This video is {len}. YouTube takes more than 15 minutes only from verified accounts."
        )),
        _ => {}
    }
    if matches!(place, "tiktok" | "reels") && fps < 23 {
        out.push(format!(
            "It asks for 23 to 60 frames per second; this has {fps}."
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TALL: SizePx = SizePx { w: 1080, h: 1920 };
    const WIDE: SizePx = SizePx { w: 1920, h: 1080 };

    fn said(id: &str, canvas: SizePx, fps: u32, ns: i64) -> String {
        let st = Place::find(id).expect(id).settings();
        notes(&st, canvas, fps, ns).join(" ")
    }

    #[test]
    fn every_place_names_itself_and_survives_a_round_trip() {
        for p in PLACES {
            let st = p.settings();
            assert_eq!(st.made_for.as_deref(), Some(p.id));
            assert_eq!(st, st.clone().normalized(), "{}", p.id);
            let back: ExportSettings =
                serde_json::from_value(serde_json::to_value(&st).expect("json")).expect("back");
            assert_eq!(back, st);
        }
    }

    #[test]
    fn the_vertical_places_always_ask_for_1080_by_1920() {
        for id in ["tiktok", "reels", "shorts"] {
            let st = Place::find(id).expect(id).settings();
            assert_eq!(
                (st.frame, st.size, st.upscale, st.fps),
                (Some(Aspect::R9x16), SizeChoice::Long(1920), true, 60)
            );
        }
        assert_eq!(
            Place::find("youtube").expect("youtube").settings().frame,
            None
        );
    }

    #[test]
    fn a_video_within_the_limits_gets_no_note() {
        for id in ["tiktok", "reels", "shorts"] {
            assert_eq!(said(id, TALL, 60, 3 * MIN), "", "{id}");
        }
        assert_eq!(said("youtube", WIDE, 60, 15 * MIN), "");
        assert_eq!(said("email", TALL, 15, 60 * MIN), "");
    }

    #[test]
    fn each_limit_is_said_just_past_it() {
        assert!(said("tiktok", TALL, 60, 10 * MIN + S).contains("10 minutes; this video is 10:01"));
        assert!(said("reels", TALL, 60, 3 * MIN + S).contains("new people; this one is 3:01"));
        assert!(said("reels", TALL, 60, 15 * MIN + S).contains("15 minutes; this video is 15:01"));
        assert!(said("reels", TALL, 60, 2 * S).contains("at least 3 seconds"));
        assert!(said("shorts", TALL, 60, 3 * MIN + S).contains("this one, 3:01"));
        assert!(said("youtube", WIDE, 60, 61 * MIN).contains("1:01:00"));
        assert!(said("tiktok", TALL, 15, MIN).contains("this has 15"));
    }

    #[test]
    fn the_shape_is_said_when_it_changes_what_the_place_does() {
        assert!(said("shorts", WIDE, 60, MIN).contains("regular video"));
        assert!(said("youtube", TALL, 60, MIN).contains("as a Short"));
        assert_eq!(said("youtube", TALL, 60, 4 * MIN), "");
        assert!(said("tiktok", WIDE, 60, MIN).contains("9:16"));
    }
}
