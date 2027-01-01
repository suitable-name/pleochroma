//! Call-local observations of completed worker ranges for threaded image tests.

use std::{
    cell::RefCell,
    collections::HashSet,
    ops::Range,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, ThreadId},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Guide,
    DenoiseCopy,
    DenoiseFilter,
    Tonemap,
}

#[derive(Default)]
struct Observations {
    threads: HashSet<ThreadId>,
    ranges: Vec<(usize, Range<usize>)>,
    installs: usize,
    timed_out: bool,
}

pub(super) struct WorkAudit {
    stage: Stage,
    workers: usize,
    observed: Mutex<Observations>,
    started: Condvar,
    cancel: Option<Arc<AtomicBool>>,
}

thread_local! {
    static AUDIT: RefCell<Option<Arc<WorkAudit>>> = const { RefCell::new(None) };
}

pub(super) struct ResetAudit;

impl Drop for ResetAudit {
    fn drop(&mut self) {
        AUDIT.with_borrow_mut(|current| *current = None);
    }
}

impl WorkAudit {
    pub(super) fn capture<R>(
        stage: Stage,
        workers: usize,
        cancel: Option<Arc<AtomicBool>>,
        run: impl FnOnce() -> R,
    ) -> (R, Arc<Self>) {
        let audit = Arc::new(Self {
            stage,
            workers,
            observed: Mutex::default(),
            started: Condvar::new(),
            cancel,
        });
        let result = audit.with_current(run);
        (result, audit)
    }

    pub(super) fn with_current<R>(self: &Arc<Self>, run: impl FnOnce() -> R) -> R {
        let _reset = self.install();
        run()
    }

    pub(super) fn install(self: &Arc<Self>) -> ResetAudit {
        AUDIT.with_borrow_mut(|current| {
            assert!(
                current.is_none(),
                "only one audit may observe a render on this thread"
            );
            *current = Some(Arc::clone(self));
        });
        self.observed.lock().unwrap().installs += 1;
        ResetAudit
    }

    /// Helper threads the observed stage started, whether or not they found work: every
    /// install beyond the one of the capturing thread.
    pub(super) fn installed_workers(&self) -> usize {
        self.observed.lock().unwrap().installs.saturating_sub(1)
    }

    /// Completed partitions of `phase`.
    pub(super) fn partitions_in_phase(&self, phase: usize) -> usize {
        self.observed
            .lock()
            .unwrap()
            .ranges
            .iter()
            .filter(|(p, _)| *p == phase)
            .count()
    }

    pub(super) fn active(stage: Stage) -> Option<Arc<Self>> {
        AUDIT.with_borrow(|current| {
            current
                .as_ref()
                .filter(|audit| audit.stage == stage)
                .cloned()
        })
    }

    pub(super) fn completed(&self, phase: usize, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let mut observed = self.observed.lock().unwrap();
        observed.ranges.push((phase, range));
        let first = observed.threads.insert(thread::current().id());
        if observed.threads.len() >= self.workers {
            drop(observed);
            if let Some(flag) = &self.cancel {
                flag.store(true, Ordering::Relaxed);
            }
            self.started.notify_all();
        } else if first {
            // Reserve one completed partition per participant in the fixture. The timeout
            // lets a missing worker fail verification without blocking the scoped join.
            let (mut observed, timeout) = self
                .started
                .wait_timeout_while(observed, Duration::from_secs(5), |state| {
                    state.threads.len() < self.workers && !state.timed_out
                })
                .unwrap();
            if timeout.timed_out() {
                observed.timed_out = true;
                self.started.notify_all();
            }
        } else {
            drop(observed);
        }
    }

    pub(super) fn assert_exact_partitions(&self, per_phase: usize, phases: usize) {
        let state = self.observed.lock().unwrap();
        assert!(
            !state.timed_out,
            "expected workers did not finish their first partition"
        );
        assert_eq!(state.threads.len(), self.workers, "nonempty workers");
        let mut writes = vec![vec![0u8; per_phase]; phases];
        for (phase, range) in &state.ranges {
            for count in &mut writes[*phase][range.clone()] {
                *count += 1;
            }
        }
        drop(state);
        assert!(
            writes.iter().flatten().all(|&count| count == 1),
            "missing or duplicate work"
        );
    }

    pub(super) fn assert_stopped_in_first_phase(&self, extent: usize) {
        let state = self.observed.lock().unwrap();
        assert!(
            !state.timed_out,
            "workers did not reach the cancellation point"
        );
        assert_eq!(state.threads.len(), self.workers);
        assert!(state.ranges.iter().all(|(phase, _)| *phase == 0));
        let done: usize = state.ranges.iter().map(|(_, range)| range.len()).sum();
        drop(state);
        assert!((1..=extent).contains(&done), "processed {done} of {extent}");
    }
}
