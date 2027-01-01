use super::*;
use crate::env::{
    observation::{WEIGHT_FRACTION_INDEX, weight_fractions},
    teacher::DEFAULT_LINE_SEARCH,
    test_fixtures::{fixture_env, fixture_env_with, sapphire},
    traits::{StepInfo, StepRejection},
};
use pleochroma_cut_core::ObjectivePreset;

#[test]
fn source_and_target_indices_differ() {
    let observation = fixture_env().build_observation();
    assert!((observation.global.refractive_index - 1.54).abs() < 1e-4);
    assert!(observation.global.target_refractive_index > 1.7);
    assert!(observation.global.target_refractive_index < 1.8);
    assert!(observation.global.target_critical_angle_deg < observation.global.critical_angle_deg);
}

#[test]
fn the_design_has_movable_tiers_and_a_finite_target_score() {
    let env = fixture_env();
    assert_eq!(env.movable_tier_indices().len(), 4);
    assert!(env.base_score().is_finite());
}

#[test]
fn reset_restores_the_base_state() {
    let mut env = fixture_env();
    let tiers = env.base_design().tiers.len();
    let base = env.base_score();
    let _ = env.step(&ContinuousTierAction::new(vec![-0.5; tiers]));
    let _ = env.reset(0);
    assert_eq!(env.current_score(), base);
    assert_eq!(env.step_count(), 0);
}

#[test]
fn wrong_length_action_is_rejected() {
    let mut env = fixture_env();
    let step = env.step(&ContinuousTierAction::new(Vec::new()));
    assert!(step.info.rejection.is_some());
    assert_eq!(
        step.reward,
        env.config().reward_config.invalid_geometry_penalty
    );
    // Rejected before it was scored: no candidate score.
    assert_eq!(step.info.candidate_score, None);
}

#[test]
fn defaults_are_the_training_defaults() {
    let config = RetargetEnvConfig::new_with_target(sapphire());
    assert_eq!(config.max_steps, 60);
    assert_eq!(config.max_step_deg, 0.5);
    assert_eq!(config.max_steps as f64 * config.max_step_deg, 30.0);
    assert_eq!(config.terminal_score, 0.0);
}

#[test]
fn score_gradient_fd_marks_pinned_tiers_none_and_leaves_the_state_alone() {
    let env = fixture_env();
    let tiers = env.base_design().tiers.len();
    let score = env.current_score();
    let observation = env.build_observation();

    let gradient = env.score_gradient_fd(0.25);
    assert_eq!(gradient.len(), tiers);
    assert_eq!(env.movable_tier_indices(), &[1, 2, 3, 4]);
    for (index, entry) in gradient.iter().enumerate() {
        if env.movable_tier_indices().contains(&index) {
            assert!(
                entry.is_some_and(f32::is_finite),
                "free tier {index}: {entry:?}"
            );
        } else {
            assert!(entry.is_none(), "pinned tier {index}: {entry:?}");
        }
    }

    // Pure: nothing moved, nothing counted, nothing recorded.
    assert_eq!(env.current_score(), score);
    assert_eq!(env.step_count(), 0);
    assert_eq!(env.build_observation(), observation);
    assert!(env.last_components().is_none());

    // A probe size that is not finite and positive gives no gradient and does not panic.
    for h in [0.0, -0.25, f64::NAN, f64::INFINITY] {
        let none = env.score_gradient_fd(h);
        assert_eq!(none.len(), tiers, "h = {h}");
        assert!(none.iter().all(Option::is_none), "h = {h}");
    }
}

