//! Model-independent validation reference identities, separate from iteration checkpoints.

use pleochroma_ai::env::{OptimizerEnvConfig, RetargetEnvConfig};
use serde::Serialize;

use super::{
    EvalJob, Journal, ObjectiveWeights, Path, PathBuf, RunnerError, encode, failure, stamp,
};

const REFERENCE_VERSION: u32 = 2;

#[derive(Serialize)]
struct ReferenceIdentity {
    version: u32,
    trainer_version: &'static str,
    observation_layout: u32,
    environment_math: &'static str,
    teacher_search: &'static str,
    noise_policy_math: &'static str,
    entry: usize,
    seed: u64,
    context_seed: u64,
    design: String,
    environment_config: String,
    line_search: Vec<f64>,
    noise_std_bits: u32,
}

pub(super) fn open_corpus(directory: &Path, corpus: &[u8]) -> Result<PathBuf, RunnerError> {
    let parent = directory
        .parent()
        .ok_or_else(|| failure("reference directory", "missing run directory"))?;
    let root = parent
        .join("reference-cases-v1")
        .join(format!("corpus-{:016x}", stamp(corpus)));
    // No model weights or training hyperparameters enter this namespace. A corpus digest
    // collision is refused by the full identity comparison, never treated as a cache hit.
    Journal::open_identity(&root, corpus)?;
    Ok(root)
}

/// Canonical inputs of one model-independent reference, in case order in the job identity.
#[cfg(test)]
pub(super) fn identity(
    job: EvalJob<'_>,
    entry: usize,
    weights: Option<ObjectiveWeights>,
) -> Result<Vec<u8>, RunnerError> {
    identity_for_contract(job, entry, weights, false)
}

fn shape_bits(shape: pleochroma_cut_core::ShapeTarget) -> (Option<u64>, Option<u64>, u32) {
    (
        shape.table_percent.map(f64::to_bits),
        shape.crown_to_pavilion.map(f64::to_bits),
        shape.weight.to_bits(),
    )
}

fn line_search_bits(scales: &[f64]) -> Vec<u64> {
    scales.iter().map(|scale| scale.to_bits()).collect()
}

pub(super) fn identity_for_contract(
    job: EvalJob<'_>,
    entry: usize,
    weights: Option<ObjectiveWeights>,
    historical: bool,
) -> Result<Vec<u8>, RunnerError> {
    use pleochroma_ai::env::recovery::{authored_design_identity, resolved_material_identity};

    let item = job
        .split
        .entries
        .get(entry)
        .ok_or_else(|| failure("reference identity", "entry is outside the corpus"))?;
    let salted = job.seed ^ (entry as u64).wrapping_mul(0x9E37_79B9);
    let target = super::super::pick_target(
        job.cfg,
        salted,
        &item.design,
        item.authored_material.as_ref(),
    )?;
    let source = super::super::sampled_source_material(
        salted,
        &item.design,
        item.authored_material.as_ref(),
    )?
    .1;
    let (shape, lighting) = super::super::sampled_context(salted);
    let (task, default_step, steps, ratio, threshold) = target.as_ref().map_or_else(
        || {
            let c = OptimizerEnvConfig::default();
            (
                "optimizer",
                c.max_step_deg,
                c.max_steps,
                c.min_girdle_ratio,
                c.terminal_score,
            )
        },
        |target| {
            let c = RetargetEnvConfig::new_with_target(target.material.clone());
            (
                "retarget",
                c.max_step_deg,
                c.max_steps,
                c.min_girdle_ratio,
                c.terminal_score,
            )
        },
    );
    let max_step = job.cfg.max_step_deg.unwrap_or(default_step);
    let probe_step = job.cfg.label_h_deg.unwrap_or(max_step);
    let target_material = target.as_ref().map_or(&source, |target| &target.material);
    let weights = weights.unwrap_or_else(|| super::super::draw_weights(job.cfg.objectives, salted));
    let conditions = (
        entry,
        job.seed,
        salted,
        task,
        job.fidelity,
        lighting as u8,
        shape.map(shape_bits),
    );
    let steps_and_search = (
        steps,
        ratio.to_bits(),
        threshold.to_bits(),
        max_step.to_bits(),
        probe_step.to_bits(),
        line_search_bits(&job.cfg.line_search),
        job.cfg.explore_std.to_bits(),
    );
    let authored = authored_design_identity(&item.design)?;
    let source = resolved_material_identity(&source)?;
    let target = resolved_material_identity(target_material)?;
    if historical {
        return encode(&(
            "reference-v3",
            pleochroma_ai::env::OBS_LAYOUT_VERSION,
            super::environment_math(job),
            "canonical-teacher-search-v2",
            "zero-mean-noise-v1",
            conditions,
            steps_and_search,
            weights_identity(weights),
            authored,
            source,
            target,
        ));
    }
    encode(&(
        "reference-v4",
        pleochroma_ai::env::OBS_LAYOUT_VERSION,
        pleochroma_ai::env::ENVIRONMENT_CONTRACT_REVISION,
        super::environment_math(job),
        pleochroma_ai::env::TEACHER_SEARCH_RECOVERY_REVISION,
        "zero-mean-noise-v1",
        conditions,
        steps_and_search,
        weights_identity(weights),
        authored,
        source,
        target,
    ))
}

