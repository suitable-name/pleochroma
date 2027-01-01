//! Flags of the command-line trainer: the help text, the parser, the cross-flag checks and the
//! [`crate::runner::RunConfig`] the flags ask for.
//!
//! A flag that is absent keeps the built-in value. Three settings resolve to the default of the
//! chosen algorithm instead of one common value (mini-batch size, epoch count and label period);
//! that resolution happens in [`build_config`], not in [`CliArgs::defaults`], so a flag that was
//! given can be told from one that was not.

use pleochroma_ai::{
    model::{ModelTier, TrainingMode},
    training::ImitationConfig,
};
use serde::{Deserialize, Serialize};

use crate::{
    dataset::DEFAULT_MAX_TIERS_CAP,
    runner::{
        self, Algorithm, DeviceChoice, EvalFidelity, MAX_WORKERS, ObjectiveSampling,
        config::default_workers,
    },
    sampling::{CorpusScope, MaterialScope},
};

#[path = "cli_args_config.rs"]
mod config;

pub use config::build_config;

#[path = "cli_args_dataset.rs"]
mod dataset;
pub use dataset::DatasetSource;

#[cfg(test)]
use {
    crate::runner::{RunConfig, config::bounded_schedule_for},
    config::imitation_schedule_for,
    pleochroma_ai::training::LrSchedule,
};

#[path = "cli_args_help.rs"]
mod help;
pub use help::HELP;

/// PPO mini-batch size when `--mini-batch` is absent (the runner's own default).
const PPO_MINI_BATCH: usize = 64;
/// PPO epochs per iteration when `--epochs` is absent (the runner's own default).
const PPO_EPOCHS: usize = 4;

/// The parsed command line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CliArgs {
    pub mode: TrainingMode,
    pub tier: ModelTier,
    pub device: DeviceChoice,
    pub algo: Algorithm,
    pub iterations: usize,
    pub workers: usize,
    pub batch_size: usize,
    /// `None` keeps the mini-batch size of each algorithm (see [`CliArgs::mini_batch_for`]).
    pub mini_batch: Option<usize>,
    /// `None` keeps the epoch count of each algorithm (see [`CliArgs::epochs_for`]).
    pub epochs: Option<usize>,
    /// Imitation optimizer updates per round; `None` keeps the built-in value (64), `Some(0)`
    /// selects the full-epoch mode.
    pub updates_per_round: Option<usize>,
    pub validation_designs: usize,
    pub validation_every: usize,
    /// Label period; `None` = 2 for imitation, 0 for PPO.
    pub label_every: Option<usize>,
    /// Probe size of the labels in degrees; `None` = the step limit.
    pub label_h_deg: Option<f64>,
    /// Capacity of the imitation aggregate; `None` keeps the built-in value.
    pub label_capacity: Option<usize>,
    /// Host replay payload budget in MiB.
    #[serde(default)]
    pub label_memory_mib: Option<usize>,
    /// Exploration noise of the imitation rollouts; `None` keeps the built-in value.
    pub explore_std: Option<f32>,
    /// Consecutive rejected imitation steps before restarting a training episode.
    pub max_rejected_steps: Option<usize>,
    /// Line-search scales; `None` keeps the built-in list.
    pub line_search: Option<Vec<f64>>,
    pub objectives: ObjectiveSampling,
    /// Share of retarget episodes aimed at their sampled source material.
    pub same_material_frac: Option<f32>,
    /// Imitation peak learning rate; `None` keeps the built-in value.
    pub imitation_lr: Option<f32>,
    /// Weight of the bounded direction discrepancy; `None` keeps the built-in value.
    pub cosine_coeff: Option<f32>,
    /// Weight of moving/stationary balanced action Huber loss; `None` keeps the built-in value.
    pub action_coeff: Option<f32>,
    /// Weight of the gain-regression loss term; `None` keeps the built-in value.
    pub gain_coeff: Option<f32>,
    /// Imitation global gradient-norm cap; `None` keeps the built-in value.
    #[serde(default)]
    pub max_grad_norm: Option<f32>,
    /// L2 weight decay of the shared Adam optimizer (both algorithms); `None` keeps `0.0`.
    #[serde(default)]
    pub weight_decay: Option<f32>,
    /// Floor of the learning-rate decay as a fraction of the peak rate (both algorithms);
    /// `None` keeps `0.0` (decay to zero).
    #[serde(default)]
    pub lr_floor: Option<f32>,
    /// PPO peak learning rate; `None` keeps the built-in PPO value.
    pub learning_rate: Option<f32>,
    /// Step limit in degrees; `None` keeps each environment's own.
    pub max_step_deg: Option<f64>,
    /// PPO entropy bonus coefficient; `None` keeps the built-in PPO value.
    pub entropy_coeff: Option<f32>,
    pub seed: u64,
    pub max_tiers: usize,
    pub corpus: CorpusScope,
    pub spectrum: MaterialScope,
    pub target_material: String,
    pub eval_test: bool,
    pub eval_fidelity: EvalFidelity,
    pub train_fidelity: EvalFidelity,
    pub full_fidelity_frac: f32,
    pub validation_fidelity: EvalFidelity,
    pub objective_sweep: bool,
    pub classical_budget: Option<usize>,
    #[serde(flatten)]
    pub dataset: DatasetSource,
    pub resume: Option<String>,
    #[serde(skip)]
    pub recover_generation: Option<String>,
    #[serde(skip)]
    pub fork_stats: Option<String>,
    #[serde(skip)]
    pub fork_weights: Option<String>,
    /// Resume only: lets a changed environment backend relabel the replay. Applies to this
    /// invocation; not saved with the run.
    #[serde(default, skip_serializing)]
    pub relabel: bool,
    pub warm_start: Option<String>,
    pub stats_path: String,
    pub weights_path: Option<String>,
    pub save_every: usize,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub enum Parsed {
    /// Print the help and stop.
    Help,
    /// Run the training.
    Run(Box<CliArgs>),
}

