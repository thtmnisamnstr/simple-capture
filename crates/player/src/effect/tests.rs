use super::*;

const RATE: u32 = 48_000;

/// Something like a voice: a buzz at 140 Hz with its overtones, louder around 700 Hz, that stops
/// for a fifth of every second.
fn voice(at: i64) -> [f32; CH] {
    let t = at as f64 / f64::from(RATE);
    if at < 0 || t.fract() > 0.8 {
        return [0.0; CH];
    }
    let v: f64 = (1..20)
        .map(|h| {
            let hz = 140.0 * f64::from(h);
            let loud = 1.0 / (1.0 + ((hz - 700.0) / 300.0).powi(2));
            loud * (std::f64::consts::TAU * (hz * t).fract() + f64::from(h)).sin()
        })
        .sum();
    [v as f32 * 0.12; CH]
}

/// `frames` of the voice from its frame `from` on, changed by `effect`.
fn heard(effect: &VoiceEffect, from: i64, frames: usize) -> Vec<f32> {
    let ns = -(-from * 1_000_000_000).div_euclid(i64::from(RATE));
    let (effect, start, skip) = Changer::warm_up(effect, RATE, ns).expect("known");
    assert_eq!(start + skip as i64, from);
    let mut at = start;
    let mut pull = |b: &mut [f32]| {
        for f in b.as_chunks_mut::<CH>().0 {
            *f = voice(at);
            at += 1;
        }
        Ok(())
    };
    let mut c = Changer::new(effect, RATE, start, skip, &mut pull).expect("new");
    let mut out = vec![0f32; frames * CH];
    for part in out.chunks_mut(2 * 700) {
        c.read(part, &mut pull).expect("read");
    }
    out
}

fn left(v: &[f32]) -> Vec<f32> {
    v.iter().step_by(CH).copied().collect()
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|s| s * s).sum::<f32>() / v.len() as f32).sqrt()
}

/// How loud `hz` is in `v`.
fn tone(v: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, s) in v.iter().enumerate() {
        let (sin, cos) = (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin_cos();
        re += f64::from(*s) * cos;
        im += f64::from(*s) * sin;
    }
    re.hypot(im) / v.len() as f64
}

/// The pitch of a buzz: the lowest frequency whose overtones hold the most.
fn pitch(v: &[f32]) -> f64 {
    let all = |hz: f64| (1..9).map(|h| tone(v, hz * f64::from(h))).sum::<f64>();
    let hz = (60..300).map(f64::from);
    hz.max_by(|a, b| all(*a).total_cmp(&all(*b))).expect("some")
}

#[test]
fn every_effect_is_heard_and_about_as_loud_as_the_voice() {
    let plain: Vec<f32> = (0..48_000).map(|i| voice(48_000 + i)[0]).collect();
    for e in &VoiceEffect::ALL {
        let v = left(&heard(e, 48_000, 48_000));
        let k = rms(&v) / rms(&plain);
        assert!((0.5..2.0).contains(&k), "{e:?}: {k}");
        let peak = v.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak <= 1.0, "{e:?}: {peak}");
        let off: f32 = v.iter().zip(&plain).map(|(a, b)| (a - b).abs()).sum();
        assert!(off / 48_000.0 > 0.02, "{e:?} changes nothing");
    }
}

#[test]
fn an_effect_sounds_the_same_wherever_it_starts() {
    use VoiceEffect::*;
    for e in [Robot, Telephone, Megaphone, Echo, Hall, Underwater] {
        let (long, late) = (heard(&e, 96_000, 24_000), heard(&e, 107_000, 13_000));
        let late: Vec<(f32, &f32)> = long[22_000..].iter().copied().zip(&late).collect();
        let off = late
            .iter()
            .map(|(a, b)| (a - **b).abs())
            .fold(0.0, f32::max);
        assert!(off < 0.02, "{e:?}: {off}");
    }
}

#[test]
fn a_pitch_goes_where_the_effect_says() {
    for (e, hz) in [
        (VoiceEffect::Deep, 111.0),
        (VoiceEffect::High, 176.0),
        (VoiceEffect::Helium, 235.0),
        (VoiceEffect::Giant, 88.0),
        (VoiceEffect::Robot, 110.0),
    ] {
        let v = left(&heard(&e, 50_000, 24_000));
        let found = pitch(&v);
        assert!((found - hz).abs() <= 2.0, "{e:?}: {found} Hz");
    }
}

#[test]
fn words_stay_in_time() {
    for e in &VoiceEffect::ALL {
        let v = left(&heard(e, 48_000, 48_000));
        let (word, pause) = (rms(&v[14_400..33_600]), rms(&v[44_600..47_000]));
        let rings = matches!(e, VoiceEffect::Echo | VoiceEffect::Hall);
        assert!(rings || pause < word * 0.1, "{e:?}: {pause} of {word}");
        assert!(rms(&v[2_400..4_800]) > word * 0.3, "{e:?} starts late");
    }
}

#[test]
fn an_effect_of_a_later_version_is_not_played() {
    let e = VoiceEffect::Other("ghost".into());
    assert!(Changer::warm_up(&e, RATE, 0).is_none());
}
