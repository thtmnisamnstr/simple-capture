//! `uses` in project.json: what a project contains that a version may not know (ADR-103).

use serde_json::Value;

use crate::effects::Effects;
use crate::project::{CameraOverlay, ProjectV1, TrackKind};

pub const KEY: &str = "uses";

/// The `id`s this version can show. A version that adds something older ones would leave out lists
/// it here and writes `{"id", "name"}` to [`KEY`] while a project has it.
const KNOWN: [&str; 19] = [
    VOICE_OVER,
    EVEN_LOUDNESS,
    LESS_NOISE,
    SCREEN_ABOVE,
    POINTER,
    PICTURES,
    MUSIC,
    TRANSITIONS,
    FADES,
    JOINED,
    REVERSED,
    RAMPS,
    CROP,
    LOOKS,
    CUTOUT,
    FILMS,
    MOTION,
    VOICE_EFFECTS,
    SPOKEN,
];
const VOICE_OVER: &str = "voice-over";
const EVEN_LOUDNESS: &str = "even-loudness";
const LESS_NOISE: &str = "less-noise";
const SCREEN_ABOVE: &str = "screen-above-camera";
const POINTER: &str = "pointer";
const PICTURES: &str = "pictures";
const MUSIC: &str = "music";
const TRANSITIONS: &str = "transitions";
const FADES: &str = "fades";
const JOINED: &str = "joined-recordings";
const REVERSED: &str = "reversed-clips";
const RAMPS: &str = "speed-ramps";
const CROP: &str = "crop";
const LOOKS: &str = "filters";
const CUTOUT: &str = "cutout";
const FILMS: &str = "videos-on-top";
const MOTION: &str = "motion";
const VOICE_EFFECTS: &str = "voice-effects";
const SPOKEN: &str = "spoken-words";

/// Brings the entries this version writes up to date with what is in `p`.
pub(crate) fn refresh(p: &mut ProjectV1) {
    let canvas = &p.output.canvas;
    let shape = canvas.aspect.ratio().unwrap_or(canvas.ratio);
    let screen_above = canvas.screen_above.is_some()
        && shape.den > shape.num
        && !p.camera_layout.overlays.is_empty();
    let pointer = crate::pointer::is_apart(p) && p.pointer.shown;
    let sound = |music: bool| {
        p.sounds.iter().any(|s| {
            let track = p.sound_tracks.iter().find(|t| t.id == s.track_id);
            track.is_some_and(|t| (t.kind == TrackKind::Music) == music)
        })
    };
    let turns = p.edl.clips.iter().any(|c| c.transition.is_some());
    let lanes = || std::iter::once(&p.edl).chain(&p.camera_edl);
    let any = |has: fn(&Effects) -> bool| {
        let mut clips = lanes().flat_map(|e| &e.clips);
        clips.any(|c| !c.hidden && has(&c.fx))
    };
    let camera = |has: fn(&CameraOverlay) -> bool| p.camera_layout.overlays.iter().any(has);
    let fades = p.fades.in_ns > 0 || p.fades.out_ns > 0;
    let moving = p.pictures.iter().any(|p| !p.motion.is_empty())
        || p.text.iter().any(|t| !t.motion.is_empty());
    let ours = [
        (VOICE_OVER, "a voice-over", sound(false)),
        (EVEN_LOUDNESS, "even loudness", p.sound_fix.even_loudness),
        (LESS_NOISE, "less noise", p.sound_fix.less_noise),
        (SCREEN_ABOVE, "the screen above the camera", screen_above),
        (POINTER, "a pointer kept apart from the picture", pointer),
        (
            PICTURES,
            "pictures",
            p.pictures.iter().any(|p| p.film.is_none()),
        ),
        (
            FILMS,
            "videos over the video",
            p.pictures.iter().any(|p| p.film.is_some()),
        ),
        (MOTION, "text or pictures that move", moving),
        (
            VOICE_EFFECTS,
            "voice effects",
            p.audio_mix.values().any(|m| m.effect.is_some()),
        ),
        (
            SPOKEN,
            "captions that follow the voice",
            p.text.iter().any(|t| t.style.spoken.is_some()),
        ),
        (MUSIC, "music", sound(true)),
        (TRANSITIONS, "transitions", turns),
        (FADES, "fades", fades),
        (JOINED, "joined recordings", crate::join::shows_joined(p)),
        (REVERSED, "clips played backwards", any(|f| f.reversed)),
        (RAMPS, "speed that changes", any(|f| f.ramp.is_some())),
        (
            CROP,
            "a cropped or turned picture",
            any(|f| f.crop.is_some()) || camera(|o| o.quarter_turns > 0),
        ),
        (
            LOOKS,
            "filters",
            any(|f| f.look.is_some()) || camera(|o| o.look.is_some()),
        ),
        (
            CUTOUT,
            "a replaced background",
            any(|f| f.cutout.is_some()) || camera(|o| o.cutout.is_some()),
        ),
    ];
    let mut list = match p.extra.get(KEY) {
        Some(Value::Array(l)) => l.clone(),
        Some(_) => return,
        None => Vec::new(),
    };
    for (id, name, wanted) in ours {
        let is_it = |u: &Value| u.get("id").and_then(Value::as_str) == Some(id);
        if !wanted {
            list.retain(|u| !is_it(u));
        } else if !list.iter().any(is_it) {
            list.push(serde_json::json!({ "id": id, "name": name }));
        }
    }
    if list.is_empty() {
        p.extra.remove(KEY);
    } else {
        p.extra.insert(KEY.into(), Value::Array(list));
    }
}