#[path = "cli_args_parse.rs"]
mod parse;
pub use parse::parse_args;

impl CliArgs {
    /// The documented defaults of every flag.
    fn defaults() -> Self {
        Self {
            mode: TrainingMode::Retarget,
            tier: ModelTier::Medium,
            device: DeviceChoice::Auto,
            algo: Algorithm::default(),
            iterations: 100,
            workers: default_workers(),
            batch_size: 256,
            mini_batch: None,
            epochs: None,
            updates_per_round: None,
            validation_designs: runner::config::DEFAULT_VALIDATION_DESIGNS,
            validation_every: runner::config::DEFAULT_VALIDATION_EVERY,
            label_every: None,
            label_h_deg: None,
            label_capacity: None,
            label_memory_mib: None,
            explore_std: None,
            max_rejected_steps: None,
            line_search: None,
            objectives: ObjectiveSampling::default(),
            same_material_frac: None,
            imitation_lr: None,
            cosine_coeff: None,
            action_coeff: None,
            gain_coeff: None,
            max_grad_norm: None,
            weight_decay: None,
            lr_floor: None,
            learning_rate: None,
            max_step_deg: None,
            entropy_coeff: None,
            seed: 42,
            max_tiers: DEFAULT_MAX_TIERS_CAP,
            corpus: CorpusScope::All,
            spectrum: MaterialScope::Spectrum,
            target_material: "Diamond".to_owned(),
            eval_test: false,
            eval_fidelity: EvalFidelity::Fast,
            train_fidelity: EvalFidelity::Fast,
            full_fidelity_frac: 0.0,
            validation_fidelity: EvalFidelity::Fast,
            objective_sweep: false,
            classical_budget: None,
            dataset: DatasetSource::Library,
            resume: None,
            recover_generation: None,
            fork_stats: None,
            fork_weights: None,
            relabel: false,
            warm_start: None,
            stats_path: "training_stats.json".to_owned(),
            weights_path: None,
            save_every: 10,
        }
    }

