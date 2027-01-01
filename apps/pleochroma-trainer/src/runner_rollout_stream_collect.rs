//! Own the thread scope and return every drained slot to the runner.

use super::{
    Arc, BuildWarnings, Coordinator, DoneItem, Instant, MAX_PENDING_WORK, Mutex, Record,
    RolloutStats, RunnerError, TrainingRunner, WorkItem, WorkerContext, advance_phase,
    commit_records, coordinator_count, fixed_quotas, mpsc, pool, restore_owned_slots,
};
use crate::runner::Optics;
use std::thread;

fn run_coordinators(
    worker: &WorkerContext<'_>,
    coordinator: &mut Coordinator<'_>,
    keep_going: &mut dyn FnMut() -> bool,
) {
    let worker_count = coordinator.worker_count;
    thread::scope(|scope| {
        let (send, receive_work) = mpsc::sync_channel::<WorkItem>(worker_count);
        let receive_work = Arc::new(Mutex::new(receive_work));
        let (done, receive_done) = mpsc::channel::<DoneItem>();
        for _ in 0..worker_count {
            let receiver = Arc::clone(&receive_work);
            let sender = done.clone();
            scope.spawn(move || worker.run(&receiver, &sender));
        }
        drop(done);
        coordinator.drive(&receive_done, &send, keep_going);
    });
}

fn record_stream_progress(
    runner: &mut TrainingRunner,
    completed: Vec<usize>,
    records: &[Record],
    capacity_bytes: usize,
    mut warnings: BuildWarnings,
) {
    warnings.sort_by_key(|(slot, local_step, _)| (*slot, *local_step));
    runner
        .warnings
        .extend(warnings.into_iter().flat_map(|(_, _, warnings)| warnings));
    for (phase, steps) in runner.label_phases.iter_mut().zip(completed) {
        *phase = advance_phase(runner.cfg.label_every, *phase, steps);
    }
    let replay_payload = records
        .iter()
        .filter_map(|record| record.replay_sample.as_ref())
        .map(super::super::imitation::LabelledSample::payload_bytes)
        .sum::<usize>();
    runner
        .aggregate
        .observe_rollout_staging(capacity_bytes + replay_payload);
}

/// Collect imitation with fixed round-robin quotas and independent deterministic slot streams.
pub(in crate::runner) fn collect(
    runner: &mut TrainingRunner,
    keep_going: &mut dyn FnMut() -> bool,
) -> Result<Option<RolloutStats>, RunnerError> {
    let slot_count = runner.slots.len();
    if slot_count == 0 {
        return Err(RunnerError::Data("rollout has no environment slots".into()));
    }
    let cpu_width = pool::pool_threads();
    let worker_count = coordinator_count(slot_count, runner.cfg.rollout_size, cpu_width);
    let quotas = fixed_quotas(runner.cfg.rollout_size, slot_count);
    let started = Instant::now();
    let mut next_rng = runner.rng.clone();
    let seed = next_rng.next_u64();
    let iteration = runner.stats.iteration;
    runner.progress.phase("streaming imitation rollout", 0);
    let worker = WorkerContext {
        cfg: runner.cfg.clone(),
        split: &runner.split,
        execution: runner.execution.clone(),
        progress: runner.progress.clone(),
        budget: Arc::new(pool::PendingBudget::new(MAX_PENDING_WORK)),
        focus_entry: runner.focus_entry,
        cpu_width,
        started,
    };
    let mut coordinator = Coordinator {
        cfg: &worker.cfg,
        model: &runner.rollout_model,
        stats: &mut runner.stats,
        progress: &worker.progress,
        execution: worker.execution.as_ref(),
        max_tiers: worker.split.max_tiers,
        label_phases: &runner.label_phases,
        iteration,
        seed,
        worker_count,
        cpu_width,
        tail_started: None,
        tail_interval: None,
        slots: std::mem::take(&mut runner.slots)
            .into_iter()
            .map(Some)
            .collect(),
        ready: (0..slot_count).filter(|&w| quotas[w] > 0).collect(),
        quotas,
        completed: vec![0; slot_count],
        next_steps: vec![0; slot_count],
        active: 0,
        records: Vec::with_capacity(worker.cfg.rollout_size),
        warnings: Vec::new(),
        stopped: false,
        fatal: None,
    };
    run_coordinators(&worker, &mut coordinator, keep_going);
    let Coordinator {
        slots,
        completed,
        records,
        warnings,
        stopped,
        fatal,
        ..
    } = coordinator;
    let restored = restore_owned_slots(slots, fatal.as_deref());
    if !records.is_empty() {
        runner.rng = next_rng;
    }
    let capacity_bytes = records.capacity() * size_of::<Record>();
    record_stream_progress(runner, completed, &records, capacity_bytes, warnings);
    let mut rollout = RolloutStats::default();
    let committed = commit_records(
        runner,
        records,
        &mut rollout,
        started.elapsed().as_secs_f32(),
    );
    let installed = restored.map(|slots| {
        runner.stats.current = slots
            .first()
            .map(|slot| Optics::from_global(&slot.obs.global));
        runner.slots = slots;
    });
    if let Err(error) = installed.and(committed) {
        runner.record_drained_rollout(rollout);
        return Err(error);
    }
    if let Some(error) = fatal {
        runner.record_drained_rollout(rollout);
        return Err(RunnerError::Data(error));
    }
    if let Err(error) = runner.check_rollout_services() {
        runner.record_drained_rollout(rollout);
        return Err(error);
    }
    if stopped {
        runner.record_drained_rollout(rollout);
        return Ok(None);
    }
    Ok(Some(rollout))
}
