#[path = "../../decode/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::{MS, TempDir, project, write_audio};
use sc_core::edit::Doc;
use sc_core::project::{AudioMixEntry, Clip, Extra, ProjectV1, Speed, TrackKind};
use sc_core::sounds::Sound;
use sc_platform::synthetic::SctrkDecoder;
use sc_player::audio::TimelineAudio;

const RATE: u32 = 48_000;

fn clip(a_ms: i64, b_ms: i64) -> Clip {
    Clip {
        fx: Default::default(),
        id: sc_core::ids::new_id(),
        src_in_rec_ns: a_ms * MS,
        src_out_rec_ns: b_ms * MS,
        speed: Speed::ONE,
        muted: false,
        hidden: false,
        source: None,
        transition: None,
        extra: Extra::new(),
    }
}

/// Sample `i` of the mic track is `i / 1e6`: the value says where it came from.
fn setup(len_ms: i64) -> (TempDir, ProjectV1) {
    let dir = TempDir::new("tl-audio");
    let mut p = project();
    let n = (len_ms * 48) as usize;
    let ramp: Vec<f32> = (0..n).map(|i| i as f32 / 1e6).collect();
    write_audio(dir.path(), &mut p, "mic", RATE, 1, 0, &ramp);
    (dir, p)
}

fn read(a: &mut TimelineAudio, frames: usize) -> Vec<f32> {
    let mut out = vec![f32::NAN; frames * 2];
    a.read(&mut out).expect("read");
    out.as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

fn timeline(dir: &TempDir, p: &ProjectV1, clips: Vec<Clip>) -> TimelineAudio {
    let mut doc = Doc::of(p);
    doc.edl.clips = clips;
    TimelineAudio::new(
        Arc::new(p.clone()),
        dir.path(),
        Arc::new(SctrkDecoder),
        doc,
        RATE,
    )
}

fn src_index(v: f32) -> i64 {
    (f64::from(v) * 1e6).round() as i64
}

#[test]
fn clips_play_their_source_ranges_in_order() {
    let (dir, p) = setup(1000);
    let mut a = timeline(&dir, &p, vec![clip(500, 600), clip(100, 200)]);
    let out = read(&mut a, 9600);
    assert_eq!(src_index(out[1000]), 500 * 48 + 1000);
    assert_eq!(src_index(out[4800 + 1000]), 100 * 48 + 1000);
    assert!(out[4799].abs() < out[4700].abs(), "fade out before the cut");
    assert_eq!(out[4800 - 120..4800 + 120].len(), 240);
    let tail = read(&mut a, 100);
    assert!(tail.iter().all(|s| *s == 0.0), "silence past the end");
}

#[test]
fn contiguous_clips_have_no_fade() {
    let (dir, p) = setup(1000);
    let mut a = timeline(&dir, &p, vec![clip(100, 200), clip(200, 300)]);
    let out = read(&mut a, 9600);
    for i in [4790, 4799, 4800, 4810] {
        assert_eq!(src_index(out[i]), 100 * 48 + i as i64, "sample {i}");
    }
}

#[test]
fn seeking_lands_on_the_right_sample() {
    let (dir, p) = setup(1000);
    let mut a = timeline(&dir, &p, vec![clip(500, 600), clip(100, 300)]);
    a.seek(150 * MS);
    let out = read(&mut a, 10);
    assert_eq!(src_index(out[0]), 150 * 48);
}

#[test]
fn gain_mute_and_clip_mute_apply() {
    let (dir, mut p) = setup(500);
    p.audio_mix.insert(
        "mic".into(),
        AudioMixEntry {
            gain_db: -6.0,
            muted: false,
            effect: None,
            extra: Extra::new(),
        },
    );
    let mut a = timeline(&dir, &p, vec![clip(100, 200)]);
    let out = read(&mut a, 2000);
    let want = (100 * 48 + 1000) as f32 / 1e6 * 10f32.powf(-6.0 / 20.0);
    assert!((out[1000] - want).abs() < 1e-6);
    let mut muted = clip(100, 200);
    muted.muted = true;
    let mut a = timeline(&dir, &p, vec![muted]);
    assert!(read(&mut a, 2000).iter().all(|s| *s == 0.0));
}

fn tone_with_clicks(len_ms: i64, clicks_ms: &[i64]) -> Vec<f32> {
    let n = (len_ms * 48) as usize;
    let mut v: Vec<f32> = (0..n)
        .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 300.0 / 48_000.0).sin() * 0.05)
        .collect();
    for c in clicks_ms {
        let i = (*c * 48) as usize;
        for k in 0..48 {
            v[i + k] = 0.9;
        }
    }
    v
}

