//! The run configuration: what a run trains, how, and the limits every value must respect.

use pleochroma_ai::{
    env::{DEFAULT_LINE_SEARCH, is_observable_displacement},
    model::{ModelTier, TrainingMode},
    training::{ImitationConfig, LrSchedule, PpoConfig},
};
use pleochroma_cut_core::optimize::ObjectiveFidelity;

use super::{Algorithm, ObjectiveSampling, RunnerError};

/// Largest worker count. A worker is one environment (a design and two score evaluations), so
/// hundreds are cheap; the threads that run them follow the core count, not this number.
pub const MAX_WORKERS: usize = 1024;

/// Default retained replay payload budget, independent of accelerator memory.
pub const MAX_LABEL_BYTES: usize = 512 * 1024 * 1024;

/// Default of [`RunConfig::label_every`]: every second committed step per slot is eligible.
pub const DEFAULT_LABEL_EVERY: usize = 2;
/// Largest value of [`RunConfig::label_every`].
pub const MAX_LABEL_EVERY: usize = 64;
/// Default of [`RunConfig::label_capacity`].
pub const DEFAULT_LABEL_CAPACITY: usize = 50_000;
/// Default of [`RunConfig::explore_std`], in pre-squash units.
pub const DEFAULT_EXPLORE_STD: f32 = 0.3;
/// Default of [`RunConfig::same_material_frac`].
pub const DEFAULT_SAME_MATERIAL_FRAC: f32 = 0.25;

/// Default of [`RunConfig::validation_designs`]: a small fixed cohort for frequent validation.
pub const DEFAULT_VALIDATION_DESIGNS: usize = 16;
/// Default of [`RunConfig::validation_every`]: often enough to show a trend within a run of a
/// few hundred iterations.
pub const DEFAULT_VALIDATION_EVERY: usize = 10;
/// Fewest validated designs for which a generalization gap is reported.
pub const MIN_GAP_DESIGNS: usize = 8;

/// Which compute backend to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DeviceChoice {
    /// CPU SIMD.
    Cpu,
    /// WGPU backend; failing to initialise it is an error.
    Gpu,
    /// Native CUDA backend; requires the `cuda` feature and never falls back.
    Cuda,
    /// GPU when it works, otherwise CPU with a warning.
    Auto,
}

/// The editable run configuration.
#[derive(Clone, Debug)]
pub struct RunConfig {
    /// Task being trained.
    pub mode: TrainingMode,
    /// Model size tier.
    pub tier: ModelTier,
    /// Backend choice.
    pub device: DeviceChoice,
    /// Parallel environments (1..=[`MAX_WORKERS`]). The threads that step them follow the core
    /// count, so more workers than cores only means more episodes in flight.
    pub workers: usize,
    /// Environment steps per update.
    pub rollout_size: usize,
    /// PPO hyperparameters (epochs and mini-batch size included); read in PPO mode.
    pub ppo: PpoConfig,
    /// Cycle the train split across workers (vs one focus stone).
    pub corpus_mode: bool,
    /// Sample the retarget target from the whole spectrum (vs `fixed_target`).
    pub universal_spectrum: bool,
    /// Target material name used when `universal_spectrum` is off.
    pub fixed_target: String,
    /// Seed of sampling, shuffling and weight initialisation (and of the fixed validation targets).
    pub seed: u64,
    /// Held-out designs per validation pass, drawn from a fixed coverage-oriented cohort.
    /// Consecutive passes measure the same stones (GUI and CLI share this value).
    pub validation_designs: usize,
    /// A validation pass runs every this many iterations (GUI and CLI share this value).
    pub validation_every: usize,
    /// Step limit override in degrees per step and tier (`None` = each environment's default);
    /// applies to both environment kinds.
    pub max_step_deg: Option<f64>,
    /// Fidelity used to score training episodes and teacher labels.
    pub train_fidelity: ObjectiveFidelity,
    /// Deterministic share of Fast training episodes labelled with the Full tilt scorer.
    /// Full training always uses Full. Zero explicitly opts out of tilt-training coverage.
    pub full_fidelity_frac: f32,
    /// Rollout fidelity for held-out diagnostics. Checkpoint selection always evaluates the
    /// default deployment rollout and its certified Full endpoint.
    pub validation_fidelity: super::EvalFidelity,
    /// Evaluate every fixed validation/test design under all seven named objective presets.
    pub objective_sweep: bool,
    /// Optional per-design classical optimizer evaluation budget.
    pub classical_budget: Option<usize>,
    /// The training algorithm.
    pub algo: Algorithm,
    /// Imitation hyperparameters (epochs per round, mini-batch size, loss weights); read in
    /// imitation mode.
    pub imitation: ImitationConfig,
    /// Label period per logical slot, staggered by slot index: one in every `label_every`
    /// committed steps is eligible for a finite-difference label
    /// (0 = none; at most [`MAX_LABEL_EVERY`]). A labelled sample costs one or two candidate
    /// evaluations per free tier plus the oracle step. In imitation mode the labels are the
    /// training data (0 is then refused); in PPO mode they only feed the telemetry.
    pub label_every: usize,
    /// Probe size of a label in degrees (`None` = the step limit).
    pub label_h_deg: Option<f64>,
    /// Maximum labelled replay states; the memory budget may limit this further.
    pub label_capacity: usize,
    /// Maximum retained replay payload in MiB of host memory.
    pub label_memory_mib: usize,
    /// Standard deviation (pre-squash units) of the exploration noise of an imitation rollout;
    /// 0 rolls the deterministic policy out.
    pub explore_std: f32,
    /// Restart an imitation training episode after this many consecutive rejected steps.
    /// Zero disables early restarts. The matched diagnostic uses the same limit as imitation.
    pub max_rejected_steps: usize,
    /// The line-search scales of every step, tried in this order (the first improving candidate
    /// is accepted). Validation and the oracle use the same list.
    pub line_search: Vec<f64>,
    /// How the objective weights of an episode are drawn.
    pub objectives: ObjectiveSampling,
    /// Share of retarget episodes judged in the source material as a same-material robustness
    /// subset; it does not replace cross-material capability evaluation.
    pub same_material_frac: f32,
}

