//! CPU classical comparator in the exact evaluation case context.

use std::time::Instant;

use pleochroma::{geometry::stone_metrics::measure_solid, optics::materials::GemMaterial};
use pleochroma_ai::{
    env::material_features::material_for_design, inference::score_design_at_fidelity,
    model::TrainingMode,
};
use pleochroma_cut_core::{
    Design, ShapeTarget,
    design::tier_hinges,
    meet_preservation::PreservationPolicy,
    optimize::{OptimizeConfig, OptimizeOptions, SearchHooks, optimize_design_with},
};

use super::{DesignContext, DesignEntry, EvalCase, EvalJob, objective_fidelity, sampled_context};

impl EvalJob<'_> {
    /// Runs the core optimizer in the episode's material, weights, lighting and shape context.
    ///
    /// The core search keeps a baseline-sized material and chooses its own scoring stages.
    /// Endpoint scores below use the AI scorer with each candidate's actual size instead.
    pub(super) fn classical_comparison(
        &self,
        item: &DesignEntry,
        ctx: &DesignContext,
        budget: usize,
        case: &mut EvalCase,
    ) {
        let salted = ctx.context_seed;
        let weights = ctx.weights;
        let (shape_target, lighting) = sampled_context(salted);
        let started = Instant::now();
        case.classical_context = Some(
            "Core Fast search with a Full final gate; material orientation and absorption scale \
             are prepared at the baseline width. Reported endpoints use the AI scorer at the \
             requested evaluation fidelity with each endpoint's own width."
                .to_owned(),
        );
        let material = ctx
            .target
            .as_ref()
            .map_or_else(|| ctx.source.clone(), |target| target.material.clone());
        let (prepared, options) =
            match classical_inputs(&item.design, &material.gem, shape_target, self.cfg.mode) {
                Ok(inputs) => inputs,
                Err(error) => {
                    case.classical_failure = Some(error);
                    case.classical_seconds = Some(started.elapsed().as_secs_f32());
                    return;
                }
            };
        let optimizer_config = OptimizeConfig {
            weights,
            seed: salted,
            max_evaluations: budget,
            polish_start_step_deg: None,
            lighting,
            ..OptimizeConfig::default()
        };
        match optimize_design_with(
            &item.design,
            &prepared,
            &optimizer_config,
            &options,
            &SearchHooks::default(),
        ) {
            Ok(result) => {
                let report_fidelity = objective_fidelity(self.fidelity);
                let baseline = score_design_at_fidelity(
                    &item.design,
                    &material.gem,
                    &weights,
                    report_fidelity,
                    lighting,
                    shape_target,
                )
                .map_err(|error| error.to_string());
                let candidate =
                    if result.outcome.changes.is_empty() && result.mast_changes.is_empty() {
                        Ok(item.design.clone())
                    } else {
                        pleochroma_cut_core::optimize::materialize_outcome(
                            &item.design,
                            &result.outcome,
                        )
                        .map(|(design, _, _)| design)
                        .map_err(|error| error.to_string())
                    };
                match (baseline, candidate) {
                    (Ok(baseline), Ok(design)) => match score_design_at_fidelity(
                        &design,
                        &material.gem,
                        &weights,
                        report_fidelity,
                        lighting,
                        shape_target,
                    ) {
                        Ok(final_score) => {
                            case.classical_base_score = Some(baseline.score);
                            case.classical_final_score = Some(final_score.score);
                        }
                        Err(error) => case.classical_failure = Some(error.to_string()),
                    },
                    (Err(error), _) | (_, Err(error)) => case.classical_failure = Some(error),
                }
                case.classical_evaluations = result.outcome.evaluations;
            }
            Err(error) => case.classical_failure = Some(error.to_string()),
        }
        case.classical_seconds = Some(started.elapsed().as_secs_f32());
    }
}

/// The core optimizer accepts a resolved material, not design orientation or size overrides.
///
/// Its API keeps this material constant during search. Preserve the raw material separately
/// for `score_design_at_fidelity`, which applies each endpoint's own measured width.
pub(super) fn classical_inputs(
    design: &Design,
    material: &GemMaterial,
    shape_target: Option<ShapeTarget>,
    mode: TrainingMode,
) -> Result<(GemMaterial, OptimizeOptions), String> {
    let solved = design.solve().map_err(|error| error.to_string())?;
    let planes = design.planes_from_solved(&solved);
    let width = measure_solid(&planes).map(|metrics| metrics.width_axis);
    let options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinges(design, &solved)
            .into_iter()
            .map(|(index, hinge)| (index, hinge.point))
            .collect(),
        shape_target,
        preservation_policy: if mode == TrainingMode::Retarget {
            PreservationPolicy::RETARGET
        } else {
            PreservationPolicy::OPTIMIZE
        },
        min_girdle_fraction: Some(0.5),
        min_girdle_thinnest_fraction: Some(0.5),
        ..OptimizeOptions::default()
    };
    Ok((material_for_design(design, material, width), options))
}
