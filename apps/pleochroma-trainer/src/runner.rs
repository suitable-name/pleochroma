//! The training loop shared by the GUI worker thread and the command-line trainer.
//!
//! [`TrainingRunner`] owns the vectorized environments, the pure-Rust set-attention network that
//! validation and the checkpoints use, the Burn trainer that updates the model (and its rollout
//! copy), the labelled aggregate of an imitation run and the run statistics. Callers drive it
//! with three operations: [`TrainingRunner::iterate`] (collect a rollout, update the model),
//! [`TrainingRunner::evaluate`] / [`TrainingRunner::validate`] (episodes on held-out designs) and
//! the checkpoint methods. Everything else is configuration.
//!
//! # Overlap of rollout and update
//!
//! The Burn trainer lives on its own update thread (`runner_update.rs`). In imitation mode the
//! update of iteration `i` trains there while the main thread collects the rollout of iteration
//! `i + 1`, which acts with the weights of update `i - 1`; PPO waits for its update at once.
//! The weights each rollout sees are fixed by the iteration index alone, never by timing (the
//! module docs of `runner_update.rs` give the schedule). Anything that reads the network or the
//! trainer for another purpose goes through [`TrainingRunner::sync_update`] first.
//!
//! # Algorithms
//!
//! [`Algorithm::Imitation`] (the default) rolls the policy out with a little exploration noise,
//! asks the simulator for the finite-difference sensitivities of every `label_every`-th state
//! and trains the model on the growing aggregate of those labelled states (`DAgger`).
//! [`Algorithm::Ppo`] is the policy-gradient alternative on the same model. Both step the
//! environment with the run's line search, and both draw the objective weights of every episode
//! ([`ObjectiveSampling`]); the observation carries those weights as task context.
//!
//! # Devices
//!
//! The action of every rollout step comes from one batched forward of the rollout copy of the
//! Burn model on the training device, so rollout numbers are the device's. Validation and the
//! checkpoints use the pure-Rust twin. Evaluation uses a batched inference service on the
//! resolved training device (and the pure-Rust reference for CPU runs). CUDA runs also use
//! native environment optical scoring and meet residuals, with explicit fallback counters.
//!
//! Conventions: scores are `ObjectiveWeights::score` figures (lower is better); an episode's
//! "improvement" is `base score - final score` (never negative: the environments are greedy).
//!
//! The child modules `runner_*.rs` hold the rest of the runner; they see this module's private
//! items. Each one's module doc names its part.

use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use pleochroma_ai::{
    env::{EnvError, EnvExecution, GLOBAL_DIM, ObservationError, StagedWorkError, TIER_DIM},
    model::{GemstoneSetAttentionNetwork, ModelError, ModelTier, Prng, WeightError},
    training::{
        BurnSetAttention, BurnTrainer, ModelShape, PpoConfig, RolloutBuffer, TrainError,
        buffer::ReturnNormalizer,
    },
};

use crate::dataset::{DatasetError, DatasetSplit};
#[cfg(test)]
use config::resumed_schedule;
#[cfg(feature = "gui")]
use envs::sampled_source_material;
use envs::{EpisodePosition, Slot, build_env, pick_target};
use eval::OracleCache;
use imitation::LabelledStates;
#[cfg(any(feature = "gui", test))]
use pleochroma_ai::model::TrainingMode;
use update::{BuildArgs, InstalledUpdate, Updater};

#[path = "runner_bootstrap.rs"]
mod bootstrap;
#[path = "runner_config.rs"]
pub mod config;
#[path = "runner_construct.rs"]
mod construct;
#[cfg(test)]
#[path = "runner_device_tests.rs"]
mod device_tests;
#[path = "runner_env.rs"]
mod envs;
#[path = "runner_eval.rs"]
mod eval;
#[path = "runner_export.rs"]
mod export;
#[path = "runner_imitation.rs"]
mod imitation;
#[path = "runner_label_cache.rs"]
mod label_cache;
#[cfg(test)]
#[path = "runner_measurement.rs"]
pub mod measurement;
#[cfg(test)]
#[path = "runner_measurement_instrumentation.rs"]
mod measurement_instrumentation;
#[path = "runner_objective.rs"]
pub mod objective;
#[path = "runner_pool.rs"]
mod pool;
#[path = "runner_progress.rs"]
pub mod progress;
#[path = "runner_recovery.rs"]
mod recovery;
#[path = "runner_recovery_identity.rs"]
mod recovery_identity;
#[path = "runner_rollout.rs"]
mod rollout;
#[path = "runner_rollout_stream.rs"]
mod rollout_stream;
#[path = "runner_setters.rs"]
mod setters;
#[path = "runner_slots.rs"]
mod slot_build;
#[cfg(test)]
#[path = "runner_slots_tests.rs"]
pub mod slot_tests;
#[path = "runner_teacher.rs"]
mod teacher;
#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
#[path = "runner_types.rs"]
mod types;
#[path = "runner_update.rs"]
mod update;
#[cfg(test)]
#[path = "runner_update_tests.rs"]
mod update_tests;
#[path = "runner_validation.rs"]
mod validation;

