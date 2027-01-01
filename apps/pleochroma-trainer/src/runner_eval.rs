//! Parallel evaluation on a fixed cohort with model-independent references.
//!
//! Every design is played from its base state by the same machinery, [`EvalJob::play`], with a
//! different [`Pilot`] choosing the action of each step:
//!
//! - the **model** (always): the policy mean, projected, stepped with the run's line search;
//! - the **sampled** pass: one stochastic episode using the run's exploration policy;
//! - the **noise** pass: zero-mean exploration with identical projection and line search;
//! - the **oracle** pass: the teacher's verified best action among coordinate probes,
//!   gradient line search and bounded rescue probes, replayed at its measured scale. This
//!   finite search is a reference policy, not a guaranteed upper bound.
//!
//! Every pass scores the same stone against the same target under the same objective weights.
//!
//! Designs are independent and run on the persistent bounded CPU pool (a design with many free
//! tiers costs many times a small one). Each outcome goes into the slot of its entry, and the
//! report is reduced serially in entry order, so the result does not depend on scheduling.
//! GPU/CUDA policy forwards share one bounded device owner that batches ready cases. CPU
//! evaluation uses the pure network; GPU floating point values may vary across backends and
//! batch shapes.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

#[path = "runner_eval_classical.rs"]
mod classical;
#[cfg(test)]
use classical::classical_inputs;
#[path = "runner_eval_identity.rs"]
mod identity;
pub(super) use identity::{OracleCache, OracleKey};

#[path = "runner_eval_dispatch.rs"]
mod dispatch;
#[path = "runner_eval_inference.rs"]
mod policy_inference;
pub(super) use dispatch::{evaluate_designs, evaluate_designs_with_legacy};
#[path = "runner_eval_matched.rs"]
mod matched;
#[cfg(test)]
use dispatch::reduce;
pub(super) use matched::matched_diagnostics;

#[path = "runner_eval_episode.rs"]
mod episode;
#[path = "runner_eval_recovery.rs"]
mod recovery;
#[path = "runner_eval_references.rs"]
mod references;
#[path = "runner_eval_work.rs"]
mod work;

use pleochroma_ai::{
    env::{
        ContinuousTierAction, EnvError, EnvExecution, GemstoneObservation, action_from_direction,
    },
    inference::InferenceConfig,
    model::{GaussianPolicy, GemstoneSetAttentionNetwork, InferenceScratch, Prng, TrainingMode},
};
use pleochroma_cut_core::{ObjectiveWeights, ResolvedMaterial, optimize::ObjectiveFidelity};

use super::{
    Algorithm, EvalCase, EvalFidelity, EvalPasses, EvalReport, ObjectiveSampling, Optics,
    RunConfig, RunnerError, build_env, draw_weights,
    envs::{EnvKind, Target, sampled_context, sampled_source_material},
    imitation::explore_raw,
    pick_target, pool,
    progress::{TaskGuard, TrainingProgress, ValidationPassProgress},
};
use crate::dataset::{DatasetSplit, DesignEntry};

/// Everything the evaluation threads read. All of it is shared immutably, so the job is `Copy`
/// and `Send`; the trainer, the optimizer state and the environments of the rollout never enter.
#[derive(Clone, Copy)]
pub(super) struct EvalJob<'a> {
    /// The network that plays (its `forward` is pure).
    pub(super) net: &'a GemstoneSetAttentionNetwork,
    /// Resolved training backend, also used by model/sample evaluation.
    pub(super) backend: &'static str,
    /// Owned device worker; absent for the pure CPU reference and restored cases.
    pub(super) inference: Option<&'a policy_inference::Client>,
    /// Optional accelerated environment, shared by the model and reference passes.
    pub(super) execution: Option<&'a Arc<EnvExecution>>,
    pub(super) cancellation: &'a AtomicBool,
    /// The data set the entry indices refer to.
    pub(super) split: &'a DatasetSplit,
    /// Task, target selection, objective sampling, line search and step-limit override.
    pub(super) cfg: &'a RunConfig,
    /// Scoring fidelity of the reported figures.
    pub(super) fidelity: EvalFidelity,
    /// Run seed: fixes the targets, the weights and the stochastic episodes.
    pub(super) seed: u64,
    /// The passes besides the model's own.
    pub(super) passes: EvalPasses,
    /// Diagnostic progress only; never part of policy or scoring decisions.
    pub(super) progress: &'a TrainingProgress,
}

