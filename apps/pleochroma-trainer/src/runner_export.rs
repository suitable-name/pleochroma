//! What leaves the runner: the telemetry records and the checkpoints.

use std::{path::Path, sync::Arc};

use pleochroma_ai::{
    env::OBS_LAYOUT_VERSION,
    model::{Checkpoint, TrainingMode, bounded_log_std},
};

use super::{Algorithm, EpisodeSummary, RunConfig, RunnerError, TrainingRunner, device_of_label};
#[cfg(test)]
#[path = "runner_export_checkpoint_tests.rs"]
mod checkpoint_tests;

use crate::stats::{
    HoldoutLineage, IterationMetricPoint, STATS_VERSION, TrainingRunStats, WeightSource,
    observations::{Exploration, LossAvailability},
    rfc3339_utc_now,
};

impl TrainingRunner {
    /// Captures the current rollout and the attributed update before another synchronization.
    #[must_use]
    pub fn metric_point(&self, steps_per_sec: f32) -> IterationMetricPoint {
        let s = &self.stats;
        let optics = s.current.unwrap_or_default();
        let val = s.last_validation.as_ref().filter(|v| v.designs > 0);
        let timing = s.telemetry.last_iteration.clone();
        let steps_per_sec = timing
            .as_ref()
            .and_then(|timing| timing.rate(timing.steps))
            .unwrap_or(steps_per_sec);
        let mut point = IterationMetricPoint {
            validation_identity: s.telemetry.validation.clone(),
            timing,
            diagnostics: s.diagnostics,
            replay_rows: Some(self.aggregate.len()),
            replay_bytes: Some(self.aggregate.retained_bytes()),
            replay_budget_bytes: Some(self.cfg.label_memory_mib * 1024 * 1024),
            iteration: s.iteration,
            episode: s.episodes,
            total_steps: s.total_steps,
            steps_per_sec,
            mean_step_reward: s.mean_step_reward,
            best_score: s.best.as_ref().map(|b| b.final_score),
            solid_closed: s.solid_closed,
            brilliance: optics.brilliance,
            windowing: optics.windowing,
            extinction: optics.extinction,
            yield_pct: optics.yield_pct,
            val_score: val.map(|v| v.mean_final_score),
            val_deployed_score: val.and_then(|v| v.mean_deployed_score),
            val_brilliance: val.map(|v| v.final_optics.brilliance),
            val_windowing: val.map(|v| v.final_optics.windowing),
            mean_step_reward_raw: s.mean_step_reward_raw,
            reward_scale: s.reward_scale,
            explained_variance: s.explained_variance,
            mean_log_std: self.mean_log_std(),
            accepted_frac: s.accepted_frac,
            episodes_finished: s.episodes_finished,
            episodes_improved_frac: s.episodes_improved_frac,
            mean_improvement: s.mean_improvement(),
            rej_unsafe: s.rej_unsafe,
            rej_unsolvable: s.rej_unsolvable,
            rej_not_closed: s.rej_not_closed,
            rej_girdle: s.rej_girdle,
            rej_manufacturability: s.rej_manufacturability,
            rej_not_improved: s.rej_not_improved,
            labelled_samples: s.labelled_samples,
            labels_this_round: s.labels_this_round,
            oracle_gain_mean: s.oracle_gain_mean,
            val_improvement: val.map(|v| v.mean_improvement),
            val_improvement_sampled: val.and_then(|v| v.mean_improvement_sampled),
            val_improvement_oracle: s.val_oracle,
            val_evaluations_per_step: val
                .filter(|v| v.designs > 0)
                .map(|v| v.mean_evaluations_per_step),
            val_designs: val.map_or(0, |v| v.designs),
            rollout_secs: s.rollout_secs,
            label_secs: s.label_secs,
            rollout_forward_ms: s.rollout_forward_ms,
            rollout_scheduling: s.rollout_scheduling.clone(),
            update_wait_secs: s.update_wait_secs,
            evaluations_this_round: s.evaluations_this_round,
            workers: self.cfg.workers,
            effective_slots: self.cfg.effective_workers(),
            cpu_pool_threads: super::pool::pool_threads(),
            ..Default::default()
        };
        self.capture_update_metrics(&mut point);
        point
    }

