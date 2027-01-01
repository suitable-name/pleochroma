//! Episode terminal, staged accounting and legacy count regressions.

use super::*;
use crate::env::{
    DEFAULT_LINE_SEARCH, GemstoneRlEnv, RetargetEnv, RewardConfig, action_from_direction,
    test_fixtures::{fixture_env, fixture_env_with},
};
use pleochroma_cut_core::ObjectivePreset;
use std::sync::atomic::Ordering::Relaxed;

fn action(env: &RetargetEnv, tier: usize, delta: f64) -> ContinuousTierAction {
    let mut deltas = vec![0.0; env.current_design().tiers.len()];
    deltas[tier] = delta;
    ContinuousTierAction::new(deltas)
}

pub(super) fn measured_rejection(env: &RetargetEnv) -> ContinuousTierAction {
    for &tier in env.movable_tier_indices() {
        for delta in [0.05, -0.05, 0.1, -0.1, 0.25, -0.25] {
            let input = action(env, tier, delta);
            let candidate = env.core.try_candidate(&input, 1.0);
            if candidate.evaluated && !candidate.is_accepted() {
                return input;
            }
        }
    }
    panic!("expected a scored rejection on the concave fixture");
}

#[test]
fn actual_scorer_calls_match_wide_counts_in_serial_and_staged_searches() {
    let mut serial = fixture_env();
    let mut staged = fixture_env();
    let input = measured_rejection(&serial);
    for count in [0, 1, 254, 255, 256, 300] {
        let mut scales = vec![1.0; count];
        scales.extend([f64::NAN, 0.0, -1.0, f64::INFINITY]);
        let expected = count.max(1);
        // One and fallback use the real optical scorer. For the long lists,
        // refuse at the same admission point after counting each scorer call.
        serial.core.refuse_candidate_at_scorer = count >= 254;
        staged.core.refuse_candidate_at_scorer = count >= 254;
        serial.core.candidate_scorer_calls.store(0, Relaxed);
        staged.core.candidate_scorer_calls.store(0, Relaxed);
        let reference = serial.step_scaled(&input, &scales);
        let mut work = staged.prepare_step_scaled(&input, &scales);
        assert!(staged.advance_step(&mut work).unwrap());
        let actual = staged.complete_step(work).unwrap();
        assert_eq!(actual, reference);
        for env in [&serial, &staged] {
            assert_eq!(env.core.candidate_scorer_calls.load(Relaxed), expected);
        }
        assert_eq!(actual.info.evaluations, expected);
        assert_eq!(actual.info.attempted_scales, Some(expected));
        assert_eq!(actual.info.speculative_evaluations, Some(0));
        assert!(actual.info.evaluations_exact());
    }
}

#[test]
fn a_long_search_counts_late_acceptance_and_never_touches_the_suffix() {
    let refusal = || CandidateOutcome::refused(StepRejection::NotClosed, true);
    let mut success = refusal();
    success.rejection = None;
    let rest = (0..255)
        .map(|_| (1.0, refusal()))
        .chain(std::iter::once((0.5, success)));
    let must_not_run = std::iter::once_with(|| panic!("accepted search visited its suffix"));
    let search = fold_search((1.0, refusal()), rest.chain(must_not_run));
    assert_eq!(search.accepted_scale, Some(0.5));
    assert_eq!(search.attempted_scales, 257);
    assert_eq!(search.evaluations, 257);
}

#[test]
fn late_real_acceptance_visits_only_the_scales_it_needs() {
    let (mut env, improving) = improving_env(2);
    env.core.candidate_scorer_calls.store(0, Relaxed);
    let mut scales = vec![f64::MIN_POSITIVE; 256];
    scales.extend([1.0, 0.5]);
    let step = env.step_scaled(&improving, &scales);
    assert_eq!(step.info.scale, Some(1.0));
    assert_eq!(step.info.attempted_scales, Some(257));
    assert_eq!(step.info.evaluations, 1);
    assert_eq!(env.core.candidate_scorer_calls.load(Relaxed), 1);
}

#[test]
fn a_scored_gate_refusal_counts_as_evaluation() {
    let mut env = fixture_env();
    let input = measured_rejection(&env);
    env.core.base_eval.girdle_thickness = Some(1e6);
    env.core.candidate_scorer_calls.store(0, Relaxed);
    let step = env.step(&input);
    assert_eq!(step.info.rejection, Some(StepRejection::GirdleViolation));
    assert_eq!(step.info.evaluations, 1);
    assert_eq!(step.info.attempted_scales, Some(1));
    assert_eq!(env.core.candidate_scorer_calls.load(Relaxed), 1);
}