fn loud_spots(v: &[f32]) -> Vec<i64> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if v[i].abs() > 0.4 {
            out.push(i as i64 / 48);
            i += 48 * 50;
        } else {
            i += 1;
        }
    }
    out
}

#[test]
fn double_speed_keeps_events_in_time() {
    let dir = TempDir::new("tl-speed");
    let mut p = project();
    write_audio(
        dir.path(),
        &mut p,
        "mic",
        RATE,
        1,
        0,
        &tone_with_clicks(4000, &[1000, 2000, 3000]),
    );
    let mut fast = clip(0, 4000);
    fast.speed = Speed { num: 2, den: 1 };
    let mut a = timeline(&dir, &p, vec![fast]);
    let out = read(&mut a, 2000 * 48);
    let spots = loud_spots(&out);
    assert_eq!(spots.len(), 3, "{spots:?}");
    for (got, want) in spots.iter().zip([500, 1000, 1500]) {
        assert!(
            (got - want).abs() <= 25,
            "click at {got} ms, want {want} ms ({spots:?})"
        );
    }
}

#[test]
fn an_unlinked_mic_follows_the_camera_clips() {
    let (dir, p) = setup(1000);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(100, 200), clip(200, 300)];
    let mut gap = clip(0, 100);
    gap.hidden = true;
    doc.camera_edl = Some(sc_core::project::Edl {
        clips: vec![clip(500, 600), gap],
        extra: Extra::new(),
    });
    let mut a = TimelineAudio::new(
        Arc::new(p.clone()),
        dir.path(),
        Arc::new(SctrkDecoder),
        doc,
        RATE,
    );
    assert_eq!(a.len_frames(), 9600);
    let out = read(&mut a, 9600);
    assert_eq!(src_index(out[1000]), 500 * 48 + 1000);
    assert!(
        out[5000..].iter().all(|s| *s == 0.0),
        "the camera gap is silent"
    );
}

#[test]
fn a_held_frame_is_silent_and_the_sound_goes_on_after_it() {
    let (dir, p) = setup(4000);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 4000)];
    let op = sc_core::edit::EditOp::Hold {
        at_tl_ns: 1000 * MS,
        len_ns: 2000 * MS,
    };
    let lim = sc_core::edit::Limits {
        rec_len_ns: 4000 * MS,
        ..Default::default()
    };
    let doc = sc_core::edit::apply(&doc, &op, &lim).unwrap();
    let mut a = timeline(&dir, &p, doc.edl.clips);
    let out = read(&mut a, 6 * RATE as usize);
    assert!(out[48_000..144_000].iter().all(|v| *v == 0.0));
    assert_eq!(src_index(out[24_000]), 24_000);
    assert_eq!(src_index(out[168_000]), 72_000);
}