    fn capture_update_metrics(&self, point: &mut IterationMetricPoint) {
        let s = &self.stats;
        // A checkpoint save first synchronizes the update thread. Keep that pending update's
        // figures visible until the next iterate consumes them into its IterationReport.
        let pending = self.installed_update.as_ref();
        let last_train = pending.map_or(&s.last_train, |update| &update.train);
        let last_imitation = pending.map_or(s.last_imitation, |update| update.imitation);
        let update_secs = pending.map_or(s.update_secs, |update| update.secs);
        let weight_export_secs = pending.map_or(s.weight_export_secs, |update| update.export_secs);
        let update_of_iteration =
            pending.map_or(s.update_of_iteration, |update| Some(update.iteration));
        let imitation = last_imitation.unwrap_or_default();
        let update = s
            .telemetry
            .updates
            .last()
            .filter(|event| Some(event.rollout) == update_of_iteration);
        let availability = update.map_or_else(
            || {
                update_of_iteration
                    .is_none()
                    .then_some(LossAvailability::NoUpdate)
            },
            |event| Some(event.imitation_loss()),
        );
        point.imitation_loss_availability = availability;
        point.update_counts = update.and_then(crate::stats::observations::UpdateEvent::counts);
        point.update_generation = update.map(|event| event.adam_generation);
        point.policy_loss = last_train.policy_loss;
        point.value_loss = last_train.value_loss;
        point.entropy = last_train.entropy;
        point.clip_fraction = last_train.clip_fraction;
        point.approx_kl = last_train.approx_kl;
        point.grad_norm = last_imitation.map_or(last_train.grad_norm, |metrics| metrics.grad_norm);
        point.early_stopped = last_train.early_stopped;
        point.imitation_loss = imitation.loss;
        point.imitation_objective_revision = last_imitation
            .filter(|metrics| metrics.updates > 0 && metrics.objective_revision >= 2)
            .map(|m| format!("component-huber-balanced-action-bounded-direction-rejected-direction-gain-support-gated-v{}", m.objective_revision));
        point.sens_mse = imitation.sens_mse;
        point.train_cosine = last_imitation.filter(|m| m.updates > 0).map(|m| m.cosine);
        point.action_loss = imitation.action_loss;
        point.action_samples = imitation.action_samples;
        point.rejected_action_samples = imitation.rejected_action_samples;
        point.gain_loss = imitation.gain_loss;
        point.zero_loss = imitation.zero_loss;
        point.zero_sens = imitation.zero_sens;
        point.zero_action = imitation.zero_action;
        point.zero_gain = imitation.zero_gain;
        point.skipped_minibatches = imitation.skipped_minibatches;
        point.component_support = imitation.component_support;
        point.update_secs = update_secs;
        point.packing_ms =
            last_imitation.map_or(last_train.packing_ms, |metrics| metrics.packing_ms);
        point.training_host_ms =
            last_imitation.map_or(last_train.update_ms, |metrics| metrics.update_ms);
        point.weight_export_ms = weight_export_secs * 1_000.0;
        point.update_of_iteration = update_of_iteration;
    }

    fn mean_log_std(&self) -> f32 {
        let values = &self.net.log_std_raw;
        values.iter().map(|&raw| bounded_log_std(raw)).sum::<f32>() / values.len().max(1) as f32
    }

