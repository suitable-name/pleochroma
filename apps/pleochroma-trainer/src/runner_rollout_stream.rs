//! Bounded imitation rollout streams. Policy inference stays on the caller; each slot has one
//! sequential stream, while its staged optical work shares the trainer's bounded CPU pool.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

use pleochroma_ai::{
    env::{EnvExecution, StepRejection},
    model::{GaussianPolicy, Prng},
};

#[path = "runner_rollout_stream_workers.rs"]
mod workers;
use workers::WorkerContext;
#[cfg(test)]
use workers::{build_stream_slot, catch_job};

use super::{
    DatasetSplit, EpisodeSummary, RolloutStats, RunConfig, RunnerError, Slot, TrainingRunner,
    imitation::LabelledSample,
    pool,
    rollout::{MAX_PENDING_WORK, PendingStep, SlotOutcome, step_slot},
    teacher::{advance_phase, labels_at_phase},
    types::LabelSummary,
};

const ACTION_STREAM: u64 = 0x4C55_4E41_5F41_4354;
const RESPAWN_STREAM: u64 = 0x4C55_4E41_5F52_5350;

struct Work {
    slot_index: usize,
    local_step: usize,
    slot: Slot,
    pending: PendingStep,
    #[cfg(test)]
    dispatched_at: Option<Instant>,
}

struct BuildWork {
    slot_index: usize,
    local_step: usize,
    start: usize,
    seed: u64,
    fallback: Slot,
}

enum WorkItem {
    Step(Work),
    Build(BuildWork),
}

impl WorkItem {
    const fn slot_index(&self) -> usize {
        match self {
            Self::Step(work) => work.slot_index,
            Self::Build(work) => work.slot_index,
        }
    }
}

struct Done {
    slot_index: usize,
    local_step: usize,
    slot: Slot,
    pending: PendingStep,
    outcome: SlotOutcome,
    probe_interval: Option<(f32, f32)>,
    #[cfg(test)]
    dispatch_to_worker_secs: Option<f64>,
}

enum DoneItem {
    LostSlot { slot_index: usize, message: String },
    Step(Box<Result<Done, (usize, Slot, String)>>),
    Build(Box<BuildDone>),
}

struct BuildDone {
    slot_index: usize,
    local_step: usize,
    fallback: Slot,
    result: Result<(Slot, Vec<String>), String>,
}

fn restore_owned_slots(
    slots: Vec<Option<Slot>>,
    fatal: Option<&str>,
) -> Result<Vec<Slot>, RunnerError> {
    slots
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            let cause = fatal.unwrap_or("rollout workers did not return every slot");
            RunnerError::Data(format!(
                "{cause}; slot ownership was lost; restore the last committed recovery"
            ))
        })
}

struct LabelFlags {
    eligible: bool,
    attempted: bool,
}

struct OutcomeFlags {
    unchanged: bool,
    closed: bool,
    stalled: bool,
}

struct Record {
    slot_index: usize,
    local_step: usize,
    entry: usize,
    replay_sample: Option<LabelledSample>,
    label: Option<LabelSummary>,
    label_flags: LabelFlags,
    outcome_flags: OutcomeFlags,
    candidate_work: super::types::CandidateWork,
    reward: f32,
    rejection: Option<StepRejection>,
    probe_interval: Option<(f32, f32)>,
    summary: Option<EpisodeSummary>,
}

const fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

const fn stream_rng(
    seed: u64,
    domain: u64,
    iteration: usize,
    slot: usize,
    local_step: usize,
) -> Prng {
    let stream = splitmix64(
        domain
            ^ splitmix64(iteration as u64)
            ^ splitmix64((slot as u64).rotate_left(21))
            ^ splitmix64((local_step as u64).rotate_left(42)),
    );
    Prng::from_stream(seed, stream)
}

fn fixed_quotas(rollout_size: usize, slot_count: usize) -> Vec<usize> {
    (0..slot_count)
        .map(|w| rollout_size / slot_count + usize::from(w < rollout_size % slot_count))
        .collect()
}

fn remaining_quota(quotas: &[usize], completed: &[usize]) -> (usize, usize) {
    quotas
        .iter()
        .zip(completed)
        .fold((0, 0), |(slots, steps), (&quota, &done)| {
            let remaining = quota.saturating_sub(done);
            (slots + usize::from(remaining > 0), steps + remaining)
        })
}