#[test]
fn a_voice_over_plays_from_its_place_and_runs_on_across_a_cut() {
    let (dir, mut p) = setup(4000);
    let voice: Vec<f32> = (0..96_000).map(|i| 0.5 + i as f32 / 1e6).collect();
    write_audio(dir.path(), &mut p, "voice-1", RATE, 1, 0, &voice);
    let t = p.recording.tracks.pop().unwrap();
    p.sound_tracks.push(t);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 1000), clip(3000, 4000)];
    doc.sounds.push(sc_core::sounds::Sound {
        id: "s".into(),
        track_id: "voice-1".into(),
        start_tl_ns: 500 * MS,
        src_in_ns: 250 * MS,
        src_out_ns: 1250 * MS,
        fade_in_ns: 0,
        fade_out_ns: 0,
        duck_db: 0.0,
        speed: sc_core::project::Speed::ONE,
        extra: Extra::new(),
    });
    let open = |doc: &Doc| {
        let dec = Arc::new(SctrkDecoder);
        TimelineAudio::new(Arc::new(p.clone()), dir.path(), dec, doc.clone(), RATE)
    };
    let mut a = open(&doc);
    let mut whole = Vec::new();
    for n in [777, 30_000, 4096, 61_127] {
        whole.extend(read(&mut a, n));
    }
    assert_eq!(src_index(whole[12_000]), 12_000, "before it");
    assert_eq!(src_index(whole[30_000] - 0.5), 30_000 + 12_000 + 6_000);
    let after = whole[60_000] - 0.5;
    assert_eq!(src_index(after), (144_000 + 12_000) + 12_000 + 36_000);
    assert_eq!(src_index(whole[80_000]), 144_000 + 32_000, "after it");

    let mut b = open(&doc);
    b.seek(1250 * MS);
    let sought = read(&mut b, 1000);
    assert!((sought[500] - whole[60_500]).abs() < 1e-6);

    let mix = doc
        .audio_mix
        .entry("voice-1".into())
        .or_insert_with(|| AudioMixEntry {
            gain_db: 0.0,
            muted: false,
            effect: None,
            extra: Extra::new(),
        });
    mix.muted = true;
    let mut c = open(&doc);
    assert_eq!(src_index(read(&mut c, 40_000)[30_000]), 30_000);
}

#[test]
fn a_split_voice_over_plays_on_and_a_muted_half_fades() {
    let (dir, mut p) = setup(2000);
    write_audio(
        dir.path(),
        &mut p,
        "voice-1",
        RATE,
        1,
        0,
        &vec![0.5; 96_000],
    );
    let t = p.recording.tracks.pop().unwrap();
    p.sound_tracks.push(t);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![Clip {
        muted: true,
        ..clip(0, 2000)
    }];
    let piece = |id: &str, a: i64, b: i64| sc_core::sounds::Sound {
        id: id.into(),
        track_id: "voice-1".into(),
        start_tl_ns: a * MS,
        src_in_ns: a * MS,
        src_out_ns: b * MS,
        fade_in_ns: 0,
        fade_out_ns: 0,
        duck_db: 0.0,
        speed: sc_core::project::Speed::ONE,
        extra: Extra::new(),
    };
    doc.sounds = vec![piece("b", 700, 1500), piece("a", 100, 700)];
    let open = |doc: &Doc| {
        let dec = Arc::new(SctrkDecoder);
        TimelineAudio::new(Arc::new(p.clone()), dir.path(), dec, doc.clone(), RATE)
    };
    let out = read(&mut open(&doc), 96_000);
    let voice = &out[110 * 48..1490 * 48];
    assert!(voice.iter().all(|v| (v - 0.5).abs() < 1e-3), "no dropout");
    assert!(out[100 * 48 + 1] < 0.1 && out[1500 * 48 - 2] < 0.1);

    doc.sounds.clear();
    doc.edl.clips = vec![
        clip(0, 1000),
        Clip {
            muted: true,
            ..clip(1000, 2000)
        },
    ];
    let out = read(&mut open(&doc), 96_000);
    assert!(out[47_998].abs() < 0.01, "it goes down before the cut");
    let whole = src_index(out[24_000]);
    assert_eq!(whole, 24_000);
}

#[test]
fn a_voice_over_stops_where_the_timeline_ends() {
    let (dir, mut p) = setup(1000);
    write_audio(
        dir.path(),
        &mut p,
        "voice-1",
        RATE,
        1,
        0,
        &vec![0.5; 96_000],
    );
    let t = p.recording.tracks.pop().unwrap();
    p.sound_tracks.push(t);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 1000)];
    doc.sounds.push(sc_core::sounds::Sound {
        id: "s".into(),
        track_id: "voice-1".into(),
        start_tl_ns: 0,
        src_in_ns: 0,
        src_out_ns: 2000 * MS,
        fade_in_ns: 0,
        fade_out_ns: 0,
        duck_db: 0.0,
        speed: sc_core::project::Speed::ONE,
        extra: Extra::new(),
    });
    let dec = Arc::new(SctrkDecoder);
    let mut a = TimelineAudio::new(Arc::new(p), dir.path(), dec, doc, RATE);
    let out = read(&mut a, 60_000);
    assert!(out[47_000] > 0.5 && out[48_000..].iter().all(|v| *v == 0.0));
}