    /// The full telemetry record of the run so far.
    #[must_use]
    pub fn export_stats(
        &self,
        history: &[IterationMetricPoint],
        event_logs: &[(String, String, String)],
    ) -> TrainingRunStats {
        let s = &self.stats;
        let baseline = s.baseline.unwrap_or_default();
        let current = s.current.unwrap_or_default();
        let (title, filename) = self
            .display_entry()
            .map(|e| {
                let entry = &self.split.entries[e];
                (entry.title.clone(), entry.filename.clone())
            })
            .unwrap_or_default();
        let target_material = self.describe_target_material();
        let (telemetry, explore_std) = self.exploration_observations();
        TrainingRunStats {
            telemetry: (telemetry.revision != 0).then_some(telemetry),
            version: STATS_VERSION.to_owned(),
            timestamp_rfc3339: rfc3339_utc_now(),
            mode: match self.cfg.mode {
                TrainingMode::Optimizer => "Optimizer".to_owned(),
                TrainingMode::Retarget => "Retarget".to_owned(),
            },
            model_tier: self.cfg.tier.code_str().to_owned(),
            device: self.device_label.to_owned(),
            build_provenance: Some(crate::provenance::BuildProvenance::current(Some(
                self.device_label,
            ))),
            active_design_title: title,
            active_design_filename: filename,
            target_material,
            total_iterations: s.iteration,
            total_episodes: s.episodes,
            total_steps: s.total_steps,
            best_score: s.best.as_ref().map(|b| b.final_score),
            best_improvement: s.best_improvement.as_ref().map(EpisodeSummary::improvement),
            final_return: s.mean_step_reward,
            baseline_brilliance: baseline.brilliance,
            baseline_windowing: baseline.windowing,
            baseline_extinction: baseline.extinction,
            baseline_yield_pct: baseline.yield_pct,
            final_brilliance: current.brilliance,
            final_windowing: current.windowing,
            final_extinction: current.extinction,
            final_yield_pct: current.yield_pct,
            val_score: s
                .last_validation
                .as_ref()
                .filter(|v| v.designs > 0)
                .map(|v| v.mean_final_score),
            val_deployed_score: s
                .last_validation
                .as_ref()
                .and_then(|v| v.mean_deployed_score),
            generalization_gap: self.generalization_gap(),
            train_designs_count: self.split.train.len(),
            val_designs_count: self.split.val.len(),
            test_designs_count: self.split.test.len(),
            split_seed: self.split.split_seed,
            holdout_lineage: self.holdout_lineage,
            corpus_identity: Some(self.corpus_identity.fields.clone()),
            weight_source: self.weight_source.clone(),
            legacy_evaluation_counts: self.legacy_evaluation_counts,
            algo: self.cfg.algo.to_string(),
            label_every: self.cfg.label_every,
            objectives: self.cfg.objectives.to_string(),
            train_fidelity: match self.cfg.train_fidelity {
                pleochroma_cut_core::ObjectiveFidelity::Fast => "fast",
                pleochroma_cut_core::ObjectiveFidelity::Full => "full",
            }
            .to_owned(),
            validation_fidelity: match self.cfg.validation_fidelity {
                super::EvalFidelity::Fast => "fast",
                super::EvalFidelity::Full => "full",
            }
            .to_owned(),
            // Descriptive constants of the sampling design in `runner_env::sampled_context`,
            // not per-run configuration; keep them in sync with that function.
            shape_target_sampling: "episode-seeded: none/table/crown/both".to_owned(),
            full_fidelity_frac: self.cfg.full_fidelity_frac,
            lighting_sampling: "episode-seeded: iso/daylight/incandescent/ring/shop/tray/aset"
                .to_owned(),
            objective_sweep: self.cfg.objective_sweep,
            classical_budget: self.cfg.classical_budget,
            explore_std,
            max_rejected_steps: if self.cfg.algo == Algorithm::Imitation {
                self.cfg.max_rejected_steps
            } else {
                0
            },
            max_step_deg: self.max_step_deg(),
            recent_rewards: s.reward_history.iter().copied().collect(),
            metrics_history: history.to_vec(),
            event_logs: event_logs.to_vec(),
        }
    }