fn coordinator_count(slot_count: usize, rollout_size: usize, cpu_width: usize) -> usize {
    if cpu_width <= 1 {
        1
    } else {
        let cap = rollout_size
            .min(cpu_width.saturating_mul(3))
            .min(MAX_PENDING_WORK);
        let workers = slot_count.min(cap);
        workers.max(1)
    }
}

const fn stream_labelled(every: usize, phase: usize, local_step: usize) -> bool {
    labels_at_phase(every, advance_phase(every, phase, local_step))
}

fn canonical_slot_order<T>(items: &mut [T], key: impl FnMut(&T) -> (usize, usize)) {
    items.sort_by_key(key);
}

fn take_ready_batch(ready: &mut VecDeque<usize>, capacity: usize) -> Vec<usize> {
    let mut batch: Vec<_> = (0..capacity).filter_map(|_| ready.pop_front()).collect();
    batch.sort_unstable();
    batch
}

const fn respawn_seed(rollout_seed: u64, iteration: usize, w: usize, local_step: usize) -> u64 {
    stream_rng(rollout_seed, RESPAWN_STREAM, iteration, w, local_step).next_u64()
}

fn summary(slot: &Slot, optics: super::Optics) -> EpisodeSummary {
    EpisodeSummary {
        entry: slot.entry,
        base_score: slot.env.base_score(),
        final_score: slot.env.current_score(),
        optics,
    }
}

fn merge_probe_intervals(
    raw_intervals: impl IntoIterator<Item = (f32, f32)>,
    max_elapsed: f32,
) -> f32 {
    let mut intervals: Vec<(f32, f32)> = raw_intervals
        .into_iter()
        .filter_map(|(start, end)| {
            let lo = start.clamp(0.0, max_elapsed);
            let hi = end.clamp(lo, max_elapsed);
            (hi > lo).then_some((lo, hi))
        })
        .collect();
    if intervals.is_empty() {
        return 0.0;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut total = 0.0f32;
    let (mut cur_lo, mut cur_hi) = intervals[0];
    for &(lo, hi) in &intervals[1..] {
        if lo <= cur_hi {
            cur_hi = cur_hi.max(hi);
        } else {
            total += cur_hi - cur_lo;
            cur_lo = lo;
            cur_hi = hi;
        }
    }
    (total + (cur_hi - cur_lo)).min(max_elapsed)
}

fn merged_probe_seconds(records: &[Record], max_elapsed: f32) -> f32 {
    merge_probe_intervals(
        records.iter().filter_map(|record| record.probe_interval),
        max_elapsed,
    )
}

fn commit_records(
    runner: &mut TrainingRunner,
    mut records: Vec<Record>,
    rollout: &mut RolloutStats,
    rollout_elapsed: f32,
) -> Result<(), RunnerError> {
    canonical_slot_order(&mut records, |record| {
        (record.slot_index, record.local_step)
    });
    rollout.label_secs = merged_probe_seconds(&records, rollout_elapsed);
    for record in records {
        rollout.record_step_entry(record.entry, &runner.split);
        rollout.record_candidate_work(record.candidate_work, record.label)?;
        rollout.diagnostics.unchanged_proposals += usize::from(record.outcome_flags.unchanged);
        rollout.record_teacher(
            (record.slot_index, record.entry),
            record.label_flags.eligible,
            record.label_flags.attempted,
            record.label,
        );
        if let Some(sample) = record.replay_sample {
            runner.admit_replay_row(sample)?;
            if !runner.aggregate.is_empty() {
                rollout.record_retained_label(record.entry);
            }
        }
        rollout.steps += 1;
        rollout.reward_sum += record.reward;
        rollout.count_rejection(record.rejection);
        if record.slot_index == 0 {
            runner.stats.solid_closed = record.outcome_flags.closed;
        }
        if let Some(summary) = record.summary {
            rollout.diagnostics.stalled_episodes += usize::from(record.outcome_flags.stalled);
            rollout.episodes_improved += usize::from(summary.improvement() > 0.0);
            rollout.finished.push(summary);
        }
    }
    Ok(())
}

type BuildWarnings = Vec<(usize, usize, Vec<String>)>;

struct Coordinator<'a> {
    cfg: &'a RunConfig,
    model: &'a super::BurnSetAttention,
    stats: &'a mut super::RunnerStats,
    progress: &'a super::progress::TrainingProgress,
    execution: Option<&'a Arc<EnvExecution>>,
    max_tiers: usize,
    label_phases: &'a [usize],
    iteration: usize,
    seed: u64,
    worker_count: usize,
    cpu_width: usize,
    tail_started: Option<(Instant, usize)>,
    tail_interval: Option<(Instant, usize, usize)>,
    slots: Vec<Option<Slot>>,
    quotas: Vec<usize>,
    completed: Vec<usize>,
    next_steps: Vec<usize>,
    ready: VecDeque<usize>,
    active: usize,
    records: Vec<Record>,
    warnings: BuildWarnings,
    stopped: bool,
    fatal: Option<String>,
}

