//! Logical imitation mini-batches and their single optimizer transaction.

#[cfg(test)]
use super::{
    ActionLabels, Device, ImitationRowData, LabelTensors, LrSchedule, MOBILITY_INDEX, NORM_SQ_EPS,
    RowRef, RowSupport, draw_minibatch,
};
use super::{
    BurnTrainer, GradientsAccumulator, GradientsParams, IMITATION_OBJECTIVE_REVISION,
    ImitationBatch, ImitationConfig, ImitationMemoryDiagnostics, ImitationMemorySample,
    ImitationMetrics, ImitationReplay, ImitationRows, ImitationStageDiagnostics, Instant,
    LossSupport, LossTerms, MinibatchOutcome, N_COMPONENTS, PREPARED_ROUND_BUDGET_BYTES,
    PackedImitation, Prng, ReplaySummary, RoundStats, SlicePlan, Tensor, TrainError, UpdateStats,
    clip_global_grad_norm, count_action_samples, count_component_support, count_labelled_tiers,
    effective_learning_rate, host_vec, imitation_terms, pack_action_support, sync_slice,
    zero_baseline_terms,
};
use crate::training::burn_model::BurnSetAttention;

#[path = "imitation_sampling.rs"]
mod sampling;
use sampling::{BoundedOrder, Selection};

fn round_metrics(
    batch: &dyn ImitationRows,
    selected: Selection,
    mut sum: RoundStats,
    round_started: Instant,
) -> Result<ImitationMetrics, TrainError> {
    let updates = sum.updates;
    if updates == 0 && sum.skipped_minibatches > 0 {
        return Err(TrainError::NonFinite(format!(
            "all {} labelled imitation mini-batches had a non-finite loss or gradient norm; \
             no optimizer step was taken",
            sum.skipped_minibatches
        )));
    }
    let (mut action_samples, mut rejected_action_samples, mut labelled_tiers) = (0, 0, 0);
    let mut component_support = [0; N_COMPONENTS];
    selected.visit(batch.len(), |index| {
        let row = [index];
        action_samples += count_action_samples(batch, &row);
        rejected_action_samples += usize::from(batch.support(index).rejected_direction);
        labelled_tiers += count_labelled_tiers(batch, &row);
        for (total, count) in component_support
            .iter_mut()
            .zip(count_component_support(batch, &row))
        {
            *total += count;
        }
    });
    let denom = updates.max(1) as f64;
    let elapsed = round_started.elapsed().as_secs_f32().max(f32::MIN_POSITIVE);
    sum.stages.applied_rows_per_second = sum.stages.applied_rows as f32 / elapsed;
    sum.stages.applied_updates_per_second = updates as f32 / elapsed;
    sum.stages.memory.finish();
    Ok(ImitationMetrics {
        loss: (sum.totals.loss / denom) as f32,
        sens_mse: (sum.totals.sens_mse / denom) as f32,
        cosine: (sum.totals.cosine / denom) as f32,
        action_loss: (sum.totals.action_loss / denom) as f32,
        action_samples,
        applied_action_samples: sum.applied_action_samples,
        rejected_action_samples,
        gain_loss: (sum.totals.gain_loss / denom) as f32,
        zero_loss: (sum.totals.zero_loss / denom) as f32,
        zero_sens: (sum.totals.zero_sens / denom) as f32,
        zero_action: (sum.totals.zero_action / denom) as f32,
        zero_gain: (sum.totals.zero_gain / denom) as f32,
        grad_norm: (sum.totals.grad_norm / denom) as f32,
        labelled_tiers,
        component_support,
        updates,
        attempted_minibatches: sum.attempted_minibatches,
        unsupported_minibatches: sum.unsupported_minibatches,
        skipped_minibatches: sum.skipped_minibatches,
        packing_ms: sum.packing_ms,
        update_ms: sum.update_ms,
        stages: sum.stages,
        objective_revision: if updates > 0 {
            IMITATION_OBJECTIVE_REVISION
        } else {
            0
        },
    })
}