/// Speech-like bursts of a tone at `level(second)`, 0.7 s on and 0.3 s off, over steady noise.
fn speech(secs: usize, hiss: f32, level: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut seed = 12_345u32;
    (0..secs * 48_000)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let n = (f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0) as f32 * hiss;
            let on = i % 48_000 < 33_600;
            let tone = (i as f32 * std::f32::consts::TAU * 400.0 / 48_000.0).sin();
            n + if on { tone * level(i / 48_000) } else { 0.0 }
        })
        .collect()
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|s| s * s).sum::<f32>() / v.len() as f32).sqrt()
}

fn fixed(secs: usize, samples: &[f32], even: bool, clean: bool) -> (TempDir, ProjectV1) {
    let dir = TempDir::new("tl-voice");
    let mut p = project();
    write_audio(dir.path(), &mut p, "mic", RATE, 1, 0, samples);
    p.sound_fix.even_loudness = even;
    p.sound_fix.less_noise = clean;
    p.edl.clips = vec![clip(0, secs as i64 * 1000)];
    (dir, p)
}

fn heard(dir: &TempDir, p: &ProjectV1, from_s: usize, secs: usize) -> Vec<f32> {
    let mut a = timeline(dir, p, p.edl.clips.clone());
    a.seek(from_s as i64 * 1000 * MS);
    read(&mut a, secs * 48_000)
}

#[test]
fn even_loudness_brings_a_quiet_and_a_loud_half_together() {
    let samples = speech(40, 0.0, |s| if s < 20 { 0.03 } else { 0.15 });
    let (dir, p) = fixed(40, &samples, true, false);
    let all = heard(&dir, &p, 0, 40);
    let at = |s: usize| rms(&all[s * 48_000..][..33_600]);
    let (quiet, loud) = (at(8), at(32));
    assert!((quiet / loud - 1.0).abs() < 0.1, "{quiet} {loud}");
    assert!(quiet > 0.1, "{quiet}");
    let later = heard(&dir, &p, 31, 3);
    let diff = later
        .iter()
        .zip(&all[31 * 48_000..])
        .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(diff < 1e-3, "the same wherever playback starts: {diff}");
}

#[test]
fn less_noise_turns_down_the_pauses_and_keeps_the_voice() {
    let samples = speech(20, 0.01, |_| 0.2);
    let (dir, p) = fixed(20, &samples, false, true);
    let all = heard(&dir, &p, 0, 20);
    let pause = |v: &[f32]| rms(&v[10 * 48_000 + 36_000..][..9_600]);
    let voice = |v: &[f32]| rms(&v[10 * 48_000 + 2_400..][..28_800]);
    let drop_db = 20.0 * (pause(&samples) / pause(&all)).log10();
    assert!(drop_db > 12.0, "the noise went down by {drop_db} dB");
    assert!((voice(&all) / voice(&samples) - 1.0).abs() < 0.05);
    let shift = all[10 * 48_000 + 5_000..][..4_800]
        .iter()
        .zip(&samples[10 * 48_000 + 5_000..])
        .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(shift < 0.03, "in step with the recording: {shift}");
    let later = heard(&dir, &p, 7, 2);
    let diff = later
        .iter()
        .zip(&all[7 * 48_000..])
        .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(diff < 0.005, "the same wherever playback starts: {diff}");
}