#[test]
fn score_gradient_fd_is_the_secant_of_the_steps_the_policy_would_make() {
    // Request the full step limit. A bounded policy command reaches tanh(MEAN_BOUND)
    // times that limit. Replay those finite endpoints and divide by their executed span.
    let h = 0.25;
    let mut env = fixture_env_with(|config| config.max_step_deg = h);
    let tiers = env.base_design().tiers.len();
    let gradient = env.score_gradient_fd(h);
    let base = f64::from(env.current_score());
    let endpoint = crate::env::MEAN_BOUND;
    let radius = crate::model::GaussianPolicy::squash(&[endpoint], h).deltas_deg[0];
    assert!(radius > 0.0 && radius < h);
    let mut checked = 0;
    for tier in env.movable_tier_indices().to_vec() {
        let mut side = |raw_endpoint: f32| {
            let obs = env.reset(0);
            let mut raw = vec![0.0; tiers];
            raw[tier] = raw_endpoint;
            let mut action = crate::model::GaussianPolicy::squash(&raw, h);
            crate::model::GemstoneSetAttentionNetwork::project_actions(
                &mut action,
                &obs.tiers,
                obs.global.target_critical_angle_deg,
                h,
            );
            assert_eq!(
                action.deltas_deg[tier].abs(),
                radius,
                "fixture has symmetric room"
            );
            let step = env.step(&action);
            matches!(step.info.rejection, None | Some(StepRejection::NotImproved)).then(|| {
                step.info
                    .candidate_score
                    .expect("a closed, scored candidate")
            })
        };
        let (plus, minus) = (side(endpoint), side(-endpoint));
        let secant = match (plus, minus) {
            (Some(plus), Some(minus)) => {
                Some((f64::from(plus) - f64::from(minus)) / (2.0 * radius))
            }
            (Some(plus), None) => Some((f64::from(plus) - base) / radius),
            (None, Some(minus)) => Some((base - f64::from(minus)) / radius),
            (None, None) => None,
        };
        match (gradient[tier], secant) {
            (Some(slope), Some(secant)) => {
                assert!(
                    (f64::from(slope) - secant).abs() < 1e-4,
                    "tier {tier}: {slope} vs {secant}"
                );
                checked += 1;
            }
            (None, None) => {}
            (slope, secant) => panic!("tier {tier}: label {slope:?}, steps {secant:?}"),
        }
    }
    assert!(checked > 0, "no free tier had a feasible probe");
}

#[test]
fn candidate_score_is_reported_for_a_rejected_but_scored_proposal() {
    let mut env = fixture_env();
    let tiers = env.base_design().tiers.len();
    let mut scored_rejections = 0;
    let mut check = |info: &StepInfo| {
        // A candidate that solved and closed is a scored one, whatever the gates said.
        assert_eq!(info.candidate_score.is_some(), info.is_closed);
        match info.rejection {
            None => assert_eq!(info.candidate_score, Some(info.current_score)),
            Some(StepRejection::NotImproved) => {
                let candidate = info.candidate_score.expect("scored but not improved");
                assert!(candidate >= info.current_score, "{candidate}");
                scored_rejections += 1;
            }
            Some(StepRejection::GirdleViolation | StepRejection::ManufacturabilityRegression) => {
                assert!(
                    info.candidate_score.is_some(),
                    "a gate failure is still scored"
                );
                scored_rejections += 1;
            }
            // Rejected before it was scored.
            Some(_) => assert_eq!(info.candidate_score, None),
        }
    };
    for delta in [0.5, -0.5, 0.25, -0.25] {
        let _ = env.reset(0);
        let first = env.step(&ContinuousTierAction::new(vec![delta; tiers]));
        check(&first.info);
        if first.info.rejection.is_none() {
            // Undoing an accepted move from the improved state lands on the worse base
            // stone: it scores, and it does not improve.
            let back = env.step(&ContinuousTierAction::new(vec![-delta; tiers]));
            check(&back.info);
        }
    }
    assert!(
        scored_rejections > 0,
        "no proposal was rejected after scoring"
    );
}

