//! The rollout and the update of one training iteration, for both algorithms.
//!
//! PPO collects round-robin passes because its rollout buffer needs complete on-policy samples.
//! Imitation assigns fixed per-slot quotas once and streams each slot independently, batching
//! policy inference over whichever slots are ready. Both paths share the same per-slot optical
//! continuation stages and drain all work before an iteration boundary:
//!
//! 1. **Batched forward** (serial). The flat observations of the `n` slots go through the
//!    rollout copy of the Burn model in ONE call (`BurnSetAttention::forward_host`), on the
//!    training device. Validation also uses the selected device; checkpoints retain the
//!    portable pure-Rust twin exported after every update.
//! 2. **Sampling** (serial, in slot order, with the runner's own generator, so the random stream
//!    does not depend on anything else): the policy's own draw in PPO mode, the mean plus
//!    exploration noise on the free tiers in imitation mode; then squash and projection.
//! 3. **Probes, labels and steps** (parallel dependencies). Free-tier probes share the CPU
//!    pool. Each slot starts its label and step as soon as its own probes complete; unlabelled
//!    and cache-hit slots are ready immediately. Optical tickets release CPU workers between
//!    preparation and completion, so unrelated work can supply the GPU during a slow probe.
//! 4. **Per-slot continuation** keeps the state unchanged until its label and policy search
//!    complete. Both searches reduce results in canonical order and retain all hard cases.
//! 5. **Commit** in canonical slot/local-step order. PPO ends the return at the episode horizon;
//!    imitation folds labels, replay, metrics and episode summaries after streams drain.
//! 6. **Respawn** on the bounded CPU pool, using the stream's deterministic slot/step seed.
//!
//! Each task writes its own result; RNG streams and canonical commits do not depend on
//! completion order. Adaptive inference batches can still change GPU floating-point
//! reduction order, so bitwise trajectories across thread counts are not guaranteed.
//!
//! The update that follows a rollout lives in `runner_update.rs`: an imitation update trains on
//! the update thread while the next rollout runs, so [`TrainingRunner::iterate`] reports the
//! figures of the update installed during it, which is the one of the previous iteration.

use std::time::Instant;

use pleochroma_ai::{
    env::{ContinuousTierAction, GemstoneObservation, Step, TeacherLabel},
    model::{GaussianPolicy, GemstoneSetAttentionNetwork},
    training::{EpisodeEnd, TrainError, TrainingMetrics, TrajectoryStep},
};

use super::{
    Algorithm, EpisodeSummary, IterationReport, Optics, RolloutStats, RunConfig, RunnerError, Slot,
    TrainingRunner, build_slot,
    imitation::{LabelledSample, explore_raw},
    pool,
    teacher::{advance_phase, labels_at_phase},
};

/// Everything the parallel stepping of a slot needs from the serial sampling.
pub(super) struct PendingStep {
    /// Which real tiers the environment moves.
    pub(super) free: Vec<bool>,
    /// The raw (pre-squash) action that was drawn.
    pub(super) raw: Vec<f32>,
    /// Log-probability of `raw` under the sampling policy (PPO mode only; 0 otherwise).
    pub(super) log_prob: f32,
    /// The critic's value of the state (PPO mode only).
    pub(super) value: f32,
    /// The squashed and projected action the environment is stepped with.
    pub(super) action: ContinuousTierAction,
    /// The flat observation the action was chosen in.
    pub(super) state: Vec<f32>,
    /// Whether this sample gets a finite-difference label (see `labels_pass`).
    pub(super) labelled: bool,
}

#[path = "runner_rollout_stages.rs"]
pub(super) mod stages;
pub(super) use stages::{MAX_PENDING_WORK, step_slot};

/// What the dependency pipeline returns for one slot.
pub(super) struct SlotOutcome {
    pub(super) step: Step<GemstoneObservation>,
    /// The finished label of a flagged slot.
    pub(super) label: Option<TeacherLabel>,
    /// Whether the teacher measured this state in the current pass rather than reusing it.
    pub(super) fresh_label: bool,
}

