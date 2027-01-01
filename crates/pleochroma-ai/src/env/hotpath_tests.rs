//! Regressions for unchanged-identity proposals and ordered scale search.

use super::*;
use crate::env::{teacher::DEFAULT_LINE_SEARCH, test_fixtures::fixture_env, traits::GemstoneRlEnv};
use std::sync::atomic::Ordering::Relaxed;

#[test]
fn unchanged_valid_stone_pays_step_cost_and_reports_its_known_score() {
    let mut env = fixture_env();
    let before = env.current_design().clone();
    let score = env.current_score();
    let action = ContinuousTierAction::new(vec![0.0; before.tiers.len()]);
    let step = env.step_scaled(&action, &DEFAULT_LINE_SEARCH);
    assert_eq!(step.info.rejection, Some(StepRejection::NotImproved));
    assert_eq!(step.info.evaluations, 0);
    assert!(step.info.unchanged);
    assert_eq!(step.info.candidate_score, Some(score));
    assert!(step.info.is_closed);
    assert!(step.info.manufacturability_ok);
    assert_eq!(step.reward, env.config().reward_config.step_cost);
    assert_eq!(env.current_design(), &before);
}

#[test]
fn failed_proposals_are_not_reported_as_preserved_identity_candidates() {
    let mut env = fixture_env();
    let step = env.step(&ContinuousTierAction::new(Vec::new()));
    assert!(!step.info.unchanged);
    assert!(!step.info.is_closed);
    assert_eq!(step.info.candidate_score, None);
}

#[test]
fn identity_reuses_the_score_but_still_applies_the_original_girdle_gate() {
    let mut env = fixture_env();
    env.core.base_eval.girdle_thickness = Some(-1.0);
    env.core.current_eval.girdle_thickness = Some(-1.0);
    let action = ContinuousTierAction::new(vec![0.0; env.base_design().tiers.len()]);
    let step = env.step(&action);
    assert_eq!(step.info.rejection, Some(StepRejection::GirdleViolation));
    assert!(step.info.unchanged);
    assert!(step.info.is_closed);
    assert_eq!(step.info.evaluations, 0);
}

#[test]
fn old_serialized_step_info_defaults_to_no_known_identity() {
    let mut value = serde_json::to_value(StepInfo::default()).expect("serialize step");
    value
        .as_object_mut()
        .expect("step object")
        .remove("unchanged");
    let restored: StepInfo = serde_json::from_value(value).expect("legacy step info");
    assert!(!restored.unchanged);
}

#[test]
fn unchanged_diagnostic_describes_the_first_proposal_when_no_scale_is_accepted() {
    let env = fixture_env();
    let zero = ContinuousTierAction::new(vec![0.0; env.base_design().tiers.len()]);
    let invalid = ContinuousTierAction::new(Vec::new());
    let search = fold_search(
        (1.0, env.core.try_candidate(&invalid, 1.0)),
        std::iter::once((0.5, env.core.try_candidate(&zero, 0.5))),
    );
    assert!(!search.outcome.unchanged);
    let search = fold_search(
        (1.0, env.core.try_candidate(&zero, 1.0)),
        std::iter::once((0.5, env.core.try_candidate(&invalid, 0.5))),
    );
    assert!(search.outcome.unchanged);
    assert_eq!(search.accepted_scale, None);
}

#[test]
fn worker_count_does_not_change_first_acceptance_or_paid_rejection() {
    let (mut serial, improving) = super::contract_tests::improving_env(2);
    let before = serial.current_design().clone();
    let mut pooled = crate::env::RetargetEnv::new(before.clone(), serial.config().clone()).unwrap();
    let rejected = super::contract_tests::measured_rejection(&serial);
    let early = [1.0, 0.5];
    let late = [f64::NAN, f64::MIN_POSITIVE, 1.0, 1.0];
    let cases = [
        (&improving, &early[..], Some(1.0), 1, 1),
        (&improving, &late[..], Some(1.0), 2, 1),
        (&rejected, &late[..], None, 3, 2),
    ];
    for threads in [1, 2] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("test pool");
        for (action, scales, acceptance, attempts, evaluations) in cases {
            let _ = serial.reset(42);
            let _ = pooled.reset(42);
            serial.core.candidate_scorer_calls.store(0, Relaxed);
            pooled.core.candidate_scorer_calls.store(0, Relaxed);
            let expected = serial.step_scaled(action, scales);
            let actual = pool.install(|| pooled.step_scaled(action, scales));
            assert_eq!(actual, expected, "{threads} workers");
            assert_eq!(actual.info.scale, acceptance);
            assert_eq!(actual.info.attempted_scales, Some(attempts));
            assert_eq!(actual.info.speculative_evaluations, Some(0));
            assert_eq!(actual.info.evaluations, evaluations);
            assert_eq!(
                serial.core.candidate_scorer_calls.load(Relaxed),
                evaluations
            );
            assert_eq!(
                pooled.core.candidate_scorer_calls.load(Relaxed),
                evaluations
            );
            assert_eq!(pooled.current_design(), serial.current_design());
            assert_eq!(pooled.current_design() == &before, acceptance.is_none());
            assert_eq!(pooled.last_components(), serial.last_components());
        }
    }
}

#[test]
fn ordered_slope_oracle_matches_its_single_scale_prefix_with_spare_workers() {
    let env = fixture_env();
    let measured = env.score_gradient_fd(0.25);
    let scales = [0.25, 1.0, 0.5];
    let before = env.current_design().clone();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .expect("test pool");
    for slopes in [measured, vec![Some(0.0); before.tiers.len()]] {
        let mut expected = crate::env::OracleOutcome {
            gain: Some(0.0),
            ..crate::env::OracleOutcome::default()
        };
        for scale in scales {
            let single = env.oracle_outcome(&slopes, &[scale]);
            expected.evaluations += single.evaluations;
            if single.scale.is_some() {
                expected.scale = single.scale;
                expected.gain = single.gain;
                break;
            }
        }
        env.core.candidate_scorer_calls.store(0, Relaxed);
        let actual = pool.install(|| env.oracle_outcome(&slopes, &scales));
        assert_eq!(actual, expected);
        assert_eq!(
            env.core.candidate_scorer_calls.load(Relaxed),
            expected.evaluations
        );
        assert_eq!(env.current_design(), &before);
        assert_eq!(env.step_count(), 0);
        assert!(env.last_components().is_none());
    }
}
