mod common;

use common::*;
use sc_core::folder::LocalDateTime;
use sc_export::settings::{AudioCodec, Encoder, ExportSettings, Format, VideoCodec};
use sc_export::store::{
    ExportStore, NamedSettings, availability, delete_preset, estimate, format_key, load,
    named_encoder_ok, options, remember, save, save_preset, store_path,
};
use serde::Deserialize;
use serde_json::json;

#[test]
fn the_store_remembers_the_last_settings_per_format_and_named_presets() {
    let tmp = TempDir::new("store");
    let data = tmp.path();
    assert_eq!(
        load(data),
        ExportStore::default(),
        "no file is an empty store"
    );
    std::fs::write(store_path(data), b"{ not json").expect("junk");
    assert_eq!(load(data), ExportStore::default(), "nor is a damaged one");

    let mut gif = ExportSettings::for_format(Format::Gif);
    gif.fps = 12;
    remember(data, &gif).expect("remember");
    remember(data, &ExportSettings::for_format(Format::Mp4)).expect("remember");
    let s = load(data);
    assert_eq!(s.last_format, Some(Format::Mp4));
    assert_eq!(s.per_format["gif"], gif);
    assert_eq!(
        s.last_settings(),
        ExportSettings::for_format(Format::Mp4).normalized()
    );
    let last_gif = ExportStore {
        last_format: Some(Format::Gif),
        ..s.clone()
    };
    assert_eq!(last_gif.last_settings(), gif.clone().normalized());
    assert_eq!(
        ExportStore::default().last_settings(),
        ExportSettings::for_format(Format::Mp4).normalized(),
        "without a last format"
    );
    assert_eq!(format_key(Format::Webp), "webp");
    assert_eq!(
        s.per_format.keys().collect::<Vec<_>>(),
        ["gif", "mp4"],
        "keyed by the format's JSON name"
    );

    let small = ExportSettings::for_format(Format::Webm);
    let after = save_preset(data, "Small".into(), small.clone()).expect("preset");
    assert_eq!(after.presets.len(), 1);
    let after = save_preset(data, "Small".into(), gif.clone()).expect("replace");
    assert_eq!(
        after.presets,
        [NamedSettings {
            name: "Small".into(),
            settings: gif.clone(),
            extra: serde_json::Map::new(),
        }],
        "a preset of the same name is replaced"
    );
    save_preset(data, "Other".into(), small).expect("second");
    let after = delete_preset(data, "Small").expect("delete");
    assert_eq!(after.presets.len(), 1);
    assert_eq!(after, load(data), "what is returned is what is saved");

    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(store_path(data)).expect("read")).expect("json");
    assert!(v.get("folder_bookmarks").is_none(), "{v}");
    save(data, &ExportStore::default()).expect("save");
    assert_eq!(load(data), ExportStore::default());
}

#[test]
fn availability_has_the_sheet_shape() {
    let all = availability(|_, _| true, true);
    assert_eq!(all["gifski"], true);
    let codecs: Vec<&String> = all["video"].as_object().expect("video").keys().collect();
    assert_eq!(codecs.len(), 7, "{codecs:?}");
    let phone = availability(
        |v, _| matches!(v, VideoCodec::H264 | VideoCodec::Hevc),
        false,
    );
    assert_eq!(
        phone["video"]["hevc"],
        json!({ "best": true, "fast": true })
    );
    assert_eq!(
        phone["video"]["av1"],
        json!({ "best": false, "fast": false })
    );
    assert_eq!(phone["gifski"], false);

    let only = named_encoder_ok(|name| name == "libx264");
    assert!(only(VideoCodec::H264, Encoder::Best));
    assert!(!only(VideoCodec::Hevc, Encoder::Best));
}

fn mp4_only(s: &ExportSettings) -> Result<(), String> {
    if s.format == Format::Mp4 && s.audio == AudioCodec::Aac {
        Ok(())
    } else {
        Err("MP4 only".into())
    }
}

