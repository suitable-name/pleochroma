//! A window can wait for the metrics evaluation that was already running when it closed.

use super::ViewWorkers;
use std::{
    collections::HashMap,
    mem,
    sync::{Arc, OnceLock},
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

const METRICS: &str = "metrics";

#[derive(Default)]
pub(super) struct MetricsWindow {
    retiring: bool,
    active: HashMap<ThreadId, Arc<Evaluation>>,
}

struct Evaluation {
    thread: ThreadId,
    started: Instant,
    finished: OnceLock<Instant>,
}

pub struct MetricsEvaluation {
    owner: ViewWorkers,
    evaluation: Arc<Evaluation>,
}

impl Drop for MetricsEvaluation {
    fn drop(&mut self) {
        let _ = self.evaluation.finished.set(Instant::now());
        self.owner
            .lock()
            .metrics
            .active
            .remove(&self.evaluation.thread);
    }
}

pub struct MetricsRetirement {
    owner: ViewWorkers,
    evaluation: Arc<Evaluation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingWorkers {
    Other,
    MetricsEvaluation,
    Drained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetricsDrain {
    Waiting,
    Drained,
    Failed,
}

impl ViewWorkers {
    /// Marks actual evaluation time on the owning worker. Debounce, idle time and
    /// publication are outside this scope.
    pub(crate) fn begin_metrics_evaluation() -> Option<MetricsEvaluation> {
        let current = thread::current();
        if current.name() != Some(METRICS) {
            return None;
        }
        let owner = Self::current()?;
        let mut workers = owner.lock();
        let metrics = &mut workers.metrics;
        let thread = current.id();
        if metrics.retiring || metrics.active.contains_key(&thread) {
            return None;
        }
        let evaluation = Arc::new(Evaluation {
            thread,
            started: Instant::now(),
            finished: OnceLock::new(),
        });
        metrics.active.insert(thread, Arc::clone(&evaluation));
        drop(workers);
        Some(MetricsEvaluation { owner, evaluation })
    }

    /// Take one snapshot before stopping the window. Later requests and a repeated
    /// drain of this window cannot acquire an evaluation budget.
    pub(crate) fn retire_metrics(&self) -> Option<MetricsRetirement> {
        let mut workers = self.lock();
        let metrics = &mut workers.metrics;
        if mem::replace(&mut metrics.retiring, true) || metrics.active.len() != 1 {
            return None;
        }
        let evaluation = metrics.active.values().next().cloned()?;
        drop(workers);
        Some(MetricsRetirement {
            owner: self.clone(),
            evaluation,
        })
    }

    pub(crate) fn pending_for_shutdown(
        &self,
        retirement: Option<&MetricsRetirement>,
    ) -> PendingWorkers {
        self.reap_finished();
        match self.lock().running.as_slice() {
            [] => PendingWorkers::Drained,
            [(name, handle)]
                if *name == METRICS
                    && retirement.is_some_and(|ticket| {
                        Arc::ptr_eq(&self.0, &ticket.owner.0)
                            && handle.thread().id() == ticket.evaluation.thread
                    }) =>
            {
                PendingWorkers::MetricsEvaluation
            },
            _ => PendingWorkers::Other,
        }
    }
}

impl MetricsRetirement {
    /// Admission requires the evaluation to be the only pending handle at the end of
    /// the ordinary drain, still computing and inside its own operation budget.
    pub(crate) fn admit(
        &self,
        pending: PendingWorkers,
        now: Instant,
        operation: Duration,
        cleanup: Duration,
    ) -> Option<Duration> {
        let cutoff = self.evaluation.started + operation;
        (pending == PendingWorkers::MetricsEvaluation
            && self.evaluation.finished.get().is_none()
            && now < cutoff)
            .then(|| (cutoff + cleanup).duration_since(now))
    }

    pub(crate) fn progress(
        &self,
        pending: PendingWorkers,
        now: Instant,
        operation: Duration,
        cleanup: Duration,
    ) -> MetricsDrain {
        let cutoff = self.evaluation.started + operation;
        match (pending, self.evaluation.finished.get()) {
            (PendingWorkers::Drained, Some(&finished))
                if finished <= cutoff && now <= finished + cleanup =>
            {
                MetricsDrain::Drained
            },
            (PendingWorkers::MetricsEvaluation, Some(&finished))
                if finished <= cutoff && now < finished + cleanup =>
            {
                MetricsDrain::Waiting
            },
            (PendingWorkers::MetricsEvaluation, None) if now < cutoff => MetricsDrain::Waiting,
            _ => MetricsDrain::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPERATION: Duration = Duration::from_secs(30);
    const CLEANUP: Duration = Duration::from_secs(10);

    fn ticket() -> (MetricsRetirement, Instant) {
        let started = Instant::now();
        (MetricsRetirement {
            owner: ViewWorkers::default(),
            evaluation: Arc::new(Evaluation {
                thread: thread::current().id(),
                started,
                finished: OnceLock::new(),
            }),
        }, started)
    }

    #[test]
    fn only_a_live_matching_evaluation_inside_its_budget_is_admitted() {
        let (ticket, start) = ticket();
        let during = start + Duration::from_secs(20);
        for pending in [PendingWorkers::Other, PendingWorkers::Drained] {
            assert_eq!(ticket.admit(pending, during, OPERATION, CLEANUP), None);
        }
        let matching = PendingWorkers::MetricsEvaluation;
        assert_eq!(ticket.admit(matching, during, OPERATION, CLEANUP), Some(Duration::from_secs(20)));
        assert_eq!(ticket.admit(matching, start + OPERATION, OPERATION, CLEANUP), None);
        assert_eq!(ticket.progress(matching, start + OPERATION, OPERATION, CLEANUP), MetricsDrain::Failed);
        ticket.evaluation.finished.set(during).unwrap();
        assert_eq!(ticket.admit(matching, during, OPERATION, CLEANUP), None);
    }

    #[test]
    fn cleanup_starts_at_the_real_finish_and_never_waives_a_late_or_unrelated_exit() {
        let (ticket, start) = ticket();
        let finish = start + Duration::from_secs(22);
        ticket.evaluation.finished.set(finish).unwrap();
        let matching = PendingWorkers::MetricsEvaluation;
        assert_eq!(ticket.progress(PendingWorkers::Other, finish, OPERATION, CLEANUP), MetricsDrain::Failed);
        assert_eq!(ticket.progress(matching, finish, OPERATION, CLEANUP), MetricsDrain::Waiting);
        let last = finish + CLEANUP;
        assert_eq!(ticket.progress(PendingWorkers::Drained, last, OPERATION, CLEANUP), MetricsDrain::Drained);
        assert_eq!(ticket.progress(matching, last, OPERATION, CLEANUP), MetricsDrain::Failed);
        assert_eq!(ticket.progress(PendingWorkers::Drained, last + Duration::from_millis(1), OPERATION, CLEANUP), MetricsDrain::Failed);
    }

    #[test]
    fn finishing_at_the_evaluation_deadline_qualifies_and_finishing_late_does_not() {
        for (extra, expected) in [(0, MetricsDrain::Drained), (1, MetricsDrain::Failed)] {
            let (ticket, start) = ticket();
            let finish = start + OPERATION + Duration::from_millis(extra);
            ticket.evaluation.finished.set(finish).unwrap();
            assert_eq!(ticket.progress(PendingWorkers::Drained, finish, OPERATION, CLEANUP), expected);
        }
    }
}
