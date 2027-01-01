//! Complete device-independent trainer snapshots at completed update boundaries.
//!
//! The model's Burn record retains parameter IDs, so Adam's moment tensors still
//! belong to the same parameters on restore. The pure inference checkpoint alone
//! cannot provide that guarantee. A caller publishes the enclosing snapshot
//! directory only after every file has been written successfully.
//!
//! Version 2 restores the configured coupled decay and records the fresh shuffle seed and schedule
//! offset separately. A version 1 nonzero-decay history may include steps taken after decay was
//! lost during an earlier restore. Its moments are retained, and that ambiguity is recorded in
//! subsequent saves. The historical trajectory requires an earlier sound snapshot. Version 1
//! could use a historical estimate as the optimizer counter. Its recorded position is retained as
//! a schedule offset and the exact counter records new steps taken after migration.

use std::{
    fs::File,
    io::{BufReader, BufWriter, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
};

use burn::{
    module::{Module, ModuleVisitor, Param},
    nn::LayerNormConfig,
    optim::OptimizerRecord,
    prelude::Tensor,
    store::ModuleRecord,
};
use serde::{Deserialize, Serialize};

use super::{
    BurnSetAttention, BurnTrainer, ModelShape, PpoConfig, TrainError,
    burn_recovery_optimizer::{adam_config, optimizer_for_restore},
};
use crate::model::{GemstoneSetAttentionNetwork, Prng};

const VERSION: u32 = 2;
const META: &str = "trainer.json";
const MODEL: &str = "trainer-model.bpk";
const OPTIMIZER: &str = "trainer-optimizer.bpk";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainerState {
    version: u32,
    shape: ModelShape,
    config: PpoConfig,
    updates: u64,
    shuffle: Prng,
    #[serde(default)]
    shuffle_seed: Option<u64>,
    #[serde(default)]
    schedule_offset: u64,
    #[serde(default)]
    schedule_source_iteration: Option<u64>,
    #[serde(default)]
    ambiguous_decay_history: bool,
    #[serde(default)]
    inherited_adam_state: bool,
    parameter_ids: Vec<u64>,
    optimizer_tensors: usize,
    pre_attn_eps: Vec<f32>,
    post_attn_eps: Vec<f32>,
    final_eps: f32,
}

#[derive(Default)]
struct ParameterIds(Vec<u64>);

impl ModuleVisitor for ParameterIds {
    fn visit_float<const D: usize>(&mut self, param: &Param<Tensor<D>>) {
        self.0.push(param.id.val());
    }
}

fn parameter_ids(model: &super::BurnSetAttention) -> Vec<u64> {
    let mut ids = ParameterIds::default();
    model.visit(&mut ids);
    ids.0
}

fn recovery_error(context: &str, error: impl std::fmt::Display) -> TrainError {
    TrainError::Recovery(format!("{context}: {error}"))
}

impl BurnTrainer {
    /// Start a new optimizer trajectory from the supplied weights.
    ///
    /// The configured seed restarts shuffling and the learning-rate schedule starts from zero.
    /// Full continuation uses [`Self::restore_training_state`]. Inference-only code can use
    /// [`BurnSetAttention::from_set_attention`] or [`Self::rollout_model`].
    ///
    /// # Errors
    ///
    /// [`TrainError::ShapeMismatch`] when the network's dimensions differ from this trainer's
    /// model or its arrays are inconsistent; the current model is left untouched.
    pub fn load_weights(&mut self, net: &GemstoneSetAttentionNetwork) -> Result<(), TrainError> {
        if net.d_tier != self.model.d_tier
            || net.d_global != self.model.d_global
            || net.d_model != self.model.d_model
            || net.num_heads != self.model.num_heads
            || net.attn_layers.len() != self.model.num_layers
        {
            return Err(TrainError::ShapeMismatch(format!(
                "network (d_tier {}, d_global {}, d_model {}, heads {}, layers {}) does not match the trainer model \
                 (d_tier {}, d_global {}, d_model {}, heads {}, layers {})",
                net.d_tier,
                net.d_global,
                net.d_model,
                net.num_heads,
                net.attn_layers.len(),
                self.model.d_tier,
                self.model.d_global,
                self.model.d_model,
                self.model.num_heads,
                self.model.num_layers
            )));
        }
        let candidate = BurnSetAttention::from_set_attention(net, &self.device)?;
        let optimizer = adam_config(self.config.weight_decay).init();
        self.model = candidate;
        self.optimizer = optimizer;
        self.updates = 0;
        self.schedule_offset = 0;
        self.schedule_source_iteration = None;
        self.ambiguous_decay_history = false;
        self.inherited_adam_state = false;
        self.shuffle = Prng::new(self.shuffle_seed);
        Ok(())
    }

    /// The current PPO configuration.
    #[must_use]
    pub const fn config(&self) -> &PpoConfig {
        &self.config
    }

    /// Change PPO hyperparameters while preserving the optimizer transformation and moments.
    ///
    /// # Errors
    ///
    /// [`TrainError::InvalidConfig`] for invalid settings or a change to Adam's coupled decay.
    pub fn set_config(&mut self, config: PpoConfig) -> Result<(), TrainError> {
        config.validate()?;
        if config.weight_decay != self.config.weight_decay {
            return Err(TrainError::InvalidConfig(
                "changing Adam weight decay requires a new trainer".into(),
            ));
        }
        self.config = config;
        Ok(())
    }

    /// Count of tracked Adam steps. For a legacy snapshot this counts steps since its migration.
    #[must_use]
    pub const fn update_count(&self) -> u64 {
        self.updates
    }

    /// Set an explicitly requested historical learning-rate offset on a fresh optimizer.
    ///
    /// # Errors
    ///
    /// [`TrainError::InvalidConfig`] if this optimizer has already stepped.
    pub fn set_schedule_offset(
        &mut self,
        updates: u64,
        source_iteration: u64,
    ) -> Result<(), TrainError> {
        if self.updates != 0
            || self.inherited_adam_state
            || self.schedule_source_iteration.is_some()
            || updates == u64::MAX
        {
            return Err(TrainError::InvalidConfig(
                "a schedule offset may be selected once on a fresh optimizer and must leave room for a step".into(),
            ));
        }
        self.schedule_offset = updates;
        self.schedule_source_iteration = Some(source_iteration);
        Ok(())
    }

    /// Index of the next optimizer step in its learning-rate schedule.
    #[must_use]
    pub const fn schedule_position(&self) -> u64 {
        self.schedule_offset.saturating_add(self.updates)
    }

    /// Whether an older snapshot may contain steps taken with missing Adam decay.
    #[must_use]
    pub const fn has_ambiguous_decay_history(&self) -> bool {
        self.ambiguous_decay_history
    }

    const fn recovery_shape(&self) -> ModelShape {
        ModelShape {
            d_tier: self.model.d_tier,
            d_global: self.model.d_global,
            d_model: self.model.d_model,
            num_heads: self.model.num_heads,
            num_layers: self.model.num_layers,
            max_tiers: self.max_tiers,
        }
    }

    /// Write weights, Adam moments, shuffling state and schedule position.
    ///
    /// `directory` must be an unpublished snapshot directory. This method does
    /// not publish or replace a latest pointer; its caller must commit the whole
    /// run bundle only after all trainer and environment files are complete.
    ///
    /// # Errors
    ///
    /// [`TrainError::Recovery`] for an unreadable tensor or failed file write.
    pub fn save_training_state(&self, directory: &Path) -> Result<(), TrainError> {
        self.model
            .clone()
            .into_record()
            .save(directory.join(MODEL))
            .map_err(|error| recovery_error(MODEL, error))?;
        let optimizer = self.optimizer.to_record();
        let state = TrainerState {
            version: VERSION,
            shape: self.recovery_shape(),
            config: self.config.clone(),
            updates: self.updates,
            shuffle: self.shuffle.clone(),
            shuffle_seed: Some(self.shuffle_seed),
            schedule_offset: self.schedule_offset,
            schedule_source_iteration: self.schedule_source_iteration,
            ambiguous_decay_history: self.ambiguous_decay_history,
            inherited_adam_state: self.inherited_adam_state,
            parameter_ids: parameter_ids(&self.model),
            optimizer_tensors: optimizer.len(),
            pre_attn_eps: self.model.pre_attn_eps.clone(),
            post_attn_eps: self.model.post_attn_eps.clone(),
            final_eps: self.model.final_eps,
        };
        optimizer
            .save(directory.join(OPTIMIZER))
            .map_err(|error| recovery_error(OPTIMIZER, error))?;
        let file =
            File::create(directory.join(META)).map_err(|error| recovery_error(META, error))?;
        let mut writer = BufWriter::new(file);
        serde_json::to_writer(&mut writer, &state).map_err(|error| recovery_error(META, error))?;
        writer
            .flush()
            .map_err(|error| recovery_error(META, error))?;
        writer
            .get_ref()
            .sync_all()
            .map_err(|error| recovery_error(META, error))
    }

    /// Restore a complete snapshot on this trainer's explicitly selected device.
    ///
    /// Model shape must match. Unlike loading inference weights, this preserves
    /// Adam moments, parameter identities, shuffle RNG and the exact schedule
    /// position. Device changes may change floating-point results, not progress.
    /// Nothing is installed until all three files have loaded and validated.
    ///
    /// # Errors
    ///
    /// [`TrainError::Recovery`] for incompatible, incomplete or corrupt state.
    pub fn restore_training_state(&mut self, directory: &Path) -> Result<(), TrainError> {
        let file = File::open(directory.join(META)).map_err(|error| recovery_error(META, error))?;
        let state: TrainerState = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| recovery_error(META, error))?;
        self.validate_recovery(&state)?;
        let record = ModuleRecord::load(directory.join(MODEL))
            .map_err(|error| recovery_error(MODEL, error))?;
        // The record contains tensors, not LayerNorm's private epsilon. Construct
        // the matching norm modules before installing saved parameters and IDs.
        let mut model = self.model.clone();
        let norm = |epsilon: f32| {
            LayerNormConfig::new(state.shape.d_model)
                .with_epsilon(f64::from(epsilon))
                .init(&self.device)
        };
        model.pre_attn_norms = state
            .pre_attn_eps
            .iter()
            .map(|&epsilon| norm(epsilon))
            .collect();
        model.post_attn_norms = state
            .post_attn_eps
            .iter()
            .map(|&epsilon| norm(epsilon))
            .collect();
        model.final_norm = norm(state.final_eps);
        let mut model = model
            .try_load_record(record)
            .map_err(|error| recovery_error(MODEL, error))?;
        if parameter_ids(&model) != state.parameter_ids {
            return Err(recovery_error(
                MODEL,
                "parameter identities do not match trainer metadata",
            ));
        }
        model.pre_attn_eps = state.pre_attn_eps;
        model.post_attn_eps = state.post_attn_eps;
        model.final_eps = state.final_eps;
        // Also check finite weights through the pure-network validation.
        model
            .export_to_set_attention()?
            .validate()
            .map_err(|error| recovery_error(MODEL, error))?;
        let optimizer = OptimizerRecord::load(directory.join(OPTIMIZER))
            .map_err(|error| recovery_error(OPTIMIZER, error))?;
        if optimizer.len() != state.optimizer_tensors {
            return Err(recovery_error(
                OPTIMIZER,
                "moment tensor count differs from metadata",
            ));
        }
        let optimizer = catch_unwind(AssertUnwindSafe(|| {
            optimizer_for_restore(&self.device, state.config.weight_decay).load_record(optimizer)
        }))
        .map_err(|_| {
            recovery_error(
                OPTIMIZER,
                "invalid Adam state or backend rejected restoration",
            )
        })?;
        if optimizer.to_record().len() != state.optimizer_tensors {
            return Err(recovery_error(
                OPTIMIZER,
                "incomplete Adam state was refused",
            ));
        }
        self.model = model;
        self.optimizer = optimizer;
        self.ambiguous_decay_history = state.ambiguous_decay_history
            || (state.version == 1 && state.updates > 0 && state.config.weight_decay > 0.0);
        self.config = state.config;
        self.shuffle_seed = state.shuffle_seed.unwrap_or(self.shuffle_seed);
        if state.version == 1 {
            self.schedule_offset = state.updates;
            self.schedule_source_iteration = None;
            self.updates = 0;
            self.inherited_adam_state = state.updates > 0;
        } else {
            self.schedule_offset = state.schedule_offset;
            self.schedule_source_iteration = state.schedule_source_iteration;
            self.updates = state.updates;
            self.inherited_adam_state = state.inherited_adam_state;
        }
        self.shuffle = state.shuffle;
        Ok(())
    }

    pub(super) fn next_update_count(&self) -> Result<u64, TrainError> {
        self.schedule_position()
            .checked_add(1)
            .map(|_| self.updates + 1)
            .ok_or_else(|| TrainError::InvalidConfig("optimizer schedule cursor exhausted".into()))
    }

    fn validate_recovery(&self, state: &TrainerState) -> Result<(), TrainError> {
        if !matches!(state.version, 1 | VERSION) || state.shape != self.recovery_shape() {
            return Err(recovery_error(
                META,
                "trainer schema or model shape mismatch",
            ));
        }
        state.config.validate()?;
        if (state.version == VERSION && state.shuffle_seed.is_none())
            || (state.schedule_offset > 0
                && state.schedule_source_iteration.is_none()
                && !state.inherited_adam_state)
            || (state.inherited_adam_state
                && (state.schedule_offset == 0 || state.schedule_source_iteration.is_some()))
        {
            return Err(recovery_error(
                META,
                "missing schedule or shuffle provenance",
            ));
        }
        if (state.updates > 0 || state.inherited_adam_state) && state.optimizer_tensors == 0 {
            return Err(recovery_error(
                META,
                "optimizer step history has no Adam moments; \
                 use an intentional fresh weight import to restart from the saved model",
            ));
        }
        if state.updates == 0 && !state.inherited_adam_state && state.optimizer_tensors > 0 {
            return Err(recovery_error(
                META,
                "Adam moments require optimizer step provenance",
            ));
        }
        if state.schedule_offset.checked_add(state.updates).is_none() {
            return Err(recovery_error(
                META,
                "optimizer schedule position overflows",
            ));
        }
        if state.pre_attn_eps.len() != state.shape.num_layers
            || state.post_attn_eps.len() != state.shape.num_layers
            || state
                .pre_attn_eps
                .iter()
                .chain(&state.post_attn_eps)
                .chain([&state.final_eps])
                .any(|epsilon| !epsilon.is_finite() || *epsilon <= 0.0)
        {
            return Err(recovery_error(META, "invalid normalization epsilon"));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "burn_recovery_tests.rs"]
mod tests;