impl RunConfig {
    /// Environment slots that can receive at least one step in each rollout.
    #[must_use]
    pub const fn effective_workers(&self) -> usize {
        if self.workers < self.rollout_size {
            self.workers
        } else {
            self.rollout_size
        }
    }
}

/// The default worker count: three environments per core (at least 1, at most [`MAX_WORKERS`]).
///
/// The threads that step them still follow the core count; the extra episodes in flight make the
/// slowest slot of a pass a smaller share of it.
#[must_use]
pub fn default_workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .saturating_mul(3)
        .clamp(1, MAX_WORKERS)
}

impl RunConfig {
    /// Defaults for `mode` and `tier`: imitation, three workers per core ([`default_workers`]), 128
    /// steps per update, a label on every second sample, exploration noise of 0.3, the default
    /// line search, mixed objective weights, a quarter of the retarget episodes in the design's
    /// own material, the environments' own step limit and a constant learning rate (the CLI
    /// selects a linear decay with [`linear_schedule_for`]; a GUI run has no fixed length). The
    /// PPO settings are 4 epochs of 64.
    #[must_use]
    pub fn new(mode: TrainingMode, tier: ModelTier) -> Self {
        Self {
            mode,
            tier,
            device: DeviceChoice::Auto,
            workers: default_workers(),
            rollout_size: 128,
            ppo: PpoConfig {
                epochs_per_batch: 4,
                mini_batch_size: 64,
                lr_schedule: LrSchedule::Constant,
                ..PpoConfig::default()
            },
            corpus_mode: true,
            universal_spectrum: true,
            fixed_target: "Diamond".to_owned(),
            seed: 42,
            validation_designs: DEFAULT_VALIDATION_DESIGNS,
            validation_every: DEFAULT_VALIDATION_EVERY,
            max_step_deg: None,
            train_fidelity: ObjectiveFidelity::Fast,
            full_fidelity_frac: 0.0,
            validation_fidelity: super::EvalFidelity::Fast,
            objective_sweep: false,
            classical_budget: None,
            algo: Algorithm::Imitation,
            imitation: ImitationConfig::default(),
            label_every: DEFAULT_LABEL_EVERY,
            label_h_deg: None,
            label_capacity: DEFAULT_LABEL_CAPACITY,
            label_memory_mib: MAX_LABEL_BYTES / (1024 * 1024),
            explore_std: DEFAULT_EXPLORE_STD,
            max_rejected_steps: 8,
            line_search: DEFAULT_LINE_SEARCH.to_vec(),
            objectives: ObjectiveSampling::Mixed,
            same_material_frac: DEFAULT_SAME_MATERIAL_FRAC,
        }
    }