/// Figures of one evaluated design.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct DesignFigures {
    case: EvalCase,
    /// Score before the episode.
    base_score: f32,
    /// Score after the model's episode.
    final_score: f32,
    /// Optics before the episode.
    base: Optics,
    /// Optics after the model's episode.
    fin: Optics,
    /// Score after the stochastic episode (same fidelity); `None` when it was not played.
    sampled_final_score: Option<f32>,
    /// Score after the oracle episode (same fidelity); `None` when it was not played.
    oracle_final_score: Option<f32>,
    /// Candidate evaluations the model's episode spent.
    model_evaluations: usize,
    /// Environment steps the model's episode took.
    model_steps: usize,
}

/// What one design came to: figures, or the reason it could not be evaluated.
#[derive(serde::Serialize, serde::Deserialize)]
enum DesignResult {
    Figures(DesignFigures),
    Failed(EvalCase),
}

/// A design's outcome: its result, or the error that stops the evaluation.
type DesignOutcome = Result<DesignResult, RunnerError>;

/// Who chooses the action of each step of an episode.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Pilot {
    /// The policy mean.
    Model,
    /// The same policy mean in a separate deployment environment when diagnostics differ.
    Deployment,
    /// One draw per step. `explore_std` is the exploration noise around the mean (imitation
    /// runs); `None` draws from the policy's own distribution (PPO runs).
    Sampled { rng: Prng, explore_std: Option<f32> },
    /// Same exploration distribution without a learned mean; imitation only.
    Noise { rng: Prng, std: f32 },
    /// The finite-difference oracle.
    Oracle,
    /// Training-style sampling for the independent, non-selection diagnostic cohort.
    DiagnosticSample {
        rng: Prng,
        explore_std: Option<f32>,
        stall_limit: usize,
    },
}

impl Pilot {
    const fn name(&self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Deployment => "deployed model",
            Self::Sampled { .. } => "sampled",
            Self::DiagnosticSample { .. } => "matched sampled",
            Self::Noise { .. } => "zero-mean noise",
            Self::Oracle => "oracle",
        }
    }
}

struct CaseProgress<'a> {
    task: TaskGuard,
    case: usize,
    entry: usize,
    tail: &'a pool::Tail,
}

impl CaseProgress<'_> {
    fn begin_pass(&self, pilot: &Pilot) {
        let key = pilot.key();
        self.task.update_validation(|case| {
            case.current_pass = Some(key);
            case.passes.remove(key);
        });
    }

    fn update_pass(&self, pilot: &Pilot, update: impl FnOnce(&mut ValidationPassProgress)) {
        let key = pilot.key();
        self.task.update_validation(|case| {
            case.current_pass = Some(key);
            update(case.passes.entry(key).or_default());
        });
    }

    fn result_completed(&self) {
        self.task
            .update_validation(|case| case.result_completed = true);
    }

    fn result_published(&self) {
        self.task.update_validation(|case| {
            case.result_completed = true;
            case.result_durable = true;
        });
    }

    fn stage(&self, detail: &str) {
        self.task
            .update_detail(format!("case {} entry {}: {detail}", self.case, self.entry));
    }
}

/// How an episode went.
struct Played {
    /// The observation after the last step.
    obs: GemstoneObservation,
    /// Environment steps taken.
    steps: usize,
    /// Candidates the steps and any teacher search scored (not reset/endpoint scoring).
    evaluations: usize,
    evaluations_exact: Option<bool>,
    attempted_scales: Option<usize>,
    speculative_evaluations: Option<usize>,
    accepted: usize,
    rejections: std::collections::BTreeMap<String, usize>,
    action_rms_sum: f64,
    base: Optics,
    seconds: f64,
    restored_complete: bool,
}

