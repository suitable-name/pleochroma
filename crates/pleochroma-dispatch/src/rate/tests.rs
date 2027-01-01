//! Tests for [`RateModel`], [`ChunkPolicy`] and [`marginal_rate`].

use super::*;

#[test]
fn marginal_rate_divides_samples_by_elapsed_seconds() {
    assert_eq!(marginal_rate(100, Duration::from_secs(2)), Some(50.0));
    assert_eq!(marginal_rate(0, Duration::from_secs(1)), None);
    assert_eq!(marginal_rate(100, Duration::ZERO), None);
}

/// two progress reports read back to back (20 microseconds apart) are not a
/// throughput; the shortest span that counts is 50 ms.
#[test]
fn marginal_rate_refuses_a_span_under_the_minimum() {
    assert_eq!(marginal_rate(4, Duration::from_micros(20)), None);
    assert_eq!(marginal_rate(4, Duration::from_millis(49)), None);
    assert_eq!(marginal_rate(4, Duration::from_millis(50)), Some(80.0));
}

/// the whole-chunk wall time the model falls back to has no minimum span: a fast
/// lane whose chunk took 2 ms is still calibrated.
#[test]
fn a_short_wall_time_still_calibrates_a_model() {
    let mut model = RateModel::new(1.0);
    assert_eq!(
        model.observe(8, Duration::from_millis(2), None),
        Some(4000.0)
    );
    assert!(model.is_calibrated());
}

/// the values of the policies the desktop used before it took them from this
/// crate (`remote_chunk_samples` with 22 s and 90 s, `live_chunk_samples`), so the move
/// cannot change a chunk size unnoticed. Each row is `(rate, expected)`.
#[test]
fn the_presets_size_chunks_like_the_desktop_did() {
    let remote: [(f64, u32); 5] = [
        (0.01, 32),
        (1.0, 32),
        (1.5, 33),
        (1000.0, 22_000),
        (1e9, 65_536),
    ];
    for (rate, expected) in remote {
        assert_eq!(
            ChunkPolicy::EXPORT.samples_for_rate(rate),
            expected,
            "{rate}"
        );
    }
    let coordinator: [(f64, u32); 4] = [(0.01, 32), (0.5, 45), (100.0, 9000), (1e9, 65_536)];
    for (rate, expected) in coordinator {
        assert_eq!(
            ChunkPolicy::COORDINATOR_EXPORT.samples_for_rate(rate),
            expected,
            "{rate}"
        );
    }
    assert_eq!(ChunkPolicy::EXPORT.first_chunk_samples(), 8);
    assert_eq!(ChunkPolicy::COORDINATOR_EXPORT.first_chunk_samples(), 8);
    assert_eq!(ChunkPolicy::COORDINATOR_EXPORT.min_samples, 32);
    let live = ChunkPolicy::LIVE;
    assert_eq!(live.first_chunk_samples(), 8);
    assert_eq!(live.min_samples, 2);
    assert_eq!(live.max_samples, 65_536);
    let live_rows: [(f64, f64, u32); 6] = [
        (0.1, 1.5, 2),
        (2.0, 1.5, 3),
        (100.0, 1.5, 150),
        (100.0, 30.0, 3000),
        (100.0, 8.0, 800),
        (1e9, 1.5, 65_536),
    ];
    for (rate, secs, expected) in live_rows {
        let policy = live.with_target(Duration::from_secs_f64(secs));
        assert_eq!(
            policy.samples_for_rate(rate),
            expected,
            "{rate} for {secs} s"
        );
    }
}

/// a wanted size is rounded half up at exactly `.5`, and below it down.
#[test]
fn samples_for_rate_rounds_half_up() {
    let policy = ChunkPolicy {
        target: Duration::from_secs(1),
        min_samples: 1,
        max_samples: 1000,
        calibration_samples: 1,
    };
    assert_eq!(policy.samples_for_rate(2.5), 3);
    assert_eq!(policy.samples_for_rate(3.5), 4);
    assert_eq!(policy.samples_for_rate(2.49), 2);
    assert_eq!(policy.samples_for_rate(999.5), 1000);
}

/// the tail share is a whole number of samples, cut at the whole part: 10 samples
/// left for a lane with a third of the rate is `ceil(3.33)` = 4, and 9 left is 3.
#[test]
fn the_tail_share_is_a_whole_number_of_samples() {
    let policy = ChunkPolicy {
        target: Duration::from_secs(1000),
        min_samples: 1,
        max_samples: 1000,
        calibration_samples: 1,
    };
    assert_eq!(policy.tail_aware_samples(1.0, 10, 3.0), 4);
    assert_eq!(policy.tail_aware_samples(1.0, 9, 3.0), 3);
    assert_eq!(policy.tail_aware_samples(1.0, 2000, 1.0), 1000);
}

