//! Physical, numerical and trajectory checks performed before installing a saved episode.

use pleochroma::color::metrics::FaceUpTone;
use pleochroma_cut_core::Design;

use super::{
    super::{
        ContinuousTierAction,
        common::{CoreSettings, DesignEval, EnvCore, girdle_ok, preform_volume},
        error::EnvError,
        evaluation::{evaluate_configured, score_measurements},
        moves::MoveContract,
    },
    AcceptedMove, ENVIRONMENT_CONTRACT_REVISION, EpisodeSnapshot, SNAPSHOT_VERSION,
    encoding::digest,
};

pub(super) const CPU_EPISODE_MATH: &str = "cpu-env-v1";

pub(super) fn validate_history(
    saved: &EpisodeSnapshot,
    at_baseline: bool,
    settings: &CoreSettings,
) -> Result<(), EnvError> {
    if saved.step_count > settings.max_steps {
        return Err(EnvError::InvalidConfig(
            "recovery step count exceeds the episode limit",
        ));
    }
    if saved.best_score.to_bits() != saved.current_eval.score.to_bits()
        || saved.best_score > saved.base_eval.score
    {
        return Err(EnvError::InvalidConfig(
            "recovery best score disagrees with greedy acceptance",
        ));
    }
    if at_baseline && digest(&saved.base_eval)? != digest(&saved.current_eval)? {
        return Err(EnvError::InvalidConfig(
            "recovery baseline geometry has different current measurements",
        ));
    }
    if !at_baseline && saved.current_eval.score >= saved.base_eval.score {
        return Err(EnvError::InvalidConfig(
            "recovery changed geometry has no accepted improvement",
        ));
    }
    if (at_baseline && (saved.acceptance.is_some() || saved.historical_endpoint))
        || (!at_baseline
            && saved.version != 0
            && saved.acceptance.is_some() == saved.historical_endpoint)
    {
        return Err(EnvError::InvalidConfig(
            "recovery episode has inconsistent acceptance provenance",
        ));
    }
    if saved.step_count == 0 && (!at_baseline || saved.last_components.is_some()) {
        return Err(EnvError::InvalidConfig(
            "recovery step zero must agree with the baseline and have no probe",
        ));
    }
    if saved
        .last_components
        .is_some_and(|c| !c.into_iter().all(nonnegative))
    {
        return Err(EnvError::InvalidConfig(
            "recovery last candidate has invalid optical components",
        ));
    }
    Ok(())
}

pub(super) fn validate_shape_binding(
    saved: &EpisodeSnapshot,
    design: &Design,
) -> Result<(), EnvError> {
    if saved.preform_volume.map(f64::to_bits) != preform_volume(design).map(f64::to_bits) {
        return Err(EnvError::InvalidConfig(
            "recovery preform volume differs from the original preform",
        ));
    }
    if let Some(binding) = &saved.measurement_binding {
        if !supported_math(&binding.base_math)
            || !supported_math(&binding.current_math)
            || binding.digest
                != saved.measurement_digest(&binding.base_math, &binding.current_math)?
        {
            return Err(EnvError::InvalidConfig(
                "recovery evaluation binding differs from geometry, measurements or arithmetic",
            ));
        }
    } else if saved.version != 0 {
        return Err(EnvError::InvalidConfig(
            "recovery episode has no evaluation binding",
        ));
    }
    Ok(())
}

// V9 measurement bindings retain a decoder after the active CUDA producer advances.
fn supported_math(math: &str) -> bool {
    matches!(math, CPU_EPISODE_MATH | "cuda-env-v9") || math == crate::env::CUDA_ENVIRONMENT_MATH
}

