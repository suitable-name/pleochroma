//! Tracks actual worker exits for one UI harness window.

use crate::gui::thread_start::start_thread;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
};

mod metrics;

#[cfg(feature = "ui-harness")]
pub use metrics::MetricsRetirement;
pub use metrics::{MetricsDrain, PendingWorkers};

thread_local! {
    static CURRENT: RefCell<Option<ViewWorkers>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct Workers {
    started: BTreeSet<&'static str>,
    running: Vec<(&'static str, JoinHandle<()>)>,
    panicked: Vec<&'static str>,
    metrics: metrics::MetricsWindow,
}

#[derive(Clone, Default)]
pub struct ViewWorkers(Arc<Mutex<Workers>>);

impl ViewWorkers {
    /// Associates starts on the UI thread, including callbacks after the library opens,
    /// with this launch until the harness has retired the window.
    pub(crate) fn begin() -> Self {
        let workers = Self::default();
        CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            assert!(
                current.is_none(),
                "the previous window's workers are still registered"
            );
            *current = Some(workers.clone());
        });
        workers
    }

    pub(crate) fn current() -> Option<Self> {
        CURRENT.with(|current| current.borrow().clone())
    }

    pub(crate) fn end(&self) {
        CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            if current.as_ref().is_some_and(|active| Arc::ptr_eq(&active.0, &self.0)) {
                *current = None;
            }
        });
    }

    fn lock(&self) -> MutexGuard<'_, Workers> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn start(
        &self,
        name: &'static str,
        work: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        let owner = self.clone();
        let handle = start_thread(name, move || {
            // A child (including a restarted display) is recorded against this window
            // before its parent can return. No UI-thread access is needed to register it.
            CURRENT.with(|current| *current.borrow_mut() = Some(owner));
            work();
        })?;
        self.track(name, handle);
        Ok(())
    }

    /// Records a handle the window owns, including cancelled work handed over by a polled job.
    pub(crate) fn track(&self, name: &'static str, handle: JoinHandle<()>) {
        let mut workers = self.lock();
        workers.started.insert(name);
        workers.running.push((name, handle));
    }

    pub(crate) fn started(&self) -> Vec<&'static str> {
        self.lock().started.iter().copied().collect()
    }

    /// Reaps finished handles without holding the list lock through a join.
    fn reap_finished(&self) {
        let finished: Vec<_> = self
            .lock()
            .running
            .extract_if(.., |(_, handle)| handle.is_finished())
            .collect();
        for (name, handle) in finished {
            if handle.join().is_err() {
                self.lock().panicked.push(name);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn pending(&self) -> Vec<&'static str> {
        self.reap_finished();
        self.remaining()
    }

    pub(crate) fn remaining(&self) -> Vec<&'static str> {
        self.lock().running.iter().map(|(name, _)| *name).collect()
    }

    pub(crate) fn take_panicked(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.lock().panicked)
    }

    #[cfg(test)]
    pub(crate) fn drained_within(&self, timeout: std::time::Duration) -> bool {
        let limit = std::time::Instant::now() + timeout;
        while !self.pending().is_empty() {
            if std::time::Instant::now() >= limit {
                return false;
            }
            std::thread::yield_now();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::{background::{JobPoll, PolledJob}, thread_start::start_view_worker},
        harness_support::refuse_next_thread,
    };
    use std::{
        panic::catch_unwind,
        sync::mpsc::channel,
        time::{Duration, Instant},
    };

    #[test]
    fn a_late_child_keeps_its_parents_window_live_until_it_exits() {
        let workers = ViewWorkers::begin();
        let (start_child, parent_gate) = channel();
        let (child_started, observe_child) = channel();
        let (finish_child, child_gate) = channel();
        start_view_worker("view-test-parent", move || {
            parent_gate.recv().unwrap();
            start_view_worker("view-test-child", move || {
                child_gate.recv().unwrap();
            })
            .unwrap();
            child_started.send(()).unwrap();
        })
        .unwrap();
        workers.end();
        assert_eq!(workers.pending(), ["view-test-parent"]);
        start_child.send(()).unwrap();
        observe_child.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(workers.remaining().contains(&"view-test-child"));
        assert_eq!(workers.started(), ["view-test-child", "view-test-parent"]);
        finish_child.send(()).unwrap();
        assert!(workers.drained_within(Duration::from_secs(2)));
    }

    #[test]
    fn a_dropped_polled_view_job_returns_to_its_original_window() {
        let first = ViewWorkers::begin();
        let (entered, observe_entered) = channel();
        let (read_cancel, wait_to_read) = channel();
        let (cancellation, observe_cancel) = channel();
        let (release, wait_to_exit) = channel();
        let job = PolledJob::start_for_view("baseline-deltas", 1, move |control| {
            entered.send(()).expect("the owner observes worker entry");
            wait_to_read.recv().expect("the owner asks to read cancellation");
            cancellation.send(control.cancelled()).expect("the owner reads cancellation");
            wait_to_exit.recv().expect("the owner releases the worker");
        }).expect("the job starts");
        observe_entered.recv_timeout(Duration::from_secs(10)).expect("the worker enters");
        assert!(!job.is_cancelled());
        first.end();
        let second = ViewWorkers::begin();
        drop(job);
        assert_eq!(first.pending(), ["baseline-deltas"]);
        assert_eq!(second.remaining(), [] as [&str; 0]);
        read_cancel.send(()).expect("the worker is waiting");
        assert_eq!(observe_cancel.recv_timeout(Duration::from_secs(10)), Ok(true));
        assert_eq!(first.pending(), ["baseline-deltas"], "the cancelled worker has not exited yet");

        release.send(()).expect("the cancelled worker is still waiting");
        assert!(first.drained_within(Duration::from_secs(10)));
        assert_eq!(first.take_panicked(), [] as [&str; 0]);
        assert_eq!(second.started(), [] as [&str; 0]);
        second.end();
    }

    #[test]
    fn a_completed_or_refused_polled_view_job_needs_no_retired_handle() {
        let workers = ViewWorkers::begin();
        let mut polled = PolledJob::start_for_view("baseline-deltas", 1, |_| 7).expect("the job starts");
        let deadline = Instant::now() + Duration::from_secs(10);
        let finished = loop {
            let outcome = polled.poll();
            if !matches!(outcome, JobPoll::Running { .. }) || Instant::now() >= deadline {
                break outcome;
            }
            std::thread::yield_now();
        };
        assert_eq!(finished, JobPoll::Finished(7));
        drop(polled);

        let mut waited = PolledJob::start_for_view("baseline-deltas", 1, |_| 8).expect("the job starts");
        waited.wait();
        assert_eq!(waited.poll(), JobPoll::Finished(8));
        drop(waited);

        let refused = refuse_next_thread("baseline-deltas");
        let error = PolledJob::<()>::start_for_view("baseline-deltas", 1, |_| unreachable!())
            .err()
            .expect("the worker is refused");
        assert_eq!(error.to_string(), "refused by the UI harness");
        assert!(refused.reached());
        assert_eq!(workers.started(), [] as [&str; 0]);
        assert_eq!(workers.remaining(), [] as [&str; 0]);
        workers.end();
    }

    #[test]
    fn a_nested_launch_cannot_replace_the_active_windows_worker_scope() {
        let active = ViewWorkers::begin();
        assert!(catch_unwind(ViewWorkers::begin).is_err());
        let current = ViewWorkers::current().expect("the original scope is still installed");
        assert!(Arc::ptr_eq(&active.0, &current.0));
        active.end();
        assert!(ViewWorkers::current().is_none());
    }

    #[test]
    fn a_refused_start_and_a_panicking_worker_can_both_be_drained() {
        let workers = ViewWorkers::begin();
        let refusal = refuse_next_thread("view-test-refused");
        assert!(start_view_worker("view-test-refused", || unreachable!()).is_err());
        assert!(refusal.reached());
        assert_eq!(workers.started(), Vec::<&str>::new());
        assert_eq!(workers.pending(), Vec::<&str>::new());
        start_view_worker("view-test-panic", || panic!("test worker exit")).unwrap();
        workers.end();
        assert!(workers.drained_within(Duration::from_secs(2)));
        assert_eq!(workers.take_panicked(), ["view-test-panic"]);
        assert_eq!(workers.take_panicked(), Vec::<&str>::new());
    }
}