/// every fallback of `tail_aware_samples` gives the plain rate-sized chunk, and the
/// share never goes below the floor or above the ceiling.
#[test]
fn tail_aware_sizing_falls_back_to_the_rate_sized_chunk() {
    let policy = ChunkPolicy {
        target: Duration::from_secs(10),
        min_samples: 5,
        max_samples: 100,
        calibration_samples: 1,
    };
    let plain = policy.samples_for_rate(8.0);
    assert_eq!(plain, 80);
    assert_eq!(
        policy.tail_aware_samples(8.0, 0, 8.0),
        plain,
        "nothing left"
    );
    for sum_rates in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            policy.tail_aware_samples(8.0, 50, sum_rates),
            plain,
            "{sum_rates}"
        );
    }
    // A rate that is no throughput is the floor, whatever is left.
    for rate in [0.0, -3.0, f64::NAN] {
        assert_eq!(policy.tail_aware_samples(rate, 1000, 8.0), 5, "{rate}");
    }
    // The floor masks a share below it; a share at or above the ceiling is the ceiling.
    assert_eq!(
        policy.tail_aware_samples(8.0, 2, 80.0),
        5,
        "share 1 -> floor"
    );
    assert_eq!(
        policy.tail_aware_samples(8.0, 5000, 8.0),
        80,
        "share 5000 -> by target"
    );
    let wide = ChunkPolicy {
        target: Duration::from_secs(1000),
        ..policy
    };
    assert_eq!(
        wide.tail_aware_samples(8.0, 5000, 8.0),
        100,
        "share >= max -> max"
    );
}

/// a policy whose floor is above its ceiling keeps the ceiling.
#[test]
fn a_floor_above_the_ceiling_is_clamped_to_the_ceiling() {
    let policy = ChunkPolicy {
        target: Duration::from_secs(1),
        min_samples: 50,
        max_samples: 20,
        calibration_samples: 1,
    };
    assert_eq!(policy.samples_for_rate(1.0), 20);
    assert_eq!(policy.samples_for_rate(1000.0), 20);
}

/// the model ignores an infinite or zero reported rate and measures wall time.
#[test]
fn observe_ignores_an_unusable_reported_rate() {
    let mut model = RateModel::new(1.0);
    assert_eq!(
        model.observe(10, Duration::from_secs(1), Some(0.0)),
        Some(10.0)
    );
    let mut model = RateModel::new(1.0);
    assert_eq!(
        model.observe(10, Duration::from_secs(1), Some(f64::INFINITY)),
        Some(10.0)
    );
}

/// the chunk sample ceiling is the worker's per-request cap (the worker re-exports it as
/// `MAX_SAMPLES_PER_REQUEST`), so its value is pinned: a change is a change of what a worker
/// accepts.
#[test]
fn the_chunk_ceiling_is_the_workers_request_ceiling() {
    assert_eq!(DEFAULT_MAX_CHUNK_SAMPLES, 65_536);
    assert_eq!(ChunkPolicy::EXPORT.max_samples, DEFAULT_MAX_CHUNK_SAMPLES);
    assert_eq!(ChunkPolicy::LIVE.max_samples, DEFAULT_MAX_CHUNK_SAMPLES);
}

#[test]
fn samples_for_rate_clamps_and_survives_non_finite_rates() {
    let policy = ChunkPolicy::EXPORT;
    // Every rate that is no usable throughput gives the floor, +inf included (its product
    // with the target is not finite), and each one is pinned to that value.
    for rate in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -100.0, 0.0] {
        assert_eq!(policy.samples_for_rate(rate), 32, "{rate}");
    }
    assert_eq!(policy.samples_for_rate(1e12), DEFAULT_MAX_CHUNK_SAMPLES);
}

#[test]
fn a_degenerate_policy_still_yields_positive_chunks() {
    let policy = ChunkPolicy {
        target: Duration::from_secs(1),
        min_samples: 0,
        max_samples: 0,
        calibration_samples: 0,
    };
    assert_eq!(policy.samples_for_rate(1000.0), 1);
    assert_eq!(policy.first_chunk_samples(), 1);
    assert_eq!(ChunkPolicy::fixed(0).samples_for_rate(5.0), 1);
}

#[test]
fn fixed_policy_ignores_the_rate() {
    let policy = ChunkPolicy::fixed(7);
    for rate in [0.0, 1.0, 1e6, f64::NAN] {
        assert_eq!(policy.samples_for_rate(rate), 7);
    }
    assert_eq!(policy.first_chunk_samples(), 7);
}