/// A slot whose episode ended in this pass: where its next episode starts in the train split
/// and the seed it is drawn from (drawn serially, in slot order, so the random stream does not
/// depend on how the respawn is scheduled).
struct Respawn {
    w: usize,
    start: usize,
    seed: u64,
}

/// The probe size of `slot`: the configured one, or the step limit.
fn probe_size(cfg: &RunConfig, slot: &Slot) -> f64 {
    cfg.label_h_deg.unwrap_or_else(|| slot.env.max_step_deg())
}

impl TrainingRunner {
    /// Steps 1 and 2 of a pass: the batched forward over the first `n` slots, then the serial
    /// sampling in slot order. Each logical slot carries its own teacher phase.
    fn prepare_pass(&mut self, n: usize) -> Result<Vec<PendingStep>, RunnerError> {
        let max_tiers = self.split.max_tiers;
        let mut states = Vec::with_capacity(n);
        let mut n_tiers = Vec::with_capacity(n);
        for slot in &self.slots[..n] {
            states.push(slot.obs.try_flatten(max_tiers)?);
            n_tiers.push(slot.obs.tiers.len());
        }
        let forward_started = Instant::now();
        self.progress.phase("device forward", 1);
        let batch = {
            let _task = self.progress.task(format!("batched forward for {n} slots"));
            self.rollout_model.forward_host(&states, &n_tiers)?
        };
        #[cfg(test)]
        super::measurement_instrumentation::policy_batch(n);
        self.stats.rollout_forward_ms = forward_started
            .elapsed()
            .as_secs_f32()
            .mul_add(1_000.0, self.stats.rollout_forward_ms);
        if batch.means.len() != n || batch.log_stds.len() != n || batch.values.len() != n {
            return Err(RunnerError::Train(TrainError::ShapeMismatch(format!(
                "the batched forward returned {} means, {} log-stds and {} values for {n} slots",
                batch.means.len(),
                batch.log_stds.len(),
                batch.values.len()
            ))));
        }
        let rows = batch
            .means
            .into_iter()
            .zip(batch.log_stds)
            .zip(batch.values);
        let mut pending = Vec::with_capacity(n);
        for (w, (state, ((mean, log_std), value))) in states.into_iter().zip(rows).enumerate() {
            let labelled = labels_at_phase(self.cfg.label_every, self.label_phases[w]);
            let policy = GaussianPolicy { mean, log_std };
            pending.push(self.sample_step(w, state, &policy, value, labelled));
        }
        Ok(pending)
    }

    /// Draws, squashes and projects the action of slot `w` from the batched `policy`.
    fn sample_step(
        &mut self,
        w: usize,
        state: Vec<f32>,
        policy: &GaussianPolicy,
        value: f32,
        labelled: bool,
    ) -> PendingStep {
        let slot = &self.slots[w];
        // Pinned and flat tiers never reach the environment: they are neither sampled nor scored.
        let free = slot.obs.free_tier_mask();
        let (raw, log_prob) = match self.cfg.algo {
            Algorithm::Ppo => policy.sample_raw_masked(&mut self.rng, &free),
            Algorithm::Imitation => (
                explore_raw(&policy.mean, &free, self.cfg.explore_std, &mut self.rng),
                0.0,
            ),
        };
        let max_step = slot.env.max_step_deg();
        let mut action = GaussianPolicy::squash(&raw, max_step);
        GemstoneSetAttentionNetwork::project_actions(
            &mut action,
            &slot.obs.tiers,
            slot.obs.global.target_critical_angle_deg,
            max_step,
        );
        PendingStep {
            free,
            raw,
            log_prob,
            value,
            action,
            state,
            labelled,
        }
    }