#[test]
fn options_and_the_estimate_for_a_project() {
    let tmp = TempDir::new("store-estimate");
    let mut proj = new_project(tmp.path(), "est", 2_000);
    proj.segment(Seg::new(0, 2_000, 1280, 720));
    let dir = proj.save();
    let data = tmp.path().join("data");
    std::fs::create_dir_all(&data).expect("data");
    remember(&data, &ExportSettings::for_format(Format::Gif)).expect("remember");

    let o = options(&proj.project, &dir, &data, json!({ "video": {} }), None);
    assert_eq!(o["store"]["last_format"], "gif");
    assert_eq!(o["available"], json!({ "video": {} }));
    assert_eq!(o["default_dir"], json!(tmp.path()));
    assert!(o["ratio"].is_array());
    assert!(
        o.get("formats").is_none(),
        "every format unless a device limits them"
    );
    let o = options(
        &proj.project,
        &dir,
        &data,
        json!({}),
        Some(&[Format::Mp4, Format::Gif]),
    );
    assert_eq!(o["formats"], json!(["mp4", "gif"]));

    let st = ExportSettings::for_format(Format::Mp4);
    let out = tmp.path().join("out.mp4");
    let e = estimate(
        &proj.project,
        &dir,
        &st,
        None,
        Some(out.clone()),
        LocalDateTime::now(),
        None,
    )
    .expect("estimate");
    assert_eq!(e["file"], json!(out));
    assert_eq!(e["duration_ns"], 2_000 * MS);
    assert!(e["bytes_low"].as_u64() <= e["bytes_high"].as_u64());
    assert_eq!(e["too_large_for_fast"], false);
    assert_eq!(
        e["less_compatible"],
        json!(null),
        "H.264 and AAC in MP4 play everywhere"
    );
    assert!(e["canvas"]["w"].as_u64().is_some_and(|w| w > 0));
    assert!(
        estimate(
            &proj.project,
            &dir,
            &st,
            None,
            None,
            LocalDateTime::now(),
            Some(&mp4_only)
        )
        .is_ok()
    );
    let gif = ExportSettings::for_format(Format::Gif);
    assert_eq!(
        estimate(
            &proj.project,
            &dir,
            &gif,
            None,
            None,
            LocalDateTime::now(),
            Some(&mp4_only)
        ),
        Err("MP4 only".into())
    );
}

/// `export.json` as versions before ADR-090 read it: every settings key required, unknown keys
/// ignored.
#[derive(Deserialize)]
struct OldStore {
    last_format: Option<Format>,
    per_format: std::collections::BTreeMap<String, OldSettings>,
    presets: Vec<OldNamed>,
}

#[derive(Deserialize)]
struct OldNamed {
    name: String,
    settings: OldSettings,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct OldSettings {
    format: Format,
    video: VideoCodec,
    audio: AudioCodec,
    encoder: Encoder,
    quality: sc_export::settings::Quality,
    fps: u32,
    size: sc_export::settings::SizeChoice,
    upscale: bool,
    gif: sc_export::settings::GifSettings,
    out_dir: Option<std::path::PathBuf>,
    name: String,
    audio_kbps: Option<u32>,
}

#[test]
fn an_older_app_reads_the_store_and_a_newer_ones_keys_are_kept() {
    let tmp = TempDir::new("store-compat");
    let data = tmp.path();
    let mut mp4 = serde_json::to_value(ExportSettings::for_format(Format::Mp4)).expect("json");
    mp4["hdr"] = json!({ "pq": true });
    let mut preset = json!({ "name": "Wide", "settings": mp4.clone() });
    preset["pinned"] = json!(true);
    let newer = json!({
        "last_format": "mp4",
        "per_format": { "mp4": mp4 },
        "presets": [preset],
        "folder_bookmarks": { "/out": "00ff" },
        "cloud": { "v": 2 },
    });
    std::fs::write(store_path(data), serde_json::to_vec(&newer).expect("json")).expect("write");

    remember(data, &ExportSettings::for_format(Format::Gif)).expect("remember");
    save_preset(
        data,
        "Small".into(),
        ExportSettings::for_format(Format::Gif),
    )
    .expect("preset");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(store_path(data)).expect("read")).expect("json");
    assert_eq!(
        saved["cloud"],
        json!({ "v": 2 }),
        "an unknown top-level key stays"
    );
    assert_eq!(saved["folder_bookmarks"], json!({ "/out": "00ff" }));
    assert_eq!(saved["per_format"]["mp4"]["hdr"], json!({ "pq": true }));
    assert_eq!(saved["presets"][0]["pinned"], true);
    assert_eq!(
        saved["presets"][0]["settings"]["hdr"],
        json!({ "pq": true })
    );
    assert_eq!(saved["last_format"], "gif");

    let old: OldStore = serde_json::from_value(saved).expect("the old shape reads it");
    assert_eq!(old.last_format, Some(Format::Gif));
    assert_eq!(old.per_format.len(), 2);
    assert_eq!(
        old.per_format["gif"].fps,
        ExportSettings::for_format(Format::Gif).fps
    );
    let names: Vec<&str> = old.presets.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Wide", "Small"]);
    assert_eq!(old.presets[1].settings.format, Format::Gif);
}
