//! The interfaces work out for themselves where a clip's moments are, how much of a straightened
//! picture shows and where a moving item is; `ui/tests/effects_math.json` holds them to the
//! engine's answers. `SC_BLESS=1` writes it.

use std::path::Path;

use sc_core::effects::Crop;
use sc_core::motion::{MotionKey, pose_at};
use sc_core::project::Clip;
use sc_geometry::SizePx;
use serde_json::{Value, json};

fn read<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).expect("reads")
}

fn clips() -> Value {
    let ramps = &sc_core::effects::offered()["ramps"];
    let clip = |reversed: bool, ramp: Value, num: u32, den: u32| {
        let mut c = json!({
            "id": "c", "src_in_rec_ns": 2_000_000_000i64, "src_out_rec_ns": 9_000_000_123i64,
            "speed": { "num": num, "den": den }, "muted": false, "reversed": reversed,
        });
        if !ramp.is_null() {
            c["ramp"] = json!({ "points": ramp });
        }
        let clip: Clip = read(&c);
        let len = clip.tl_len();
        let steps = |to: i64| (0..=8).map(move |i| to * i / 8);
        let rec: Vec<_> = steps(len - 1).map(|t| json!([t, clip.rec_at(t)])).collect();
        let tl: Vec<_> = steps(clip.src_len())
            .map(|s| clip.src_in_rec_ns + s)
            .map(|r| json!([r, clip.tl_at(r)]))
            .collect();
        json!({ "clip": c, "tl_len": len, "rec_at": rec, "tl_at": tl })
    };
    json!([
        clip(false, Value::Null, 1, 1),
        clip(false, Value::Null, 3, 2),
        clip(true, Value::Null, 1, 1),
        clip(true, Value::Null, 1, 2),
        clip(false, ramps[0]["points"].clone(), 7, 4),
        clip(false, ramps[2]["points"].clone(), 11, 4),
        clip(true, ramps[4]["points"].clone(), 2, 1),
    ])
}

fn crops() -> Value {
    let one = |x: f64, y: f64, w: f64, h: f64, turns: u8, angle: f64| {
        let crop = json!({
            "rect_norm": { "x": x, "y": y, "w": w, "h": h },
            "quarter_turns": turns, "flip": false, "angle_deg": angle,
        });
        let size = SizePx { w: 1920, h: 1080 };
        let c: Crop = read(&crop);
        json!({ "crop": crop, "size": size, "fitted": c.fitted(size), "shown": c.size_on(size) })
    };
    json!([
        one(0.0, 0.0, 1.0, 1.0, 0, 0.0),
        one(0.0, 0.0, 1.0, 1.0, 0, 5.0),
        one(0.0, 0.0, 1.0, 1.0, 1, -12.0),
        one(0.1, 0.2, 0.5, 0.6, 0, 3.0),
        one(0.7, 0.7, 0.3, 0.3, 3, 20.0),
        one(0.95, 0.0, 0.05, 0.05, 0, 45.0),
        one(0.25, 0.25, 0.5, 0.5, 2, 0.0),
    ])
}

fn moves() -> Value {
    let key = |at: i64, x: f64, y: f64, scale: f64, turn: f64, opacity: f64, easing: &str| {
        json!({ "at_ns": at, "center_norm": { "x": x, "y": y }, "scale": scale,
            "rotation_deg": turn, "opacity": opacity, "easing": easing })
    };
    let keys = json!([
        key(500, 0.2, 0.3, 1.0, 0.0, 1.0, "ease_in_out"),
        key(1500, 0.8, 0.1, 3.0, 90.0, 0.5, "linear"),
        key(2500, 0.5, 0.5, 0.5, -45.0, 1.0, "step"),
        key(3000, 0.1, 0.9, 1.0, 0.0, 0.0, "ease_in_out"),
    ]);
    let read: Vec<MotionKey> = read(&keys);
    let at: Vec<_> = (0..=14)
        .map(|i| i * 250)
        .map(|t| {
            let p = pose_at(&read, t).expect("moves");
            json!([t, { "center_norm": p.center, "scale": p.scale,
                "rotation_deg": p.rotation_deg, "opacity": p.opacity }])
        })
        .collect();
    json!({ "keys": keys, "at": at })
}

/// The same numbers, but for the last digits another machine may work out otherwise.
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_i64(), y.as_i64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1,
            _ => (x.as_f64().expect("a number") - y.as_f64().expect("a number")).abs() < 1e-9,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| close(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, x)| y.get(k).is_some_and(|y| close(x, y)))
        }
        _ => a == b,
    }
}

#[test]
fn the_interfaces_are_held_to_these_sums() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../ui/tests/effects_math.json"
    );
    let now = json!({ "clips": clips(), "crops": crops(), "moves": moves() });
    if std::env::var_os("SC_BLESS").is_some() {
        let text = serde_json::to_string_pretty(&now).expect("writes") + "\n";
        std::fs::write(Path::new(file), text).expect("effects_math.json");
    }
    let text = std::fs::read_to_string(file).expect("effects_math.json");
    let kept: Value = serde_json::from_str(&text).expect("JSON");
    assert!(
        close(&now, &kept),
        "ui/tests/effects_math.json is out of date"
    );
}