#[test]
fn system_audio_is_left_alone_next_to_a_voice() {
    let mic = speech(6, 0.0, |_| 0.05);
    let (dir, mut p) = fixed(6, &mic, true, true);
    let other = vec![0.02f32; 6 * 48_000];
    write_audio(dir.path(), &mut p, "system_audio", RATE, 1, 0, &other);
    let sys = p.recording.tracks.len() - 1;
    p.recording.tracks[sys].kind = sc_core::project::TrackKind::SystemAudio;
    let doc = Doc::of(&p);
    assert_eq!(sc_player::voice::fixed_tracks(&p, &doc), ["mic"]);
    let mut alone = doc.clone();
    alone.audio_mix.insert(
        "mic".into(),
        AudioMixEntry {
            gain_db: 0.0,
            muted: true,
            effect: None,
            extra: Extra::new(),
        },
    );
    assert_eq!(sc_player::voice::fixed_tracks(&p, &alone), ["system_audio"]);
    let dec: Arc<dyn sc_platform::Decoder> = Arc::new(SctrkDecoder);
    let stop = sc_player::voice::prepare_unless(&p, dir.path(), &dec, &doc, &|| true);
    assert!(stop.is_err());
    sc_player::voice::prepare(&p, dir.path(), &dec, &doc).unwrap();
    p.recording.tracks[0].take = Some("camera-2".into());
    assert_eq!(
        sc_player::voice::fixed_tracks(&p, &doc),
        ["system_audio"],
        "the microphone of a take that is not used is no voice"
    );
}

#[test]
fn muting_the_voice_plays_on_while_the_other_track_is_measured() {
    let (dir, mut p) = fixed(20, &speech(20, 0.0, |_| 0.05), true, false);
    write_audio(
        dir.path(),
        &mut p,
        "system_audio",
        RATE,
        1,
        0,
        &speech(20, 0.0, |_| 0.02),
    );
    let sys = p.recording.tracks.len() - 1;
    p.recording.tracks[sys].kind = sc_core::project::TrackKind::SystemAudio;
    let doc = Doc::of(&p);
    let dec: Arc<dyn sc_platform::Decoder> = Arc::new(SctrkDecoder);
    sc_player::voice::prepare(&p, dir.path(), &dec, &doc).unwrap();
    let mut a = TimelineAudio::new(Arc::new(p.clone()), dir.path(), dec, doc.clone(), 48_000);
    assert!(!a.measured(), "nothing to measure");

    let mut alone = doc;
    let muted = AudioMixEntry {
        gain_db: 0.0,
        muted: true,
        effect: None,
        extra: Extra::new(),
    };
    alone.audio_mix.insert("mic".into(), muted);
    a.set_doc_now(alone);
    let level = |a: &mut TimelineAudio| {
        a.seek(8_000 * MS);
        rms(&read(a, 33_600))
    };
    let before = level(&mut a);
    assert!((before - 0.02 / 2f32.sqrt()).abs() < 0.002, "{before}");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !a.measured() {
        assert!(std::time::Instant::now() < until, "never measured");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let after = level(&mut a);
    assert!(after > 3.0 * before, "{before} {after}");
    assert!(!a.measured(), "only once");
}

fn sound(track: &str, at_ms: i64, len_ms: i64) -> Sound {
    Sound {
        id: format!("on-{track}"),
        track_id: track.into(),
        start_tl_ns: at_ms * MS,
        src_in_ns: 0,
        src_out_ns: len_ms * MS,
        fade_in_ns: 0,
        fade_out_ns: 0,
        duck_db: 0.0,
        speed: sc_core::project::Speed::ONE,
        extra: Extra::new(),
    }
}

fn add_sound(dir: &TempDir, p: &mut ProjectV1, id: &str, kind: TrackKind, samples: &[f32]) {
    write_audio(dir.path(), p, id, RATE, 1, 0, samples);
    let mut t = p.recording.tracks.pop().expect("a track");
    t.kind = kind;
    p.sound_tracks.push(t);
}

#[test]
fn the_whole_mix_fades_with_the_video() {
    let (dir, mut p) = setup(0);
    p.recording.tracks.clear();
    write_audio(dir.path(), &mut p, "mic", RATE, 1, 0, &vec![0.5; 96_000]);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 2000)];
    doc.fades.in_ns = 500 * MS;
    doc.fades.out_ns = 1000 * MS;
    let dec = Arc::new(SctrkDecoder);
    let mut a = TimelineAudio::new(Arc::new(p), dir.path(), dec, doc, RATE);
    let mut out = Vec::new();
    for n in [100, 50_000, 45_900] {
        out.extend(read(&mut a, n));
    }
    assert!(out[0] < 1e-6 && out[95_999] < 1e-6);
    assert!((out[12_000] - 0.25).abs() < 1e-3, "{}", out[12_000]);
    assert!((out[36_000] - 0.5).abs() < 1e-6);
    assert!((out[72_000] - 0.25).abs() < 1e-3, "{}", out[72_000]);
}

