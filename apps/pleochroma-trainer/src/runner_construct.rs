//! Construction of the runner and its scoped device services.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use pleochroma_ai::{
    env::{EnvError, EnvExecution},
    model::Prng,
    training::{RolloutBuffer, buffer::ReturnNormalizer},
};

use super::{
    BuildArgs, CUDA_LABEL, DatasetSplit, LabelledStates, RunConfig, RunnerError, RunnerStats,
    TrainingRunner, Updater, build_trainer, device_of_label, progress,
};

impl TrainingRunner {
    /// Builds the run: trainer on the requested device, seeded network, one environment per
    /// worker. Warnings (for example a GPU fallback) are available from
    /// [`Self::take_warnings`].
    ///
    /// # Errors
    ///
    /// [`RunnerError`] for an invalid configuration, an unavailable explicit device, or when no
    /// training design builds an environment.
    pub fn new(cfg: RunConfig, split: DatasetSplit) -> Result<Self, RunnerError> {
        Self::new_scoped(cfg, split, Arc::default())
    }

    pub(in crate::runner) fn check_cancellation(&self) -> Result<(), RunnerError> {
        if self.cancellation.load(Ordering::Relaxed) {
            if let Some(execution) = &self.execution {
                execution.check().map_err(RunnerError::Data)?;
            }
            return Err(RunnerError::Env(EnvError::Cancelled));
        }
        Ok(())
    }

    pub(crate) fn new_scoped(
        cfg: RunConfig,
        split: DatasetSplit,
        cancellation: Arc<AtomicBool>,
    ) -> Result<Self, RunnerError> {
        let mut runner = Self::build_without_slots(cfg, split, cancellation)?;
        runner.rebuild_slots()?;
        Ok(runner)
    }

    /// Builds the device and model owners without constructing throwaway initial episodes.
    ///
    /// Call [`Self::restore_recovery`] before iterating. The recovered slots each reconstruct
    /// their immutable geometry once and reuse saved optical measurements and material features.
    ///
    /// # Errors
    /// As [`Self::new`], excluding environment construction (deferred to recovery).
    pub fn new_for_recovery(cfg: RunConfig, split: DatasetSplit) -> Result<Self, RunnerError> {
        Self::build_without_slots(cfg, split, Arc::default())
    }

    fn build_without_slots(
        cfg: RunConfig,
        split: DatasetSplit,
        cancellation: Arc<AtomicBool>,
    ) -> Result<Self, RunnerError> {
        let net = cfg.tier.init_network(cfg.seed);
        Self::build_from_network(cfg, split, cancellation, net, None)
    }

    pub(super) fn build_from_network(
        cfg: RunConfig,
        split: DatasetSplit,
        cancellation: Arc<AtomicBool>,
        net: super::GemstoneSetAttentionNetwork,
        execution: Option<Arc<EnvExecution>>,
    ) -> Result<Self, RunnerError> {
        cfg.validate()?;
        split
            .validate_training_families()
            .map_err(RunnerError::Data)?;
        let holdout_lineage = crate::stats::HoldoutLineage::new(&split);
        let corpus_identity = super::recovery_identity::corpus_identity(&split)?;
        let (updater, built) = Updater::spawn(BuildArgs {
            ppo: cfg.ppo.clone(),
            tier: cfg.tier,
            max_tiers: split.max_tiers,
            device: cfg.device,
            seed: cfg.seed,
            net: net.clone(),
        })?;
        let (device_label, warning) = (built.label, built.warning);
        let execution = if device_label == CUDA_LABEL {
            Some(match execution {
                Some(execution) => execution,
                None => EnvExecution::new_cuda_scoped(0, Arc::clone(&cancellation))
                    .map_err(RunnerError::Data)?,
            })
        } else {
            None
        };
        let progress = progress::TrainingProgress::default();
        progress.set_execution(execution.clone());
        let (mut rollout_trainer, _, _) = build_trainer(
            &cfg.ppo,
            cfg.tier,
            split.max_tiers,
            device_of_label(device_label),
            cfg.seed,
        )?;
        rollout_trainer.load_weights(&net)?;
        let focus_entry = split.train[0];
        let rollout_model = rollout_trainer.rollout_model();
        let runner = Self {
            rng: Prng::from_stream(cfg.seed, 1),
            aggregate: LabelledStates::with_budget(
                cfg.label_capacity,
                cfg.label_memory_mib * 1024 * 1024,
                split.max_tiers,
            )?,
            cfg,
            split,
            corpus_identity,
            updater,
            rollout_trainer,
            net,
            rollout_model,
            installed_update: None,
            slots: Vec::new(),
            buffer: RolloutBuffer::default(),
            n_tiers: Vec::new(),
            free_masks: Vec::new(),
            label_phases: Vec::new(),
            normalizer: ReturnNormalizer::new(),
            focus_entry,
            warnings: warning.into_iter().collect(),
            stats: RunnerStats::new(),
            holdout_lineage,
            weight_source: None,
            legacy_evaluation_counts: false,
            oracle_cache: None,
            diagnostic_configuration_match: Mutex::default(),
            device_label,
            execution,
            cancellation,
            progress,
            recovery_safe: true,
            allow_environment_relabel: false,
            legacy_validation_inputs: None,
        };
        Ok(runner)
    }
}