    /// Steps 3 and 4: each slot is released after its own probes. Probe wall time is measured
    /// apart from the whole pass, although other slots overlap it.
    fn step_pass(
        &mut self,
        pending: &[PendingStep],
        rollout: &mut RolloutStats,
    ) -> Vec<Result<SlotOutcome, RunnerError>> {
        let n = pending.len();
        let probe_sizes: Vec<f64> = self.slots[..n]
            .iter()
            .map(|slot| probe_size(&self.cfg, slot))
            .collect();
        let cached_labels: Vec<Option<TeacherLabel>> = pending
            .iter()
            .zip(&self.slots[..n])
            .zip(&probe_sizes)
            .map(|((pending, slot), &h)| {
                if pending.labelled {
                    slot.label_cache
                        .get(slot.env.current_design(), h, &self.cfg.line_search)
                } else {
                    None
                }
            })
            .collect();
        let fresh_labels: Vec<bool> = pending
            .iter()
            .zip(&cached_labels)
            .map(|(pending, cached)| pending.labelled && cached.is_none())
            .collect();
        let (outcomes, probe_secs) = stages::step_pass(
            &mut self.slots[..n],
            stages::PassContext {
                pending,
                fresh_labels: &fresh_labels,
                probe_sizes: &probe_sizes,
                cached_labels: &cached_labels,
                scales: &self.cfg.line_search,
                progress: &self.progress,
                slot_offset: 0,
                announce_phase: true,
            },
        );
        rollout.label_secs += probe_secs;
        outcomes
    }

    /// The deployed step budget is part of the observation and ends the control task.
    /// Only a rollout cut in the middle of an episode has future value.
    fn push_ppo_step(
        &mut self,
        w: usize,
        pending: PendingStep,
        step: &Step<GemstoneObservation>,
        ended: bool,
    ) {
        let PendingStep {
            free,
            raw,
            log_prob,
            value,
            state,
            ..
        } = pending;
        let end = if ended {
            EpisodeEnd::Terminated
        } else {
            EpisodeEnd::Continue
        };
        self.buffer.push_worker_step(
            w,
            TrajectoryStep {
                observation: state,
                action: raw.iter().map(|&x| f64::from(x)).collect(),
                reward: step.reward,
                value,
                log_prob,
            },
            end,
        );
        self.normalizer
            .track(w, step.reward, self.cfg.ppo.gamma, ended);
        self.n_tiers.push(free.len());
        self.free_masks.push(free);
    }

    /// Step 5 of a pass for slot `w`: the sample goes into the rollout buffer (PPO) or, with its
    /// label, into the aggregate (imitation); statistics; and, when this episode ended, the
    /// [`Respawn`] of the next one (built in step 6).
    fn finish_step(
        &mut self,
        w: usize,
        pending: PendingStep,
        outcome: SlotOutcome,
        rollout: &mut RolloutStats,
    ) -> Result<Option<Respawn>, RunnerError> {
        let SlotOutcome {
            step,
            label,
            fresh_label,
        } = outcome;
        let summary = label.as_ref().map(super::types::LabelSummary::from);
        rollout.record_candidate_work((&step.info).into(), summary)?;
        let mut ended = step.terminated || step.truncated;
        if self.cfg.algo == Algorithm::Imitation {
            let rejected_steps = &mut self.slots[w].rejected_steps;
            *rejected_steps = if step.info.rejection.is_some() {
                rejected_steps.saturating_add(1)
            } else {
                0
            };
            if !ended
                && self.cfg.max_rejected_steps > 0
                && *rejected_steps >= self.cfg.max_rejected_steps
            {
                rollout.diagnostics.stalled_episodes += 1;
                ended = true;
            }
        }
        rollout.diagnostics.unchanged_proposals += usize::from(step.info.unchanged);
        let entry = self.slots[w].entry;
        rollout.record_teacher((w, entry), pending.labelled, fresh_label, summary);
        rollout.record_step_entry(entry, &self.split);
        match self.cfg.algo {
            Algorithm::Imitation => {
                if let Some(label) = &label
                    && fresh_label
                {
                    let sample = LabelledSample::new(pending.state, pending.free, label)
                        .with_rollout_evidence(&pending.raw, step.info.scale.is_some());
                    if sample.has_reusable_supervision() {
                        self.admit_replay_row(sample)?;
                        if !self.aggregate.is_empty() {
                            rollout.record_retained_label(entry);
                        }
                    }
                }
            }
            Algorithm::Ppo => self.push_ppo_step(w, pending, &step, ended),
        }
        self.label_phases[w] = advance_phase(self.cfg.label_every, self.label_phases[w], 1);
        rollout.steps += 1;
        rollout.reward_sum += step.reward;
        rollout.count_rejection(step.info.rejection);

        let optics = Optics::from_global(&step.observation.global);
        if w == 0 {
            self.stats.current = Some(optics);
            self.stats.solid_closed = step.info.is_closed;
        }
        self.slots[w].obs = step.observation;
        Ok(ended.then(|| self.end_episode(w, optics, rollout)))
    }