pub(super) const fn weights_identity(weights: ObjectiveWeights) -> ([u32; 5], &'static str) {
    let tone = match weights.tone_goal {
        pleochroma_cut_core::ToneGoal::Lighter => "lighter",
        pleochroma_cut_core::ToneGoal::Deeper => "deeper",
    };
    (
        [
            weights.windowing.to_bits(),
            weights.extinction.to_bits(),
            weights.tilt_brilliance.to_bits(),
            weights.yield_weight.to_bits(),
            weights.tone_weight.to_bits(),
        ],
        tone,
    )
}

/// Build the same effective environment configuration as `runner_env::build_env`, without
/// constructing geometry or scoring the baseline. Debug uses round-trippable float formatting
/// and includes the complete resolved materials, rather than a catalogue name alone.
pub(super) fn legacy_identity(
    job: EvalJob<'_>,
    entry: usize,
    weights: Option<ObjectiveWeights>,
    historical: bool,
) -> Result<Vec<u8>, RunnerError> {
    let item = job
        .split
        .entries
        .get(entry)
        .ok_or_else(|| failure("reference identity", "entry is outside the corpus"))?;
    let salted = job.seed ^ (entry as u64).wrapping_mul(0x9E37_79B9);
    let target = super::super::pick_target(
        job.cfg,
        salted,
        &item.design,
        item.authored_material.as_ref(),
    )?;
    let weights = weights.unwrap_or_else(|| super::super::draw_weights(job.cfg.objectives, salted));
    let source = super::super::sampled_source_material(
        salted,
        &item.design,
        item.authored_material.as_ref(),
    )?
    .1;
    let (shape_target, lighting) = super::super::sampled_context(salted);
    let fidelity = super::super::objective_fidelity(job.fidelity);
    let environment_config = if let Some(target) = target {
        let mut config = RetargetEnvConfig::new_with_target(target.material);
        config.weights = weights;
        config.source_material_override = Some(source);
        config.shape_target = shape_target;
        config.lighting = lighting;
        config.fidelity = fidelity;
        if let Some(h) = job.cfg.max_step_deg {
            config.max_step_deg = h;
        }
        config.probe_scale_deg = job.cfg.label_h_deg.unwrap_or(config.max_step_deg);
        format!("{config:?}")
    } else {
        let mut config = OptimizerEnvConfig {
            weights,
            shape_target,
            lighting,
            source_material_override: Some(source),
            fidelity,
            ..OptimizerEnvConfig::default()
        };
        if let Some(h) = job.cfg.max_step_deg {
            config.max_step_deg = h;
        }
        config.probe_scale_deg = job.cfg.label_h_deg.unwrap_or(config.max_step_deg);
        format!("{config:?}")
    };
    encode(&ReferenceIdentity {
        version: REFERENCE_VERSION,
        trainer_version: env!("CARGO_PKG_VERSION"),
        observation_layout: pleochroma_ai::env::OBS_LAYOUT_VERSION,
        environment_math: if job.execution.is_some() {
            pleochroma_ai::env::CUDA_ENVIRONMENT_MATH
        } else {
            crate::runner::CPU_ENVIRONMENT_MATH
        },
        teacher_search: if historical {
            "canonical-teacher-search-v2"
        } else {
            pleochroma_ai::env::TEACHER_SEARCH_RECOVERY_REVISION
        },
        noise_policy_math: super::POLICY_MATH,
        entry,
        seed: job.seed,
        context_seed: salted,
        design: format!("{:?}", item.design),
        environment_config,
        line_search: job.cfg.line_search.clone(),
        noise_std_bits: job.cfg.explore_std.to_bits(),
    })
}

#[cfg(test)]
#[path = "runner_eval_reference_journal_tests.rs"]
mod tests;