// The runner is a library module shared by the three binaries. These re-exports are the names
// the binaries and the tests use; the rest are reached through `config` or `objective` directly.
#[cfg(any(feature = "gui", test))]
pub use config::Hyperparams;
pub use config::{DeviceChoice, MAX_WORKERS, MIN_GAP_DESIGNS, RunConfig};
pub use objective::{Algorithm, ObjectiveSampling, draw_weights, draws_same_material};
#[cfg(feature = "gui")]
pub use types::MaterialLabel;
pub use types::{
    EpisodeSummary, EvalCase, EvalFidelity, EvalPasses, EvalReport, EvaluationMeanCounts,
    IterationReport, Optics, RolloutStats, RunnerStats,
};

/// First design to try at this worker's scheduled position, or the focus stone.
fn scheduled_entry(
    corpus_mode: bool,
    train: &[usize],
    focus_entry: usize,
    start: usize,
) -> Result<(EpisodePosition, usize), RunnerError> {
    if !corpus_mode {
        let pos = train
            .iter()
            .position(|&entry| entry == focus_entry)
            .ok_or_else(|| {
                RunnerError::Data("the training focus is outside the train split".into())
            })?;
        return Ok((EpisodePosition::scheduled(pos), focus_entry));
    }
    let pos = start
        .checked_rem(train.len())
        .ok_or_else(|| RunnerError::Data("the train split is empty".to_owned()))?;
    Ok((EpisodePosition::scheduled(pos), train[pos]))
}

/// The episode of `entry` (at `position.selected` of the train split): its environment with the target
/// material and the objective weights drawn from `seed`, reset to its first observation.
///
/// Pure in the runner's state, so the rollout builds the next episodes of several slots in
/// parallel. The outer error is a hard one (an unknown fixed target material); the inner one
/// says the design's environment does not build, which corpus mode skips.
fn build_slot(
    cfg: &RunConfig,
    split: &DatasetSplit,
    position: EpisodePosition,
    entry: usize,
    seed: u64,
    execution: Option<&Arc<EnvExecution>>,
) -> Result<Result<Slot, EnvError>, RunnerError> {
    if split.train.get(position.selected) != Some(&entry) {
        return Err(RunnerError::Data(
            "training slot is outside the train split".into(),
        ));
    }
    let item = &split.entries[entry];
    let design = &item.design;
    let authored = item.authored_material.as_ref();
    let target = pick_target(cfg, seed, design, authored)?;
    let weights = draw_weights(cfg.objectives, seed);
    let result = build_env(
        cfg,
        design,
        target.as_ref(),
        weights,
        (Some(config::training_fidelity(cfg, seed)), execution),
        seed,
        authored,
    );
    if let Some(execution) = execution {
        execution.check().map_err(RunnerError::Data)?;
    }
    let mut env = match result {
        Ok(env) => env,
        Err(error) => return Ok(Err(error)),
    };
    let obs = env.reset(seed);
    #[cfg(feature = "gui")]
    let (src, tgt) = {
        let (source_name, _, _) = sampled_source_material(seed, design, authored)?;
        let src = MaterialLabel {
            name: source_name,
            n_d: env.source_material().n_d,
        };
        let tgt = target.as_ref().map_or_else(
            || src.clone(),
            |t| MaterialLabel {
                name: t.name.clone(),
                n_d: t.material.n_d,
            },
        );
        (src, tgt)
    };
    Ok(Ok(Slot {
        seed,
        env,
        position,
        entry,
        #[cfg(feature = "gui")]
        src,
        #[cfg(feature = "gui")]
        tgt,
        obs,
        label_cache: label_cache::LabelCache::default(),
        rejected_steps: 0,
    }))
}