    /// Records the episode slot `w` just finished and draws the seed of the next one.
    fn end_episode(&mut self, w: usize, optics: Optics, rollout: &mut RolloutStats) -> Respawn {
        let slot = &self.slots[w];
        let summary = EpisodeSummary {
            entry: slot.entry,
            base_score: slot.env.base_score(),
            final_score: slot.env.current_score(),
            optics,
        };
        rollout.episodes_improved += usize::from(summary.improvement() > 0.0);
        rollout.finished.push(summary);
        let start = slot.position.next_start(&self.cfg);
        Respawn {
            w,
            start,
            seed: self.rng.next_u64(),
        }
    }

    /// Step 6 of a pass: the next episodes of the slots that ended, built in parallel and
    /// installed serially in slot order. The designs are chosen serially first (so the set of
    /// skipped entries is read in slot order); a design whose environment fails to build is
    /// skipped exactly as the serial spawn skips it (a hard error in single-stone mode) and its
    /// slot takes the next design.
    fn respawn_slots(&mut self, ended: Vec<Respawn>) -> Result<(), RunnerError> {
        if ended.is_empty() {
            return Ok(());
        }
        let mut chosen = Vec::with_capacity(ended.len());
        for respawn in &ended {
            let (pos, entry) = super::scheduled_entry(
                self.cfg.corpus_mode,
                &self.split.train,
                self.focus_entry,
                respawn.start,
            )?;
            chosen.push((pos, entry, respawn.seed));
        }
        let (cfg, split) = (&self.cfg, &self.split);
        let execution = self.execution.as_ref();
        // The tier count of the design ranks the builds: the biggest start first.
        let costs: Vec<u64> = chosen
            .iter()
            .map(|&(_, entry, _)| split.entries[entry].design.tiers.len() as u64)
            .collect();
        self.progress.phase("respawn", chosen.len());
        let built = pool::run_indexed_ranked(&costs, pool::pass_threads(chosen.len()), |i| {
            let (pos, entry, seed) = chosen[i];
            let _task = self
                .progress
                .task(format!("slot {} entry {entry}", ended[i].w));
            build_slot(cfg, split, pos, entry, seed, execution)
        });
        for (respawn, ((pos, entry, seed), built)) in
            ended.into_iter().zip(chosen.into_iter().zip(built))
        {
            let slot = match built? {
                Ok(slot) => slot,
                Err(error) => self.retry_slot(pos, entry, seed, error)?,
            };
            self.install_slot(respawn.w, slot);
        }
        Ok(())
    }