struct ReplayScore {
    score: f32,
    evaluations: usize,
    evaluations_exact: Option<bool>,
    attempted_scales: Option<usize>,
    speculative_evaluations: Option<usize>,
    steps: usize,
    seconds: f64,
    restored_complete: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct DeploymentEndpoint {
    base: f32,
    score: f32,
    steps: usize,
    evaluations: usize,
    #[serde(default)]
    evaluations_exact: Option<bool>,
    #[serde(default)]
    attempted_scales: Option<usize>,
    #[serde(default)]
    speculative_evaluations: Option<usize>,
}

fn deployment_endpoint(
    env: &EnvKind,
    played: &Played,
    fidelity: ObjectiveFidelity,
) -> Result<DeploymentEndpoint, pleochroma_ai::inference::InferenceError> {
    let (base, score) = match env {
        EnvKind::Optimizer(env) => {
            let result = env.optimizer_result(fidelity, played.evaluations)?;
            (result.outcome.before_score, result.outcome.after_score)
        }
        EnvKind::Retarget(env) => {
            let result = env.retarget_result(fidelity, played.evaluations)?;
            (result.proposal.base_score, result.proposal.target_score)
        }
    };
    Ok(DeploymentEndpoint {
        base,
        score,
        steps: played.steps,
        evaluations: played.evaluations,
        evaluations_exact: played.evaluations_exact,
        attempted_scales: played.attempted_scales,
        speculative_evaluations: played.speculative_evaluations,
    })
}

/// What every pass of one design shares: the target it is judged against and the objective
/// weights it is scored with.
struct DesignContext {
    target: Option<Target>,
    source: ResolvedMaterial,
    weights: ObjectiveWeights,
    context_seed: u64,
}

impl EvalJob<'_> {
    fn deployment_config(&self) -> InferenceConfig {
        match self.cfg.mode {
            TrainingMode::Optimizer => InferenceConfig::optimizer(),
            TrainingMode::Retarget => InferenceConfig::retarget(),
        }
    }

    fn needs_deployment_rollout(&self, env: &EnvKind, defaults: &InferenceConfig) -> bool {
        let horizon = match env {
            EnvKind::Optimizer(env) => env.config().max_steps,
            EnvKind::Retarget(env) => env.config().max_steps,
        };
        self.backend != super::CPU_LABEL
            || self.execution.is_some()
            || self.inference.is_some()
            || objective_fidelity(self.fidelity) != defaults.rollout_fidelity
            || horizon != defaults.steps
            || env.max_step_deg().partial_cmp(&defaults.max_step_deg)
                != Some(std::cmp::Ordering::Equal)
            || self.cfg.line_search != defaults.line_search
    }

    fn check_execution(&self) -> Result<(), RunnerError> {
        self.check_backend()?;
        self.check_cancellation()
    }

    fn check_backend(&self) -> Result<(), RunnerError> {
        if let Some(execution) = self.execution {
            execution.check().map_err(RunnerError::Data)?;
        }
        Ok(())
    }

    fn check_cancellation(&self) -> Result<(), RunnerError> {
        if self.cancellation.load(Ordering::Relaxed) {
            return Err(RunnerError::Env(EnvError::Cancelled));
        }
        Ok(())
    }

    /// The exploration noise of the sampled pass: the run's `explore_std` in imitation mode,
    /// `None` (the policy's own distribution) in PPO mode.
    fn explore_std(&self) -> Option<f32> {
        (self.cfg.algo == Algorithm::Imitation).then_some(self.cfg.explore_std)
    }

    /// Replays the teacher's verified action; an unsuccessful search proposes no motion.
    fn oracle_action(
        &self,
        env: &EnvKind,
        max_step: f64,
        progress: &CaseProgress<'_>,
    ) -> (ContinuousTierAction, usize) {
        let h = self.cfg.label_h_deg.unwrap_or(max_step);
        let label = work::oracle(env, h, &self.cfg.line_search, progress.tail);
        let raw = label
            .action_target
            .unwrap_or_else(|| vec![0.0; label.tiers.len()]);
        (action_from_direction(&raw, max_step), label.evaluations)
    }

    /// The (unprojected) action and the teacher evaluations that chose it.
    fn propose(
        &self,
        env: &EnvKind,
        obs: &GemstoneObservation,
        pilot: &mut Pilot,
        scratch: &mut InferenceScratch,
        progress: &CaseProgress<'_>,
    ) -> Result<(ContinuousTierAction, usize), RunnerError> {
        let max_step = env.max_step_deg();
        let raw = match pilot {
            Pilot::Oracle => return Ok(self.oracle_action(env, max_step, progress)),
            Pilot::Model | Pilot::Deployment => self.policy_mean(obs, scratch)?,
            Pilot::Noise { rng, std } => {
                let free = obs.free_tier_mask();
                explore_raw(&vec![0.0; free.len()], &free, *std, rng)
            }
            Pilot::Sampled { rng, explore_std }
            | Pilot::DiagnosticSample {
                rng, explore_std, ..
            } => {
                let free = obs.free_tier_mask();
                match *explore_std {
                    Some(std) => explore_raw(&self.policy_mean(obs, scratch)?, &free, std, rng),
                    None => self.policy(obs, scratch)?.sample_raw_masked(rng, &free).0,
                }
            }
        };
        Ok((GaussianPolicy::squash(&raw, max_step), 0))
    }