    /// The mini-batch size `algo` trains with: the flag, which applies to both algorithms, or
    /// the algorithm's own default (256 for imitation, 64 for PPO).
    fn mini_batch_for(&self, algo: Algorithm) -> usize {
        self.mini_batch.unwrap_or_else(|| match algo {
            Algorithm::Imitation => ImitationConfig::default().mini_batch_size,
            Algorithm::Ppo => PPO_MINI_BATCH,
        })
    }

    /// The epoch count `algo` trains with: the flag, which applies to both algorithms (per round
    /// for imitation, per iteration for PPO), or the algorithm's own default (2 and 4).
    fn epochs_for(&self, algo: Algorithm) -> usize {
        self.epochs.unwrap_or_else(|| match algo {
            Algorithm::Imitation => ImitationConfig::default().epochs_per_round,
            Algorithm::Ppo => PPO_EPOCHS,
        })
    }

    /// Checks that span several flags, after every flag was read.
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.resume.is_none()
            && (self.recover_generation.is_some()
                || self.fork_stats.is_some()
                || self.fork_weights.is_some())
        {
            return Err("recovery selection and fork destinations require --resume".into());
        }
        if self.fork_stats.is_some() != self.fork_weights.is_some() {
            return Err("a fork requires both --fork-stats and --fork-weights".into());
        }
        if self.resume.is_some() && self.warm_start.is_some() {
            return Err("--resume and --warm-start are mutually exclusive".into());
        }
        if self.relabel && self.resume.is_none() {
            return Err("--relabel applies only to --resume".into());
        }
        // A PPO mini-batch always has to fit the rollout. The imitation mini-batch draws from
        // the aggregate, which outgrows the rollout, so only an explicit flag is checked there.
        let mini_batch = self.mini_batch_for(self.algo);
        if (self.mini_batch.is_some() || self.algo == Algorithm::Ppo)
            && mini_batch > self.batch_size
        {
            return Err(format!(
                "--mini-batch ({mini_batch}) must not exceed --batch-size ({})",
                self.batch_size
            ));
        }
        if self.algo == Algorithm::Imitation && self.label_every == Some(0) {
            return Err(
                "--label-every 0 leaves --algo imitation without labels to learn from; use 1 to \
                 64, or --algo ppo"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Notes on flags that were given but belong to the other algorithm and so have no effect.
    #[must_use]
    pub fn ignored_flag_notes(&self) -> Vec<String> {
        let (applies_to, flags): (&str, Vec<(&str, bool)>) = match self.algo {
            Algorithm::Imitation => (
                "ppo",
                vec![
                    ("--lr", self.learning_rate.is_some()),
                    ("--entropy-coeff", self.entropy_coeff.is_some()),
                ],
            ),
            Algorithm::Ppo => (
                "imitation",
                vec![
                    ("--imitation-lr", self.imitation_lr.is_some()),
                    ("--cosine-coeff", self.cosine_coeff.is_some()),
                    ("--action-coeff", self.action_coeff.is_some()),
                    ("--gain-coeff", self.gain_coeff.is_some()),
                    ("--max-grad-norm", self.max_grad_norm.is_some()),
                    ("--updates-per-round", self.updates_per_round.is_some()),
                    ("--max-rejected-steps", self.max_rejected_steps.is_some()),
                ],
            ),
        };
        let mut notes: Vec<String> = flags
            .into_iter()
            .filter(|&(_, given)| given)
            .map(|(flag, _)| format!("{flag} applies to --algo {applies_to} only and is ignored"))
            .collect();
        if self.algo == Algorithm::Ppo && self.label_every.unwrap_or(0) > 0 {
            notes.push(
                "--label-every runs finite-difference teacher probes for diagnostics; PPO does not use these labels in its loss".to_owned(),
            );
        }
        notes
    }
}

#[cfg(test)]
#[path = "cli_args_tests.rs"]
mod tests;