    /// Collects `rollout_size` steps using the algorithm's deterministic schedule. `keep_going`
    /// is asked before every environment step; when it returns `false` the partial rollout is
    /// discarded (the labelled states it already added to the aggregate stay: a label is exact
    /// for its state) and `None` is returned.
    pub(super) fn collect_rollout(
        &mut self,
        keep_going: &mut dyn FnMut() -> bool,
    ) -> Result<Option<RolloutStats>, RunnerError> {
        if self.slots.len() != self.cfg.effective_workers() {
            return Err(RunnerError::Data(
                "rollout slots and teacher phases are not installed".into(),
            ));
        }
        if self.slots.len() != self.label_phases.len() {
            return Err(RunnerError::Data(
                "rollout slots and teacher phases are not installed".into(),
            ));
        }
        self.clear_rollout();
        if self.cfg.algo == Algorithm::Imitation {
            return super::rollout_stream::collect(self, keep_going);
        }
        let mut rollout = RolloutStats::default();
        while rollout.steps < self.cfg.rollout_size {
            // One round-robin pass: the slots that still fit into the rollout.
            let n = self.slots.len().min(self.cfg.rollout_size - rollout.steps);
            for _ in 0..n {
                if !keep_going() {
                    self.record_drained_rollout(rollout);
                    return Ok(None);
                }
            }
            if let Some(execution) = &self.execution {
                execution.check().map_err(RunnerError::Data)?;
            }
            let rng = self.rng.clone();
            let pending = self.prepare_pass(n)?;
            if !keep_going() {
                self.rng = rng;
                self.record_drained_rollout(rollout);
                return Ok(None);
            }
            if let Some(execution) = &self.execution {
                execution.check().map_err(RunnerError::Data)?;
            }
            let outcomes = self.step_pass(&pending, &mut rollout);
            let mut ended = Vec::new();
            let mut failure = None;
            for (w, (p, outcome)) in pending.into_iter().zip(outcomes).enumerate() {
                match outcome.and_then(|outcome| self.finish_step(w, p, outcome, &mut rollout)) {
                    Ok(respawn) => ended.extend(respawn),
                    Err(error) => {
                        failure.get_or_insert(error);
                    }
                }
            }
            self.progress.steps(rollout.steps);
            self.stats
                .telemetry
                .work(rollout.steps, rollout.accepted, rollout.total_evaluations());
            if let Err(error) = failure
                .map_or_else(|| self.check_rollout_services(), Err)
                .and_then(|()| self.respawn_slots(ended))
            {
                self.record_drained_rollout(rollout);
                return Err(error);
            }
        }
        Ok(Some(rollout))
    }

    pub(super) fn check_rollout_services(&self) -> Result<(), RunnerError> {
        self.check_cancellation()?;
        if let Some(execution) = &self.execution {
            execution.check().map_err(RunnerError::Data)?;
        }
        Ok(())
    }

    /// One iteration: collect a rollout, then update the network (PPO or imitation, as
    /// configured).
    ///
    /// The update is not necessarily the one of this rollout. PPO updates on this rollout and
    /// waits for it. Imitation installs the update of the previous iteration (which trained
    /// while this rollout ran), then starts the update on this rollout's aggregate and returns
    /// without waiting for it: [`IterationReport::update_of_iteration`] says which iteration the
    /// reported update belongs to (`None` when none was installed, as in iteration 0). The
    /// schedule and its determinism contract are in the module docs of `runner_update.rs`.
    ///
    /// Returns `None` when `keep_going` ended the rollout early (nothing was trained; an update
    /// still training is finished and installed first, so the weights are never half applied).
    ///
    /// # Errors
    ///
    /// [`RunnerError`] from the environments, the network or the trainer (an imitation update
    /// all of whose labelled mini-batches diverged included; it surfaces at the wait point after
    /// the iteration the update belongs to, and `net` keeps the weights before it). A failed
    /// iteration can leave episodes half-stepped, so the run then refuses to iterate or save
    /// until [`Self::restore_recovery`] or [`Self::resync_after_failure`] (or a reset or weight
    /// load) makes it consistent again ([`Self::needs_resync`]).
    pub fn iterate(
        &mut self,
        keep_going: &mut dyn FnMut() -> bool,
    ) -> Result<Option<IterationReport>, RunnerError> {
        let started = Instant::now();
        if !self.recovery_safe {
            return Err(RunnerError::Data(
                "a previous iteration failed; restore the last committed recovery or re-synchronise \
                 the run before training"
                    .into(),
            ));
        }
        if self.slots.is_empty() {
            return Err(RunnerError::Data(
                "restore the recovery bundle before training".into(),
            ));
        }
        self.progress
            .begin(self.stats.iteration + 1, self.cfg.rollout_size);
        // Set before entering mutable work, so an unwinding panic is covered too.
        // A normal cancellation drains work and commits consistent observations.
        self.recovery_safe = false;
        self.stats
            .telemetry
            .begin_iteration(self.stats.iteration, started);
        let result = self.iterate_inner(keep_going);
        self.recovery_safe = result.is_ok();
        self.stats
            .telemetry
            .finish_iteration(started, matches!(result, Ok(Some(_))));
        self.progress.finish(match &result {
            Ok(Some(_)) => "iteration complete",
            Ok(None) => "cancelled",
            Err(_) => "failed",
        });
        result
    }