    /// Policy numbers come from the selected backend; RNG and action handling stay per case.
    fn policy_mean(
        &self,
        obs: &GemstoneObservation,
        scratch: &mut InferenceScratch,
    ) -> Result<Vec<f32>, RunnerError> {
        if let Some(inference) = self.inference {
            inference.mean(obs)
        } else if self.backend == super::CPU_LABEL {
            Ok(self
                .net
                .forward_observation_mean_with_scratch(obs, scratch)?)
        } else {
            Err(self.missing_inference_worker())
        }
    }

    fn policy(
        &self,
        obs: &GemstoneObservation,
        scratch: &mut InferenceScratch,
    ) -> Result<GaussianPolicy, RunnerError> {
        if let Some(inference) = self.inference {
            inference.policy(obs)
        } else if self.backend == super::CPU_LABEL {
            Ok(self.net.forward_observation_with_scratch(obs, scratch)?.0)
        } else {
            Err(self.missing_inference_worker())
        }
    }

    fn missing_inference_worker(&self) -> RunnerError {
        RunnerError::Data(format!(
            "validation policy on {} has no inference worker",
            self.backend
        ))
    }

    /// Plays `pilot` from the base design again and returns the final score.
    ///
    /// Every step, observation and acceptance decision uses this job's evaluation fidelity.
    fn replay(
        &self,
        env: &mut EnvKind,
        pilot: Pilot,
        scratch: &mut InferenceScratch,
        progress: &CaseProgress<'_>,
        journal: Option<&recovery::CaseJournal>,
    ) -> Result<ReplayScore, RunnerError> {
        let played = self.play(env, pilot, scratch, progress, journal)?;
        Ok(ReplayScore {
            score: env.current_score(),
            evaluations: played.evaluations,
            evaluations_exact: played.evaluations_exact,
            attempted_scales: played.attempted_scales,
            speculative_evaluations: played.speculative_evaluations,
            steps: played.steps,
            seconds: played.seconds,
            restored_complete: played.restored_complete,
        })
    }