    /// Checks every value against its limits.
    ///
    /// # Errors
    ///
    /// [`RunnerError::Config`] naming the first offending value, or the trainer's own complaint
    /// about the PPO or imitation hyperparameters.
    pub(super) fn validate(&self) -> Result<(), RunnerError> {
        if !(0.0..=1.0).contains(&self.full_fidelity_frac) {
            return Err(RunnerError::Config(
                "full-fidelity fraction must lie in 0..=1".into(),
            ));
        }
        if !(1..=MAX_WORKERS).contains(&self.workers) {
            return Err(RunnerError::Config(format!(
                "workers must be 1..={MAX_WORKERS} (got {})",
                self.workers
            )));
        }
        if self.rollout_size == 0 {
            return Err(RunnerError::Config(
                "rollout size must be at least 1".into(),
            ));
        }
        if self.algo == Algorithm::Ppo && self.ppo.mini_batch_size > self.rollout_size {
            return Err(RunnerError::Config(format!(
                "mini-batch size ({}) must not exceed the rollout size ({})",
                self.ppo.mini_batch_size, self.rollout_size
            )));
        }
        if self.validation_designs == 0 {
            return Err(RunnerError::Config(
                "validation designs must be at least 1".into(),
            ));
        }
        if self.validation_every == 0 {
            return Err(RunnerError::Config(
                "validation interval must be at least 1 iteration".into(),
            ));
        }
        if let Some(h) = self.max_step_deg
            && !is_observable_displacement(h)
        {
            return Err(RunnerError::Config(format!(
                "step limit must produce a finite positive policy token (got {h})"
            )));
        }
        self.validate_labelling()?;
        self.ppo.validate()?;
        self.imitation.validate()?;
        Ok(())
    }

    /// The checks of the labelling, exploration, line-search and objective settings.
    fn validate_labelling(&self) -> Result<(), RunnerError> {
        if self.label_every > MAX_LABEL_EVERY {
            return Err(RunnerError::Config(format!(
                "label period must be 0..={MAX_LABEL_EVERY} (got {})",
                self.label_every
            )));
        }
        if self.algo == Algorithm::Imitation && self.label_every == 0 {
            return Err(RunnerError::Config(
                "imitation trains on labels: the label period must be at least 1".into(),
            ));
        }
        if let Some(h) = self.label_h_deg
            && !is_observable_displacement(h)
        {
            return Err(RunnerError::Config(format!(
                "label probe size must produce a finite positive policy token (got {h})"
            )));
        }
        if self.label_memory_mib == 0 || self.label_memory_mib.checked_mul(1024 * 1024).is_none() {
            return Err(RunnerError::Config(
                "label memory must be a positive representable MiB value".into(),
            ));
        }
        if self.label_capacity == 0 {
            return Err(RunnerError::Config(
                "label capacity must be at least 1".into(),
            ));
        }
        if !(self.explore_std.is_finite() && self.explore_std >= 0.0) {
            return Err(RunnerError::Config(format!(
                "exploration noise must be finite and at least 0 (got {})",
                self.explore_std
            )));
        }
        if self.line_search.is_empty() {
            return Err(RunnerError::Config(
                "the line search needs at least one scale".into(),
            ));
        }
        if let Some(scale) = self
            .line_search
            .iter()
            .find(|scale| !(scale.is_finite() && **scale > 0.0))
        {
            return Err(RunnerError::Config(format!(
                "every line-search scale must be finite and above 0 (got {scale})"
            )));
        }
        if !(0.0..=1.0).contains(&self.same_material_frac) {
            return Err(RunnerError::Config(format!(
                "the same-material fraction must lie in 0..=1 (got {})",
                self.same_material_frac
            )));
        }
        Ok(())
    }
}

/// Reproducible episode fidelity; the observation tells the policy which scorer it faces.
pub(super) fn training_fidelity(cfg: &RunConfig, seed: u64) -> ObjectiveFidelity {
    if cfg.train_fidelity == ObjectiveFidelity::Full
        || pleochroma_ai::model::Prng::from_stream(seed, 0x5449_4c54_5452_4149).next_f32()
            < cfg.full_fidelity_frac
    {
        ObjectiveFidelity::Full
    } else {
        ObjectiveFidelity::Fast
    }
}

/// The linear learning-rate decay for a run of `iterations` PPO iterations.
///
/// It takes one optimizer step
/// per mini-batch, `ceil(rollout_size / mini_batch)` mini-batches per epoch and `epochs` epochs
/// per iteration. When the KL stop ends epochs early fewer steps happen and the
/// rate ends above zero, which is the intent.
#[must_use]
pub fn linear_schedule_for(
    iterations: usize,
    rollout_size: usize,
    mini_batch: usize,
    epochs: usize,
) -> LrSchedule {
    let mini_batches = rollout_size.div_ceil(mini_batch.max(1));
    let total_updates = (iterations as u64)
        .saturating_mul(epochs as u64)
        .saturating_mul(mini_batches as u64);
    LrSchedule::Linear {
        total_updates: total_updates.max(1),
    }
}