enum PendingBatch {
    Ready(UpdateStats, GradientsParams),
    Unlabelled,
    NonFinite,
}

fn elapsed_ms(start: Instant) -> f32 {
    start.elapsed().as_secs_f32() * 1000.0
}

fn read_slice_statistics(
    loss: &LossTerms,
    zero: LossTerms,
) -> Result<Option<UpdateStats>, TrainError> {
    let figures = host_vec(Tensor::cat(
        vec![
            loss.total.clone(),
            loss.sens_mse.clone(),
            loss.cosine.clone(),
            loss.action_loss.clone(),
            loss.gain_loss.clone(),
            zero.total,
            zero.sens_mse,
            zero.action_loss,
            zero.gain_loss,
        ],
        0,
    ))?;
    let figures = <[f32; 9]>::try_from(figures).map_err(|got| {
        TrainError::Tensor(format!(
            "expected nine imitation loss statistics, got {}",
            got.len()
        ))
    })?;
    if !figures.iter().all(|value| value.is_finite()) {
        return Ok(None);
    }
    let [
        loss,
        sens_mse,
        cosine,
        action_loss,
        gain_loss,
        zero_loss,
        zero_sens,
        zero_action,
        zero_gain,
    ] = figures.map(f64::from);
    Ok(Some(UpdateStats {
        loss,
        sens_mse,
        cosine,
        action_loss,
        gain_loss,
        zero_loss,
        zero_sens,
        zero_action,
        zero_gain,
        ..UpdateStats::default()
    }))
}

impl BurnTrainer {
    pub(super) fn logical_support(
        &self,
        batch: &dyn ImitationRows,
        idx: &[usize],
        plan: SlicePlan,
        stages: &mut ImitationStageDiagnostics,
    ) -> Result<LossSupport, TrainError> {
        let start = Instant::now();
        let (mut support, has_actions) = LossSupport::count_host(batch, idx);
        if has_actions {
            for (rows, shape) in plan.slices(idx) {
                let action = pack_action_support(batch, rows, shape, &self.device);
                support.include_device_actions(&action, rows.len())?;
                drop(action);
                sync_slice(&self.device)?;
                let action_bytes = shape.rows * (2 * shape.tiers + 1) * shape.source_element_bytes;
                stages.max_source_tensor_bytes = stages.max_source_tensor_bytes.max(action_bytes);
            }
        }
        stages.support_ms += elapsed_ms(start);
        Ok(support)
    }

    fn slice_gradients(
        &self,
        packed: PackedImitation,
        config: &ImitationConfig,
        support: Option<LossSupport>,
        stages: &mut ImitationStageDiagnostics,
        input_memory: ImitationMemorySample,
    ) -> Result<Option<(UpdateStats, GradientsParams)>, TrainError> {
        let forward = Instant::now();
        let out = self
            .model
            .forward(packed.tiers, packed.globals, packed.mask);
        let terms = imitation_terms(out, packed.labels.clone(), config, support);
        let zero = zero_baseline_terms(&packed.labels, config, support);
        stages.forward_loss_submit_ms += elapsed_ms(forward);
        let readback = Instant::now();
        let stats = read_slice_statistics(&terms, zero)?;
        stages.loss_readback_ms += elapsed_ms(readback);
        let forward_memory = stages
            .memory
            .sample(|m| &mut m.forward_live, &self.device)?;
        stages
            .memory
            .observe_forward_growth(input_memory, forward_memory);
        stats
            .map(|stats| {
                let backward = Instant::now();
                let grads = GradientsParams::from_grads(terms.total.backward(), &self.model);
                stages.backward_optimizer_ms += elapsed_ms(backward);
                Ok((stats, grads))
            })
            .transpose()
    }