#[test]
fn music_fades_and_gets_quieter_while_someone_speaks() {
    let dir = TempDir::new("tl-music");
    let mut p = project();
    let mut mic = vec![0f32; 12 * 48_000];
    mic[4 * 48_000..7 * 48_000].copy_from_slice(&speech(3, 0.0, |_| 0.1));
    write_audio(dir.path(), &mut p, "mic", RATE, 1, 0, &mic);
    let steady = vec![0.2f32; 20 * 48_000];
    add_sound(&dir, &mut p, "music-1", TrackKind::Music, &steady);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 2000), clip(3000, 12_000)];
    let mut music = sound("music-1", 0, 20_000);
    music.fade_in_ns = 1000 * MS;
    music.fade_out_ns = 2000 * MS;
    music.duck_db = 20.0;
    doc.sounds = vec![music];
    let dec: Arc<dyn sc_platform::Decoder> = Arc::new(SctrkDecoder);
    let only = |ids: &[&str], doc: &Doc| {
        TimelineAudio::with_tracks(
            Arc::new(p.clone()),
            dir.path(),
            dec.clone(),
            doc.clone(),
            RATE,
            Some(ids.iter().map(|s| s.to_string()).collect()),
        )
    };
    let out = read(&mut only(&["music-1"], &doc), 11 * 48_000);
    let at = |ms: usize| out[ms * 48];
    assert!(at(0) < 1e-3 && (at(500) - 0.1).abs() < 1e-3);
    assert!((at(2000) - 0.2).abs() < 1e-4, "before anyone speaks");
    assert!((at(3300) - 0.02).abs() < 1e-3, "down while they do");
    assert!((at(4900) - 0.02).abs() < 1e-3, "and between sentences");
    assert!(at(2850) < 0.19 && at(2850) > 0.02, "on its way there");
    assert!((at(7500) - 0.2).abs() < 1e-4, "back up");
    assert!((at(10_000) - 0.1).abs() < 1e-3, "out by the timeline's end");
    assert!(at(10_999) < 1e-3);

    let mut late = only(&["music-1"], &doc);
    late.seek(4900 * MS);
    let sought = read(&mut late, 480);
    assert!((sought[100] - out[4900 * 48 + 100]).abs() < 1e-4);

    let mut a = only(&["mic"], &doc);
    a.seek(3300 * MS);
    let voice = read(&mut a, 4800);
    assert!((rms(&voice) - 0.07).abs() < 0.01, "only the voice");

    doc.audio_mix.insert(
        "mic".into(),
        AudioMixEntry {
            gain_db: 0.0,
            muted: true,
            effect: None,
            extra: Extra::new(),
        },
    );
    let out = read(&mut only(&["music-1"], &doc), 4 * 48_000);
    assert!((out[3300 * 48] - 0.2).abs() < 1e-4, "a muted voice is none");
}

#[test]
fn music_plays_at_once_and_ducks_when_the_voice_is_measured() {
    let dir = TempDir::new("tl-music-now");
    let mut p = project();
    write_audio(
        dir.path(),
        &mut p,
        "mic",
        RATE,
        1,
        0,
        &speech(4, 0.0, |_| 0.1),
    );
    let steady = vec![0.2f32; 4 * 48_000];
    add_sound(&dir, &mut p, "music-1", TrackKind::Music, &steady);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 4000)];
    let plain = doc.clone();
    let mut music = sound("music-1", 0, 4000);
    music.duck_db = 20.0;
    doc.sounds = vec![music];
    let mut a = TimelineAudio::with_tracks(
        Arc::new(p),
        dir.path(),
        Arc::new(SctrkDecoder),
        plain,
        RATE,
        Some(vec!["music-1".into()]),
    );
    a.set_doc_now(doc);
    assert!((read(&mut a, 48_000)[24_000] - 0.2).abs() < 1e-4);
    let t = std::time::Instant::now();
    while !a.measured() {
        assert!(t.elapsed().as_secs() < 20, "it never measured the voice");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!((read(&mut a, 48_000)[24_000] - 0.02).abs() < 1e-3);
}

