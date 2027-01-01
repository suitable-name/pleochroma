use super::*;
use crate::env::{
    observation::weight_fractions, teacher::DEFAULT_LINE_SEARCH, traits::StepRejection,
};
use pleochroma_cut_core::ObjectivePreset;

fn fixture_env() -> OptimizerEnv {
    OptimizerEnv::new(Design::concave_fixture(), OptimizerEnvConfig::default())
        .expect("the fixture is a closed, movable stone")
}

#[test]
fn fixture_has_four_free_tiers_and_a_finite_base_score() {
    let env = fixture_env();
    assert_eq!(env.free_tier_indices().len(), 4);
    assert!(env.base_score().is_finite());
    assert_eq!(env.base_score(), env.current_score());
}

#[test]
fn source_index_comes_from_the_design_not_from_diamond() {
    let observation = fixture_env().build_observation();
    assert!((observation.global.refractive_index - 1.54).abs() < 1e-4);
    assert!((observation.global.target_refractive_index - 1.54).abs() < 1e-4);
    assert!(observation.global.windowing_pct.is_finite());
}

#[test]
fn a_design_without_a_material_reports_its_i_line_index_and_no_dispersion() {
    let mut design = Design::concave_fixture();
    design.material = pleochroma_cut_core::MaterialSelection::none();
    let env = OptimizerEnv::new(design, OptimizerEnvConfig::default())
        .expect("the fixture is a closed, movable stone");
    let observation = env.build_observation();
    assert!((observation.global.refractive_index - 1.54).abs() < 1e-4);
    assert!(observation.global.dispersion.abs() < 1e-6);
}

#[test]
fn free_tier_mask_matches_the_environment() {
    let env = fixture_env();
    let observation = env.build_observation();
    let mask = observation.free_tier_mask();
    assert_eq!(mask.len(), observation.tiers.len());
    let crit = observation.global.target_critical_angle_deg;
    for (index, free) in mask.iter().enumerate() {
        // The mask is the environment's movable set minus the tiers the projection forces
        // (a tier outside its magnitude window is overridden by the projection).
        let forced =
            crate::env::observation::projection_overrides_tier(&observation.tiers[index], crit);
        assert_eq!(
            *free,
            env.free_tier_indices().contains(&index) && !forced,
            "tier {index}"
        );
    }
}

#[test]
fn observation_carries_one_token_per_tier() {
    let env = fixture_env();
    let observation = env.build_observation();
    assert_eq!(observation.tiers.len(), env.base_design().tiers.len());
    let pinned = observation
        .tiers
        .iter()
        .filter(|t| t.is_pinned > 0.5)
        .count();
    assert_eq!(pinned, observation.tiers.len() - 4);
}

#[test]
fn wrong_length_action_is_rejected_without_panic() {
    let mut env = fixture_env();
    let before = env.current_score();
    let action = ContinuousTierAction::new(vec![0.1; 2]);
    let step = env.step(&action);
    assert!(matches!(
        step.info.rejection,
        Some(StepRejection::WrongActionLength {
            expected: 5,
            got: 2
        })
    ));
    assert_eq!(
        step.reward,
        env.config().reward_config.invalid_geometry_penalty
    );
    assert_eq!(env.current_score(), before);
}

#[test]
fn reset_restores_the_base_state() {
    let mut env = fixture_env();
    let base = env.base_score();
    let tiers = env.base_design().tiers.len();
    let _ = env.step(&ContinuousTierAction::new(vec![0.3; tiers]));
    let observation = env.reset(7);
    assert_eq!(env.current_score(), base);
    assert_eq!(env.step_count(), 0);
    assert_eq!(observation.global.progress_ratio, 0.0);
    assert_eq!(env.current_design().tiers.len(), tiers);
}