#[test]
fn scales_can_be_visited_without_any_scorer_call() {
    let mut env = fixture_env_with(|cfg| cfg.max_step_deg = 100.0);
    let tiers = env.current_design().tiers.len();
    let zero = ContinuousTierAction::new(vec![0.0; tiers]);
    let invalid = ContinuousTierAction::new(Vec::new());
    let unsafe_angle = action(&env, 1, 100.0);
    for input in [&zero, &invalid, &unsafe_angle] {
        let step = env.step_scaled(input, &[1.0, 2.0]);
        assert_eq!(step.info.attempted_scales, Some(2));
        assert_eq!(step.info.evaluations, 0);
    }
    assert_eq!(env.core.candidate_scorer_calls.load(Relaxed), 0);
}

#[test]
fn prepared_steps_cannot_replace_a_newly_accepted_improvement() {
    use crate::env::StagedWorkError;

    let (mut env, improving) = improving_env(3);
    let zero = ContinuousTierAction::new(vec![0.0; env.current_design().tiers.len()]);
    let mut better = env.prepare_step_scaled(&improving, &[1.0]);
    let mut worse = env.prepare_step_scaled(&zero, &[1.0]);
    assert!(env.advance_step(&mut worse).unwrap());
    assert!(env.advance_step(&mut better).unwrap());
    let accepted = env.complete_step(better).unwrap();
    assert!(accepted.info.rejection.is_none());
    let design = env.current_design().clone();
    assert_eq!(env.advance_step(&mut worse), Err(StagedWorkError::Stale));
    assert_eq!(env.complete_step(worse), Err(StagedWorkError::Stale));
    assert_eq!(env.current_design(), &design);
    assert_eq!(env.build_observation(), accepted.observation);
    assert_eq!(env.step_count(), 1);
}

#[test]
fn legacy_saturation_stays_unknown_without_affecting_new_counts() {
    let mut legacy = serde_json::to_value(StepInfo::default()).unwrap();
    let fields = legacy.as_object_mut().unwrap();
    fields.remove("attempted_scales");
    fields.remove("speculative_evaluations");
    for (count, exact) in [(254, true), (255, false)] {
        legacy["evaluations"] = serde_json::json!(count);
        let info: StepInfo = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(info.evaluations, count);
        assert_eq!(info.evaluations_exact(), exact);
    }
    let fresh = StepInfo {
        evaluations: 300,
        attempted_scales: Some(301),
        speculative_evaluations: Some(0),
        ..StepInfo::default()
    };
    let restored: StepInfo = serde_json::from_value(serde_json::to_value(&fresh).unwrap()).unwrap();
    assert_eq!(restored, fresh);
    assert!(restored.evaluations_exact());
}

/// DOC-04: `DEFAULT_LINE_SEARCH` predicts three visited scales for three scored refusals and one for a first-scale win.
#[test]
fn default_line_search_counts_three_scored_refusals_and_a_first_scale_win() {
    assert_eq!(DEFAULT_LINE_SEARCH, [1.0, 0.5, 0.25]);
    let (mut refused, refused_action) = improving_env(2);
    refused.core.current_eval.score = -1e9;
    refused.core.candidate_scorer_calls.store(0, Relaxed);
    let refused_step = refused.step_scaled(&refused_action, &DEFAULT_LINE_SEARCH);
    assert_eq!(refused_step.info.scale, None);
    assert_eq!(
        refused_step.info.rejection,
        Some(StepRejection::NotImproved)
    );
    assert_eq!(refused_step.info.attempted_scales, Some(3));
    assert_eq!(refused_step.info.evaluations, 3);
    assert_eq!(refused_step.info.speculative_evaluations, Some(0));
    assert_eq!(refused.core.candidate_scorer_calls.load(Relaxed), 3);

    let (mut accepted, improving) = improving_env(2);
    accepted.core.candidate_scorer_calls.store(0, Relaxed);
    let accepted_step = accepted.step_scaled(&improving, &DEFAULT_LINE_SEARCH);
    assert_eq!(accepted_step.info.scale, Some(1.0));
    assert_eq!(accepted_step.info.rejection, None);
    assert_eq!(accepted_step.info.attempted_scales, Some(1));
    assert_eq!(accepted_step.info.evaluations, 1);
    assert_eq!(accepted_step.info.speculative_evaluations, Some(0));
    assert_eq!(accepted.core.candidate_scorer_calls.load(Relaxed), 1);
}