pub(super) fn validate_geometry(
    saved: &EpisodeSnapshot,
    core: &EnvCore,
) -> Result<Design, EnvError> {
    let current = saved.current.apply(&core.base_design)?;
    core.space.validate_recovery_geometry(
        &current,
        saved.step_count,
        core.settings.max_step_deg,
    )?;
    if !core.space.has_policy_tier(&current) {
        return Err(EnvError::NoMovableTiers);
    }
    check_masts(&core.base_design, &saved.base_eval)?;
    if current != core.base_design {
        check_masts(&current, &saved.current_eval)?;
        core.space.certify_recovery_geometry(&current)?;
        if let Some(accepted) = &saved.acceptance {
            validate_accepted_move(saved, core, &current, accepted)?;
        }
        if !girdle_ok(
            saved.base_eval.girdle_thickness,
            saved.current_eval.girdle_thickness,
            core.settings.min_girdle_ratio,
        ) || saved.current_eval.vanishing_facets > saved.base_eval.vanishing_facets
            || saved.current_eval.undersized_facets > saved.base_eval.undersized_facets
        {
            return Err(EnvError::InvalidConfig(
                "recovery geometry regressed the girdle or manufacturability gate",
            ));
        }
    }
    let binding = saved.measurement_binding.as_ref();
    check_measurements(
        core,
        &core.base_design,
        &saved.base_eval,
        binding.map(|b| b.base_math.as_str()),
    )?;
    if current != core.base_design {
        check_measurements(
            core,
            &current,
            &saved.current_eval,
            binding.map(|b| b.current_math.as_str()),
        )?;
    }
    Ok(current)
}

fn validate_accepted_move(
    saved: &EpisodeSnapshot,
    core: &EnvCore,
    current: &Design,
    accepted: &AcceptedMove,
) -> Result<(), EnvError> {
    if accepted.step == 0
        || accepted.step > saved.step_count
        || !accepted.previous_score.is_finite()
        || accepted.previous_score > saved.base_eval.score
        || accepted.previous_score <= saved.current_eval.score
    {
        return Err(EnvError::InvalidConfig(
            "recovery accepted transition has invalid step or score history",
        ));
    }
    let parent = accepted.parent.apply(&core.base_design)?;
    if (parent == core.base_design) != (accepted.previous_score == saved.base_eval.score) {
        return Err(EnvError::InvalidConfig(
            "recovery preceding state disagrees with the baseline score",
        ));
    }
    core.space.validate_recovery_geometry(
        &parent,
        accepted.step - 1,
        core.settings.max_step_deg,
    )?;
    if parent != core.base_design {
        core.space.certify_recovery_geometry(&parent)?;
    }
    let contract = match (saved.version, accepted.movement_contract) {
        (0 | super::PREVIOUS_SNAPSHOT_VERSION, None) | (SNAPSHOT_VERSION, Some(1)) => {
            MoveContract::Historical
        }
        (SNAPSHOT_VERSION, Some(ENVIRONMENT_CONTRACT_REVISION)) => MoveContract::Current,
        _ => {
            return Err(EnvError::InvalidConfig(
                "unsupported recovery movement contract",
            ));
        }
    };
    core.space.validate_recovery_request(
        &parent,
        current,
        &ContinuousTierAction::new(accepted.action_deg.clone()),
        core.settings.max_step_deg,
        (
            saved
                .measurement_binding
                .as_ref()
                .map(|b| b.current_math.as_str()),
            core.evaluation_math(),
        ),
        contract,
    )
}

fn check_masts(design: &Design, saved: &DesignEval) -> Result<(), EnvError> {
    let solved = design.solve().map_err(EnvError::Unsolvable)?;
    if !solved
        .iter()
        .zip(&saved.masts)
        .all(|(tier, mast)| tier.mast.to_bits() == mast.to_bits())
    {
        return Err(EnvError::InvalidConfig(
            "recovery evaluated mast differs from the authored design solve",
        ));
    }
    Ok(())
}

fn check_measurements(
    core: &EnvCore,
    design: &Design,
    saved: &DesignEval,
    math: Option<&str>,
) -> Result<(), EnvError> {
    let execution = match math {
        Some(CPU_EPISODE_MATH) => None,
        None => core.execution.as_ref(),
        Some(math) if math == core.evaluation_math() => core.execution.as_ref(),
        // The producer's device/implementation cannot be replayed here. The original
        // certified CPU geometry, score formula and versioned measurement binding still apply.
        Some(_) => return Ok(()),
    };
    let actual = evaluate_configured(
        design,
        &core.gem,
        &core.settings,
        core.preform_volume,
        execution,
    )?;
    if digest(&actual)? == digest(saved)? {
        Ok(())
    } else {
        Err(EnvError::InvalidConfig(
            "recovery evaluation differs from its design and original scoring path",
        ))
    }
}