#[test]
fn defaults_are_the_training_defaults() {
    let config = OptimizerEnvConfig::default();
    assert_eq!(config.max_steps, 60);
    assert_eq!(config.max_step_deg, 0.5);
    // 60 steps of 0.5 degrees keep the reachable range per episode at 30 degrees.
    assert_eq!(config.max_steps as f64 * config.max_step_deg, 30.0);
    assert_eq!(config.terminal_score, 0.0);
}

#[test]
fn base_angle_is_the_episode_start_angle() {
    let mut env = fixture_env();
    let start: Vec<f32> = env
        .base_design()
        .tiers
        .iter()
        .map(|tier| tier.angle_deg as f32)
        .collect();
    for (tier, base) in env.build_observation().tiers.iter().zip(&start) {
        assert_eq!(tier.base_angle_deg, *base);
        assert_eq!(tier.angle_deg, *base);
    }
    for _ in 0..3 {
        let before: Vec<f32> = env
            .build_observation()
            .tiers
            .iter()
            .map(|tier| tier.angle_deg)
            .collect();
        let step = env.step(&ContinuousTierAction::new(vec![-0.4; start.len()]));
        let mut moved = false;
        for (index, tier) in step.observation.tiers.iter().enumerate() {
            // The episode-start angle never changes, whatever the step did.
            assert_eq!(tier.base_angle_deg, start[index], "tier {index}");
            if step.info.rejection.is_some() {
                assert_eq!(tier.angle_deg, before[index], "rejected, tier {index}");
            }
            if tier.is_pinned > 0.5 {
                assert_eq!(tier.angle_deg, start[index], "pinned, tier {index}");
            }
            moved |= tier.angle_deg != before[index];
        }
        // An accepted step moved the current angle of at least one tier.
        assert_eq!(moved, step.info.rejection.is_none());
    }
    for tier in &env.reset(0).tiers {
        assert_eq!(tier.angle_deg, tier.base_angle_deg);
    }
}

#[test]
fn the_observation_carries_the_tier_position_the_azimuth_and_the_base_score() {
    let env = fixture_env();
    let design = env.base_design();
    // The fixture is a 16-tooth wheel; the first index of each tier is 0, 0, 2, 0, 2.
    assert_eq!(design.meta.gear_teeth, 16);
    let first: Vec<Option<f64>> = design
        .tiers
        .iter()
        .map(|tier| tier.indices.first().copied())
        .collect();
    assert_eq!(
        first,
        [Some(0.0), Some(0.0), Some(2.0), Some(0.0), Some(2.0)]
    );
    let observation = env.build_observation();
    // Index 0 is azimuth 0; index 2 of 16 is an eighth turn (sqrt(1/2), sqrt(1/2)).
    let eighth = std::f32::consts::FRAC_1_SQRT_2;
    for (index, tier) in observation.tiers.iter().enumerate() {
        let (sin, cos) = if first[index] == Some(2.0) {
            (eighth, eighth)
        } else {
            (0.0, 1.0)
        };
        assert!((tier.azimuth_sin - sin).abs() < 1e-6, "tier {index}");
        assert!((tier.azimuth_cos - cos).abs() < 1e-6, "tier {index}");
        // Position over count: 0/5, 1/5, ... 4/5.
        assert!(
            (tier.index_frac - index as f32 / 5.0).abs() < 1e-6,
            "tier {index}"
        );
    }
    assert_eq!(observation.global.base_score, env.base_score());
}

#[test]
fn the_state_never_gets_worse() {
    let mut env = fixture_env();
    let tiers = env.base_design().tiers.len();
    let base = env.base_score();
    for _ in 0..3 {
        let _ = env.step(&ContinuousTierAction::new(vec![0.4; tiers]));
        assert!(env.current_score() <= base);
    }
}

#[test]
fn invalid_configuration_is_an_error() {
    let config = OptimizerEnvConfig {
        max_steps: 0,
        ..OptimizerEnvConfig::default()
    };
    assert!(matches!(
        OptimizerEnv::new(Design::concave_fixture(), config),
        Err(EnvError::InvalidConfig(_))
    ));
    let config = OptimizerEnvConfig {
        max_step_deg: f64::NAN,
        ..OptimizerEnvConfig::default()
    };
    assert!(matches!(
        OptimizerEnv::new(Design::concave_fixture(), config),
        Err(EnvError::InvalidConfig(_))
    ));
}