    fn iterate_inner(
        &mut self,
        keep_going: &mut dyn FnMut() -> bool,
    ) -> Result<Option<IterationReport>, RunnerError> {
        use crate::stats::observations::Phase;
        self.stats.rollout_forward_ms = 0.0;
        self.stats.rollout_scheduling = crate::stats::RolloutSchedulingDiagnostics::default();
        let started = Phase::Rollout.start();
        let rollout = self.collect_rollout(keep_going);
        self.stats.telemetry.phase(Phase::Rollout, started);
        let Some(rollout) = rollout? else {
            self.check_cancellation()?;
            self.sync_update()?;
            self.refresh_rollout_model()?;
            return Ok(None);
        };
        if let Err(error) = self.check_cancellation() {
            self.record_drained_rollout(rollout);
            return Err(error);
        }
        if !keep_going() {
            self.record_drained_rollout(rollout);
            self.sync_update()?;
            self.refresh_rollout_model()?;
            return Ok(None);
        }
        // The timing timeline retains the barrier inside the wall span of rollout. The
        // scalar rollout and update-wait figures charge the barrier only to update wait.
        let rollout_secs = started
            .elapsed()
            .saturating_sub(self.updater.replay_wait())
            .as_secs_f32();
        let iteration = self.stats.iteration;
        let update_wait_secs = match self.update_step(iteration, keep_going) {
            Ok(Some(secs)) => secs,
            result => {
                self.record_drained_rollout(rollout);
                return result.map(|_| None);
            }
        };
        let installed = self.installed_update.take();
        let (train, imitation, update_secs, weight_export_secs, update_of_iteration) =
            match installed {
                Some(update) => (
                    update.train,
                    update.imitation,
                    update.secs,
                    update.export_secs,
                    Some(update.iteration),
                ),
                None => (TrainingMetrics::default(), None, 0.0, 0.0, None),
            };

        let steps = rollout.steps;
        self.stats
            .telemetry
            .work(steps, rollout.accepted, rollout.total_evaluations());
        let mean_step_reward = rollout.reward_sum / steps.max(1) as f32;
        let labels_this_round = rollout.labels;
        let oracle_gain_mean = rollout.mean_oracle_gain();
        let label_secs = rollout.label_secs;
        let evaluations_this_round = rollout.total_evaluations();
        let new_best_improvement = self.record_rollout(rollout, &train);
        let stats = &mut self.stats;
        stats.last_imitation = imitation;
        stats.labelled_samples = self.aggregate.len();
        stats.rollout_secs = rollout_secs;
        stats.update_secs = update_secs;
        stats.weight_export_secs = weight_export_secs;
        stats.update_wait_secs = update_wait_secs;
        stats.update_of_iteration = update_of_iteration;
        let packing_ms = imitation.map_or(train.packing_ms, |metrics| metrics.packing_ms);
        let training_host_ms = imitation.map_or(train.update_ms, |metrics| metrics.update_ms);
        Ok(Some(IterationReport {
            diagnostics: stats.diagnostics,
            #[cfg(test)]
            train,
            mean_step_reward,
            steps,
            new_best_improvement,
            accepted_frac: stats.accepted_frac,
            imitation,
            labels_this_round,
            oracle_gain_mean,
            rollout_secs,
            label_secs,
            update_secs,
            packing_ms,
            training_host_ms,
            weight_export_ms: weight_export_secs * 1_000.0,
            rollout_forward_ms: stats.rollout_forward_ms,
            rollout_scheduling: stats.rollout_scheduling.clone(),
            update_wait_secs,
            update_of_iteration,
            evaluations_this_round,
        }))
    }