const MAX_NAMES: usize = 5;
const MAX_NAME_CHARS: usize = 40;

/// What to tell the person when `p` has something this version can't show.
pub fn newer_notice(p: &ProjectV1) -> Option<String> {
    notice(p.extra.get(KEY)?, &KNOWN)
}

fn notice(uses: &Value, known: &[&str]) -> Option<String> {
    let unknown: Vec<&Value> = uses
        .as_array()?
        .iter()
        .filter(|u| {
            u.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| !known.contains(&id))
        })
        .collect();
    if unknown.is_empty() {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    for name in unknown
        .iter()
        .filter_map(|u| u.get("name")?.as_str())
        .map(clean)
    {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    let what = if names.len() < unknown.len() || names.len() > MAX_NAMES {
        "features from a newer version".to_string()
    } else {
        list(&names)
    };
    Some(format!(
        "This project uses {what}, which this version of simple-capture can't show or export. \
         Update simple-capture to see everything in it."
    ))
}

/// The name comes from a file that may be someone else's.
fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn project() -> ProjectV1 {
        ProjectV1::new_recording(
            "id".into(),
            "Title".into(),
            "2026-12-24T10:00:00+00:00".into(),
            "0.2.0".into(),
            crate::ClockKind::MachHost,
        )
    }

    fn uses(v: Value) -> Option<String> {
        notice(&v, &["music"])
    }

    #[test]
    fn a_project_of_this_version_says_nothing() {
        assert_eq!(newer_notice(&project()), None);
        assert_eq!(uses(json!([])), None);
        assert_eq!(uses(json!([{ "id": "music", "name": "music" }])), None);
    }

    #[test]
    fn unknown_features_are_named() {
        let one =
            uses(json!([{ "id": "music", "name": "music" }, { "id": "x", "name": "pictures" }]));
        assert_eq!(
            one.expect("a notice"),
            "This project uses pictures, which this version of simple-capture can't show or export. \
             Update simple-capture to see everything in it."
        );
        let three = uses(json!([
            { "id": "a", "name": "pictures" },
            { "id": "b", "name": "fades", "since": "0.9.0" },
            { "id": "c", "name": "voice-over" },
        ]));
        assert!(
            three
                .expect("a notice")
                .contains("uses pictures, fades and voice-over, which")
        );
    }

    #[test]
    fn odd_entries_never_stop_a_project_from_opening() {
        for v in [
            json!(null),
            json!("music"),
            json!([1, null, "x", {}]),
            json!({ "id": "x" }),
        ] {
            assert_eq!(uses(v), None);
        }
        for v in [
            json!([{ "id": "x" }]),
            json!([{ "id": "x", "name": " \n" }, { "id": "y", "name": "fades" }]),
        ] {
            assert!(
                uses(v)
                    .expect("a notice")
                    .contains("features from a newer version")
            );
        }
        let long = uses(json!([{ "id": "x", "name": "n".repeat(5_000) }])).expect("a notice");
        assert!(long.chars().count() < 250, "{long}");
    }

    #[test]
    fn a_newer_projects_list_survives_a_save_by_this_version() {
        let mut raw = serde_json::to_value(project()).expect("json");
        let list = json!([{ "id": "stickers", "name": "stickers", "more": { "a": 1 } }]);
        raw[KEY] = list.clone();
        raw["stickers"] = json!([{ "file": "assets/star.png" }]);
        let mut p: ProjectV1 = serde_json::from_value(raw).expect("opens");
        assert!(newer_notice(&p).is_some());
        p.title = "Renamed".into();
        let saved = serde_json::to_value(&p).expect("json");
        assert_eq!(saved[KEY], list);
        assert_eq!(saved["stickers"][0]["file"], "assets/star.png");
    }

    #[test]
    fn the_screen_above_the_camera_counts_only_where_it_shows() {
        use crate::project::{CameraKey, CameraOverlay};
        use sc_geometry::Aspect;
        let mut p = project();
        p.output.canvas.screen_above = Some(0.5);
        p.output.canvas.aspect = Aspect::R9x16;
        refresh(&mut p);
        assert!(!p.extra.contains_key(KEY), "there is no camera");
        p.camera_layout.overlays.push(CameraOverlay {
            quarter_turns: 0,
            look: None,
            cutout: None,
            id: "cam0".into(),
            track_id: "camera-1".into(),
            keyframes: vec![CameraKey::default_placement()],
            extra: Default::default(),
        });
        refresh(&mut p);
        assert_eq!(p.extra[KEY][0]["id"], SCREEN_ABOVE);
        assert_eq!(newer_notice(&p), None);
        p.output.canvas.aspect = Aspect::R16x9;
        refresh(&mut p);
        assert!(!p.extra.contains_key(KEY), "a wide frame has the bubble");
    }
}