    fn pending_imitation_batch(
        &self,
        batch: &dyn ImitationRows,
        idx: &[usize],
        config: &ImitationConfig,
        plan: SlicePlan,
        round: &mut RoundStats,
        mut after_slice: impl FnMut(usize) -> Result<(), TrainError>,
    ) -> Result<PendingBatch, TrainError> {
        let split = plan.is_split(idx.len());
        let local_supported = !split
            && idx
                .iter()
                .any(|&row| batch.support(row).unambiguous_active(config));
        let support = if local_supported {
            None
        } else {
            let support = self.logical_support(batch, idx, plan, &mut round.stages)?;
            if !support.active(config) {
                return Ok(PendingBatch::Unlabelled);
            }
            split.then_some(support)
        };

        let mut stats = UpdateStats::default();
        let mut gradients = GradientsAccumulator::<BurnSetAttention>::new();
        for (number, (rows, shape)) in plan.slices(idx).enumerate() {
            let packing = Instant::now();
            let packed = self.pack_imitation_slice(batch, rows, shape);
            round.packing_ms += elapsed_ms(packing);
            round.stages.prepared_windows += 1;
            round.stages.max_prepared_rows = round.stages.max_prepared_rows.max(shape.rows);
            round.stages.max_padded_tiers = round.stages.max_padded_tiers.max(shape.tiers);
            round.stages.max_source_tensor_bytes =
                round.stages.max_source_tensor_bytes.max(shape.source_bytes);
            round.stages.attention_pairs_per_head +=
                shape.rows as u64 * (shape.tiers as u64 + 1).pow(2);
            let input_memory = round
                .stages
                .memory
                .sample(|m| &mut m.input_live, &self.device)?;
            let contribution =
                self.slice_gradients(packed, config, support, &mut round.stages, input_memory)?;
            if let Some((part, grads)) = contribution {
                stats.add(part);
                round
                    .stages
                    .memory
                    .observe_gradient_payload(&self.model, &grads);
                gradients.accumulate(&self.model, grads);
            } else {
                sync_slice(&self.device)?;
                return Ok(PendingBatch::NonFinite);
            }
            // Source handles have gone out of scope. Drain lazy work and transfers before
            // starting another upload so two source slices cannot coexist.
            sync_slice(&self.device)?;
            round
                .stages
                .memory
                .sample(|m| &mut m.gradient_live, &self.device)?;
            after_slice(number)?;
        }
        if !stats.reportable() {
            return Ok(PendingBatch::NonFinite);
        }
        Ok(PendingBatch::Ready(stats, gradients.grads()))
    }

    fn finish_imitation_batch(
        &mut self,
        pending: PendingBatch,
        config: &ImitationConfig,
        stages: &mut ImitationStageDiagnostics,
    ) -> Result<MinibatchOutcome, TrainError> {
        let (mut stats, grads) = match pending {
            PendingBatch::Ready(stats, grads) => (stats, grads),
            PendingBatch::Unlabelled => return Ok(MinibatchOutcome::Unlabelled),
            PendingBatch::NonFinite => return Ok(MinibatchOutcome::NonFinite),
        };
        let next_update = self.next_update_count()?;
        let started = Instant::now();
        let (grads, grad_norm) =
            match clip_global_grad_norm(grads, &self.model, config.max_grad_norm) {
                Ok(clipped) => clipped,
                Err(TrainError::NonFinite(_)) => return Ok(MinibatchOutcome::NonFinite),
                Err(error) => return Err(error),
            };
        let lr = effective_learning_rate(
            config.learning_rate,
            config.lr_schedule,
            config.lr_floor,
            self.schedule_position(),
        );
        let mut optimizer = self.optimizer.clone();
        let model = optimizer.step(f64::from(lr), self.model.clone(), grads);
        // Keep the published model and its moment tensors alive until the candidate Adam work
        // completes. A late device error leaves all three parts of the old state in place.
        sync_slice(&self.device)?;
        stages.memory.sample(|m| &mut m.after_adam, &self.device)?;
        self.model = model;
        self.optimizer = optimizer;
        self.updates = next_update;
        stages.backward_optimizer_ms += elapsed_ms(started);
        stats.grad_norm = f64::from(grad_norm);
        Ok(MinibatchOutcome::Stepped(stats))
    }