impl Coordinator<'_> {
    fn select(&mut self, keep_going: &mut dyn FnMut() -> bool) -> Vec<usize> {
        let count = self.worker_count - self.active;
        let queued = take_ready_batch(&mut self.ready, count);
        let mut selected = Vec::with_capacity(count);
        for slot in queued {
            if !keep_going() {
                self.stopped = true;
                break;
            }
            selected.push(slot);
        }
        selected
    }

    fn submit_ready(
        &mut self,
        selected: &[usize],
        send: &mpsc::SyncSender<WorkItem>,
        keep_going: &mut dyn FnMut() -> bool,
    ) {
        if selected.is_empty() {
            return;
        }
        let started = Instant::now();
        let mut states = Vec::with_capacity(selected.len());
        let mut counts = Vec::with_capacity(selected.len());
        for &index in selected {
            let slot = self.slots[index]
                .as_ref()
                .expect("ready slot owns its environment");
            match slot.obs.try_flatten(self.max_tiers) {
                Ok(state) => states.push(state),
                Err(error) => {
                    self.fatal = Some(error.to_string());
                    return;
                }
            }
            counts.push(slot.obs.tiers.len());
        }
        let (means, profile) = match self.model.forward_means_host_profiled(&states, &counts) {
            Ok(result) => result,
            Err(error) => {
                self.fatal = Some(error.to_string());
                return;
            }
        };
        let diagnostics = &mut self.stats.rollout_scheduling;
        #[cfg(test)]
        super::measurement_instrumentation::policy_batch(profile.real_rows);
        diagnostics.forward_batches += 1;
        diagnostics.real_rows += profile.real_rows;
        diagnostics.padded_rows += profile.padded_rows;
        diagnostics.padded_tiers += profile.padded_tiers;
        diagnostics.validation_ms += profile.validation_ms;
        diagnostics.inference_view_ms += profile.inference_view_ms;
        diagnostics.packing_ms += profile.packing_ms;
        diagnostics.forward_submit_ms += profile.forward_submit_ms;
        diagnostics.readback_ms += profile.readback_ms;
        diagnostics.unpacking_ms += profile.unpacking_ms;
        if means.len() != selected.len() {
            self.fatal = Some("batched inference returned an unexpected row count".into());
            return;
        }
        let secs = started.elapsed().as_secs_f32();
        let millis = secs * 1_000.0;
        self.stats.rollout_forward_ms += millis;
        for ((&index, state), mean) in selected.iter().zip(states).zip(means) {
            if !keep_going() {
                self.stopped = true;
                break;
            }
            let slot = self.slots[index].take().expect("forwarded slot is ready");
            let free = slot.obs.free_tier_mask();
            let local_step = self.next_steps[index];
            let mut rng = stream_rng(self.seed, ACTION_STREAM, self.iteration, index, local_step);
            let raw = super::imitation::explore_raw(&mean, &free, self.cfg.explore_std, &mut rng);
            let max_step = slot.env.max_step_deg();
            let mut action = GaussianPolicy::squash(&raw, max_step);
            super::GemstoneSetAttentionNetwork::project_actions(
                &mut action,
                &slot.obs.tiers,
                slot.obs.global.target_critical_angle_deg,
                max_step,
            );
            let pending = PendingStep {
                free,
                raw,
                log_prob: 0.0,
                value: 0.0,
                action,
                state,
                labelled: stream_labelled(
                    self.cfg.label_every,
                    self.label_phases[index],
                    local_step,
                ),
            };
            match send.send(WorkItem::Step(Work {
                slot_index: index,
                local_step,
                slot,
                pending,
                #[cfg(test)]
                dispatched_at: super::measurement_instrumentation::dispatch_start(),
            })) {
                Ok(()) => {
                    self.active += 1;
                    self.next_steps[index] += 1;
                }
                Err(error) => {
                    if let WorkItem::Step(work) = error.0 {
                        self.slots[index] = Some(work.slot);
                    }
                    self.fatal
                        .get_or_insert_with(|| "rollout worker queue closed".into());
                    break;
                }
            }
        }
    }

    fn finish_step(&mut self, mut done: Done, send: &mpsc::SyncSender<WorkItem>) {
        #[cfg(test)]
        super::measurement_instrumentation::dispatch_wait(done.dispatch_to_worker_secs);
        let SlotOutcome {
            step,
            label,
            fresh_label,
        } = done.outcome;
        done.slot.obs = step.observation;
        done.slot.rejected_steps = if step.info.rejection.is_some() {
            done.slot.rejected_steps.saturating_add(1)
        } else {
            0
        };
        let stalled = !step.terminated
            && !step.truncated
            && self.cfg.max_rejected_steps > 0
            && done.slot.rejected_steps >= self.cfg.max_rejected_steps;
        let ended = step.terminated || step.truncated || stalled;
        let episode_summary = ended.then(|| {
            summary(
                &done.slot,
                super::Optics::from_global(&done.slot.obs.global),
            )
        });
        let entry = done.slot.entry;
        let label_summary = label.as_ref().map(LabelSummary::from);
        let replay_sample = label
            .as_ref()
            .filter(|_| fresh_label)
            .map(|label| {
                LabelledSample::new(done.pending.state, done.pending.free, label)
                    .with_rollout_evidence(&done.pending.raw, step.info.scale.is_some())
            })
            .filter(LabelledSample::has_reusable_supervision);
        self.records.push(Record {
            slot_index: done.slot_index,
            local_step: done.local_step,
            entry,
            replay_sample,
            label: label_summary,
            label_flags: LabelFlags {
                eligible: done.pending.labelled,
                attempted: fresh_label,
            },
            outcome_flags: OutcomeFlags {
                unchanged: step.info.unchanged,
                closed: step.info.is_closed,
                stalled,
            },
            candidate_work: (&step.info).into(),
            reward: step.reward,
            rejection: step.info.rejection,
            probe_interval: done.probe_interval,
            summary: episode_summary,
        });
        self.completed[done.slot_index] += 1;
        self.progress.steps(self.records.len());
        if ended {
            let start = done.slot.position.next_start(self.cfg);
            let job = BuildWork {
                slot_index: done.slot_index,
                local_step: done.local_step,
                start,
                seed: respawn_seed(self.seed, self.iteration, done.slot_index, done.local_step),
                fallback: done.slot,
            };
            if let Err(error) = send.send(WorkItem::Build(job)) {
                if let WorkItem::Build(work) = error.0 {
                    self.slots[work.slot_index] = Some(work.fallback);
                }
                self.fatal
                    .get_or_insert_with(|| "respawn worker queue closed".into());
                return;
            }
            self.active += 1;
        } else {
            self.slots[done.slot_index] = Some(done.slot);
        }
        if !ended && self.completed[done.slot_index] < self.quotas[done.slot_index] {
            self.ready.push_back(done.slot_index);
        }
    }

    fn handle_event(&mut self, event: DoneItem, send: &mpsc::SyncSender<WorkItem>) {
        self.active -= 1;
        match event {
            DoneItem::LostSlot { message, .. } => {
                if let Some(previous) = &mut self.fatal {
                    previous.push_str("; ");
                    previous.push_str(&message);
                } else {
                    self.fatal = Some(message);
                }
            }
            DoneItem::Step(result) => match *result {
                Ok(done) => self.finish_step(done, send),
                Err((index, slot, message)) => {
                    self.slots[index] = Some(slot);
                    self.fatal.get_or_insert(message);
                }
            },
            DoneItem::Build(done) => {
                let BuildDone {
                    slot_index,
                    local_step,
                    fallback,
                    result,
                } = *done;
                match result {
                    Ok((replacement, warnings)) => {
                        if slot_index == 0 {
                            let optics = super::Optics::from_global(&replacement.obs.global);
                            self.stats.baseline = Some(optics);
                            self.stats.current = Some(optics);
                        }
                        self.warnings.push((slot_index, local_step, warnings));
                        self.slots[slot_index] = Some(replacement);
                        if self.completed[slot_index] < self.quotas[slot_index] {
                            self.ready.push_back(slot_index);
                        }
                    }
                    Err(message) => {
                        self.slots[slot_index] = Some(fallback);
                        self.fatal.get_or_insert(message);
                    }
                }
            }
        }
    }

    fn receive_events(
        &mut self,
        receive: &mpsc::Receiver<DoneItem>,
        send: &mpsc::SyncSender<WorkItem>,
    ) -> bool {
        let Ok(first) = receive.recv() else {
            self.fatal.get_or_insert_with(|| {
                "rollout workers stopped before returning all in-flight slots".into()
            });
            return false;
        };
        let mut events = vec![first];
        while let Ok(event) = receive.try_recv() {
            events.push(event);
        }
        events.sort_by_key(|event| match event {
            DoneItem::LostSlot { slot_index, .. } => (*slot_index, usize::MAX, 0usize),
            DoneItem::Step(result) => match &**result {
                Ok(done) => (done.slot_index, done.local_step, 0usize),
                Err((w, _, _)) => (*w, usize::MAX, 0),
            },
            DoneItem::Build(done) => (done.slot_index, done.local_step, 1),
        });
        for event in events {
            self.handle_event(event, send);
            self.track_tail();
        }
        if self
            .execution
            .is_some_and(|execution| execution.check().is_err())
        {
            self.fatal
                .get_or_insert_with(|| "environment execution failed during rollout".into());
        }
        true
    }

    fn track_tail(&mut self) {
        let now = Instant::now();
        let (slots, steps) = remaining_quota(&self.quotas, &self.completed);
        if let Some((previous, previous_slots, previous_records)) = self.tail_interval {
            let buckets = &mut self.stats.rollout_scheduling.tail_by_remaining_slots;
            if let Some(bucket) = buckets
                .iter_mut()
                .find(|bucket| bucket.slots_with_steps_remaining == previous_slots)
            {
                bucket.wall_secs += now.duration_since(previous).as_secs_f64();
                bucket.completed_steps += self.records.len() - previous_records;
            } else {
                buckets.push(crate::stats::RolloutTailBucket {
                    slots_with_steps_remaining: previous_slots,
                    wall_secs: now.duration_since(previous).as_secs_f64(),
                    completed_steps: self.records.len() - previous_records,
                });
            }
            self.tail_interval = Some((now, slots, self.records.len()));
        } else if slots > 0 && slots <= self.cpu_width {
            let diagnostics = &mut self.stats.rollout_scheduling;
            diagnostics.tail_slot_threshold = self.cpu_width;
            diagnostics.tail_start_slots = slots;
            diagnostics.tail_start_steps_remaining = steps;
            self.tail_started = Some((now, self.records.len()));
            self.tail_interval = Some((now, slots, self.records.len()));
        }
    }

    fn drive(
        &mut self,
        receive: &mpsc::Receiver<DoneItem>,
        send: &mpsc::SyncSender<WorkItem>,
        keep_going: &mut dyn FnMut() -> bool,
    ) {
        self.track_tail();
        while self.active > 0 || (!self.ready.is_empty() && !self.stopped && self.fatal.is_none()) {
            if !self.stopped
                && self.fatal.is_none()
                && self.active < self.worker_count
                && !self.ready.is_empty()
            {
                let selected = self.select(keep_going);
                self.submit_ready(&selected, send, keep_going);
            }
            if self.active == 0 {
                continue;
            }
            if !self.receive_events(receive, send) {
                break;
            }
        }
        self.track_tail();
        if let Some((started, records)) = self.tail_started {
            self.stats.rollout_scheduling.tail_secs = started.elapsed().as_secs_f64();
            self.stats.rollout_scheduling.tail_completed_steps = self.records.len() - records;
        }
    }
}

#[path = "runner_rollout_stream_collect.rs"]
mod collect;
pub(super) use collect::collect;

#[cfg(test)]
#[path = "runner_rollout_stream_tests.rs"]
mod tests;