    /// Folds a finished rollout and its update into the statistics. Returns the episode that set
    /// a new largest score drop, if any.
    fn record_rollout(
        &mut self,
        rollout: RolloutStats,
        train: &TrainingMetrics,
    ) -> Option<EpisodeSummary> {
        let steps = rollout.steps.max(1) as f32;
        let mean_step_reward = rollout.reward_sum / steps;
        let finished = rollout.finished.len();
        let stats = &mut self.stats;
        stats.iteration += 1;
        stats.total_steps += rollout.steps;
        stats.mean_step_reward = if stats.reward_history.is_empty() {
            mean_step_reward
        } else {
            super::REWARD_EMA.mul_add(
                mean_step_reward,
                (1.0 - super::REWARD_EMA) * stats.mean_step_reward,
            )
        };
        stats.reward_history.push_back(mean_step_reward);
        if stats.reward_history.len() > super::REWARD_HISTORY_LEN {
            stats.reward_history.pop_front();
        }
        stats.last_train = train.clone();
        stats.mean_step_reward_raw = mean_step_reward;
        stats.accepted_frac = rollout.accepted as f32 / steps;
        stats.episodes_finished = finished;
        stats.episodes_improved_frac = if finished == 0 {
            0.0
        } else {
            rollout.episodes_improved as f32 / finished as f32
        };
        stats.rej_unsafe = rollout.rej_unsafe;
        stats.rej_unsolvable = rollout.rej_unsolvable;
        stats.rej_not_closed = rollout.rej_not_closed;
        stats.rej_girdle = rollout.rej_girdle;
        stats.rej_manufacturability = rollout.rej_manufacturability;
        stats.rej_not_improved = rollout.rej_not_improved;
        stats.diagnostics = rollout.diagnostics;
        stats.labels_this_round = rollout.labels;
        stats.oracle_gain_mean = rollout.mean_oracle_gain();
        stats.label_secs = rollout.label_secs;
        stats.evaluations_this_round = rollout.total_evaluations();

        self.record_episodes(rollout.finished)
    }

    pub(super) fn record_drained_rollout(&mut self, rollout: RolloutStats) {
        self.stats
            .telemetry
            .work(rollout.steps, rollout.accepted, rollout.total_evaluations());
        self.stats.total_steps += rollout.steps;
        self.stats.labelled_samples = self.aggregate.len();
        let _ = self.record_episodes(rollout.finished);
        self.clear_rollout();
    }

    fn record_episodes(&mut self, episodes: Vec<EpisodeSummary>) -> Option<EpisodeSummary> {
        let stats = &mut self.stats;
        let mut new_best_improvement = None;
        for episode in episodes {
            let improvement = episode.improvement();
            stats.episodes += 1;
            stats.recent_improvements.push_back(improvement);
            if stats.recent_improvements.len() > super::IMPROVEMENT_WINDOW {
                stats.recent_improvements.pop_front();
            }
            // A drop of zero is no record: the first episodes of a run would all "win".
            if improvement > 0.0
                && stats
                    .best_improvement
                    .as_ref()
                    .is_none_or(|b| improvement > b.improvement())
            {
                stats.best_improvement = Some(episode.clone());
                new_best_improvement = Some(episode.clone());
            }
            if stats
                .best
                .as_ref()
                .is_none_or(|b| episode.final_score < b.final_score)
            {
                stats.best = Some(episode);
            }
        }
        new_best_improvement
    }
}

#[cfg(test)]
#[path = "runner_rollout_tests.rs"]
mod tests;