/// Backend label of the GPU trainer.
pub const GPU_LABEL: &str = "GPU (WGPU)";
/// Backend label of native CUDA training.
pub const CUDA_LABEL: &str = "GPU (CUDA)";
/// Backend label of the CPU trainer.
pub const CPU_LABEL: &str = "CPU (Flex SIMD)";
/// Environment arithmetic of every run without native CUDA environments (CPU and WGPU).
pub const CPU_ENVIRONMENT_MATH: &str = "cpu-env-v1";
/// Environment arithmetic of the WGPU route; same CPU math, different device route.
pub const WGPU_ENVIRONMENT_MATH: &str = "wgpu-cpu-env-v1";

/// The environment-arithmetic route namespace of a backend label: CUDA runs use the native
/// math revision, everything else the shared CPU arithmetic (WGPU keeps its own namespace so
/// a physics or policy route change cannot mix completed cases into an older journal).
#[must_use]
pub fn environment_route(backend: &str) -> &'static str {
    match backend {
        CUDA_LABEL => pleochroma_ai::env::CUDA_ENVIRONMENT_MATH,
        GPU_LABEL => WGPU_ENVIRONMENT_MATH,
        _ => CPU_ENVIRONMENT_MATH,
    }
}

/// Reward history length kept for the bar chart.
const REWARD_HISTORY_LEN: usize = 60;
/// Finished episodes the rolling improvement is averaged over.
const IMPROVEMENT_WINDOW: usize = 64;
/// Smoothing of the per-step reward average.
const REWARD_EMA: f32 = 0.05;
/// Prefix of the warning raised for a design whose environment cannot be built; the CLI uses it
/// to cap the number of skip lines it prints.
pub const SKIPPED_PREFIX: &str = "skipping design ";