pub(super) fn improving_env(steps: usize) -> (RetargetEnv, ContinuousTierAction) {
    for preset in [
        ObjectivePreset::Balanced,
        ObjectivePreset::LowWindowing,
        ObjectivePreset::Brilliance,
        ObjectivePreset::KeepWeight,
        ObjectivePreset::LowExtinction,
    ] {
        let env = fixture_env_with(|cfg| {
            cfg.max_steps = steps;
            cfg.weights = preset.weights();
            cfg.reward_config = RewardConfig {
                invalid_geometry_penalty: -8.0,
                safety_bound_penalty: -7.0,
                new_best_bonus: 5.0,
                reward_clip: 4.0,
                ..RewardConfig::default()
            };
        });
        if let Some(raw) = env.teacher_label(0.1, &[1.0]).action_target {
            let action = action_from_direction(&raw, env.config().max_step_deg);
            assert!(env.core.try_candidate(&action, 1.0).is_accepted());
            return (env, action);
        }
    }
    panic!("expected a certified improving proposal on the concave fixture");
}

#[test]
fn improved_snapshot_earns_terminal_bonus_on_a_malformed_last_step_once() {
    let (mut env, improving) = improving_env(2);
    let first = env.step(&improving);
    assert!(first.info.rejection.is_none());
    assert!(!first.truncated);
    let snapshot = env.snapshot_episode().unwrap();
    let mut restored =
        RetargetEnv::from_episode(env.base_design().clone(), env.config().clone(), &snapshot)
            .unwrap();
    let malformed = ContinuousTierAction::new(Vec::new());
    let expected = env.step(&malformed);
    assert_eq!(restored.step(&malformed), expected);
    assert!(expected.truncated);
    assert_eq!(expected.reward, -3.0);
    assert_eq!(expected.info.score_delta, 0.0);
    let finished = restored.snapshot_episode().unwrap();
    let mut resumed = RetargetEnv::from_episode(
        restored.base_design().clone(),
        restored.config().clone(),
        &finished,
    )
    .unwrap();
    let mut extra = resumed.prepare_step_scaled(&improving, &[1.0]);
    assert!(resumed.advance_step(&mut extra).unwrap());
    let repeated = resumed.complete_step(extra).unwrap();
    assert_eq!(repeated, restored.step(&improving));
    assert_eq!(repeated.info.rejection, Some(StepRejection::EpisodeEnded));
    assert_eq!(repeated.reward, 0.0);
    assert_eq!(repeated.info.episode_step, 2);
    assert_eq!(repeated.info.attempted_scales, Some(0));
    assert_eq!(repeated.observation, expected.observation);
}

#[test]
fn safety_invalid_geometry_and_ordinary_refusals_emit_terminal_reward() {
    let (mut env, improving) = improving_env(2);
    assert!(env.step(&improving).info.rejection.is_none());
    let improved = env.snapshot_episode().unwrap();
    let restored = || {
        RetargetEnv::from_episode(env.base_design().clone(), env.config().clone(), &improved)
            .unwrap()
    };

    let mut unsafe_env = restored();
    unsafe_env.core.settings.max_step_deg = 100.0;
    let unsafe_input = action(&unsafe_env, 1, 100.0);
    let unsafe_step = unsafe_env.step(&unsafe_input);
    assert_eq!(unsafe_step.info.rejection, Some(StepRejection::UnsafeAngle));
    assert_eq!(unsafe_step.reward, -2.0);

    let invalid_geometry = Search {
        outcome: CandidateOutcome::refused(StepRejection::NotClosed, true),
        accepted_scale: None,
        evaluations: 1,
        attempted_scales: 1,
        last_components: None,
    };
    let invalid_step = restored().core.finish_search(invalid_geometry, &improving);
    assert!(invalid_step.truncated);
    assert_eq!(invalid_step.reward, -3.0);

    let zero = ContinuousTierAction::new(vec![0.0; env.current_design().tiers.len()]);
    let rejected = restored().step(&zero);
    assert_eq!(rejected.info.rejection, Some(StepRejection::NotImproved));
    assert_eq!(rejected.reward, 4.0);
}

#[test]
fn an_improving_last_step_that_terminates_and_truncates_clips_the_bonus_once() {
    let (mut env, improving) = improving_env(1);
    env.core.settings.terminal_score = env.base_score();
    let step = env.step(&improving);
    assert!(step.terminated && step.truncated);
    assert!(step.info.rejection.is_none());
    assert_eq!(step.reward, 4.0);

    let zero_bonus = RewardConfig {
        new_best_bonus: 0.0,
        ..RewardConfig::default()
    };
    let mut zero_env = fixture_env_with(|cfg| {
        cfg.reward_config = zero_bonus;
        cfg.max_steps = 1;
    });
    let malformed = ContinuousTierAction::new(Vec::new());
    let step = zero_env.step(&malformed);
    assert!(step.truncated);
    assert_eq!(step.reward, -2.0);

    let mut no_improvement = fixture_env_with(|cfg| {
        cfg.reward_config.new_best_bonus = 5.0;
        cfg.max_steps = 1;
    });
    assert_eq!(no_improvement.step(&malformed).reward, -2.0);
}