    /// Evaluates the model and requested reference policies at the job's fidelity.
    ///
    /// An environment that cannot be built produces a [`DesignResult::Failed`]; a material
    /// lookup or network failure stops the evaluation instead.
    fn evaluate_design_with_recovery(
        &self,
        entry: usize,
        objective_override: Option<ObjectiveWeights>,
        progress: &CaseProgress<'_>,
        journal: Option<&recovery::CaseJournal>,
        references: Option<&recovery::CaseJournal>,
    ) -> DesignOutcome {
        self.check_execution()?;
        let item = &self.split.entries[entry];
        let salted = self.seed ^ (entry as u64).wrapping_mul(0x9E37_79B9);
        let target = pick_target(
            self.cfg,
            salted,
            &item.design,
            item.authored_material.as_ref(),
        )?;
        let weights =
            objective_override.unwrap_or_else(|| draw_weights(self.cfg.objectives, salted));
        let mut case = new_case(item, target.as_ref(), weights, salted)?;
        let references = references.or(journal);
        let Some(mut env) = self.validation_env(
            item,
            (target.as_ref(), weights, salted),
            &mut case,
            progress,
            (journal, references),
        )?
        else {
            return Ok(DesignResult::Failed(case));
        };
        let ctx = DesignContext {
            target,
            source: env.source_material().clone(),
            weights,
            context_seed: salted,
        };
        let mut scratch = InferenceScratch::default();

        let model = self.play(&mut env, Pilot::Model, &mut scratch, progress, journal)?;
        let started = Instant::now();
        let Some(endpoint) = self.case_deployment_endpoint(
            &env,
            (&model, &mut case),
            &mut scratch,
            progress,
            journal,
        )?
        else {
            return Ok(DesignResult::Failed(case));
        };
        case.deployment_base_score = Some(endpoint.base);
        case.deployed_score = Some(endpoint.score);
        case.deployment_steps = Some(endpoint.steps);
        case.deployment_evaluations = Some(endpoint.evaluations);
        case.deployment_evaluations_exact = endpoint.evaluations_exact;
        case.deployment_attempted_scales = endpoint.attempted_scales;
        case.deployment_speculative_evaluations = endpoint.speculative_evaluations;
        let endpoint_seconds = started.elapsed().as_secs_f64();
        let final_optics = Optics::from_global(&model.obs.global);
        let (base_score, final_score, base, fin) = (
            env.base_score(),
            env.current_score(),
            model.base,
            final_optics,
        );
        let mut figures = DesignFigures {
            case,
            base_score,
            final_score,
            base,
            fin,
            sampled_final_score: None,
            oracle_final_score: None,
            model_evaluations: model.evaluations,
            model_steps: model.steps,
        };
        figures.case.model_seconds = Some(pleochroma::cast::f64_to_f32(model.seconds));
        figures.case.evaluations_exact = model.evaluations_exact;
        figures.case.attempted_scales = model.attempted_scales;
        figures.case.speculative_evaluations = model.speculative_evaluations;
        figures.case.accepted_steps = model.accepted;
        figures.case.rejections = model.rejections;
        figures.case.mean_action_rms_deg =
            (model.steps > 0).then_some(model.action_rms_sum / model.steps as f64);

        let reference_seconds = self.reference_passes(
            &mut env,
            salted,
            &mut scratch,
            progress,
            &mut figures,
            (journal, references),
        )?;
        figures.case.base_score = Some(figures.base_score);
        figures.case.final_score = Some(figures.final_score);
        figures.case.score_drop = Some(figures.base_score - figures.final_score);
        figures.case.accepted = Some(figures.final_score < figures.base_score);
        figures.case.evaluations = figures.model_evaluations;
        figures.case.steps = figures.model_steps;
        // Keep model throughput separate from the optional comparator's CPU time.
        figures.case.elapsed_seconds = Some(pleochroma::cast::f64_to_f32(
            model.seconds + endpoint_seconds + reference_seconds,
        ));
        if let Some(budget) = self.cfg.classical_budget {
            progress.stage("classical optimizer comparison on CPU");
            self.classical_comparison(item, &ctx, budget, &mut figures.case);
        }
        Ok(DesignResult::Figures(figures))
    }
}

#[path = "runner_eval_baseline.rs"]
mod baseline;

/// The report row of `item` before it is played: which material, objective and context it
/// draws.
fn new_case(
    item: &DesignEntry,
    target: Option<&Target>,
    weights: ObjectiveWeights,
    salted: u64,
) -> Result<EvalCase, RunnerError> {
    let (shape_target, lighting) = sampled_context(salted);
    let (source_name, _, augmentation) =
        sampled_source_material(salted, &item.design, item.authored_material.as_ref())?;
    Ok(EvalCase {
        design_id: item.id,
        design_title: item.title.clone(),
        objective: objective_name(weights),
        target_material: target.map_or_else(|| source_name.clone(), |target| target.name.clone()),
        source_material: source_name,
        seed: salted,
        material_augmentation: augmentation,
        physical_size_mm: item.design.girdle_diameter_mm,
        physical_size_augmented: item.physical_size_augmented.into(),
        target_augmentation: target
            .map_or_else(|| "none".to_owned(), |target| target.augmentation.clone()),
        lighting: format!("{lighting:?}"),
        shape_target: shape_target.map_or_else(
            || "none".to_owned(),
            |shape| {
                format!(
                    "table={:?}, crown/pavilion={:?}, weight={:.2}",
                    shape.table_percent, shape.crown_to_pavilion, shape.weight
                )
            },
        ),
        ..EvalCase::default()
    })
}

fn objective_name(weights: ObjectiveWeights) -> String {
    pleochroma_cut_core::ObjectivePreset::ALL
        .into_iter()
        .find(|preset| preset.weights() == weights)
        .map_or_else(|| "weighted".to_owned(), |preset| format!("{preset:?}"))
}

const fn objective_fidelity(fidelity: EvalFidelity) -> ObjectiveFidelity {
    match fidelity {
        EvalFidelity::Fast => ObjectiveFidelity::Fast,
        EvalFidelity::Full => ObjectiveFidelity::Full,
    }
}

#[cfg(test)]
#[path = "runner_eval_tests.rs"]
mod tests;
