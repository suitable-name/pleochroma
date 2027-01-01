//! One long run on a thread of its own, with progress and cancellation, that the window
//! thread looks at from a timer. (A look, and not a call back from the worker, lets the
//! continuation hold `Rc`s.)

use super::guarded;
use crate::gui::thread_start::start_thread;
#[cfg(any(test, feature = "ui-harness"))]
use crate::harness_support::view_workers::ViewWorkers;
use std::{
    io,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
};

/// What the work of a [`PolledJob`] sees of it.
pub struct JobControl {
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicUsize>,
}

impl JobControl {
    /// Whether the work is asked to stop.
    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// The flag behind [`Self::cancelled`], for engines that take one.
    #[must_use]
    pub fn flag(&self) -> &AtomicBool {
        &self.cancel
    }

    /// Says how many of the job's steps are done.
    pub fn set_done(&self, done: usize) {
        self.done.store(done, Ordering::Relaxed);
    }
}

/// What a look at a job finds.
#[derive(Debug, PartialEq, Eq)]
pub enum JobPoll<T> {
    /// No outcome to hand over, with the number of steps done.
    Running {
        /// The last number given to [`JobControl::set_done`].
        done: usize,
    },
    /// The work returned this.
    Finished(T),
    /// The work panicked with this text.
    Died(String),
}

/// A flag that its owner raises when it goes away.
#[derive(Debug, Default)]
pub struct CancelOnDrop(Arc<AtomicBool>);

impl CancelOnDrop {
    /// A flag that is not raised.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Raises the flag.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether the flag is raised.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// The flag itself, for the work that is to stop.
    #[must_use]
    pub fn shared(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.0)
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// A running job, seen from the thread that started it. Dropping it asks the work to stop.
pub struct PolledJob<T> {
    cancel: CancelOnDrop,
    done: Arc<AtomicUsize>,
    total: usize,
    result: Arc<Mutex<Option<Result<T, String>>>>,
    worker: Option<JoinHandle<()>>,
    #[cfg(any(test, feature = "ui-harness"))]
    retire_to: Option<(ViewWorkers, &'static str)>,
}

impl<T: Send + 'static> PolledJob<T> {
    /// Starts `work`, of `total` steps, on a thread called `name`.
    ///
    /// # Errors
    ///
    /// The operating system refused the thread.
    pub fn start(
        name: &'static str,
        total: usize,
        work: impl FnOnce(&JobControl) -> T + Send + 'static,
    ) -> io::Result<Self> {
        let cancel = CancelOnDrop::new();
        let done = Arc::new(AtomicUsize::new(0));
        let result = Arc::new(Mutex::new(None));
        let control = JobControl {
            cancel: cancel.shared(),
            done: Arc::clone(&done),
        };
        let store = Arc::clone(&result);
        let worker = start_thread(name, move || {
            let outcome = guarded(name, || work(&control));
            *store.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        })?;
        Ok(Self {
            cancel,
            done,
            total,
            result,
            worker: Some(worker),
            #[cfg(any(test, feature = "ui-harness"))]
            retire_to: None,
        })
    }

    /// Starts a polled job that may outlive its owner for a short time after cancellation.
    /// The harness takes its unjoined handle for the originating window's shutdown.
    ///
    /// # Errors
    ///
    /// The operating system refused the thread.
    pub fn start_for_view(
        name: &'static str,
        total: usize,
        work: impl FnOnce(&JobControl) -> T + Send + 'static,
    ) -> io::Result<Self> {
        #[cfg(any(test, feature = "ui-harness"))]
        let retire_to = ViewWorkers::current().map(|workers| (workers, name));
        let job = Self::start(name, total, work)?;
        #[cfg(any(test, feature = "ui-harness"))]
        let job = {
            let mut job = job;
            job.retire_to = retire_to;
            job
        };
        Ok(job)
    }
}

#[cfg(any(test, feature = "ui-harness"))]
impl<T> Drop for PolledJob<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some((workers, name)) = self.retire_to.take()
            && let Some(worker) = self.worker.take()
        {
            workers.track(name, worker);
        }
    }
}