    fn describe_target_material(&self) -> String {
        if self.cfg.mode == TrainingMode::Optimizer {
            "Sampled source material (optimizer)".to_owned()
        } else if self.cfg.universal_spectrum {
            "Universal Spectrum (n=1.43-2.90)".to_owned()
        } else {
            self.cfg.fixed_target.clone()
        }
    }

    fn exploration_observations(&self) -> (crate::stats::observations::RunTelemetry, f32) {
        let mut telemetry = self.stats.telemetry.clone();
        let explore_std = match self.cfg.algo {
            Algorithm::Imitation => {
                telemetry.exploration = Some(Exploration::Imitation {
                    standard_deviation: self.cfg.explore_std,
                });
                self.cfg.explore_std
            }
            Algorithm::Ppo => {
                telemetry.exploration = Some(Exploration::Ppo {
                    mean_policy_log_std: self.mean_log_std(),
                });
                0.0
            }
        };
        (telemetry, explore_std)
    }

    /// Reason holdout evidence from the current weights cannot support model selection.
    #[must_use]
    pub const fn holdout_exclusion_reason(&self) -> Option<&'static str> {
        self.holdout_lineage.exclusion_reason()
    }

    // ---- checkpoints ------------------------------------------------------------------------

    /// The current network with its metadata: the weights of the last installed update. An
    /// imitation update still training is not in it; call [`Self::sync_update`] first to
    /// include it (a final [`Self::validate`] does so too).
    #[must_use]
    pub fn checkpoint(&self) -> Checkpoint {
        let mut checkpoint = Checkpoint::new(
            self.cfg.mode,
            self.cfg.tier,
            OBS_LAYOUT_VERSION,
            self.split.max_tiers,
            self.stats.iteration as u64,
            self.cfg.seed,
            self.net.clone(),
        );
        checkpoint.probe_scale_deg = self
            .cfg
            .label_h_deg
            .or_else(|| self.slots.first().map(|slot| slot.env.max_step_deg()))
            .or(self.cfg.max_step_deg);
        checkpoint
    }

    /// Writes a weight-only export to `path` (temporary file, then rename).
    ///
    /// This inference/warm-start file omits replay and optimizer state. Complete CLI recovery
    /// uses [`Self::save_recovery`] and its transactionally published bundle instead.
    ///
    /// # Errors
    ///
    /// [`RunnerError::Weights`] on IO failure.
    pub fn save_checkpoint(&self, path: &Path) -> Result<(), RunnerError> {
        self.checkpoint().save(path)?;
        Ok(())
    }

    /// Loads a weight-only checkpoint into fresh optimizer, episode and sampling state.
    ///
    /// The source iteration and seed are retained as provenance. The new run's counters and
    /// configured learning-rate schedule start from the beginning.
    ///
    /// # Errors
    ///
    /// Incompatible weights, backend failure or an unavailable training focus.
    pub fn load_checkpoint(&mut self, path: &Path) -> Result<(), RunnerError> {
        let checkpoint = Checkpoint::load(path, OBS_LAYOUT_VERSION)?;
        self.install_checkpoint(checkpoint)
    }

    pub(crate) fn validate_checkpoint(&self, checkpoint: &Checkpoint) -> Result<(), RunnerError> {
        checkpoint.validate_for(self.cfg.mode)?;
        if checkpoint.tier != self.cfg.tier {
            return Err(RunnerError::Data(format!(
                "checkpoint is for model tier {}, the run uses {}",
                checkpoint.tier.code_str(),
                self.cfg.tier.code_str()
            )));
        }
        Ok(())
    }

    pub(crate) fn install_checkpoint(&mut self, checkpoint: Checkpoint) -> Result<(), RunnerError> {
        self.validate_checkpoint(&checkpoint)?;
        let source = WeightSource {
            iteration: checkpoint.iteration,
            seed: checkpoint.seed,
            max_tiers: checkpoint.max_tiers,
            probe_scale_deg: checkpoint.probe_scale_deg,
        };
        let lineage = if self.split.is_shared_smoke_fixture() {
            HoldoutLineage::SharedSmokeFixture
        } else {
            HoldoutLineage::Unverified
        };
        self.replace_model(self.cfg.clone(), checkpoint.network, lineage, Some(source))
    }

    pub(super) fn replace_model(
        &mut self,
        mut cfg: RunConfig,
        net: super::GemstoneSetAttentionNetwork,
        lineage: HoldoutLineage,
        source: Option<WeightSource>,
    ) -> Result<(), RunnerError> {
        let requested_device = cfg.device;
        cfg.device = device_of_label(self.device_label);
        let mut rebuilt = Self::build_from_network(
            cfg,
            self.split.clone(),
            Arc::clone(&self.cancellation),
            net,
            self.execution.clone(),
        )?;
        rebuilt.cfg.device = requested_device;
        rebuilt.focus_entry = self.focus_entry;
        rebuilt.holdout_lineage = lineage;
        rebuilt.weight_source = source;
        rebuilt.rebuild_slots()?;
        if let Some(source) = &rebuilt.weight_source {
            if source.max_tiers != rebuilt.split.max_tiers {
                rebuilt.warnings.push(format!(
                    "Source checkpoint pads to {} tiers. The new run pads to {}.",
                    source.max_tiers, rebuilt.split.max_tiers,
                ));
            }
            if source.seed != rebuilt.cfg.seed {
                rebuilt.warnings.push(format!(
                    "Source checkpoint seed is {}. The new run samples with seed {}.",
                    source.seed, rebuilt.cfg.seed,
                ));
            }
        }
        if let Some(reason) = rebuilt.holdout_lineage.exclusion_reason() {
            rebuilt.warnings.push(reason.into());
        }
        if let Err(error) = self.sync_update() {
            rebuilt.warnings.push(format!(
                "The previous run ended with an update failure: {error}"
            ));
        }
        rebuilt.progress = self.progress.clone();
        rebuilt.progress.set_execution(rebuilt.execution.clone());
        let mut warnings = std::mem::take(&mut self.warnings);
        warnings.append(&mut rebuilt.warnings);
        rebuilt.warnings = warnings;
        *self = rebuilt;
        Ok(())
    }
}