    #[cfg(test)]
    pub(super) fn reference_update(
        &mut self,
        packed: PackedImitation,
        config: &ImitationConfig,
    ) -> Result<MinibatchOutcome, TrainError> {
        let mut stages = ImitationStageDiagnostics::default();
        let pending = self
            .slice_gradients(
                packed,
                config,
                None,
                &mut stages,
                ImitationMemorySample::default(),
            )?
            .map_or(PendingBatch::NonFinite, |(stats, grads)| {
                PendingBatch::Ready(stats, grads)
            });
        self.finish_imitation_batch(pending, config, &mut stages)
    }

    fn train_logical_minibatch(
        &mut self,
        batch: &dyn ImitationRows,
        rows: &[usize],
        config: &ImitationConfig,
        budget: usize,
        selected: &mut Selection,
        round: &mut RoundStats,
    ) -> Result<(), TrainError> {
        let start = Instant::now();
        let packing_before = round.packing_ms;
        let plan = self.imitation_plan(batch, rows, budget)?;
        round.attempted_minibatches += 1;
        round.stages.max_minibatch_rows = round.stages.max_minibatch_rows.max(rows.len());
        selected.include(rows);
        let pending = self.pending_imitation_batch(batch, rows, config, plan, round, |_| Ok(()))?;
        match self.finish_imitation_batch(pending, config, &mut round.stages)? {
            MinibatchOutcome::Stepped(stats) => {
                round.totals.add(stats);
                round.updates += 1;
                round.stages.applied_rows += rows.len();
                if config.action_coeff > 0.0 {
                    round.applied_action_samples += count_action_samples(batch, rows);
                }
            }
            MinibatchOutcome::Unlabelled => round.unsupported_minibatches += 1,
            MinibatchOutcome::NonFinite => round.skipped_minibatches += 1,
        }
        round.update_ms += (elapsed_ms(start) - (round.packing_ms - packing_before)).max(0.0);
        Ok(())
    }

    /// Train over logical mini-batches using one bounded source upload at a time.
    ///
    /// Each logical mini-batch keeps its draw order and uses one gradient clip and Adam step.
    /// Steps without supervision for an enabled term are recorded as unsupported. A non-finite
    /// logical mini-batch is skipped and counted in [`ImitationMetrics::skipped_minibatches`].
    ///
    /// # Errors
    ///
    /// Returns configuration, input validation or impossible source-shape errors before training.
    /// Returns [`TrainError::NonFinite`] when every supported mini-batch had a non-finite loss or
    /// gradient norm. A device error leaves the current logical batch unapplied and preserves
    /// earlier successfully applied batches.
    pub fn train_imitation_epochs(
        &mut self,
        batch: &ImitationBatch<'_>,
        config: &ImitationConfig,
    ) -> Result<ImitationMetrics, TrainError> {
        self.train_imitation_with_budget(batch, config, PREPARED_ROUND_BUDGET_BYTES)
    }

    pub(super) fn train_imitation_with_budget(
        &mut self,
        batch: &ImitationBatch<'_>,
        config: &ImitationConfig,
        budget: usize,
    ) -> Result<ImitationMetrics, TrainError> {
        self.train_imitation_measured(
            batch,
            config,
            budget,
            &ImitationMemoryDiagnostics::requested(),
        )
    }