#[test]
fn a_design_with_no_movable_tier_is_an_error() {
    let config = OptimizerEnvConfig {
        vary_anchored: false,
        ..OptimizerEnvConfig::default()
    };
    assert!(matches!(
        OptimizerEnv::new(Design::concave_fixture(), config),
        Err(EnvError::NoMovableTiers)
    ));
}

#[test]
fn a_face_up_tone_weight_is_scored() {
    for preset in [ObjectivePreset::LightenDark, ObjectivePreset::IntensifyPale] {
        let config = OptimizerEnvConfig {
            weights: preset.weights(),
            ..OptimizerEnvConfig::default()
        };
        let env = OptimizerEnv::new(Design::concave_fixture(), config).expect("tone scores");
        assert!(env.base_score().is_finite(), "{preset:?}");
    }
}

#[test]
fn the_weights_reach_the_score_and_the_observation() {
    let weights = ObjectivePreset::KeepWeight.weights();
    let env = OptimizerEnv::new(
        Design::concave_fixture(),
        OptimizerEnvConfig {
            weights,
            ..OptimizerEnvConfig::default()
        },
    )
    .expect("the fixture is a closed, movable stone");
    assert_eq!(env.weights(), &weights);
    let observation = env.build_observation();
    assert_eq!(
        observation.global.weight_fractions,
        weight_fractions(&weights)
    );
    // The yield is measurable on the fixture and weighs in the score.
    let yield_pct = observation.global.yield_pct;
    assert!(yield_pct > 0.0);
    assert_eq!(
        env.base_score(),
        weights.score_with_yield(&env.base_components(), 100.0 - yield_pct)
    );
    let optical = fixture_env();
    assert_eq!(optical.weights(), &ObjectiveWeights::default());
    assert_eq!(
        optical.base_score(),
        optical.weights().score(&optical.base_components())
    );
}

#[test]
fn step_scaled_with_the_unit_scale_is_step() {
    let mut plain = fixture_env();
    let mut scaled = fixture_env();
    let tiers = plain.base_design().tiers.len();
    let action = ContinuousTierAction::new(vec![0.3; tiers]);
    for _ in 0..2 {
        assert_eq!(plain.step(&action), scaled.step_scaled(&action, &[1.0]));
    }
    assert_eq!(plain.step_count(), 2);
    assert_eq!(scaled.step_count(), 2);
}

#[test]
fn the_teacher_label_covers_the_free_tiers_and_changes_nothing() {
    let env = fixture_env();
    let score = env.current_score();
    let observation = env.build_observation();
    let label = env.teacher_label(0.25, &DEFAULT_LINE_SEARCH);
    assert_eq!(label.tiers.len(), env.base_design().tiers.len());
    let mut measured = 0;
    for (index, entry) in label.tiers.iter().enumerate() {
        if env.free_tier_indices().contains(&index) {
            measured += usize::from(entry.is_some());
        } else {
            assert!(entry.is_none(), "pinned tier {index}: {entry:?}");
        }
    }
    assert!(measured > 0, "no free tier had a feasible probe");
    assert!(label.oracle_gain.is_some_and(|gain| gain >= 0.0));
    assert_eq!(env.current_score(), score);
    assert_eq!(env.step_count(), 0);
    assert_eq!(env.build_observation(), observation);
    assert!(env.last_components().is_none());
    // The wrapper is the core's label: the score slopes are the gradient.
    let gradient = env.score_gradient_fd(0.25);
    for (entry, slope) in label.tiers.iter().zip(&gradient) {
        assert_eq!(entry.map(|sensitivity| sensitivity.score), *slope);
    }
}
