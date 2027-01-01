//! CPU jobs, ownership recovery after panic, and environment recycling for rollout streams.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

use pleochroma_ai::env::EnvExecution;

use super::{
    BuildDone, BuildWork, DatasetSplit, Done, DoneItem, MAX_PENDING_WORK, RunConfig, Slot, Work,
    WorkItem, pool, step_slot,
};
use crate::runner::{SKIPPED_PREFIX, build_slot, progress, scheduled_entry};

pub(super) fn catch_job(slot_index: usize, job: impl FnOnce() -> DoneItem) -> DoneItem {
    catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|payload| {
        let detail = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| {
                payload
                    .downcast_ref::<&'static str>()
                    .map(|s| (*s).to_owned())
            })
            .unwrap_or_else(|| "unknown panic".into());
        DoneItem::LostSlot {
            slot_index,
            message: format!("rollout worker lost slot {slot_index} after panic: {detail}"),
        }
    })
}

pub(super) fn build_stream_slot(
    cfg: &RunConfig,
    split: &DatasetSplit,
    execution: Option<&Arc<EnvExecution>>,
    focus_entry: usize,
    start: usize,
    seed: u64,
) -> Result<(Slot, Vec<String>), String> {
    let mut warnings = Vec::new();
    let mut last_error = None;
    let (mut position, mut entry) =
        scheduled_entry(cfg.corpus_mode, &split.train, focus_entry, start)
            .map_err(|error| error.to_string())?;
    for _ in 0..split.train.len() {
        let cost = split.entries[entry].design.tiers.len() as u64;
        let built = pool::run_indexed_ranked(&[cost], 1, |_| {
            let _active = pool::SharedActiveGuard::enter(true);
            build_slot(cfg, split, position, entry, seed, execution)
        })
        .pop()
        .expect("one build result");
        match built.map_err(|error| error.to_string())? {
            Ok(slot) => return Ok((slot, warnings)),
            Err(error) if cfg.corpus_mode => {
                let title = &split.entries[entry].title;
                last_error = Some(error.to_string());
                warnings.push(format!("{SKIPPED_PREFIX}'{title}': {error}"));
                position = position.fallback(split.train.len());
                entry = split.train[position.selected];
            }
            Err(error) => {
                return Err(format!(
                    "the selected design '{}' cannot be trained: {error}",
                    split.entries[entry].title
                ));
            }
        }
    }
    Err(format!(
        "no sampled training design builds an environment for this target/objective: {}",
        last_error.unwrap_or_else(|| "empty train split".into())
    ))
}

pub(super) struct WorkerContext<'a> {
    pub(super) cfg: RunConfig,
    pub(super) split: &'a DatasetSplit,
    pub(super) execution: Option<Arc<EnvExecution>>,
    pub(super) progress: progress::TrainingProgress,
    pub(super) budget: Arc<pool::PendingBudget>,
    pub(super) focus_entry: usize,
    pub(super) cpu_width: usize,
    pub(super) started: Instant,
}

impl WorkerContext<'_> {
    fn step(&self, work: Work) -> DoneItem {
        #[cfg(test)]
        let dispatch_to_worker_secs = work.dispatched_at.map(|sent| sent.elapsed().as_secs_f64());
        let slot_index = work.slot_index;
        let local_step = work.local_step;
        let mut slot = work.slot;
        let step_started = self.started.elapsed().as_secs_f32();
        let result = catch_unwind(AssertUnwindSafe(|| {
            step_slot(
                &mut slot,
                &work.pending,
                &self.cfg,
                &self.progress,
                slot_index,
                pool::StagedLimits {
                    threads: self.cpu_width,
                    pending: MAX_PENDING_WORK,
                    shared: Some(Arc::clone(&self.budget)),
                },
            )
        }));
        match result {
            Ok(Ok((outcome, probe_secs))) => DoneItem::Step(Box::new(Ok(Done {
                slot_index,
                local_step,
                slot,
                pending: work.pending,
                outcome,
                probe_interval: (probe_secs > 0.0)
                    .then_some((step_started, step_started + probe_secs)),
                #[cfg(test)]
                dispatch_to_worker_secs,
            }))),
            Ok(Err(error)) => DoneItem::Step(Box::new(Err((slot_index, slot, error.to_string())))),
            Err(payload) => {
                let message = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| {
                        payload
                            .downcast_ref::<&'static str>()
                            .map(|s| (*s).to_owned())
                    })
                    .unwrap_or_else(|| "rollout worker panicked".into());
                DoneItem::Step(Box::new(Err((slot_index, slot, message))))
            }
        }
    }

    fn build(&self, work: BuildWork) -> DoneItem {
        let _task = self.progress.task(format!(
            "respawn slot {} after step {}",
            work.slot_index, work.local_step
        ));
        let result = catch_unwind(AssertUnwindSafe(|| {
            build_stream_slot(
                &self.cfg,
                self.split,
                self.execution.as_ref(),
                self.focus_entry,
                work.start,
                work.seed,
            )
        }))
        .map_err(|_| "environment respawn worker panicked".to_owned())
        .and_then(|result| result);
        DoneItem::Build(Box::new(BuildDone {
            slot_index: work.slot_index,
            local_step: work.local_step,
            fallback: work.fallback,
            result,
        }))
    }

    pub(super) fn run(
        &self,
        receiver: &Mutex<mpsc::Receiver<WorkItem>>,
        sender: &mpsc::Sender<DoneItem>,
    ) {
        loop {
            let next = receiver
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recv();
            let Ok(work) = next else {
                break;
            };
            let slot_index = work.slot_index();
            let done = catch_job(slot_index, || match work {
                WorkItem::Step(work) => self.step(work),
                WorkItem::Build(work) => self.build(work),
            });
            let _ = sender.send(done);
        }
    }
}