#[test]
fn an_uncalibrated_model_reports_its_guess() {
    let model = RateModel::new(1000.0);
    assert!(!model.is_calibrated());
    assert_eq!(model.rate(), 1000.0);
    assert_eq!(model.estimate(), None);
}

/// a guess that is not a usable number would make the pool's `sum_rates` NaN or
/// infinite; it is `0.0` instead, through `new` and `calibrated` alike.
#[test]
fn a_non_finite_or_negative_guess_is_zero() {
    for guess in [f64::NAN, -3.0, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(RateModel::new(guess).rate(), 0.0, "new({guess})");
        let calibrated = RateModel::calibrated(guess);
        assert_eq!(calibrated.rate(), 0.0, "calibrated({guess})");
        assert!(!calibrated.is_calibrated(), "calibrated({guess})");
    }
    assert_eq!(RateModel::new(0.0).rate(), 0.0);
    assert_eq!(RateModel::new(12.5).rate(), 12.5);
}

#[test]
fn the_first_measurement_replaces_the_guess_outright() {
    let mut model = RateModel::new(1000.0);
    assert_eq!(
        model.observe(8, Duration::from_millis(80), None),
        Some(100.0)
    );
    assert!(model.is_calibrated());
    assert_eq!(model.rate(), 100.0);
    assert_eq!(ChunkPolicy::EXPORT.samples_for_rate(model.rate()), 2200);
}

#[test]
fn a_reported_rate_is_preferred_over_wall_clock() {
    let mut model = RateModel::new(1.0);
    model.observe(10, Duration::from_secs(10), Some(40.0));
    assert_eq!(model.rate(), 40.0);
    // An invalid report falls back to wall clock.
    model = RateModel::new(1.0);
    model.observe(10, Duration::from_secs(10), Some(f64::NAN));
    assert_eq!(model.rate(), 1.0);
    assert!(model.is_calibrated());
}

#[test]
fn a_measurement_of_nothing_leaves_the_model_unchanged() {
    let mut model = RateModel::calibrated(50.0);
    assert_eq!(model.observe(0, Duration::from_secs(1), None), None);
    assert_eq!(model.observe(5, Duration::ZERO, Some(-3.0)), None);
    assert_eq!(model.rate(), 50.0);
}

#[test]
fn calibrated_rejects_an_unusable_rate() {
    assert!(RateModel::calibrated(250.0).is_calibrated());
    assert!(!RateModel::calibrated(0.0).is_calibrated());
    assert!(!RateModel::calibrated(f64::NAN).is_calibrated());
}

#[test]
fn a_staggered_model_is_calibrated_and_hands_out_half_a_chunk_exactly_once() {
    let mut model = RateModel::staggered(250.0);
    assert!(model.is_calibrated());
    assert_eq!(model.rate(), 250.0);
    assert_eq!(model.take_first_chunk_scale(), Some(0.5));
    assert_eq!(model.take_first_chunk_scale(), None);
    // Taking the scale changes nothing else about the model.
    assert_eq!(model.rate(), 250.0);
    assert_eq!(ChunkPolicy::EXPORT.samples_for_rate(model.rate()), 5500);
}

#[test]
fn only_a_staggered_model_carries_a_first_chunk_scale() {
    assert_eq!(RateModel::new(100.0).take_first_chunk_scale(), None);
    assert_eq!(RateModel::calibrated(100.0).take_first_chunk_scale(), None);
    // No usable rate, no calibrated first chunk to halve: a plain uncalibrated model.
    for rate in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        let mut model = RateModel::staggered(rate);
        assert!(!model.is_calibrated(), "{rate}");
        assert_eq!(model.take_first_chunk_scale(), None, "{rate}");
    }
}

#[test]
fn observing_a_chunk_keeps_a_staggered_models_scale_until_it_is_taken() {
    let mut model = RateModel::staggered(100.0);
    model.observe(200, Duration::from_secs(1), None);
    assert_eq!(model.take_first_chunk_scale(), Some(0.5));
}

#[test]
fn scaled_samples_rounds_and_clamps_like_a_rate_sized_chunk() {
    let export = ChunkPolicy::EXPORT;
    assert_eq!(export.scaled_samples(22_000, 0.5), 11_000);
    // Below the 32-sample floor: the floor.
    assert_eq!(export.scaled_samples(40, 0.5), 32);
    assert_eq!(export.scaled_samples(1, 0.5), 32);
    // Above the ceiling: the ceiling.
    assert_eq!(
        export.scaled_samples(DEFAULT_MAX_CHUNK_SAMPLES, 4.0),
        DEFAULT_MAX_CHUNK_SAMPLES
    );
    assert_eq!(export.scaled_samples(100, f64::NAN), 32);
    assert_eq!(ChunkPolicy::INTERACTIVE.scaled_samples(1500, 0.5), 750);
    assert_eq!(ChunkPolicy::fixed(7).scaled_samples(7, 0.5), 7);
}