/// Looking at a job asks nothing of its value, so a caller that is generic over it can.
impl<T> PolledJob<T> {
    /// Looks at the job. The outcome is handed over once; drop the job after it.
    pub fn poll(&mut self) -> JobPoll<T> {
        let outcome = self
            .result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(outcome) = outcome else {
            return JobPoll::Running {
                done: self.done.load(Ordering::Relaxed),
            };
        };
        self.join();
        match outcome {
            Ok(value) => JobPoll::Finished(value),
            Err(text) => JobPoll::Died(text),
        }
    }

    /// Asks the work to stop; its outcome still arrives.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Whether the owner has requested cancellation, even before the worker finishes.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// The number of steps the job was started with.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.total
    }

    /// Waits for the work to end, so the next [`Self::poll`] finds it over.
    #[cfg(test)]
    pub fn wait(&mut self) {
        self.join();
    }

    fn join(&mut self) {
        if let Some(worker) = self.worker.take() {
            // The thread catches the panic of the work, so there is nothing to read here.
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;
    use std::{sync::mpsc, thread, time::Duration};

    /// Long enough for a loaded machine, short enough that a hang fails the test.
    const WAIT: Duration = Duration::from_secs(10);

    /// Pins: the four things a look at a run can find, and a refused start as an error.
    #[test]
    fn a_polled_job_reports_progress_result_and_death() {
        let (at, reached) = mpsc::channel::<()>();
        let (open, gate) = mpsc::channel::<()>();
        let mut job = PolledJob::start("t", 3, move |control| {
            control.set_done(2);
            let _ = at.send(());
            let _ = gate.recv_timeout(WAIT);
            7
        })
        .expect("the thread starts");
        reached.recv_timeout(WAIT).expect("the job runs");
        assert_eq!(job.poll(), JobPoll::Running { done: 2 });
        assert_eq!(job.total(), 3);
        open.send(()).expect("the job waits");
        job.wait();
        assert_eq!(job.poll(), JobPoll::Finished(7));
        assert_eq!(job.poll(), JobPoll::Running { done: 2 });

        let mut dead = PolledJob::start("t", 1, |_| -> u8 { panic!("boom") }).expect("starts");
        dead.wait();
        assert_eq!(dead.poll(), JobPoll::Died("boom".to_owned()));

        let fault = refuse_next_thread("t");
        let refused = PolledJob::start("t", 1, |_| 0_u8)
            .err()
            .expect("the start is refused");
        assert_eq!(refused.to_string(), "refused by the UI harness");
        assert!(fault.reached());
    }

    /// Pins: a job whose owner drops it, or cancels it, sees its flag raised and stops.
    #[test]
    fn dropping_a_polled_job_raises_its_flag() {
        for dropped in [true, false] {
            let (ended, seen) = mpsc::channel::<bool>();
            let job = PolledJob::start("t", 1, move |control| {
                while !control.cancelled() {
                    thread::yield_now();
                }
                let _ = ended.send(control.flag().load(Ordering::Relaxed));
            })
            .expect("the thread starts");
            assert!(!job.is_cancelled());
            let kept = if dropped {
                drop(job);
                None
            } else {
                job.cancel();
                assert!(job.is_cancelled());
                Some(job)
            };
            assert_eq!(seen.recv_timeout(WAIT), Ok(true));
            assert_eq!(
                seen.recv_timeout(WAIT),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            if let Some(mut job) = kept {
                job.wait();
                assert_eq!(job.poll(), JobPoll::Finished(()));
            }
        }

        let owner = CancelOnDrop::new();
        let flag = owner.shared();
        assert!(!owner.is_cancelled());
        owner.cancel();
        assert!(owner.is_cancelled() && flag.load(Ordering::Relaxed));
        let owner = CancelOnDrop::new();
        let flag = owner.shared();
        assert!(!flag.load(Ordering::Relaxed));
        drop(owner);
        assert!(flag.load(Ordering::Relaxed));
    }
}