#[cfg(test)]
mod objective_descriptor_tests {
    use pleochroma_ai::training::imitation::IMITATION_OBJECTIVE_REVISION;

    use super::*;
    use crate::runner::tests::fixture_runner_with;

    /// Missed telemetry (Opus triage, 2026-12-17): the reported imitation objective tag must
    /// name the objective's components and its revision, not the pre-5 action-vector objective.
    #[test]
    fn imitation_objective_descriptor_names_components_and_revision() {
        let mut runner = fixture_runner_with(|cfg| {
            cfg.algo = Algorithm::Imitation;
            cfg.workers = 1;
            cfg.rollout_size = 2;
            cfg.label_every = 1;
            cfg.imitation.mini_batch_size = 2;
            cfg.imitation.updates_per_round = 1;
        });
        runner.iterate(&mut || true).unwrap().unwrap();
        runner.sync_update().unwrap();
        assert!(runner.updater.update_count().unwrap() > 0);
        let point = runner.metric_point(0.0);
        let descriptor = point
            .imitation_objective_revision
            .expect("the imitation update reports its objective");
        assert_eq!(
            descriptor,
            format!(
                "component-huber-balanced-action-bounded-direction-rejected-direction-gain-support-gated-v{IMITATION_OBJECTIVE_REVISION}"
            )
        );
        for component in [
            "component-huber",
            "balanced-action",
            "bounded-direction",
            "rejected-direction",
            "gain",
            "support-gated",
        ] {
            assert!(descriptor.contains(component), "{descriptor}");
        }
    }
}