#[test]
fn a_reversed_clip_plays_its_sound_backwards() {
    let (dir, p) = setup(4000);
    let mut back = clip(500, 3500);
    back.fx.reversed = true;
    let (left, right) = (clip(1700, 3500), clip(500, 1700));
    let split = [left, right].map(|mut c| {
        c.fx.reversed = true;
        c
    });
    for clips in [vec![back], split.to_vec()] {
        let mut a = timeline(&dir, &p, clips);
        let out = read(&mut a, 144_000);
        for i in [0, 1, 47_999, 48_000, 86_399, 86_400, 100_000, 143_999] {
            assert_eq!(src_index(out[i]), 3500 * 48 - 1 - i as i64, "frame {i}");
        }
        a.seek(1234 * MS);
        let out = read(&mut a, 10);
        assert_eq!(src_index(out[0]), (3500 - 1234) * 48 - 1);
    }
}

#[test]
fn a_changing_speed_keeps_events_in_time() {
    let dir = TempDir::new("tl-ramp");
    let mut p = project();
    let beeps = [500, 2000, 4000, 7000];
    let mut tone = vec![0f32; 8000 * 48];
    for at in beeps {
        let from = (at as usize - 40) * 48;
        for (i, v) in tone[from..from + 80 * 48].iter_mut().enumerate() {
            *v = (i as f32 * std::f32::consts::TAU / 48.0).sin() * 0.8;
        }
    }
    write_audio(dir.path(), &mut p, "mic", RATE, 1, 0, &tone);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 8000)];
    let points = [(0.0, 1.0), (0.4, 1.0), (0.6, 4.0), (1.0, 4.0)];
    let op = sc_core::edit::EditOp::SetRamp {
        ids: vec![doc.edl.clips[0].id.clone()],
        ramp: Some(sc_core::ramp::Ramp {
            points: points
                .iter()
                .map(|&(at, speed)| sc_core::ramp::RampPoint { at, speed })
                .collect(),
            extra: Extra::new(),
        }),
    };
    let lim = sc_core::edit::Limits {
        rec_len_ns: 8000 * MS,
        ..Default::default()
    };
    let mut doc = sc_core::edit::apply(&doc, &op, &lim).expect("ramps");
    for reversed in [false, true] {
        doc.edl.clips[0].fx.reversed = reversed;
        let c = doc.edl.clips[0].clone();
        assert_eq!(c.tl_len(), 3200 * MS);
        let mut a = timeline(&dir, &p, vec![c.clone()]);
        let out = read(&mut a, 3200 * 48);
        for at in beeps.map(|t| c.tl_at(t * MS) / MS) {
            let near = (at - 100).max(0) as usize * 48..((at + 100) as usize * 48).min(out.len());
            let from = near.start as f64;
            let (mut sum, mut mid) = (0.0, 0.0);
            for (i, v) in out[near].iter().enumerate() {
                let e = f64::from(v * v);
                sum += e;
                mid += e * (from + i as f64) / 48.0;
            }
            assert!(sum > 100.0, "{reversed}: nothing at {at} ms");
            let off = mid / sum - at as f64;
            assert!(off.abs() <= 12.0, "{reversed}: {off} ms from {at} ms");
        }
    }
}

#[test]
fn a_sound_laid_over_plays_at_its_own_speed() {
    let (dir, mut p) = setup(4000);
    let tone = tone_with_clicks(3000, &[1000, 2000]);
    write_audio(dir.path(), &mut p, "voice-1", RATE, 1, 0, &tone);
    let t = p.recording.tracks.pop().expect("a track");
    p.sound_tracks.push(t);
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 4000)];
    doc.edl.clips[0].muted = true;
    let slow = Sound {
        speed: Speed { num: 4, den: 5 },
        src_in_ns: 200 * MS,
        ..sound("voice-1", 500, 2600)
    };
    assert_eq!(slow.len(), 3000 * MS);
    doc.sounds.push(slow);
    let mut a = TimelineAudio::new(
        Arc::new(p.clone()),
        dir.path(),
        Arc::new(SctrkDecoder),
        doc,
        RATE,
    );
    let spots = loud_spots(&read(&mut a, 4000 * 48));
    assert_eq!(spots.len(), 2, "{spots:?}");
    for (got, want) in spots.iter().zip([1500, 2750]) {
        assert!((got - want).abs() <= 30, "{got} for {want}");
    }
}