    fn train_imitation_measured(
        &mut self,
        batch: &ImitationBatch<'_>,
        config: &ImitationConfig,
        budget: usize,
        memory: &ImitationMemoryDiagnostics,
    ) -> Result<ImitationMetrics, TrainError> {
        let round_started = Instant::now();
        config.validate()?;
        batch.validate(self.model.d_global, self.model.d_tier, self.max_tiers)?;
        self.train_imitation_rows(batch, config, budget, memory, round_started, None)
    }

    /// Trains on a frozen replay ordered by its queue or an explicit selection.
    ///
    /// The replay checks every row on admission and owns its fixed layout and objective identity.
    ///
    /// # Errors
    ///
    /// Returns an error for an incompatible replay, an out-of-range index, an invalid
    /// configuration or any of the same optimizer and device errors as the public batch path.
    pub fn train_imitation_replay(
        &mut self,
        replay: &ImitationReplay,
        selection: Option<&[usize]>,
        config: &ImitationConfig,
    ) -> Result<ImitationMetrics, TrainError> {
        let round_started = Instant::now();
        config.validate()?;
        replay.check_model(self)?;
        let (view, summary) = replay.view(selection)?;
        self.train_imitation_rows(
            &view,
            config,
            PREPARED_ROUND_BUDGET_BYTES,
            &ImitationMemoryDiagnostics::requested(),
            round_started,
            Some(summary),
        )
    }

    fn train_imitation_rows(
        &mut self,
        batch: &dyn ImitationRows,
        config: &ImitationConfig,
        budget: usize,
        memory: &ImitationMemoryDiagnostics,
        round_started: Instant,
        summary: Option<ReplaySummary>,
    ) -> Result<ImitationMetrics, TrainError> {
        let rows = batch.len();
        if rows == 0 {
            return Ok(ImitationMetrics::default());
        }
        let max_tiers = summary.map_or_else(
            || (0..rows).map(|row| batch.row(row).tiers).max().unwrap_or(1),
            |summary| summary.max_tiers,
        );
        let width = super::super::burn_model_host::tier_bucket(max_tiers, self.max_tiers);
        self.imitation_plan_at_width(width, budget)?;
        let mb_size = config.mini_batch_size.min(rows);
        if config.updates_per_round == 0
            && rows
                .div_ceil(mb_size)
                .checked_mul(config.epochs_per_round)
                .is_none()
        {
            return Err(TrainError::InvalidConfig(
                "imitation mini-batch count overflow".into(),
            ));
        }
        // Keep the all-unsupported no-draw gate. Device reductions still decide each
        // logical minibatch's exact support, including near the action norm boundary.
        if !summary.map_or_else(
            || (0..rows).any(|row| batch.support(row).has_host_supervision(config)),
            |summary| summary.active(config),
        ) {
            return Ok(ImitationMetrics::default());
        }
        let mut round = RoundStats::default();
        round.stages.validation_ms = elapsed_ms(round_started);
        round.stages.memory = *memory;
        round
            .stages
            .memory
            .sample(|m| &mut m.before_slices, &self.device)?;
        let selected = if config.updates_per_round == 0 {
            let mut selected = Selection::All;
            let mut order: Vec<usize> = (0..rows).collect();
            for _ in 0..config.epochs_per_round {
                self.shuffle.shuffle(&mut order);
                for rows in order.chunks(mb_size) {
                    self.train_logical_minibatch(
                        batch,
                        rows,
                        config,
                        budget,
                        &mut selected,
                        &mut round,
                    )?;
                }
            }
            selected
        } else {
            let (mut order, mut selected) =
                BoundedOrder::new(rows, mb_size, config.updates_per_round);
            for _ in 0..config.updates_per_round {
                let rows = order.draw(&mut self.shuffle, mb_size);
                self.train_logical_minibatch(
                    batch,
                    rows,
                    config,
                    budget,
                    &mut selected,
                    &mut round,
                )?;
            }
            selected
        };
        round_metrics(batch, selected, round, round_started)
    }
}

#[cfg(test)]
#[path = "imitation_stream_tests.rs"]
mod stream_tests;
