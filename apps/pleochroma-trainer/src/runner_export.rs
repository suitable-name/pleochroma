//! What leaves the runner: the telemetry records and the checkpoints.

use std::path::Path;

use pleochroma_ai::{
    env::OBS_LAYOUT_VERSION,
    model::{Checkpoint, TrainingMode, bounded_log_std},
};

use super::{
    Algorithm, EpisodeSummary, RunnerError, RunnerStats, TrainingRunner, resumed_schedule,
};
use crate::stats::{IterationMetricPoint, STATS_VERSION, TrainingRunStats, rfc3339_utc_now};

impl TrainingRunner {
    /// The metrics point of the iteration that just finished.
    ///
    /// The loss figures are the imitation update's in imitation mode (the PPO figures are then
    /// zero) and the PPO update's otherwise; `grad_norm` follows the algorithm. `train_cosine`
    /// is the direction cosine of the last imitation update and `None` when none ran;
    /// `val_improvement_oracle` is the cached oracle drop of the last validation.
    #[must_use]
    pub fn metric_point(&self, steps_per_sec: f32) -> IterationMetricPoint {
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
        let optics = s.current.unwrap_or_default();
        let val = s.last_validation.as_ref().filter(|v| v.designs > 0);
        let imitation = last_imitation.unwrap_or_default();
        let log_std = &self.net.log_std_raw;
        let mean_log_std = if log_std.is_empty() {
            0.0
        } else {
            log_std.iter().map(|&raw| bounded_log_std(raw)).sum::<f32>() / log_std.len() as f32
        };
        IterationMetricPoint {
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
            policy_loss: last_train.policy_loss,
            value_loss: last_train.value_loss,
            entropy: last_train.entropy,
            clip_fraction: last_train.clip_fraction,
            approx_kl: last_train.approx_kl,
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
            grad_norm: if last_imitation.is_some() {
                imitation.grad_norm
            } else {
                last_train.grad_norm
            },
            mean_log_std,
            early_stopped: last_train.early_stopped,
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
            imitation_loss: imitation.loss,
            imitation_objective_revision: last_imitation
                .filter(|metrics| metrics.updates > 0 && metrics.objective_revision >= 2)
                .map(|m| format!("balanced-action-vector-v{}", m.objective_revision)),
            sens_mse: imitation.sens_mse,
            train_cosine: last_imitation.filter(|m| m.updates > 0).map(|m| m.cosine),
            action_loss: imitation.action_loss,
            action_samples: imitation.action_samples,
            rejected_action_samples: imitation.rejected_action_samples,
            gain_loss: imitation.gain_loss,
            zero_loss: imitation.zero_loss,
            zero_sens: imitation.zero_sens,
            zero_action: imitation.zero_action,
            zero_gain: imitation.zero_gain,
            skipped_minibatches: imitation.skipped_minibatches,
            labelled_samples: s.labelled_samples,
            component_support: imitation.component_support,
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
            update_secs,
            packing_ms: if last_imitation.is_some() {
                imitation.packing_ms
            } else {
                last_train.packing_ms
            },
            training_host_ms: if last_imitation.is_some() {
                imitation.update_ms
            } else {
                last_train.update_ms
            },
            weight_export_ms: weight_export_secs * 1_000.0,
            rollout_forward_ms: s.rollout_forward_ms,
            rollout_scheduling: s.rollout_scheduling.clone(),
            update_wait_secs: s.update_wait_secs,
            update_of_iteration,
            evaluations_this_round: s.evaluations_this_round,
            workers: self.cfg.workers,
            effective_slots: self.cfg.effective_workers(),
            cpu_pool_threads: super::pool::pool_threads(),
        }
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
        let target_material = if self.cfg.mode == TrainingMode::Optimizer {
            "Sampled source material (optimizer)".to_owned()
        } else if self.cfg.universal_spectrum {
            "Universal Spectrum (n=1.43-2.90)".to_owned()
        } else {
            self.cfg.fixed_target.clone()
        };
        let mut metrics_history = history.to_vec();
        if let Some(last) = metrics_history
            .last_mut()
            .filter(|point| point.iteration == s.iteration)
        {
            *last = self.metric_point(last.steps_per_sec);
        }
        TrainingRunStats {
            version: STATS_VERSION.to_owned(),
            timestamp_rfc3339: rfc3339_utc_now(),
            mode: match self.cfg.mode {
                TrainingMode::Optimizer => "Optimizer".to_owned(),
                TrainingMode::Retarget => "Retarget".to_owned(),
            },
            model_tier: self.cfg.tier.code_str().to_owned(),
            device: self.device_label.to_owned(),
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
            explore_std: self.cfg.explore_std,
            max_rejected_steps: if self.cfg.algo == Algorithm::Imitation {
                self.cfg.max_rejected_steps
            } else {
                0
            },
            max_step_deg: self.max_step_deg(),
            recent_rewards: s.reward_history.iter().copied().collect(),
            metrics_history,
            event_logs: event_logs.to_vec(),
        }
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

    /// Loads a weight-only checkpoint into this run and continues its counters.
    ///
    /// This is not complete recovery ([`Self::restore_recovery`]) or a fresh warm start
    /// ([`Self::warm_start_checkpoint`]). It refuses a different mode, tier or observation
    /// layout. The iteration counter continues from the checkpoint. A PPO run also continues
    /// the learning-rate schedule position (a linear schedule is read as the steps still to run,
    /// so its end moves out by the steps already done); the Adam moments and the reward scale
    /// start over (the scale is re-estimated from the first rollout of the resumed run). An
    /// imitation run keeps its schedule as configured: the number of optimizer steps a round
    /// takes depends on the size of the aggregate, which is not saved. The run statistics
    /// (episodes, best score, validation) start over too, because they describe the replaced
    /// model, and the environments are rebuilt so that no episode mixes the two models. A
    /// differing `max_tiers` or seed is raised as a warning.
    ///
    /// Loading weights also re-synchronises a failed run ([`Self::needs_resync`]): both trainers
    /// take the loaded weights, a failed update in flight is dropped with a warning, and once the
    /// environments rebuild the run is trainable again. Should they not rebuild, the weights are
    /// loaded but the run stays failed (the failed iteration's episodes cannot continue).
    ///
    /// # Errors
    ///
    /// [`RunnerError`] for any mismatch or an unreadable file; nothing changes then.
    pub fn load_checkpoint(&mut self, path: &Path) -> Result<(), RunnerError> {
        let checkpoint = Checkpoint::load(path, OBS_LAYOUT_VERSION)?;
        checkpoint.ensure_mode(self.cfg.mode)?;
        if checkpoint.tier != self.cfg.tier {
            return Err(RunnerError::Data(format!(
                "checkpoint is for model tier {}, the run uses {}",
                checkpoint.tier.code_str(),
                self.cfg.tier.code_str()
            )));
        }
        // The update in flight trains the weights that are about to be replaced: let it finish
        // so the load is the last word on the trainer. In a failed run the update thread is
        // reloaded below anyway, so an update that fails now is only reported.
        let failed = !self.recovery_safe;
        if failed {
            if let Err(error) = self.sync_update() {
                self.warnings.push(format!(
                    "the update in flight failed and was discarded: {error}"
                ));
            }
        } else {
            self.sync_update()?;
        }
        self.updater.load_weights(checkpoint.network.clone())?;
        self.net = checkpoint.network;
        self.refresh_rollout_model()?;
        self.installed_update = None;
        let iteration = usize::try_from(checkpoint.iteration).unwrap_or(usize::MAX);
        // The statistics belong to the model: the previous model's episodes, best score, reward
        // history and validation are dropped. The displayed stone's optics describe the live
        // environments, not the model, so they stay.
        self.stats = RunnerStats {
            iteration,
            baseline: self.stats.baseline,
            current: self.stats.current,
            solid_closed: self.stats.solid_closed,
            ..RunnerStats::new()
        };
        // Fresh environments, so no episode mixes the previous weights with the loaded ones. The
        // rebuild is transactional: on failure the old slots stay usable and only a warning is
        // raised, because the cause is unrelated to the checkpoint. The episodes of a failed
        // iteration may be half-stepped, so a failed run becomes trainable only after a rebuild.
        match self.rebuild_slots() {
            Ok(()) => self.recovery_safe = true,
            Err(e) if failed => {
                self.clear_rollout();
                self.warnings.push(format!(
                    "environments could not be rebuilt after loading weights ({e}); the failed \
                     iteration's episodes cannot continue, so training stays blocked until the \
                     environments rebuild (start or reset again)"
                ));
            }
            Err(e) => self.warnings.push(format!(
                "environments could not be rebuilt after loading weights ({e}); the current \
                 episodes finish under the loaded model"
            )),
        }
        // The reward scale is not part of a checkpoint: the resumed run re-estimates it from its
        // own first rollout. The rebuild above resets it too; this covers the failed rebuild.
        self.normalizer.reset();
        if self.cfg.algo == Algorithm::Ppo {
            self.resume_ppo_schedule(iteration);
        }
        if checkpoint.max_tiers != self.split.max_tiers {
            self.warnings.push(format!(
                "checkpoint was trained with a {}-tier layout, this run pads to {}",
                checkpoint.max_tiers, self.split.max_tiers
            ));
        }
        if checkpoint.seed != self.cfg.seed {
            self.warnings.push(format!(
                "checkpoint seed {} differs from the run seed {}; sampling and shuffling \
                 continue from the run seed",
                checkpoint.seed, self.cfg.seed
            ));
        }
        Ok(())
    }

    /// The learning-rate schedule of a resumed PPO run continues where the checkpointed run
    /// stopped: one optimizer step per mini-batch, `epochs_per_batch` passes per iteration (an
    /// upper bound when the KL stop ended epochs early). A linear schedule counts the steps
    /// still to run, so its end moves out by the steps done; otherwise the resumed run would
    /// start at (or past) the end of the decay.
    fn resume_ppo_schedule(&mut self, iteration: usize) {
        let mini_batches = self
            .cfg
            .rollout_size
            .div_ceil(self.cfg.ppo.mini_batch_size.max(1));
        let steps = (iteration as u64)
            .saturating_mul(self.cfg.ppo.epochs_per_batch as u64)
            .saturating_mul(mini_batches as u64);
        self.updater.set_update_count(steps);
        let schedule = resumed_schedule(self.cfg.ppo.lr_schedule, steps);
        self.cfg.ppo.lr_schedule = schedule;
        self.updater.set_ppo_config(self.cfg.ppo.clone());
    }
}