#[test]
fn later_measurements_blend_with_the_default_weight() {
    let mut model = RateModel::calibrated(100.0);
    model.observe(200, Duration::from_secs(1), None);
    // 0.7 * 100 + 0.3 * 200
    assert!((model.rate() - 130.0).abs() < 1e-9);
}

/// A lane whose true throughput jumps (thermal throttling, another job finishing)
/// converges to the new rate within a handful of noisy chunks.
#[test]
fn the_moving_average_converges_to_a_new_steady_rate() {
    let mut model = RateModel::new(10.0);
    // Calibrate at ~500/s, then the lane speeds up to ~2000/s with +-5 % noise.
    model.observe(500, Duration::from_secs(1), None);
    let noise = [1.05, 0.95, 1.02, 0.98, 1.04, 0.96, 1.01, 0.99];
    for step in 0..24 {
        let rate = 2000.0 * noise[step % noise.len()];
        model.observe(0, Duration::ZERO, Some(rate));
    }
    let error = (model.rate() - 2000.0).abs() / 2000.0;
    assert!(
        error < 0.05,
        "estimate {} not within 5 % of 2000",
        model.rate()
    );
}

/// With plenty remaining, a single lane's tail-aware size equals
/// [`ChunkPolicy::samples_for_rate`]: the share term (`remaining`, since `sum_rates ==
/// rate` for one lane) only binds in the run's tail.
#[test]
fn tail_aware_samples_matches_plain_sizing_for_one_lane_with_plenty_of_room() {
    let policy = ChunkPolicy::EXPORT;
    let rate = 1000.0;
    let plain = policy.samples_for_rate(rate);
    // `remaining` comfortably exceeds the plain chunk many times over.
    let remaining = plain * 50;
    assert_eq!(policy.tail_aware_samples(rate, remaining, rate), plain);
}

/// A single lane's very own tail (nothing else contributes to `sum_rates`) is still
/// capped at what is actually left, never past it -- `share == remaining` exactly.
/// `INTERACTIVE`'s `min_samples` floor is `1`, so it never masks the share term the
/// way `EXPORT`'s 32-sample floor would for a tail this small.
#[test]
fn tail_aware_samples_caps_a_single_lanes_own_tail_at_what_remains() {
    let policy = ChunkPolicy::INTERACTIVE;
    let rate = 1000.0;
    let remaining = 5; // far below the plain target-duration chunk (1500 samples).
    assert_eq!(policy.tail_aware_samples(rate, remaining, rate), remaining);
}

/// Two lanes at a 10:1 rate ratio sharing a small tail: each one's want, converted to the
/// time that lane needs for it (`want / rate`), lands within about one fast-lane chunk
/// duration of the other's, so the slow lane does not take an oversized share.
#[test]
fn tail_aware_samples_shares_a_small_tail_close_to_proportionally() {
    let policy = ChunkPolicy {
        target: Duration::from_millis(300),
        min_samples: 1,
        max_samples: DEFAULT_MAX_CHUNK_SAMPLES,
        calibration_samples: 1,
    };
    let fast_rate = 1000.0;
    let slow_rate = 100.0;
    let sum_rates = fast_rate + slow_rate;
    // Small relative to either lane's own target-duration chunk (300 and 30 samples).
    let remaining = 20;

    let fast_want = policy.tail_aware_samples(fast_rate, remaining, sum_rates);
    let slow_want = policy.tail_aware_samples(slow_rate, remaining, sum_rates);
    assert!(
        fast_want + slow_want <= remaining + 1,
        "shares must not overshoot what is left by more than rounding"
    );

    // The exact shares: ceil(20 * 1000 / 1100) = 19 and ceil(20 * 100 / 1100) = 2, both
    // below the lanes' own target-duration chunks (300 and 30). The time each lane needs
    // for its share is then 19 ms and 20 ms: within one slow sample (10 ms) of each other.
    assert_eq!((fast_want, slow_want), (19, 2));
    let fast_chunk_duration = f64::from(fast_want) / fast_rate;
    let slow_chunk_duration = f64::from(slow_want) / slow_rate;
    assert!(
        (fast_chunk_duration - slow_chunk_duration).abs() <= 1.0 / slow_rate + 1e-9,
        "fast={fast_chunk_duration}s slow={slow_chunk_duration}s"
    );
    // Without tail-awareness the slow lane's plain chunk would be
    // `policy.samples_for_rate(slow_rate)` (30, target-duration, ignoring `remaining`
    // entirely) -- several times the whole tail; the tail-aware share is much smaller.
    assert!(slow_want < policy.samples_for_rate(slow_rate));
}
