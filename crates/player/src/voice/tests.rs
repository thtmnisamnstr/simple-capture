use super::*;

fn noise(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (f64::from(*seed) / f64::from(u32::MAX) * 2.0 - 1.0) as f32
}

fn block(db: f64) -> Block {
    let peak = 10f64.powf(db / 20.0);
    Block {
        loud: (peak * peak) as f32,
        peak: peak as f32,
    }
}

#[test]
fn a_1_khz_tone_measures_what_the_standard_says() {
    let mut w = KWeight::default();
    let mut sum = 0.0;
    for i in 0..96_000 {
        let s = (f64::from(i) * 2.0 * std::f64::consts::PI * 997.0 / 48_000.0).sin();
        let k = w.next(s as f32);
        if i >= 48_000 {
            sum += k * k;
        }
    }
    assert!((lufs(sum / 48_000.0) - -3.01).abs() < 0.05);
}

#[test]
fn quiet_and_loud_speech_come_out_alike_and_pauses_keep_the_gain() {
    let mut b = vec![block(-30.0); 100];
    b.extend(vec![block(-80.0); 60]);
    b.extend(vec![block(-20.0); 100]);
    let g = gains_db(&b);
    let after = |i: usize| f64::from(g[i]) + lufs(f64::from(b[i].loud));
    assert!((after(40) - TARGET).abs() < 0.5, "{}", after(40));
    assert!((after(220) - TARGET).abs() < 0.5, "{}", after(220));
    assert!(
        g[100..160].iter().all(|x| *x < 16.0),
        "a pause is not turned up more than the speech around it"
    );
    assert!(g.windows(2).all(|w| (w[0] - w[1]).abs() < 1.5), "no jumps");
}

#[test]
fn nothing_is_pushed_past_full_scale() {
    let mut b = vec![block(-40.0); 200];
    b[100].peak = 0.9;
    let g = gains_db(&b);
    assert!(
        g[99..=101]
            .iter()
            .all(|x| 0.9 * 10f32.powf(x / 20.0) < 0.85)
    );
    assert!(g[50] > 14.0);
}

#[test]
fn a_silent_track_stays_as_it_is() {
    assert_eq!(gains_db(&vec![block(-200.0); 50]), vec![0.0; 50]);
    assert!(gains_db(&[]).is_empty());
}

#[test]
fn the_transform_goes_there_and_back() {
    let mut seed = 7;
    let frames: Vec<f32> = (0..N * 2).map(|_| noise(&mut seed)).collect();
    let mut s = Spectrum::new(N);
    s.window.fill(1.0);
    s.load(&frames);
    s.transform();
    s.inverse();
    for (i, f) in frames.as_chunks::<2>().0.iter().enumerate() {
        assert!((s.re[i] - f[0]).abs() < 1e-4 && (s.im[i] - f[1]).abs() < 1e-4);
    }
}

#[test]
fn a_kept_measurement_is_used_only_for_the_file_it_was_made_from() {
    let m = Measured {
        blocks: vec![block(-20.0), block(-30.0)],
        noise: vec![0.5; N / 2 + 1],
    };
    let v = to_bytes(&m, 77);
    assert_eq!(from_bytes(&v, 77), Some(m));
    assert_eq!(from_bytes(&v, 78), None);
    assert_eq!(from_bytes(&v[..v.len() - 1], 77), None);
    assert_eq!(from_bytes(b"", 77), None);
}