#[test]
fn a_yield_weight_adds_the_yield_loss_when_the_yield_is_measurable() {
    // Without a yield weight the score is the optical one, bit for bit.
    let optical = fixture_env();
    assert_eq!(optical.weights().yield_weight, 0.0);
    assert_eq!(
        optical.base_score(),
        optical.weights().score(&optical.base_components())
    );

    // With one, the fixture's block preform makes the yield measurable and it joins the
    // score as `100 - yield`.
    let weights = ObjectivePreset::KeepWeight.weights();
    let weighted = fixture_env_with(|config| config.weights = weights);
    assert_eq!(weighted.weights(), &weights);
    let yield_pct = weighted.build_observation().global.yield_pct;
    assert!(yield_pct > 0.0, "the fixture's yield is measurable");
    assert_eq!(
        weighted.base_score(),
        weights.score_with_yield(&weighted.base_components(), 100.0 - yield_pct)
    );
    assert_ne!(
        weighted.base_score(),
        weights.score(&weighted.base_components())
    );
    // The optical figures themselves do not depend on the weights.
    assert_eq!(weighted.base_components(), optical.base_components());
}

#[test]
fn the_observation_carries_the_weight_fractions() {
    let balanced = fixture_env().build_observation();
    let third = 1.0 / 3.0;
    assert_eq!(
        balanced.global.weight_fractions,
        [third, third, third, 0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(
        balanced.global_token()[WEIGHT_FRACTION_INDEX..WEIGHT_FRACTION_INDEX + 7],
        [third, third, third, 0.0, 0.0, 0.0, 0.0]
    );

    for preset in [
        ObjectivePreset::Brilliance,
        ObjectivePreset::LowWindowing,
        ObjectivePreset::LowExtinction,
        ObjectivePreset::KeepWeight,
    ] {
        let mut env = fixture_env_with(|config| config.weights = preset.weights());
        let fractions = weight_fractions(&preset.weights());
        let observation = env.build_observation();
        assert_eq!(observation.global.weight_fractions, fractions, "{preset:?}");
        assert_eq!(
            observation.global_token()[WEIGHT_FRACTION_INDEX..WEIGHT_FRACTION_INDEX + 7],
            fractions,
            "{preset:?}"
        );
        // The fractions are part of the state at every step, not only at the start.
        let tiers = env.base_design().tiers.len();
        let step = env.step(&ContinuousTierAction::new(vec![-0.3; tiers]));
        assert_eq!(step.observation.global.weight_fractions, fractions);
    }
}

#[test]
fn face_up_tone_weights_are_scored() {
    for preset in [ObjectivePreset::LightenDark, ObjectivePreset::IntensifyPale] {
        let config = RetargetEnvConfig {
            weights: preset.weights(),
            ..RetargetEnvConfig::new_with_target(sapphire())
        };
        let accepted = RetargetEnv::new(Design::concave_fixture(), config);
        assert!(accepted.is_ok(), "{preset:?}");
    }
}

#[test]
fn the_default_line_search_never_makes_the_state_worse() {
    let mut env = fixture_env();
    let tiers = env.base_design().tiers.len();
    let base = env.base_score();
    let mut previous = base;
    for _ in 0..4 {
        let step = env.step_scaled(
            &ContinuousTierAction::new(vec![0.4; tiers]),
            &DEFAULT_LINE_SEARCH,
        );
        assert!(env.current_score() <= previous);
        assert!(step.info.evaluations <= DEFAULT_LINE_SEARCH.len());
        if let Some(scale) = step.info.scale {
            // An accepted candidate improved the score, at one of the scales.
            assert!(step.info.rejection.is_none());
            assert!(env.current_score() < previous);
            assert!(
                DEFAULT_LINE_SEARCH
                    .iter()
                    .any(|&known| known as f32 == scale)
            );
        } else {
            assert!(step.info.rejection.is_some());
            assert_eq!(env.current_score(), previous);
        }
        previous = env.current_score();
    }
    assert_eq!(env.step_count(), 4);
    assert!(env.current_score() <= base);
}