fn nonnegative(v: f32) -> bool {
    v.is_finite() && v >= 0.0
}

pub(super) fn validate_evaluation(
    eval: &DesignEval,
    design: &Design,
    settings: &CoreSettings,
) -> Result<(), EnvError> {
    let valid_optics = [
        eval.components.windowing_pct,
        eval.components.extinction_pct,
        eval.components.tilt_brilliance_pct,
        eval.tone.l_star,
        eval.tone.chroma,
        eval.tone.hue_deg,
        eval.tone.mean_path_units,
    ]
    .into_iter()
    .all(nonnegative)
        && (0.0..=1.0).contains(&eval.tone.returned_fraction);
    let valid_geometry = eval.masts.len() == design.tiers.len()
        && eval.masts.iter().all(|v| v.is_finite())
        && eval.live_tier_geometry.len() == design.tiers.len()
        && eval.live_tier_geometry.iter().all(|live| {
            nonnegative(live.area_fraction) && live.centroid.iter().all(|v| v.is_finite())
        })
        && eval.yield_pct.is_none_or(nonnegative)
        && [
            eval.table_percent,
            eval.crown_to_pavilion,
            eval.girdle_thickness,
        ]
        .into_iter()
        .flatten()
        .all(|v| v.is_finite() && v >= 0.0)
        && eval.width_axis.is_none_or(|v| v.is_finite() && v > 0.0);
    if !valid_geometry || !valid_optics {
        return Err(EnvError::InvalidConfig(
            "invalid recovery evaluation measurements",
        ));
    }
    let (score, shape, lighter, deeper) = score_measurements(
        settings.weights,
        settings.shape_target,
        &eval.components,
        (eval.tone != FaceUpTone::NONE).then_some(&eval.tone),
        eval.table_percent,
        eval.crown_to_pavilion,
        eval.yield_pct,
    );
    if !score.is_finite()
        || eval.score.to_bits() != score.to_bits()
        || eval.tone_lighter_loss_pct.map(f32::to_bits) != lighter.map(f32::to_bits)
        || eval.tone_deeper_loss_pct.map(f32::to_bits) != deeper.map(f32::to_bits)
    {
        return Err(EnvError::InvalidConfig(
            "recovery evaluation score differs from its measured objective components",
        ));
    }
    if if settings.shape_target.is_some() {
        !shape.is_finite() || eval.shape_distance_pct.to_bits() != shape.to_bits()
    } else {
        !eval.shape_distance_pct.is_nan()
    } {
        return Err(EnvError::InvalidConfig(
            "recovery shape measurement disagrees with the configured target",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CPU_EPISODE_MATH, EnvError, supported_math, validate_shape_binding};
    use crate::env::{CUDA_ENVIRONMENT_MATH, test_fixtures::fixture_env};

    #[test]
    fn supported_measurement_math_distinguishes_legacy_v9_from_unknown() {
        for math in [CPU_EPISODE_MATH, "cuda-env-v9", CUDA_ENVIRONMENT_MATH] {
            assert!(supported_math(math), "{math}");
        }
        for math in ["", "cuda-env-v8", "cuda-env-future", "cpu-env-unknown"] {
            assert!(!supported_math(math), "{math}");
        }
    }

    #[test]
    fn a_valid_digest_does_not_authorize_an_unknown_measurement_revision() {
        let env = fixture_env();
        let mut snapshot = env.snapshot_episode().unwrap();
        for (base, current, expected) in [
            ("cuda-env-v9", CUDA_ENVIRONMENT_MATH, true),
            ("cuda-env-future", CUDA_ENVIRONMENT_MATH, false),
            (CPU_EPISODE_MATH, "cuda-env-future", false),
        ] {
            let digest = snapshot.measurement_digest(base, current).unwrap();
            let binding = snapshot.measurement_binding.as_mut().unwrap();
            binding.base_math = base.to_owned();
            binding.current_math = current.to_owned();
            binding.digest = digest;

            let result = validate_shape_binding(&snapshot, env.base_design());
            if expected {
                assert!(result.is_ok(), "{result:?}");
            } else {
                assert!(matches!(
                    result,
                    Err(EnvError::InvalidConfig(
                        "recovery evaluation binding differs from geometry, measurements or arithmetic"
                    ))
                ));
            }
        }
    }
}
