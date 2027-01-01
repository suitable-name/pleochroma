use super::*;
use crate::env::{ContinuousTierAction, GemstoneRlEnv, test_fixtures::fixture_env};

type SnapshotCorruption = (fn(&mut EpisodeSnapshot), &'static str);
type MastMutation = fn(&mut (f64, ConstraintState));
type GeometryCorruption = (usize, MastMutation, &'static str);

#[test]
fn reconstructed_episode_keeps_the_accepted_state_and_next_observation() {
    let mut original = fixture_env();
    let action = ContinuousTierAction::new(vec![0.05; original.base_design().tiers.len()]);
    let _ = original.step(&action);
    let saved = original.snapshot_episode().unwrap();
    let restored = RetargetEnv::from_episode(
        original.base_design().clone(),
        original.config().clone(),
        &saved,
    )
    .unwrap();
    assert_eq!(restored.build_observation(), original.build_observation());
    assert_eq!(restored.current_design(), original.current_design());
    assert_eq!(restored.step_count(), original.step_count());
    assert_eq!(
        restored.current_score().to_bits(),
        original.current_score().to_bits()
    );
}

#[test]
fn saved_scores_require_the_original_inputs_and_complete_measurements() {
    let original = fixture_env();
    let saved = original.snapshot_episode().unwrap();
    let rebuild = |saved: &EpisodeSnapshot| {
        RetargetEnv::from_episode(
            original.base_design().clone(),
            original.config().clone(),
            saved,
        )
    };
    let mut changed = saved.clone();
    assert!(changed.base_eval.masts.pop().is_some());
    assert!(rebuild(&changed).is_err());
    changed = saved.clone();
    assert!(changed.current_eval.live_tier_geometry.pop().is_some());
    assert!(rebuild(&changed).is_err());
    changed = saved.clone();
    changed.base_eval.score = f32::NAN;
    assert!(rebuild(&changed).is_err());
    let mut config = original.config().clone();
    config.max_step_deg *= 0.5;
    assert!(RetargetEnv::from_episode(original.base_design().clone(), config, &saved).is_err());
}

#[test]
fn a_changed_debug_layout_restores_through_the_field_identity() {
    let original = fixture_env();
    let rebuild = |saved: &EpisodeSnapshot, config| {
        RetargetEnv::from_episode(original.base_design().clone(), config, saved)
    };
    // A changed legacy text fails the legacy check; the field-level identity still matches.
    let mut saved = original.snapshot_episode().unwrap();
    saved.identity.push_str("\nfield added by a later build");
    let Ok(restored) = rebuild(&saved, original.config().clone()) else {
        panic!("the field-level identity matches");
    };
    assert_eq!(restored.build_observation(), original.build_observation());
    // Snapshots without it keep the exact legacy comparison.
    saved.semantic_identity = None;
    assert!(rebuild(&saved, original.config().clone()).is_err());

    // A real change is refused under both identities, and the field is named.
    let fresh = original.snapshot_episode().unwrap();
    let mut config = original.config().clone();
    config.max_step_deg *= 0.5;
    let Err(error) = rebuild(&fresh, config) else {
        panic!("a changed step limit must be refused");
    };
    assert!(
        error.to_string().contains("settings.max_step_deg"),
        "{error}"
    );
}
fn historical(env: &RetargetEnv) -> EpisodeSnapshot {
    let mut saved = env.snapshot_episode().unwrap();
    let core = &env.core;
    saved.version = 0;
    saved.material_identity = None;
    saved.measurement_binding = None;
    saved.semantic_identity = None;
    saved.identity = baseline_identity(&core.base_design, &core.gem, &core.settings, &core.reward);
    saved
}

fn refresh_binding(saved: &mut EpisodeSnapshot) {
    let previous = saved.measurement_binding.take().unwrap();
    saved.measurement_binding = Some(MeasurementBinding {
        digest: saved
            .measurement_digest(&previous.base_math, &previous.current_math)
            .unwrap(),
        ..previous
    });
}

#[test]
fn legacy_inputs_and_semantic_revisions_are_checked_before_restore() {
    let mut env = fixture_env();
    let before = env.build_observation();
    let historical = historical(&env);
    env.restore_episode(&historical).unwrap();
    assert_eq!(env.build_observation(), before);
    let mut changed = env.snapshot_episode().unwrap();
    changed.identity.clone_from(&historical.identity);
    changed.semantic_identity.as_mut().unwrap().revision += 1;
    let err = env.restore_episode(&changed).unwrap_err();
    assert!(err.to_string().contains("identity revision"), "{err}");
    changed.semantic_identity = None;
    assert!(env.restore_episode(&changed).is_err());
    assert_eq!(env.build_observation(), before);
}

#[test]
fn both_materials_and_derived_tokens_belong_to_the_episode() {
    let mut env = fixture_env();
    let saved = env.snapshot_episode().unwrap();
    let legacy = historical(&env);
    let mut changed = env.config().clone();
    let mut source = env.source_material().clone();
    source.n_d += 0.01;
    changed.source_material_override = Some(source);
    let mut other = RetargetEnv::new(env.base_design().clone(), changed.clone()).unwrap();
    let other_before = other.build_observation();
    for snapshot in [&saved, &legacy] {
        assert!(other.restore_episode(snapshot).is_err());
        assert_eq!(other.build_observation(), other_before);
        assert!(
            RetargetEnv::from_episode(env.base_design().clone(), changed.clone(), snapshot)
                .is_err()
        );
    }
    for change in [
        (|source: &mut ResolvedMaterial| {
            source.gem.c_axis = glam::Vec3::new(1.0, 1.0, 0.5).normalize();
        }) as fn(&mut ResolvedMaterial),
        |source: &mut ResolvedMaterial| source.gem.absorption_path_scale += 0.125,
        |source: &mut ResolvedMaterial| {
            source
                .gem
                .absorption
                .o_ray
                .push(pleochroma::optics::absorption::AbsorptionBand {
                    center_nm: 503.0,
                    width_nm: 22.0,
                    peak: 0.1,
                    shape: pleochroma::optics::absorption::BandShape::GaussianEnergy,
                });
        },
    ] {
        let mut changed = env.config().clone();
        let mut source = env.source_material().clone();
        change(&mut source);
        changed.source_material_override = Some(source);
        assert!(RetargetEnv::from_episode(env.base_design().clone(), changed, &saved).is_err());
    }
    let mut changed_features = saved.clone();
    changed_features.source_features = changed_features.target_features.clone();
    assert!(env.restore_episode(&changed_features).is_err());

    let mut optimizer = OptimizerEnv::new(
        env.base_design().clone(),
        super::super::OptimizerEnvConfig::default(),
    )
    .unwrap();
    let optimizer_snapshot = optimizer.snapshot_episode().unwrap();
    let before = optimizer.build_observation();
    optimizer.restore_episode(&optimizer_snapshot).unwrap();
    assert_eq!(optimizer.build_observation(), before);
}

#[test]
fn finite_impossible_values_refuse_before_mutating_the_live_episode() {
    let mut env = fixture_env();
    let before = env.build_observation();
    let good = env.snapshot_episode().unwrap();
    let corruptions: [SnapshotCorruption; 6] = [
        (|saved| saved.best_score -= 1.0, "best score"),
        (|saved| saved.step_count = usize::MAX, "step count"),
        (
            |saved| saved.current_eval.shape_distance_pct = 1.0,
            "shape measurement",
        ),
        (
            |saved| {
                saved.base_eval.masts[0] += 1.0;
                saved.current_eval.masts[0] += 1.0;
            },
            "evaluated mast",
        ),
        (
            |saved| {
                saved.base_eval.width_axis = Some(50.0);
                saved.current_eval.width_axis = Some(50.0);
            },
            "scoring path",
        ),
        (
            |saved| {
                saved.measurement_binding.as_mut().unwrap().current_math =
                    "unknown-env-v99".to_owned();
            },
            "binding",
        ),
    ];
    for (corrupt, message) in corruptions {
        let mut bad = good.clone();
        bad.base_eval.shape_distance_pct = f32::NAN;
        bad.current_eval.shape_distance_pct = f32::NAN;
        corrupt(&mut bad);
        refresh_binding(&mut bad);
        let err = env.restore_episode(&bad).unwrap_err();
        assert!(err.to_string().contains(message), "{err}");
        assert_eq!(env.build_observation(), before);
    }
}

fn legacy_witness_migrates_the_movement_contract(
    env: &mut RetargetEnv,
    restored: &mut RetargetEnv,
    saved: &EpisodeSnapshot,
) {
    let mut legacy = saved.clone();
    legacy.version = PREVIOUS_SNAPSHOT_VERSION;
    legacy
        .semantic_identity
        .as_mut()
        .unwrap()
        .fields
        .remove("environment_contract");
    legacy.acceptance.as_mut().unwrap().movement_contract = None;
    refresh_binding(&mut legacy);
    restored
        .restore_episode(&legacy)
        .expect("verify the previous contract's witness");
    let migrated = restored.snapshot_episode().unwrap();
    assert_eq!(
        migrated.acceptance.as_ref().unwrap().movement_contract,
        Some(1)
    );
    env.restore_episode(&migrated)
        .expect("retain the historical witness on re-export");
}

#[test]
fn accepted_terminal_step_keeps_the_projection_request_and_rejects_a_forged_action() {
    use crate::{
        env::test_fixtures::fixture_env_with,
        model::{GaussianPolicy, GemstoneSetAttentionNetwork},
    };
    use pleochroma_cut_core::ObjectivePreset;

    let scales = [0.5];
    let mut accepted = None;
    for preset in [
        ObjectivePreset::Balanced,
        ObjectivePreset::LowWindowing,
        ObjectivePreset::Brilliance,
        ObjectivePreset::KeepWeight,
        ObjectivePreset::LowExtinction,
    ] {
        let mut env = fixture_env_with(|config| {
            config.weights = preset.weights();
            config.max_steps = 1;
        });
        let max_step = env.config().max_step_deg;
        let label = env.teacher_label(0.1, &scales);
        let Some(raw) = label.action_target else {
            continue;
        };
        let obs = env.build_observation();
        let mut action = GaussianPolicy::squash(&raw, max_step);
        GemstoneSetAttentionNetwork::project_actions(
            &mut action,
            &obs.tiers,
            obs.global.target_critical_angle_deg,
            max_step,
        );
        let step = env.step_scaled(&action, &scales);
        if step.info.scale.is_some() {
            assert!(step.truncated);
            let current = &step.observation;
            let flat = current.try_flatten(obs.tiers.len() + 1).unwrap();
            let width_index =
                41 + crate::env::design_features::GlobalDesignFeatures::FEATURE_DIM - 1;
            assert_eq!(
                flat[width_index].to_bits(),
                current.global.design.current_width_ratio.to_bits()
            );
            let mut changed_angle = false;
            for (index, (base, tier)) in obs.tiers.iter().zip(&current.tiers).enumerate() {
                let start = crate::env::flat_len(index);
                changed_angle |= base.angle_deg.to_bits() != tier.angle_deg.to_bits();
                assert_eq!(flat[start].to_bits(), tier.angle_normalized.to_bits());
                assert_eq!(
                    flat[start + 18].to_bits(),
                    tier.live_area_fraction.to_bits()
                );
            }
            assert!(changed_angle);
            accepted = Some(env);
            break;
        }
    }
    let mut env = accepted.expect("one measured objective supplies a strictly improving action");
    let saved = env.snapshot_episode().unwrap();
    let mut restored =
        RetargetEnv::from_episode(env.base_design().clone(), env.config().clone(), &saved).unwrap();
    let before = env.build_observation();
    let recovered = restored.build_observation();
    assert_eq!(recovered, before);
    let count = before.tiers.len() + 1;
    let original_flat = before.try_flatten(count).unwrap();
    let recovered_flat = recovered.try_flatten(count).unwrap();
    assert_eq!(original_flat.len(), recovered_flat.len());
    assert!(
        original_flat
            .iter()
            .zip(&recovered_flat)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );

    legacy_witness_migrates_the_movement_contract(&mut env, &mut restored, &saved);

    let mut forged = saved.clone();
    forged.acceptance.as_mut().unwrap().action_deg.fill(0.0);
    refresh_binding(&mut forged);
    let error = restored.restore_episode(&forged).unwrap_err();
    assert!(error.to_string().contains("accepted transition"), "{error}");
    assert_eq!(restored.build_observation(), before);
    env.restore_episode(&saved).unwrap();
    assert_eq!(env.build_observation(), before);
}

#[test]
fn reconstructed_tiers_obey_fixed_angles_bounds_constraint_kind_and_mast_domains() {
    use crate::env::test_fixtures::fixture_env_with;

    let base = fixture_env();
    let free = base.movable_tier_indices()[0];
    let angle = base.base_design().tiers[free].angle_deg;
    let env = fixture_env_with(|config| {
        config
            .angle_bounds
            .insert(free, (angle - 0.02, angle + 0.02));
    });
    let base = env.base_design();
    let fixed = (0..base.tiers.len())
        .find(|index| !env.movable_tier_indices().contains(index) && !base.is_tier_driven(*index))
        .unwrap();
    let anchored = base
        .tiers
        .iter()
        .position(|tier| matches!(tier.constraint, MeetConstraint::ScaleReference(_)))
        .unwrap();
    let bad_states: [GeometryCorruption; 4] = [
        (fixed, |tier| tier.0 += 3.0, "fixed tier"),
        (free, |tier| tier.0 += 0.05, "authored angle bounds"),
        (
            free,
            |tier| tier.1 = ConstraintState::Named(vec!["unknown".into()]),
            "constraint kind",
        ),
        (
            anchored,
            |tier| tier.1 = ConstraintState::Scale(-2.0),
            "anchor mast",
        ),
    ];
    for (index, corrupt, message) in bad_states {
        let mut geometry = DesignState::capture(base, base).unwrap();
        corrupt(&mut geometry.tiers[index]);
        let current = geometry.apply(base).unwrap();
        let error = env
            .core
            .space
            .validate_recovery_geometry(&current, 2, 1.0)
            .unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
}

#[test]
fn rejected_step_episode_keeps_history_and_the_next_decision() {
    let mut original = fixture_env();
    let action = ContinuousTierAction::new(vec![0.0; original.base_design().tiers.len()]);
    let rejected = original.step(&action);
    assert!(rejected.info.rejection.is_some());
    let saved = original.snapshot_episode().unwrap();
    let mut restored = fixture_env();
    restored.restore_episode(&saved).unwrap();
    assert_eq!(restored.build_observation(), original.build_observation());
    let a = original.step(&action);
    let b = restored.step(&action);
    assert_eq!(a.info.rejection, b.info.rejection);
    assert_eq!(a.reward.to_bits(), b.reward.to_bits());
    assert_eq!(restored.build_observation(), original.build_observation());
}
