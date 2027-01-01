use pleochroma_ai::env::{TierSensitivity, flat_len};

use super::*;

fn sensitivity(base: f32) -> TierSensitivity {
    TierSensitivity {
        components: [
            base,
            base + 1.0,
            base + 2.0,
            base + 3.0,
            base + 4.0,
            base + 5.0,
            base + 6.0,
        ],
        score: base * 10.0,
        forward_probe: true,
    }
}

fn label(tiers: Vec<Option<TierSensitivity>>, gain: Option<f32>) -> TeacherLabel {
    TeacherLabel {
        tiers,
        oracle_gain: gain,
        oracle_scale: gain.map(|_| 1.0),
        action_target: None,
        evaluations: 0,
    }
}

/// A sample of a stone with `n` tiers whose state starts with `marker` and whose oracle
/// gain is `marker`.
fn sample(marker: f32, n: usize) -> LabelledSample {
    let mut state = vec![0.0; flat_len(4)];
    state[0] = marker;
    let tiers = (0..n).map(|k| Some(sensitivity(k as f32))).collect();
    LabelledSample::new(state, vec![true; n], &label(tiers, Some(marker)))
}

#[test]
fn a_label_becomes_one_row_per_tier_with_nan_for_what_is_missing() {
    let tiers = vec![Some(sensitivity(1.0)), None, Some(sensitivity(3.0))];
    let s = LabelledSample::new(vec![0.5; 4], vec![true, false, true], &label(tiers, None));
    assert_eq!(s.sensitivities.len(), 3);
    assert_eq!(s.score_slopes.len(), 3);
    assert_eq!(s.sensitivities[0], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    assert_eq!(s.score_slopes[0], 10.0);
    // A tier without a label is all NaN, with a NaN score slope.
    assert!(s.sensitivities[1].iter().all(|v| v.is_nan()));
    assert!(s.score_slopes[1].is_nan());
    assert_eq!(s.sensitivities[2], [3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    // No oracle gain is NaN as well.
    assert!(s.oracle_gain.is_nan());
    assert_eq!(s.free, [true, false, true]);
    assert!(s.action_targets.iter().all(|v| v.is_nan()));
}

#[test]
fn a_verified_action_keeps_its_zero_coordinates_through_replay_eviction() {
    let mut measured = label(vec![None; 3], None);
    measured.action_target = Some(vec![0.75, 0.0, -0.25]);
    assert!(label_is_informative(&measured));
    let mut replay = LabelledStates::new(1);
    replay.push(sample(1.0, 2)).unwrap();
    replay
        .push(LabelledSample::new(
            vec![0.0; flat_len(3)],
            vec![true; 3],
            &measured,
        ))
        .unwrap();
    assert_eq!(replay.row(0).unwrap().actions, [0.75, 0.0, -0.25]);
    measured.action_target = Some(vec![0.75, f32::NAN, -0.25]);
    let invalid = LabelledSample::new(vec![], vec![true; 3], &measured);
    assert!(invalid.action_targets.iter().all(|v| v.is_nan()));
}

#[test]
fn a_yield_that_cannot_be_measured_stays_a_nan_entry_of_a_labelled_tier() {
    let mut yieldless = sensitivity(2.0);
    yieldless.components[3] = f32::NAN;
    let s = LabelledSample::new(
        vec![0.0; 2],
        vec![true],
        &label(vec![Some(yieldless)], Some(0.0)),
    );
    assert_eq!(s.sensitivities[0][..3], [2.0, 3.0, 4.0]);
    assert!(s.sensitivities[0][3].is_nan());
    assert_eq!(s.oracle_gain, 0.0);
}

#[test]
fn the_rows_follow_the_free_mask_not_the_labels_length() {
    // A shorter label leaves the extra tiers unlabelled; a longer one is cut.
    let short = LabelledSample::new(
        vec![0.0],
        vec![true; 3],
        &label(vec![Some(sensitivity(1.0))], None),
    );
    assert_eq!(short.sensitivities.len(), 3);
    assert!(short.score_slopes[1].is_nan() && short.score_slopes[2].is_nan());
    let long = LabelledSample::new(
        vec![0.0],
        vec![true; 1],
        &label(vec![Some(sensitivity(1.0)), Some(sensitivity(2.0))], None),
    );
    assert_eq!(long.sensitivities.len(), 1);
}

#[test]
fn a_label_is_informative_with_a_finite_component_or_gain() {
    assert!(!label_is_informative(&label(vec![None, None], None)));
    assert!(!label_is_informative(&label(Vec::new(), None)));
    assert!(label_is_informative(&label(vec![None], Some(0.0))));
    assert!(label_is_informative(&label(
        vec![Some(sensitivity(1.0))],
        None
    )));
    // A gain that is not a number teaches nothing.
    assert!(!label_is_informative(&label(vec![None], Some(f32::NAN))));
    // Nor does a tier whose every figure is NaN.
    let mut blank = sensitivity(1.0);
    blank.components = [f32::NAN; N_COMPONENTS];
    blank.score = f32::NAN;
    assert!(!label_is_informative(&label(vec![Some(blank)], None)));
    // Score slopes are diagnostic only: an unverified direction is not supervision.
    let mut score_only = blank;
    score_only.score = 2.0;
    assert!(!label_is_informative(&label(vec![Some(score_only)], None)));
    // So is a single finite component.
    let mut one = blank;
    one.components[1] = 0.5;
    assert!(label_is_informative(&label(vec![Some(one)], None)));
}

#[test]
fn fresh_rollout_evidence_survives_replay_and_never_overrides_a_teacher_winner() {
    let raw = [0.8, -0.2];
    let mut replay = LabelledStates::new(8);
    for accepted in [false, true] {
        let measured = LabelledSample::new(
            vec![0.0; flat_len(2)],
            vec![true; 2],
            &label(vec![None; 2], Some(0.0)),
        )
        .with_rollout_evidence(&raw, accepted);
        replay.push(measured).unwrap();
    }
    let mut winner = label(vec![None; 2], Some(2.0));
    winner.action_target = Some(vec![-0.7, 0.0]);
    replay
        .push(
            LabelledSample::new(vec![0.0; flat_len(2)], vec![true; 2], &winner)
                .with_rollout_evidence(&raw, false),
        )
        .unwrap();
    let restored = round_trip(&replay);
    let [failed, accepted, winner] = [0, 1, 2].map(|i| restored.row(i).unwrap());
    assert!(failed.rejected);
    assert!(!accepted.rejected && !winner.rejected);
    assert_eq!(failed.actions, raw);
    assert_eq!(accepted.actions, raw);
    assert_eq!(winner.actions, [-0.7, 0.0]);
    assert_eq!([failed.gain, accepted.gain, winner.gain], [0.0, 0.0, 2.0]);
}

#[test]
fn replay_utility_is_decided_after_attaching_measured_rollout_evidence() {
    let mut state = vec![0.0; flat_len(2)];
    state[pleochroma_ai::env::GLOBAL_DIM + pleochroma_ai::env::MOBILITY_INDEX] = 1.0;
    let mut flat = sensitivity(0.0);
    flat.components.fill(1e-5);
    let measured = label(vec![Some(flat), None], Some(0.0));
    let sample = || LabelledSample::new(state.clone(), vec![true; 2], &measured);
    assert!(label_is_informative(&measured));
    assert!(!sample().has_reusable_supervision());
    assert!(
        !sample()
            .with_rollout_evidence(&[0.0, 1.0], false)
            .has_reusable_supervision()
    );
    assert!(
        !sample()
            .with_rollout_evidence(&[1e-8, 0.0], false)
            .has_reusable_supervision()
    );
    assert!(
        sample()
            .with_rollout_evidence(&[0.3, 0.0], false)
            .has_reusable_supervision()
    );
    assert!(
        sample()
            .with_rollout_evidence(&[0.3, 0.0], true)
            .has_reusable_supervision()
    );
}

fn round_trip(replay: &LabelledStates) -> LabelledStates {
    let saved = rmp_serde::to_vec_named(replay).unwrap();
    let wire: SavedReplay = rmp_serde::from_slice(&saved).unwrap();
    wire.into_replay(replay.cap, replay.widths.max_tiers(), replay.byte_limit)
        .unwrap()
}

fn gains(replay: &LabelledStates) -> Vec<f32> {
    replay.rows.iter().map(|(row, _)| row.gain).collect()
}

#[test]
fn eviction_keeps_recent_rows_and_labels_aligned() {
    let mut replay = LabelledStates::new(3);
    assert!(replay.is_empty());
    for marker in 0..5_u16 {
        replay.push(sample(f32::from(marker), 2)).unwrap();
        assert_eq!(replay.len(), (usize::from(marker) + 1).min(3));
    }
    assert_eq!(replay.row(2).unwrap().gain, 4.0);
    for (row, _) in replay.rows.iter() {
        assert_eq!(row.state[0], row.gain);
        assert_eq!(row.free.len(), 2);
        assert_eq!(row.sensitivities.len(), 2);
        assert_eq!(row.score_slopes.len(), 2);
    }
}

#[test]
fn a_capacity_of_zero_still_keeps_the_newest_state() {
    let mut replay = LabelledStates::new(0);
    replay.push(sample(1.0, 1)).unwrap();
    replay.push(sample(2.0, 1)).unwrap();
    assert_eq!(gains(&replay), [2.0]);
}

#[test]
fn byte_eviction_keeps_rows_aligned_and_clear_releases_payload() {
    let mut replay = LabelledStates::new(100);
    let row_bytes = sample(0.0, 2).retained_bytes();
    for marker in [1.0, 2.0] {
        replay.push(sample(marker, 2)).unwrap();
    }
    replay.byte_limit = replay.legacy_budget_bytes();
    replay.push(sample(3.0, 2)).unwrap();
    assert!(replay.rows.reserve_bytes_for_full_epoch() <= replay.byte_limit);
    assert_eq!(replay.bytes, 2 * row_bytes);
    assert_eq!(replay.row(1).unwrap().gain, 3.0);
    replay.clear();
    assert_eq!(replay.retained_bytes(), replay.fixed_bytes());
    assert_eq!(replay.bytes, 0);
    replay.byte_limit = row_bytes - 1;
    replay.push(sample(4.0, 2)).unwrap();
    assert!(replay.is_empty());
    assert_eq!(replay.bytes, 0);
}

#[test]
fn admissible_rows_keep_their_real_tier_counts_and_compact_observations() {
    let mut replay = LabelledStates::new(10);
    for (marker, n) in [(0.0, 1), (1.0, 3), (2.0, 4), (3.0, 2)] {
        replay.push(sample(marker, n)).unwrap();
    }
    for (i, n) in [1, 3, 4, 2].into_iter().enumerate() {
        let row = replay.row(i).unwrap();
        assert_eq!(row.state.len(), flat_len(n));
        assert_eq!(row.free.len(), n);
        assert_eq!(row.sensitivities.len(), n);
        assert_eq!(row.score_slopes.len(), n);
    }
}

#[test]
fn a_wrapped_queue_still_yields_rows_in_order() {
    let mut replay = LabelledStates::new(4);
    for marker in 0..11_u16 {
        replay.push(sample(f32::from(marker), 2)).unwrap();
    }
    assert_eq!(replay.row(3).unwrap().gain, 10.0);
    assert_eq!(gains(&replay), gains(&round_trip(&replay)));
}

#[test]
fn clear_can_be_refilled_and_restarts_the_eviction_stream() {
    let mut replay = LabelledStates::new(1);
    replay.push(sample(1.0, 2)).unwrap();
    replay.push(sample(2.0, 2)).unwrap();
    assert_eq!(replay.eviction_counter, 1);
    replay.clear();
    assert!(replay.is_empty());
    assert_eq!(replay.eviction_counter, 0);
    replay.push(sample(3.0, 1)).unwrap();
    assert_eq!(gains(&replay), [3.0]);
}

#[test]
fn replay_budget_includes_queue_capacity_and_eviction_keeps_rows_aligned() {
    let mut replay = LabelledStates::with_budget(10, 1024 * 1024, 4).unwrap();
    for i in 0..10_u16 {
        replay.push(sample(f32::from(i), 2)).unwrap();
    }
    replay.byte_limit = replay.legacy_budget_bytes();
    for i in 10..100_u16 {
        replay.push(sample(f32::from(i), 2)).unwrap();
        assert!(replay.rows.reserve_bytes_for_full_epoch() <= replay.byte_limit);
        for (row, _) in replay.rows.iter() {
            assert_eq!(row.state[0], row.gain);
        }
        assert_eq!(replay.row(replay.len() - 1).unwrap().gain, f32::from(i));
    }
}

#[test]
fn compact_rows_preserve_real_values_and_resume_eviction_sequence() {
    let mut state: Vec<f32> = (0..flat_len(2)).map(|i| i as f32).collect();
    let expected = state.clone();
    state.resize(flat_len(4), 0.0);
    let mut replay = LabelledStates::with_budget(5, 8 * 1024 * 1024, 4).unwrap();
    replay
        .push(LabelledSample::new(
            state,
            vec![true, false],
            &label(vec![None; 2], Some(1.0)),
        ))
        .unwrap();
    assert_eq!(replay.row(0).unwrap().state, expected);
    for i in 0..20_u16 {
        replay.push(sample(f32::from(i), 2)).unwrap();
    }
    let mut restored = round_trip(&replay);
    for i in 20..40_u16 {
        replay.push(sample(f32::from(i), 2)).unwrap();
        restored.push(sample(f32::from(i), 2)).unwrap();
    }
    assert_eq!(gains(&replay), gains(&restored));
    for ((original, _), (resumed, _)) in replay.rows.iter().zip(restored.rows.iter()) {
        assert_eq!(original.state, resumed.state);
        assert_eq!(original.state[0], original.gain);
    }
    assert_eq!(replay.row(replay.len() - 1).unwrap().gain, 39.0);
    assert_eq!(replay.bytes, restored.bytes);
}

#[test]
fn invalid_admission_leaves_replay_order_bytes_and_evictions_untouched() {
    let mut replay = LabelledStates::new(1);
    replay.push(sample(1.0, 2)).unwrap();
    let before = rmp_serde::to_vec_named(&replay).unwrap();
    let mut malformed = sample(2.0, 2);
    malformed.state[0] = f32::NAN;
    assert!(replay.push(malformed).is_err());
    let mut infinite = sample(3.0, 2);
    infinite.sensitivities[0][0] = f32::INFINITY;
    assert!(replay.push(infinite).is_err());
    assert_eq!(rmp_serde::to_vec_named(&replay).unwrap(), before);
}

#[test]
fn exploration_without_noise_is_the_deterministic_policy_and_draws_nothing() {
    let mean = [0.5, -1.0, 0.25];
    let mut rng = Prng::new(9);
    let before = rng.clone();
    assert_eq!(explore_raw(&mean, &[true; 3], 0.0, &mut rng), mean);
    assert_eq!(explore_raw(&mean, &[true; 3], -1.0, &mut rng), mean);
    assert_eq!(rng, before, "no random number may be drawn");
}

#[test]
fn exploration_noise_is_reproducible_and_skips_tiers_that_are_not_free() {
    let mean = [0.5, -1.0, 0.25, 1.0];
    let free = [true, false, true, false];
    let a = explore_raw(&mean, &free, 0.3, &mut Prng::new(4));
    let b = explore_raw(&mean, &free, 0.3, &mut Prng::new(4));
    assert_eq!(a, b);
    assert_ne!(a[0], mean[0]);
    assert_ne!(a[2], mean[2]);
    assert_eq!((a[1], a[3]), (mean[1], mean[3]));
    // Tiers that are not free draw nothing: the free tiers see the same numbers as in a
    // stream that never met the others.
    let mut reference = Prng::new(4);
    assert_eq!(a[0], 0.3f32.mul_add(reference.standard_normal(), mean[0]));
    assert_eq!(a[2], 0.3f32.mul_add(reference.standard_normal(), mean[2]));
    // A mask shorter than the mean marks the missing tiers as not free.
    let short = explore_raw(&mean, &[true], 0.3, &mut Prng::new(4));
    assert_eq!(short[0], a[0]);
    assert_eq!(short[1..], mean[1..]);
}

#[test]
fn exploration_noise_has_the_requested_spread() {
    let mut rng = Prng::new(11);
    let n = 20_000;
    let mean = vec![0.0; n];
    let draws = explore_raw(&mean, &vec![true; n], 0.3, &mut rng);
    let average = draws.iter().sum::<f32>() / n as f32;
    let variance = draws.iter().map(|d| (d - average).powi(2)).sum::<f32>() / n as f32;
    assert!(average.abs() < 0.01, "{average}");
    assert!((variance.sqrt() - 0.3).abs() < 0.01, "{}", variance.sqrt());
}