#[test]
fn a_film_brings_its_own_sound() {
    let (dir, mut p) = setup(4000);
    let tone: Vec<f32> = (0..144_000).map(|i| 0.3 + i as f32 / 1e6).collect();
    add_sound(&dir, &mut p, "music-1", TrackKind::Music, &tone);
    let px = sc_geometry::SizePx { w: 16, h: 9 };
    let mut item = sc_core::pictures::Picture::new("assets/f.png".into(), px, 1000 * MS, 4000 * MS);
    item.fade_ns = 0;
    item.end_tl_ns = 3000 * MS;
    item.film = Some(sc_core::films::Film {
        track_id: "film-1".into(),
        sound_id: Some("music-1".into()),
        src_in_ns: 500 * MS,
        speed: Speed::ONE,
        extra: Extra::new(),
    });
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 4000)];
    doc.edl.clips[0].muted = true;
    doc.pictures = vec![item];
    let mut a = TimelineAudio::new(
        Arc::new(p.clone()),
        dir.path(),
        Arc::new(SctrkDecoder),
        doc,
        RATE,
    );
    let out = read(&mut a, 4 * RATE as usize);
    assert_eq!(out[40_000], 0.0);
    let at = |ms: i64| src_index(out[ms as usize * 48] - 0.3);
    assert_eq!((at(2000), at(2900)), (1500 * 48, 2400 * 48));
    assert_eq!(out[145_000], 0.0);
}

#[test]
fn a_voice_effect_changes_only_its_own_track() {
    let dir = TempDir::new("tl-effect");
    let mut p = project();
    let buzz = |hz: usize| -> Vec<f32> {
        let period = 48_000 / hz;
        (0..192_000)
            .map(|i| if i % period < period / 2 { 0.2 } else { -0.2 })
            .collect()
    };
    write_audio(dir.path(), &mut p, "mic", RATE, 1, 0, &buzz(200));
    write_audio(dir.path(), &mut p, "sys", RATE, 1, 0, &buzz(1000));
    p.recording.tracks[1].kind = TrackKind::SystemAudio;
    let mut doc = Doc::of(&p);
    doc.edl.clips = vec![clip(0, 4000)];
    let plain = doc.clone();
    let lim = sc_core::edit::Limits::of(&p, 4000 * MS);
    let op = sc_core::edit::EditOp::SetVoiceEffect {
        track_id: "mic".into(),
        effect: Some(sc_core::voice_effect::VoiceEffect::Echo),
    };
    doc = sc_core::edit::apply(&doc, &op, &lim).expect("applies");
    let alone = |only: &str, doc: &Doc| {
        let mut a = TimelineAudio::with_tracks(
            Arc::new(p.clone()),
            dir.path(),
            Arc::new(SctrkDecoder),
            doc.clone(),
            RATE,
            Some(vec![only.into()]),
        );
        read(&mut a, RATE as usize)
    };
    assert_eq!(alone("sys", &doc), alone("sys", &plain));
    let (with, without) = (alone("mic", &doc), alone("mic", &plain));
    let off = |a: usize| (with[a] - 0.9 * without[a]).abs();
    assert!((4800..13_000).all(|i| off(i) < 1e-3), "too early");
    assert!((14_000..48_000).any(|i| off(i) > 0.05), "no echo");

    doc.edl.clips[0].fx.reversed = true;
    let back = alone("mic", &doc);
    assert!(rms(&back[24_000..]) > 0.1);
    let steepest = |v: &[f32]| {
        v.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    };
    assert!(
        steepest(&back[5000..]) <= steepest(&with[5000..]) + 0.05,
        "a click"
    );
}