/// The linear learning-rate decay of an imitation run in the bounded mode.
///
/// The mode is `updates_per_round > 0`: every round takes exactly `updates_per_round` optimizer
/// steps, so the run takes `iterations * updates_per_round` of them (fewer only when a round finds
/// no labelled sample).
#[must_use]
pub fn bounded_schedule_for(iterations: usize, updates_per_round: usize) -> LrSchedule {
    let total_updates = (iterations as u64).saturating_mul(updates_per_round as u64);
    LrSchedule::Linear {
        total_updates: total_updates.max(1),
    }
}

/// `schedule` as it must read after `done` optimizer steps were already taken.
///
/// Those steps were taken by the run a
/// checkpoint resumes: a linear schedule describes the steps still to run, so its end moves out
/// by the steps done (otherwise a resumed run would start at a rate of zero). Constant stays.
#[cfg(test)]
#[must_use]
pub const fn resumed_schedule(schedule: LrSchedule, done: u64) -> LrSchedule {
    match schedule {
        LrSchedule::Constant => LrSchedule::Constant,
        LrSchedule::Linear { total_updates } => LrSchedule::Linear {
            total_updates: total_updates.saturating_add(done),
        },
    }
}

/// The hyperparameters that may change while a run is live.
///
/// In imitation mode `learning_rate`, `mini_batch` and `ppo_epochs` are the imitation settings
/// (learning rate, mini-batch size, epochs per round); in PPO mode they are the PPO ones.
/// `clip_epsilon` and `gae_lambda` are PPO settings and are ignored by an imitation run.
#[cfg(any(feature = "gui", test))]
#[derive(Clone, Debug, PartialEq)]
pub struct Hyperparams {
    /// Parallel environments.
    pub workers: usize,
    /// Environment steps per update.
    pub rollout_size: usize,
    /// Mini-batch size.
    pub mini_batch: usize,
    /// Epochs per update (PPO epochs, or imitation epochs per round).
    pub ppo_epochs: usize,
    /// Adam learning rate.
    pub learning_rate: f32,
    /// PPO clipping threshold.
    pub clip_epsilon: f32,
    /// GAE lambda.
    pub gae_lambda: f32,
}

#[cfg(test)]
mod fidelity_tests {
    use super::*;

    #[test]
    fn fidelity_sampling_has_exact_endpoints_and_deterministic_mixture() {
        let mut cfg = RunConfig::new(TrainingMode::Retarget, ModelTier::Small);
        for seed in 0..128 {
            assert_eq!(training_fidelity(&cfg, seed), ObjectiveFidelity::Fast);
        }
        cfg.full_fidelity_frac = 1.0;
        for seed in 0..128 {
            assert_eq!(training_fidelity(&cfg, seed), ObjectiveFidelity::Full);
        }
        cfg.full_fidelity_frac = 0.25;
        let draws: Vec<_> = (0..256).map(|seed| training_fidelity(&cfg, seed)).collect();
        assert!(draws.contains(&ObjectiveFidelity::Fast));
        assert!(draws.contains(&ObjectiveFidelity::Full));
        for (seed, expected) in draws.into_iter().enumerate() {
            assert_eq!(training_fidelity(&cfg, seed as u64), expected);
        }
        cfg.train_fidelity = ObjectiveFidelity::Full;
        cfg.full_fidelity_frac = 0.0;
        assert_eq!(training_fidelity(&cfg, 42), ObjectiveFidelity::Full);
        for invalid in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            cfg.full_fidelity_frac = invalid;
            assert!(cfg.validate().is_err());
        }
    }
}

#[cfg(test)]
mod memory_doc_tests {
    use super::*;

    fn documented_number<T: std::str::FromStr>(text: &str, prefix: &str, suffix: &str) -> T
    where
        T::Err: std::fmt::Debug,
    {
        let (value, _) = text
            .split_once(prefix)
            .expect("documented phrase")
            .1
            .split_once(suffix)
            .expect("documented number terminator");
        value
            .replace(',', "")
            .parse::<T>()
            .expect("documented number")
    }

    /// DOC-05: the default replay memory budget in `IMITATION.md` matches the trainer configuration.
    #[test]
    fn imitation_guide_pins_the_default_label_memory_to_the_config() {
        const GUIDE: &str = include_str!("../IMITATION.md");
        let guide = GUIDE.split_whitespace().collect::<Vec<_>>().join(" ");
        let config = RunConfig::new(TrainingMode::Retarget, ModelTier::Small);
        assert_eq!(config.label_memory_mib, 512);
        assert_eq!(MAX_LABEL_BYTES, 512 * 1024 * 1024);
        assert_eq!(
            documented_number::<usize>(&guide, "`--label-memory-mib` (default ", " MiB)"),
            config.label_memory_mib,
        );
        assert!(guide.contains("`--label-memory-mib` (default 512 MiB) accounted payload limit."));
    }
}