/// Anything that can stop the run.
#[derive(Debug)]
pub enum RunnerError {
    /// A configuration value is out of range.
    Config(String),
    /// The data does not allow the requested operation.
    Data(String),
    /// Data set or material error.
    Dataset(DatasetError),
    /// An environment could not be built.
    Env(EnvError),
    /// The network rejected an input.
    Model(ModelError),
    /// The trainer failed.
    Train(TrainError),
    /// A checkpoint could not be written, read or validated.
    Weights(WeightError),
    /// A design has more tiers than the observation layout holds.
    Observation(ObservationError),
    /// A staged work item lost its original environment generation.
    StagedWork(StagedWorkError),
    /// Update service stopped or lost its request/reply sequence.
    UpdaterUnavailable(&'static str),
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(m) | Self::Data(m) => f.write_str(m),
            Self::Dataset(e) => write!(f, "{e}"),
            Self::Env(e) => write!(f, "{e}"),
            Self::Model(e) => write!(f, "{e}"),
            Self::Train(e) => write!(f, "{e}"),
            Self::Weights(e) => write!(f, "{e}"),
            Self::Observation(e) => write!(f, "{e}"),
            Self::StagedWork(e) => write!(f, "{e}"),
            Self::UpdaterUnavailable(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RunnerError {}

macro_rules! runner_from {
    ($($from:ty => $variant:ident),* $(,)?) => {
        $(impl From<$from> for RunnerError {
            fn from(e: $from) -> Self { Self::$variant(e) }
        })*
    };
}
runner_from!(
    DatasetError => Dataset,
    EnvError => Env,
    ModelError => Model,
    TrainError => Train,
    WeightError => Weights,
    ObservationError => Observation,
    StagedWorkError => StagedWork,
);

/// The file name a checkpoint gets when the caller names none.
#[cfg(feature = "gui")]
#[must_use]
pub fn checkpoint_file_name(mode: TrainingMode, tier: ModelTier, iteration: usize) -> String {
    format!(
        "pleochroma-{mode}-{}-iter{iteration}.json",
        tier.code_str().to_ascii_lowercase()
    )
}

/// Threads [`TrainingRunner::evaluate`] spreads `designs` designs over: the core count, capped
/// at the design count (0 for no designs).
#[must_use]
pub fn evaluation_threads(designs: usize) -> usize {
    pool::pass_threads(designs)
}

/// Persistent environment worker pool width (serial fallback reports one).
#[must_use]
pub fn cpu_pool_threads() -> usize {
    pool::pool_threads()
}

fn build_trainer(
    ppo: &PpoConfig,
    tier: ModelTier,
    max_tiers: usize,
    device: DeviceChoice,
    seed: u64,
) -> Result<(BurnTrainer, &'static str, Option<String>), RunnerError> {
    let (d_model, num_heads, num_layers) = tier.config();
    let shape = ModelShape {
        d_tier: TIER_DIM,
        d_global: GLOBAL_DIM,
        d_model,
        num_heads,
        num_layers,
        max_tiers,
    };
    let (trainer, label, warning) = match device {
        DeviceChoice::Cpu => (BurnTrainer::new_cpu(shape, ppo.clone())?, CPU_LABEL, None),
        DeviceChoice::Gpu => (BurnTrainer::new_gpu(shape, ppo.clone())?, GPU_LABEL, None),
        DeviceChoice::Cuda => (BurnTrainer::new_cuda(shape, ppo.clone())?, CUDA_LABEL, None),
        DeviceChoice::Auto => {
            let (trainer, skipped) = BurnTrainer::new_auto(shape, ppo.clone())?;
            match skipped {
                None => (trainer, GPU_LABEL, None),
                Some(reason) => (
                    trainer,
                    CPU_LABEL,
                    Some(format!("GPU unavailable, training on the CPU: {reason}")),
                ),
            }
        }
    };
    Ok((trainer.with_seed(seed), label, warning))
}

/// The explicit device choice that reproduces the backend `label` names (what an `Auto` choice
/// resolved to), so the rollout trainer lands on the same device as the update thread's.
fn device_of_label(label: &str) -> DeviceChoice {
    match label {
        GPU_LABEL => DeviceChoice::Gpu,
        CUDA_LABEL => DeviceChoice::Cuda,
        _ => DeviceChoice::Cpu,
    }
}

/// The training run: vectorized environments, a model and its trainer, statistics.
pub struct TrainingRunner {
    cfg: RunConfig,
    split: DatasetSplit,
    corpus_identity: recovery_identity::SemanticIdentity,
    /// The update thread, which owns the Burn trainer that updates the model.
    updater: Updater,
    /// A second, never-trained trainer on the same device, kept only to turn `net` into the
    /// rollout copy (`rollout_model`) on the main thread, so no Burn object crosses threads.
    rollout_trainer: BurnTrainer,
    /// The pure-Rust twin of the model as of the last installed update: validation, `evaluate`
    /// and the checkpoints read it (call [`Self::sync_update`] first to include the update in
    /// flight).
    net: GemstoneSetAttentionNetwork,
    /// The inference copy of the Burn model the rollout acts with (one batched forward per
    /// pass on the training device). Refreshed at the wait point of every iteration and after
    /// every weight change, never by a bare [`Self::sync_update`].
    rollout_model: BurnSetAttention,
    /// The update installed since the last report (its figures go into the next one).
    installed_update: Option<InstalledUpdate>,
    slots: Vec<Slot>,
    /// PPO only: the rollout's samples.
    buffer: RolloutBuffer,
    /// PPO only: per sample of the rollout, the real tier count.
    n_tiers: Vec<usize>,
    /// PPO only: per sample of the rollout, which real tiers the environment will move.
    free_masks: Vec<Vec<bool>>,
    /// Imitation only: labelled states retained by full recovery, but not weight-only exports.
    aggregate: LabelledStates,
    /// Teacher cadence of each logical slot, retained across episodes and overlapping widths.
    label_phases: Vec<usize>,
    /// Scale of the discounted return the rewards are divided by. Persists across iterations
    /// and is saved by full recovery; weight-only warm starts re-estimate it.
    normalizer: ReturnNormalizer,
    rng: Prng,
    focus_entry: usize,
    warnings: Vec<String>,
    stats: RunnerStats,
    holdout_lineage: crate::stats::HoldoutLineage,
    weight_source: Option<crate::stats::WeightSource>,
    legacy_evaluation_counts: bool,
    /// The oracle's validation drop, kept while nothing it depends on changes.
    oracle_cache: Option<OracleCache>,
    diagnostic_configuration_match: std::sync::Mutex<Option<(String, bool)>>,
    device_label: &'static str,
    execution: Option<Arc<EnvExecution>>,
    cancellation: Arc<AtomicBool>,
    /// Shared read-only snapshots for a CLI observer or other caller.
    progress: progress::TrainingProgress,
    /// False while an iteration or recovery install can leave partially mutated state.
    /// Errors and unwinding retain this latch until a complete recovery is restored or the run
    /// is re-synchronised ([`Self::resync_after_failure`], a reset, a weight load).
    recovery_safe: bool,
    /// Whether [`Self::restore_recovery`] may discard labels made with other environment
    /// arithmetic (another device or revision) and relabel; refused by default.
    allow_environment_relabel: bool,
    /// Original normalized settings used solely to verify an older pending validation journal.
    legacy_validation_inputs: Option<(String, String, recovery_identity::SemanticIdentity)>,
}

impl TrainingRunner {
    /// The configuration in effect.
    #[must_use]
    pub const fn config(&self) -> &RunConfig {
        &self.cfg
    }

    /// The cancellation scope owned by this run's generation.
    #[cfg(all(feature = "gui", test))]
    pub(crate) const fn cancellation_token(&self) -> &Arc<AtomicBool> {
        &self.cancellation
    }

    /// The data set.
    #[must_use]
    pub const fn split(&self) -> &DatasetSplit {
        &self.split
    }

    /// Cumulative statistics.
    #[must_use]
    pub const fn stats(&self) -> &RunnerStats {
        &self.stats
    }

    /// Backend label of the trainer in use.
    #[must_use]
    pub const fn device_label(&self) -> &'static str {
        self.device_label
    }

    /// A cloneable observer handle for live progress snapshots.
    #[must_use]
    pub fn progress(&self) -> progress::TrainingProgress {
        self.progress.clone()
    }

    /// The step limit in effect, degrees per step and tier: the configured override, or the
    /// environments' own default (read from the displayed environment).
    #[must_use]
    pub fn max_step_deg(&self) -> f64 {
        self.slots
            .first()
            .map(|s| s.env.max_step_deg())
            .or(self.cfg.max_step_deg)
            .unwrap_or(0.0)
    }

    /// Source and target material of the displayed stone (worker 0).
    #[cfg(feature = "gui")]
    #[must_use]
    pub fn display_materials(&self) -> Option<(&MaterialLabel, &MaterialLabel)> {
        self.slots.first().map(|s| (&s.src, &s.tgt))
    }

    /// Data-set entry the displayed stone (worker 0) trains on.
    #[must_use]
    pub fn display_entry(&self) -> Option<usize> {
        self.slots.first().map(|s| s.entry)
    }

    /// The objective weights the displayed stone (worker 0) is scored with.
    #[cfg(test)]
    #[must_use]
    pub fn display_weights(&self) -> Option<&pleochroma_cut_core::ObjectiveWeights> {
        self.slots.first().map(|s| s.env.weights())
    }

    /// Warnings raised since the last call (skipped designs, device fallback).
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Whether a failed iteration, a failed update or an interrupted recovery install left the
    /// run inconsistent. [`Self::iterate`] and [`Self::save_recovery`] refuse such a run until
    /// [`Self::restore_recovery`], [`Self::resync_after_failure`], [`Self::reset`] or
    /// [`Self::load_checkpoint`] makes it consistent again.
    #[cfg(any(feature = "gui", test))]
    #[must_use]
    pub const fn needs_resync(&self) -> bool {
        !self.recovery_safe
    }

    /// Makes a failed run trainable again without a recovery bundle (the GUI keeps none).
    ///
    /// The update in flight is drained (a failed one is dropped with a warning), the update
    /// thread's trainer is reloaded from `net`, the weights of the last installed update (steps
    /// a failed update applied are dropped and the Adam moments start over), the rollout copy
    /// follows, and fresh environments replace the episodes the failed iteration may have left
    /// half-stepped. Statistics, iteration count and the labelled aggregate (every label is
    /// exact for its state) are kept. A no-op on a consistent run.
    ///
    /// # Errors
    ///
    /// [`RunnerError`] when the trainers cannot be reloaded or no environment builds (a latched
    /// accelerator failure, for example); the run then stays failed.
    #[cfg(any(feature = "gui", test))]
    pub fn resync_after_failure(&mut self) -> Result<(), RunnerError> {
        if self.recovery_safe {
            return Ok(());
        }
        self.resync_trainers()?;
        self.rebuild_slots()?;
        self.recovery_safe = true;
        Ok(())
    }

    /// The arithmetic the environments score with: native CUDA math, or the CPU math that the
    /// CPU and WGPU trainers share. Labels made with one are never reused with another.
    const fn environment_math(&self) -> &'static str {
        if self.execution.is_some() {
            pleochroma_ai::env::CUDA_ENVIRONMENT_MATH
        } else {
            CPU_ENVIRONMENT_MATH
        }
    }

    /// The editable hyperparameters in effect (the imitation settings in imitation mode).
    #[cfg(any(feature = "gui", test))]
    #[must_use]
    pub const fn hyperparams(&self) -> Hyperparams {
        let (mini_batch, ppo_epochs, learning_rate) = match self.cfg.algo {
            Algorithm::Ppo => (
                self.cfg.ppo.mini_batch_size,
                self.cfg.ppo.epochs_per_batch,
                self.cfg.ppo.learning_rate,
            ),
            Algorithm::Imitation => (
                self.cfg.imitation.mini_batch_size,
                self.cfg.imitation.epochs_per_round,
                self.cfg.imitation.learning_rate,
            ),
        };
        Hyperparams {
            workers: self.cfg.workers,
            rollout_size: self.cfg.rollout_size,
            mini_batch,
            ppo_epochs,
            learning_rate,
            clip_epsilon: self.cfg.ppo.clip_epsilon,
            gae_lambda: self.cfg.ppo.gae_lambda,
        }
    }

    // ---- environments -------------------------------------------------------------------

    /// Tries the remaining entries after the scheduled design failed for this seed.
    fn retry_slot(
        &mut self,
        pos: EpisodePosition,
        entry: usize,
        seed: u64,
        error: EnvError,
    ) -> Result<Slot, RunnerError> {
        let mut warnings = Vec::new();
        let build = slot_build::SlotBuild::new(self, &self.cfg);
        let result = build.retry(pos, entry, seed, error, &mut warnings);
        self.warnings.extend(warnings);
        result
    }

    fn install_slot(&mut self, w: usize, slot: Slot) {
        if w == 0 {
            self.stats.baseline = Some(Optics::from_global(&slot.obs.global));
            self.stats.current = self.stats.baseline;
        }
        if w < self.slots.len() {
            self.slots[w] = slot;
        } else {
            self.slots.push(slot);
        }
    }

    fn rebuild_slots(&mut self) -> Result<(), RunnerError> {
        let staged = self.stage_slots(&self.cfg, self.focus_entry)?;
        self.install_rebuilt_slots(staged);
        Ok(())
    }

    /// Empties the PPO rollout buffers (the imitation aggregate is a different thing: it
    /// outlives rollouts).
    fn clear_rollout(&mut self) {
        self.buffer.clear();
        self.n_tiers.clear();
        self.free_masks.clear();
    }

    /// Points the rollout copy of the model at the weights of `net` (the installed update).
    fn refresh_rollout_model(&mut self) -> Result<(), RunnerError> {
        self.progress.phase("rollout model refresh", 1);
        let _refresh = self.progress.task("install rollout weights".into());
        self.rollout_model = BurnSetAttention::inference_from_set_attention(
            &self.net,
            &self.rollout_trainer.device,
        )?;
        Ok(())
    }

    /// Drains the update thread and points both trainers at `net`. A failed update in flight is
    /// consumed; its error becomes a warning, since `net` never received its weights.
    #[cfg(any(feature = "gui", test))]
    fn resync_trainers(&mut self) -> Result<(), RunnerError> {
        if let Err(error) = self.sync_update() {
            self.warnings.push(format!(
                "the update in flight failed and was discarded: {error}"
            ));
        }
        let generation = self.stats.telemetry.next_adam_generation()?;
        self.updater.load_weights(self.net.clone())?;
        self.stats.telemetry.start_if_legacy();
        self.stats.telemetry.adam_generation = generation;
        self.refresh_rollout_model()
    }

    /// Rebuilds the environments and starts the run's counters over at the next update boundary.
    #[cfg(any(feature = "gui", test))]
    fn restart_run(&mut self, cfg: RunConfig) -> Result<(), RunnerError> {
        let staged = self.stage_slots(&cfg, self.focus_entry)?;
        if self.recovery_safe {
            self.sync_update()?;
            self.refresh_rollout_model()?;
        } else {
            self.resync_trainers()?;
        }
        self.cfg = cfg;
        self.stats = RunnerStats::new();
        self.diagnostic_configuration_match = std::sync::Mutex::default();
        self.aggregate.clear();
        self.label_phases.clear();
        self.install_rebuilt_slots(staged);
        self.oracle_cache = None;
        self.installed_update = None;
        self.recovery_safe = true;
        Ok(())
    }
}
