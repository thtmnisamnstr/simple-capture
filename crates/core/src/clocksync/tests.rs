use super::*;

const MS: i64 = 1_000_000;
const S: i64 = 1_000_000_000;
const BASE: i64 = 1_000 * S;

struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn exp(&mut self, mean_ns: f64) -> i64 {
        (-mean_ns * (1.0 - self.unit()).ln()).round() as i64
    }
}

struct Clocks {
    offset: i64,
    skew: f64,
}

impl Clocks {
    fn phone(&self, mac: i64) -> i64 {
        mac + self.offset + (self.skew * (mac - BASE) as f64).round() as i64
    }
}

struct Plan {
    bursts: usize,
    every_ns: i64,
    sample_outliers: f64,
    burst_outliers: f64,
}

/// Bursts of 8 pings 20 ms apart; each leg 1 ms plus exponential jitter (mean 3 ms); an
/// outlier ping or a whole outlier burst waits 80 ms more on the way to the phone.
fn pings(c: &Clocks, plan: &Plan, rng: &mut Rng) -> Vec<SyncSample> {
    let mut out = Vec::new();
    for b in 0..plan.bursts {
        let slow_burst = rng.unit() < plan.burst_outliers;
        for i in 0..8 {
            let t1 = BASE + b as i64 * plan.every_ns + i * 20 * MS;
            let mut d1 = MS + rng.exp(3e6);
            let d2 = MS + rng.exp(3e6);
            if slow_burst || rng.unit() < plan.sample_outliers {
                d1 += 80 * MS;
            }
            let t2 = c.phone(t1 + d1);
            let t3 = t2 + 100_000;
            let t4 = t1 + d1 + 100_000 + d2;
            out.push(SyncSample { t1, t2, t3, t4 });
        }
    }
    out
}

fn ten_minutes() -> Plan {
    Plan {
        bursts: 41,
        every_ns: 15 * S,
        sample_outliers: 0.1,
        burst_outliers: 0.1,
    }
}

#[test]
fn offset_within_1_ms_and_skew_within_2_ppm_over_10_minutes() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    for offset in [5 * S, -5 * S] {
        for ppm in [50.0, -50.0] {
            for _ in 0..8 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let c = Clocks {
                    offset,
                    skew: ppm * 1e-6,
                };
                let samples = pings(&c, &ten_minutes(), &mut Rng(seed | 1));
                let f = fit(&samples).expect("fit");
                let mid = BASE + 300 * S;
                let err = f.phone_of_mac(mid) - c.phone(mid);
                assert!(
                    err.abs() < MS,
                    "offset {offset} skew {ppm}: {err} ns at the midpoint ({f:?})"
                );
                assert!(
                    (f.skew_ppm() - ppm).abs() < 2.0,
                    "offset {offset} skew {ppm}: fitted {} ppm",
                    f.skew_ppm()
                );
                assert!(f.bursts >= 2 && f.bursts <= 41);
            }
        }
    }
}

#[test]
fn slow_bursts_are_dropped_by_the_refit() {
    let c = Clocks {
        offset: 5 * S,
        skew: 20e-6,
    };
    let mut samples = pings(
        &c,
        &Plan {
            bursts: 41,
            every_ns: 15 * S,
            sample_outliers: 0.0,
            burst_outliers: 0.0,
        },
        &mut Rng(7),
    );
    for s in samples
        .iter_mut()
        .filter(|s| (s.t1 - BASE) / (15 * S) % 10 == 3)
    {
        s.t2 += 80 * MS;
        s.t3 += 80 * MS;
        s.t4 += 80 * MS;
    }
    let f = fit(&samples).expect("fit");
    assert!(f.bursts <= 41 - 4, "the slow bursts are dropped: {f:?}");
    assert!((f.phone_of_mac(BASE + 300 * S) - c.phone(BASE + 300 * S)).abs() < MS);
}

#[test]
fn one_burst_gives_the_offset_and_no_skew() {
    let c = Clocks {
        offset: -5 * S,
        skew: 50e-6,
    };
    let plan = Plan {
        bursts: 1,
        every_ns: 15 * S,
        sample_outliers: 0.1,
        burst_outliers: 0.0,
    };
    for seed in 1..20 {
        let samples = pings(&c, &plan, &mut Rng(seed * 7919));
        let f = fit(&samples).expect("fit");
        assert_eq!(f.bursts, 1);
        assert_eq!(f.skew, 0.0);
        let mid = BASE + 70 * MS;
        let err = (f.phone_of_mac(mid) - c.phone(mid)).abs();
        assert!(
            err <= f.rtt_ns / 2 + 1,
            "within half the delay: {err} ns, {f:?}"
        );
        assert!(f.rtt_ns > 2 * MS && f.rtt_ns < MAX_DELAY_NS);
    }
}

#[test]
fn skew_needs_three_bursts_over_a_minute() {
    let c = Clocks {
        offset: S,
        skew: 50e-6,
    };
    let short = Plan {
        bursts: 4,
        every_ns: 15 * S,
        sample_outliers: 0.0,
        burst_outliers: 0.0,
    };
    assert_eq!(fit(&pings(&c, &short, &mut Rng(3))).expect("fit").skew, 0.0);
    let two = Plan {
        bursts: 2,
        every_ns: 90 * S,
        ..short
    };
    assert_eq!(fit(&pings(&c, &two, &mut Rng(3))).expect("fit").skew, 0.0);
    let enough = Plan {
        bursts: 6,
        every_ns: 15 * S,
        ..short
    };
    assert!(fit(&pings(&c, &enough, &mut Rng(3))).expect("fit").skew > 0.0);
}

#[test]
fn a_skew_over_200_ppm_is_refused() {
    let c = Clocks {
        offset: S,
        skew: 300e-6,
    };
    let f = fit(&pings(
        &c,
        &Plan {
            bursts: 41,
            every_ns: 15 * S,
            sample_outliers: 0.0,
            burst_outliers: 0.0,
        },
        &mut Rng(11),
    ))
    .expect("fit");
    assert_eq!(f.skew, 0.0);
}

#[test]
fn unusable_delays_give_no_fit() {
    assert_eq!(fit(&[]), None);
    let late = SyncSample {
        t1: BASE,
        t2: BASE + 300 * MS,
        t3: BASE + 300 * MS,
        t4: BASE + 600 * MS,
    };
    let backwards = SyncSample {
        t1: BASE,
        t2: BASE + 10 * MS,
        t3: BASE + 30 * MS,
        t4: BASE + 5 * MS,
    };
    assert_eq!(fit(&[late, backwards]), None);
}

#[test]
fn the_inverse_undoes_the_fit() {
    let f = ClockFit {
        anchor_mac_ns: BASE,
        offset_ns: 5 * S + 123,
        skew: -47.5e-6,
        rtt_ns: 0,
        residual_ns: 0,
        bursts: 3,
    };
    for m in [BASE - 3600 * S, BASE, BASE + 17 * S, BASE + 3600 * S] {
        assert!((f.mac_of_phone(f.phone_of_mac(m)) - m).abs() <= 1);
    }
}
