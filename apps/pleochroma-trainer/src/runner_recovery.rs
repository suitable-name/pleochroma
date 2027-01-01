//! Complete runner snapshots, committed by the CLI only after all payloads are durable.
//!
//! `MessagePack` retains NaN label masks and exact float bits. Replay is streamed separately
//! so a save does not duplicate its potentially large resident allocation. A recovery occurs
//! at an iteration boundary: work after that boundary is deliberately repeated after a crash.

use std::{
    fs::File,
    io::{BufReader, BufWriter, Write},
    path::Path,
    sync::{Arc, Mutex},
};

use pleochroma_ai::{
    env::{
        ENVIRONMENT_CONTRACT_REVISION, EnvExecution, GemstoneObservation, OBS_LAYOUT_VERSION,
        recovery::EpisodeSnapshot,
    },
    model::{GemstoneSetAttentionNetwork, Prng},
    training::{buffer::ReturnNormalizer, imitation::IMITATION_OBJECTIVE_REVISION},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{
    DatasetSplit, DeviceChoice, RunConfig, RunnerError, RunnerStats, TrainingRunner, draw_weights,
    envs::{EnvKind, EpisodePosition, Slot, pick_target, restore_training_env},
    eval::OracleCache,
    imitation::{LabelledStates, SavedReplay},
    label_cache::{CacheSnapshot, LabelCache},
    pool,
    progress::TrainingProgress,
    recovery_identity::{self, SemanticIdentity},
    update::InstalledUpdate,
};
#[cfg(feature = "gui")]
use super::{MaterialLabel, envs::sampled_source_material};

#[path = "runner_recovery_models.rs"]
mod models;

const LEGACY_VERSION: u32 = 1;
const SEMANTIC_VERSION: u32 = 2;
const VERSION: u32 = 3;
const ROLLOUT_SCHEDULER_REVISION: u32 = 3;
const PPO_RETURN_REVISION: u32 = 2;

#[path = "runner_recovery_slots.rs"]
mod slots;
#[cfg(test)]
use slots::legacy_scheduled_pos;
use slots::{SlotState, restore_slots};
#[derive(Serialize, Deserialize)]
struct RunnerState {
    version: u32,
    #[serde(default)]
    rollout_scheduler_revision: u32,
    #[serde(default = "legacy_imitation_objective_revision")]
    imitation_objective_revision: u32,
    #[serde(default)]
    ppo_return_revision: u32,
    obs_layout_version: u32,
    #[serde(default = "legacy_environment_math")]
    environment_math: String,
    config: String,
    corpus: String,
    network: GemstoneSetAttentionNetwork,
    rollout_network: GemstoneSetAttentionNetwork,
    installed_update: Option<InstalledUpdate>,
    slots: Vec<SlotState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label_phase: Option<usize>,
    #[serde(default)]
    label_phases: Vec<usize>,
    #[serde(default)]
    environment_contract_revision: Option<u32>,
    #[serde(default)]
    holdout_lineage: crate::stats::HoldoutLineage,
    #[serde(default)]
    weight_source: Option<crate::stats::WeightSource>,
    #[serde(default = "unknown_historical_counts")]
    legacy_evaluation_counts: bool,
    normalizer: ReturnNormalizer,
    rng: Prng,
    focus_entry: usize,
    warnings: Vec<String>,
    stats: RunnerStats,
    oracle_cache: Option<OracleCache>,
    /// Field-level configuration identity; absent in bundles written before it existed.
    #[serde(default)]
    semantic_config: Option<SemanticIdentity>,
    /// Field-level corpus identity; absent in bundles written before it existed.
    #[serde(default)]
    semantic_corpus: Option<SemanticIdentity>,
    /// Older bundles verified behavior targets at unit scale for every line search.
    #[serde(default)]
    verifies_rollout_scale: bool,
}

/// The refusal of a changed corpus, before any field-level detail.
const CHANGED_CORPUS: &str = "recovery requires an unchanged dataset, including effective physical sizes and source-material sampling. Native files whose missing values are now augmented need a fresh run with a new output prefix; use --warm-start with the model checkpoint to retain learned weights without reusing incompatible episodes or replay";

/// The refusal of a changed configuration, before any field-level detail.
const CHANGED_CONFIG: &str = "recovery requires the original run configuration";

const fn legacy_imitation_objective_revision() -> u32 {
    1
}

impl RunnerState {
    fn environment_contract(&self) -> u32 {
        self.environment_contract_revision.unwrap_or(1)
    }
}

const fn unknown_historical_counts() -> bool {
    true
}

fn legacy_environment_math() -> String {
    // Snapshots without this field do not say which arithmetic made their labels. Their labels
    // are not assumed to come from CPU arithmetic, even on a CPU resume.
    "legacy-unknown".to_owned()
}

fn historical_exposure(stats: &RunnerStats, split: &DatasetSplit) -> bool {
    stats
        .best
        .iter()
        .chain(stats.best_improvement.iter())
        .any(|episode| split.is_holdout_entry(episode.entry))
}

fn error(context: &str, error: impl std::fmt::Display) -> RunnerError {
    RunnerError::Data(format!("{context}: {error}"))
}

fn write_state(path: &Path, value: &impl Serialize) -> Result<(), RunnerError> {
    let mut output =
        BufWriter::new(File::create(path).map_err(|e| error("create recovery payload", e))?);
    value
        .serialize(&mut rmp_serde::Serializer::new(&mut output).with_struct_map())
        .map_err(|e| error("serialize recovery payload", e))?;
    output
        .flush()
        .map_err(|e| error("flush recovery payload", e))?;
    output
        .get_ref()
        .sync_all()
        .map_err(|e| error("sync recovery payload", e))
}

fn read_state<T: DeserializeOwned>(path: &Path) -> Result<T, RunnerError> {
    let file = File::open(path).map_err(|e| error("open recovery payload", e))?;
    rmp_serde::from_read(BufReader::new(file)).map_err(|e| error("decode recovery payload", e))
}

/// The `Debug` identity string a bundle records. The device is normalised: a resume may move to
/// other hardware.
fn config_identity(runner: &TrainingRunner) -> String {
    let mut config = runner.cfg.clone();
    config.device = DeviceChoice::Auto;
    format!("{config:?}")
}

/// Compares a saved `Debug` identity with the current configuration, ignoring the explicit
/// resume overrides: besides the device, the imitation learning rate and gradient-norm cap may
/// differ, so the current configuration is rendered with the values the saved identity recorded
/// for those two before comparing.
fn matches_legacy_config(saved: &str, cfg: &RunConfig) -> bool {
    let mut config = cfg.clone();
    config.device = DeviceChoice::Auto;
    let (learning_rate, max_grad_norm) = recovery_identity::legacy_imitation_step_size(saved);
    if let Some(rate) = learning_rate {
        config.imitation.learning_rate = rate;
    }
    if let Some(norm) = max_grad_norm {
        config.imitation.max_grad_norm = norm;
    }
    matches_config_identity(saved, &format!("{config:?}"), cfg.label_memory_mib)
}

/// The field-level identity governs whenever it is present. Older files used exact Debug text.
fn check_identity(
    version: u32,
    legacy_matches: impl FnOnce() -> bool,
    saved: Option<&SemanticIdentity>,
    current: impl FnOnce() -> Result<SemanticIdentity, RunnerError>,
    added: &[(&str, &str)],
    refusal: &str,
) -> Result<(), RunnerError> {
    let Some(saved) = saved else {
        return if version == LEGACY_VERSION && legacy_matches() {
            Ok(())
        } else if version == LEGACY_VERSION {
            Err(RunnerError::Data(refusal.to_owned()))
        } else {
            Err(RunnerError::Data(format!(
                "{refusal}. Missing semantic identity"
            )))
        };
    };
    let migrations = if version == LEGACY_VERSION {
        added
    } else {
        &[]
    };
    let changes = saved.changes(&current()?, migrations);
    if changes.is_empty() {
        return Ok(());
    }
    Err(RunnerError::Data(format!(
        "{refusal}. Changed: {}",
        recovery_identity::describe_changes(&changes)
    )))
}

fn matches_config_identity(saved: &str, current: &str, label_memory_mib: usize) -> bool {
    if saved == current {
        return true;
    }
    // Identities written without `label_memory_mib` implied 512 MiB. Remove exactly that field
    // from the current identity; all other fields stay part of the exact comparison, and
    // non-default budgets cannot migrate.
    let field = ", label_memory_mib: 512";
    label_memory_mib == 512
        && current.contains(field)
        && !saved.contains(", label_memory_mib:")
        && current.replacen(field, "", 1) == saved
}

impl TrainingRunner {
    /// Saves a complete, quiescent iteration boundary in a fresh unpublished directory.
    ///
    /// The caller must publish the directory transactionally after every file is durable.
    /// This includes Adam/RNG, retained labels, running episodes and the lagged rollout model.
    ///
    /// # Errors
    /// Returns an error on synchronization, export or IO failure; the bundle must not be published.
    pub fn save_recovery(&mut self, directory: &Path) -> Result<(), RunnerError> {
        if !self.recovery_safe {
            return Err(RunnerError::Data(
                "cannot checkpoint a failed iteration or recovery install; keep the last committed recovery"
                    .into(),
            ));
        }
        // A fatal device error can interrupt a rollout after environment mutation but
        // before its observation is committed. Keep the previous durable generation.
        if let Some(execution) = &self.execution {
            execution.check().map_err(RunnerError::Data)?;
        }
        if self.slots.is_empty() {
            return Err(RunnerError::Data(
                "cannot save before recovery restores the episodes".into(),
            ));
        }
        self.sync_update()?;
        let state = RunnerState {
            version: VERSION,
            rollout_scheduler_revision: ROLLOUT_SCHEDULER_REVISION,
            imitation_objective_revision: IMITATION_OBJECTIVE_REVISION,
            ppo_return_revision: PPO_RETURN_REVISION,
            obs_layout_version: OBS_LAYOUT_VERSION,
            environment_math: self.environment_math().to_owned(),
            config: config_identity(self),
            corpus: self.split.recovery_identity(),
            network: self.net.clone(),
            rollout_network: self.rollout_model.export_to_set_attention()?,
            installed_update: self.installed_update.clone(),
            slots: self
                .slots
                .iter()
                .map(SlotState::capture)
                .collect::<Result<_, _>>()?,
            label_phase: None,
            label_phases: self.label_phases.clone(),
            environment_contract_revision: Some(ENVIRONMENT_CONTRACT_REVISION),
            holdout_lineage: self.holdout_lineage,
            weight_source: self.weight_source.clone(),
            legacy_evaluation_counts: self.legacy_evaluation_counts,
            normalizer: self.normalizer.clone(),
            rng: self.rng.clone(),
            focus_entry: self.focus_entry,
            warnings: self.warnings.clone(),
            stats: self.stats.clone(),
            oracle_cache: self.oracle_cache.clone(),
            semantic_config: Some(recovery_identity::config_identity(&self.cfg)),
            semantic_corpus: Some(self.corpus_identity.clone()),
            verifies_rollout_scale: true,
        };
        self.updater.save_training_state(directory)?;
        write_state(&directory.join("runner-state.mpk"), &state)?;
        write_state(&directory.join("replay.mpk"), &self.aggregate)
    }

    /// Lets [`Self::restore_recovery`] continue a run whose environment arithmetic changed (a
    /// resume on another device, or a new CUDA math revision): its retained labels are then
    /// dropped and relabelled, with a warning naming how many. Off by default, so such a resume
    /// is refused rather than silently training the rest of the run on a handful of fresh
    /// labels while the optimizer step count and learning-rate schedule carry on.
    pub const fn set_allow_environment_relabel(&mut self, allow: bool) {
        self.allow_environment_relabel = allow;
    }

    /// Restores a saved iteration boundary with its original corpus and settings.
    ///
    /// Device selection may differ, and the imitation learning rate and gradient-norm cap may
    /// be overridden explicitly. Numerical identity across different hardware/backends is not
    /// promised. Optimizer, episode and schedule state are retained. Labels made with other
    /// environment arithmetic project actions differently: a bundle that carries any is refused
    /// unless [`Self::set_allow_environment_relabel`] allowed dropping them.
    ///
    /// The configuration and the corpus must match the bundle's semantic identities, with
    /// exact legacy comparison for historical files that predate those identities.
    ///
    /// # Errors
    /// Refuses changed data/configuration, a change of environment arithmetic that would drop
    /// labels without permission, incompatible state, or an unavailable backend.
    #[cfg(test)]
    pub fn restore_recovery(&mut self, directory: &Path) -> Result<(), RunnerError> {
        self.restore_recovery_at(directory, None)
    }

    pub(crate) fn restore_recovery_at(
        &mut self,
        directory: &Path,
        expected_iteration: Option<usize>,
    ) -> Result<(), RunnerError> {
        let allow_environment_relabel = std::mem::take(&mut self.allow_environment_relabel);
        self.progress.phase("decode recovery state", 1);
        let state: RunnerState = {
            let _task = self.progress.task("read runner-state.mpk".into());
            read_state(&directory.join("runner-state.mpk"))?
        };
        self.progress.phase("validate recovery inputs", 1);
        let validation = self
            .progress
            .task("compare original dataset, configuration and models".into());
        self.validate_recovery_state(&state)?;
        if expected_iteration.is_some_and(|iteration| iteration != state.stats.iteration) {
            return Err(RunnerError::Data(
                "runner snapshot and resume manifest disagree on iteration".into(),
            ));
        }
        drop(validation);
        self.progress.begin(state.stats.iteration, 0);
        self.progress.phase("restore replay", 2);
        let saved: SavedReplay = {
            let _task = self.progress.task("decode saved replay labels".into());
            read_state(&directory.join("replay.mpk"))?
        };
        let aggregate = {
            let _task = self.progress.task("validate saved replay labels".into());
            saved.into_replay(
                self.cfg.label_capacity,
                self.split.max_tiers,
                self.cfg.label_memory_mib * 1024 * 1024,
            )?
        };
        let cached_labels = state
            .slots
            .iter()
            .filter(|slot| slot.label_cache.is_some())
            .count();
        self.check_environment_relabel(
            &state,
            aggregate.len(),
            cached_labels,
            allow_environment_relabel,
        )?;
        let mut state = state;
        self.normalize_legacy_focus(&mut state)?;
        let slots = restore_slots(
            std::mem::take(&mut state.slots),
            &self.cfg,
            &self.split,
            self.execution.as_ref(),
            &self.progress,
        )?;
        if let Some(execution) = &self.execution {
            execution.check().map_err(RunnerError::Data)?;
        }
        self.progress.phase("restore training device", 2);
        let legacy_inputs = if matches_legacy_config(&state.config, &self.cfg) {
            Some((
                state.config.clone(),
                state.corpus.clone(),
                recovery_identity::corpus_identity(&self.split)?,
            ))
        } else {
            None
        };
        let (updater, rollout_trainer, ambiguous_decay) =
            self.stage_recovery_models(directory, &state)?;
        self.legacy_validation_inputs = legacy_inputs;
        self.rollout_model = rollout_trainer.rollout_model();
        self.rollout_trainer = rollout_trainer;
        self.updater = updater;
        self.install_recovery(state, slots, aggregate, cached_labels);
        if ambiguous_decay {
            self.warnings.push(
                "The saved optimizer predates explicit Adam decay provenance. Future steps use the recorded decay configuration. Earlier moments and weights were retained.".into(),
            );
        }
        Ok(())
    }

    pub(super) fn verified_legacy_validation_inputs(
        &self,
    ) -> Result<Option<(&str, &str)>, RunnerError> {
        let Some((config, corpus, bound_corpus)) = &self.legacy_validation_inputs else {
            return Ok(None);
        };
        Ok((matches_legacy_config(config, &self.cfg)
            && recovery_identity::corpus_identity(&self.split)? == *bound_corpus)
            .then_some((config.as_str(), corpus.as_str())))
    }

    fn validate_recovery_state(&self, state: &RunnerState) -> Result<(), RunnerError> {
        if !state
            .stats
            .telemetry
            .valid(&self.cfg.algo.to_string(), state.stats.iteration)
        {
            return Err(RunnerError::Data(
                "recovery contains invalid run observations".into(),
            ));
        }
        if !matches!(state.version, LEGACY_VERSION | SEMANTIC_VERSION | VERSION)
            || state.obs_layout_version != OBS_LAYOUT_VERSION
        {
            return Err(RunnerError::Data(
                "unsupported runner recovery schema or observation layout".into(),
            ));
        }
        self.validate_scheduler(state)?;
        let contract = state.environment_contract();
        if contract == 0
            || contract > ENVIRONMENT_CONTRACT_REVISION
            || (state.version == VERSION && state.environment_contract_revision.is_none())
        {
            return Err(RunnerError::Data(format!(
                "unsupported environment contract revision {contract}"
            )));
        }
        if self.cfg.algo == super::Algorithm::Ppo && state.ppo_return_revision > PPO_RETURN_REVISION
        {
            return Err(RunnerError::Data(format!(
                "unsupported PPO return revision {}",
                state.ppo_return_revision
            )));
        }
        if self.cfg.algo == super::Algorithm::Imitation
            && !(legacy_imitation_objective_revision()..=IMITATION_OBJECTIVE_REVISION)
                .contains(&state.imitation_objective_revision)
        {
            return Err(RunnerError::Data(format!(
                "unsupported imitation objective revision {}",
                state.imitation_objective_revision
            )));
        }
        check_identity(
            state.version,
            || matches_legacy_config(&state.config, &self.cfg),
            state.semantic_config.as_ref(),
            || Ok(recovery_identity::config_identity(&self.cfg)),
            recovery_identity::ADDED_CONFIG_FIELDS,
            CHANGED_CONFIG,
        )?;
        check_identity(
            state.version,
            || state.corpus == self.split.recovery_identity(),
            state.semantic_corpus.as_ref(),
            || {
                if state.version == LEGACY_VERSION {
                    Ok(recovery_identity::legacy_corpus_identity(&self.split))
                } else {
                    Ok(self.corpus_identity.clone())
                }
            },
            recovery_identity::ADDED_CORPUS_FIELDS,
            CHANGED_CORPUS,
        )?;
        if state.slots.len() != self.cfg.effective_workers()
            || !self.split.is_training_entry(state.focus_entry)
            || state
                .installed_update
                .as_ref()
                .is_some_and(|u| u.iteration >= state.stats.iteration)
        {
            return Err(RunnerError::Data(
                "invalid recovery slot count, focus or update iteration".into(),
            ));
        }
        if state.version >= SEMANTIC_VERSION
            && state
                .slots
                .iter()
                .any(|slot| !slot.episode.has_complete_identity())
        {
            return Err(RunnerError::Data(
                "current runner recovery contains an episode without complete identity".into(),
            ));
        }
        state.network.validate()?;
        state.rollout_network.validate()?;
        Ok(())
    }

    fn normalize_legacy_focus(&self, state: &mut RunnerState) -> Result<(), RunnerError> {
        if self.cfg.corpus_mode || state.rollout_scheduler_revision >= ROLLOUT_SCHEDULER_REVISION {
            return Ok(());
        }
        let pos = self
            .split
            .train
            .iter()
            .position(|&entry| entry == state.focus_entry)
            .ok_or_else(|| {
                RunnerError::Data("recovery focus is outside its training split".into())
            })?;
        for slot in &mut state.slots {
            if slot.pos != 0 || slot.scheduled_pos.is_some_and(|saved| saved != 0) {
                return Err(RunnerError::Data(
                    "invalid historical single-stone position".into(),
                ));
            }
            slot.pos = pos;
            slot.scheduled_pos = Some(pos);
        }
        Ok(())
    }

    fn validate_scheduler(&self, state: &RunnerState) -> Result<(), RunnerError> {
        let revision = state.rollout_scheduler_revision;
        if revision > ROLLOUT_SCHEDULER_REVISION
            || (state.version == VERSION && revision != ROLLOUT_SCHEDULER_REVISION)
        {
            return Err(RunnerError::Data(format!(
                "unsupported rollout scheduler revision {revision}"
            )));
        }
        if revision >= 2 && state.slots.iter().any(|slot| slot.scheduled_pos.is_none()) {
            return Err(RunnerError::Data(
                "recovery slot is missing its scheduled training position".into(),
            ));
        }
        if !self.cfg.corpus_mode
            && state
                .slots
                .iter()
                .any(|slot| slot.entry != state.focus_entry)
        {
            return Err(RunnerError::Data(
                "single-stone recovery slot does not match the saved focus".into(),
            ));
        }
        if revision == ROLLOUT_SCHEDULER_REVISION {
            if state.label_phases.len() != state.slots.len()
                || state
                    .label_phases
                    .iter()
                    .any(|&phase| phase >= self.cfg.label_every.max(1))
                || state.label_phase.is_some()
            {
                return Err(RunnerError::Data("invalid recovery teacher phases".into()));
            }
        } else if state.label_phase.is_none() || !state.label_phases.is_empty() {
            return Err(RunnerError::Data("invalid historical teacher phase".into()));
        }
        Ok(())
    }

    fn install_recovery(
        &mut self,
        state: RunnerState,
        slots: Vec<Slot>,
        aggregate: LabelledStates,
        cached_labels: usize,
    ) {
        let environment_contract = state.environment_contract();
        self.net = state.network;
        self.installed_update = state.installed_update;
        self.slots = slots;
        self.aggregate = aggregate;
        self.label_phases = if let Some(pass) = state.label_phase {
            (0..self.slots.len())
                .map(|slot| super::teacher::slot_phase(self.cfg.label_every, pass, slot))
                .collect()
        } else {
            state.label_phases
        };
        self.holdout_lineage = match state.holdout_lineage {
            _ if self.split.is_shared_smoke_fixture() => {
                crate::stats::HoldoutLineage::SharedSmokeFixture
            }
            crate::stats::HoldoutLineage::SharedSmokeFixture => {
                crate::stats::HoldoutLineage::Unverified
            }
            _ if historical_exposure(&state.stats, &self.split) => {
                crate::stats::HoldoutLineage::Exposed
            }
            _ if state.version < VERSION => crate::stats::HoldoutLineage::Unverified,
            lineage => lineage,
        };
        self.weight_source = state.weight_source;
        self.legacy_evaluation_counts = state.version < VERSION || state.legacy_evaluation_counts;
        self.normalizer = state.normalizer;
        self.rng = state.rng;
        self.focus_entry = state.focus_entry;
        // The saved warnings come first; this process's own (a GPU fallback, for example) stay.
        let fresh = std::mem::replace(&mut self.warnings, state.warnings);
        for warning in fresh {
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
        if self.cfg.algo == super::Algorithm::Imitation
            && state.imitation_objective_revision < IMITATION_OBJECTIVE_REVISION
        {
            let warning = format!(
                "Recovery imitation objective revision {} migrated to {}; enabled supervision terms determine which replay rows contribute. Learned weights and optimizer moments were retained. Earlier losses use their recorded objective revision.",
                state.imitation_objective_revision, IMITATION_OBJECTIVE_REVISION,
            );
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
        if state.rollout_scheduler_revision < 1 && self.cfg.algo == super::Algorithm::Imitation {
            self.warnings.push(format!(
                "Recovery scheduler revision {} migrated to 1; imitation rollout streams now use deterministic per-slot RNG and fixed quotas. Existing labels and replay were retained; bitwise action replay across this scheduler change is not promised.",
                state.rollout_scheduler_revision,
            ));
        }
        if state.rollout_scheduler_revision < 2 && self.cfg.corpus_mode {
            self.warnings.push("Recovery migrated the corpus schedule to revision 2. Each worker continues on its assigned cycle after a design fails to build. Current episodes and replay were retained.".into());
        }
        if state.rollout_scheduler_revision < ROLLOUT_SCHEDULER_REVISION {
            self.warnings.push("Historical teacher cadence used a scalar pass count. Each slot now starts at the saved pass staggered by slot index and advances on its own committed steps. Earlier attempts cannot be reconstructed.".into());
        }
        if self.legacy_evaluation_counts {
            self.warnings.push("Historical candidate evaluation counts may have reached the previous per-step reporting limit. Earlier totals are preserved with unknown completeness.".into());
        }
        self.stats = state.stats;
        self.diagnostic_configuration_match = Mutex::default();
        if self.cfg.algo == super::Algorithm::Ppo && state.ppo_return_revision == 0 {
            self.normalizer.reset();
            self.stats.reward_scale = self.normalizer.scale();
            self.warnings.push("PPO recovery retained weights, optimizer and episodes. The finite-horizon return and shape reward changed; the running return scale will be estimated from new rewards.".into());
        }
        if self.cfg.algo == super::Algorithm::Ppo && state.ppo_return_revision == 1 {
            self.warnings.push("PPO recovery retained the return scale and optimizer. Subsequent finite-horizon returns use higher-precision accumulation.".into());
        }
        if state.version == LEGACY_VERSION {
            self.warnings.push(
                "Historical episode endpoints were checked against their original geometry and scoring inputs. Earlier snapshots did not record the accepted projection request.".into(),
            );
        }
        self.oracle_cache = state.oracle_cache;
        self.invalidate_changed_environment_labels(
            &state.environment_math,
            environment_contract,
            cached_labels,
        );
        if !state.verifies_rollout_scale && self.cfg.line_search.first() != Some(&1.0) {
            self.aggregate.discard_behavior_targets();
            for slot in &mut self.slots {
                slot.label_cache = LabelCache::default();
            }
            self.oracle_cache = None;
            self.warnings.push(
                "Cleared legacy unit-scale action and gain targets for this custom line search. Retained derivative labels still describe the measured probes.".into(),
            );
        }
        // A completed rollout was already consumed by the saved optimizer; collect_rollout
        // clears these on the next iteration as well. There is no partial PPO batch to resume.
        self.clear_rollout();
        self.recovery_safe = true;
    }

    /// Refuses, before anything changes, a resume whose environment arithmetic differs from
    /// the saved one when that would drop `replay_labels` retained labels or `cached_labels`
    /// slot caches and [`Self::set_allow_environment_relabel`] did not allow it.
    fn check_environment_relabel(
        &self,
        state: &RunnerState,
        replay_labels: usize,
        cached_labels: usize,
        allow: bool,
    ) -> Result<(), RunnerError> {
        let current = self.environment_math();
        let previous = &state.environment_math;
        let old_revision = state.environment_contract();
        if (previous == current && old_revision == ENVIRONMENT_CONTRACT_REVISION)
            || allow
            || (replay_labels == 0 && cached_labels == 0)
        {
            return Ok(());
        }
        Err(RunnerError::Data(format!(
            "recovery was saved with environment arithmetic '{previous}', but this run on {} \
             computes '{current}' (environment contract {old_revision} to {ENVIRONMENT_CONTRACT_REVISION}). Resuming would discard {replay_labels} retained imitation \
             labels and {cached_labels} cached slot labels while the optimizer step count and \
             learning-rate schedule continue, so the rest of the run would train on a few fresh \
             labels at an already decayed learning rate. Resume on the original device, or pass \
             --relabel to accept dropping and relabelling them",
            self.device_label,
        )))
    }

    /// Drops every label made with other environment arithmetic (permitted by
    /// [`Self::check_environment_relabel`]) and says how many were dropped.
    fn invalidate_changed_environment_labels(
        &mut self,
        previous: &str,
        revision: u32,
        cached_labels: usize,
    ) {
        let current = self.environment_math();
        if previous == current && revision == ENVIRONMENT_CONTRACT_REVISION {
            return;
        }
        let replay_labels = self.aggregate.len();
        for slot in &mut self.slots {
            slot.label_cache = LabelCache::default();
        }
        self.aggregate.clear();
        self.stats.labelled_samples = 0;
        self.oracle_cache = None;
        self.warnings.push(format!(
            "Environment arithmetic changed from {previous} to {current} (contract {revision} to {ENVIRONMENT_CONTRACT_REVISION}): dropped {replay_labels} retained imitation labels and {cached_labels} cached slot labels, which are relabelled with the new projection; the oracle cache is cleared too. Model, optimizer, RNG, accepted episodes, iteration and learning-rate schedule are retained, so the remaining iterations train on fresh labels only. Bitwise replay across revisions is not guaranteed.",
        ));
    }

    /// Starts a new run from compatible model weights, without inheriting run progress.
    ///
    /// # Errors
    /// Requires a fresh runner, a readable checkpoint and compatible task/model dimensions.
    pub fn warm_start_checkpoint(&mut self, path: &Path) -> Result<(), RunnerError> {
        if self.stats.iteration != 0 || self.updater.in_flight().is_some() {
            return Err(RunnerError::Data(
                "warm start requires a fresh runner".into(),
            ));
        }
        self.load_checkpoint(path)
    }
}

pub(super) mod fidelity {
    use pleochroma_cut_core::optimize::ObjectiveFidelity;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        value: &dyn std::borrow::Borrow<ObjectiveFidelity>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(*value.borrow() == ObjectiveFidelity::Full)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ObjectiveFidelity, D::Error> {
        bool::deserialize(deserializer).map(|full| {
            if full {
                ObjectiveFidelity::Full
            } else {
                ObjectiveFidelity::Fast
            }
        })
    }
}

#[cfg(test)]
#[path = "runner_recovery_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "runner_recovery_scheduler_tests.rs"]
mod scheduler_tests;

#[cfg(test)]
#[path = "runner_recovery_identity_tests.rs"]
mod config_identity_migration_tests;
