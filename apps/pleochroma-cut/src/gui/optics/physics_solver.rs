//! The physics-color solver worker: a [`LatestWorker`], so the latest request wins.
//!
//! The UI thread never solves. [`SolverWorker::submit`] hands a [`SolveJob`] over and returns
//! at once. The thread starts with the first request; a refused start is the answer of that
//! request and the next one tries again. Every job that was not cancelled is reported through
//! the `on_end` callback, also one whose solver panicked. A cancelled job reports nothing --
//! and the receiving side checks the job's generation against the state's latest as a second
//! guard (`PhysicsState::finish_solve`).

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use pleochroma::optics::chromophore::{ChromophoreCatalogue, PhysicsSolveError, SolveResult};
use pleochroma_cut_core::material::color::{PickSearch, solve_cancellable};

use super::physics_state::SolveJob;
use crate::gui::{background::Lost, latest_worker::LatestWorker};

/// Why a color calculation gave no recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolveFailure {
    /// The solver's own answer.
    Solver(PhysicsSolveError),
    /// The calculation did not run to its end.
    Lost(Lost),
}

impl From<PhysicsSolveError> for SolveFailure {
    fn from(error: PhysicsSolveError) -> Self {
        Self::Solver(error)
    }
}

/// A finished solve, with the generation of the job that produced it.
#[derive(Debug, Clone)]
pub struct SolveOutcome {
    /// The job's generation stamp.
    pub generation: u64,
    /// The solver's answer or the reason it could not produce one.
    pub result: Result<SolveResult, SolveFailure>,
}

/// Handle to the solver thread. Dropping it cancels the running and the waiting job and ends the
/// thread.
pub struct SolverWorker {
    worker: LatestWorker<SolveJob>,
    /// the flag of the job in flight; raised when the worker goes
    last_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

impl Drop for SolverWorker {
    fn drop(&mut self) {
        let last = self
            .last_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(cancel) = last.as_ref() {
            cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// A cancelled solve returns no recipe. A solve stopped through the job's progress
/// answers with the closest recipe it had found.
fn solve_real(job: &SolveJob) -> Result<SolveResult, PhysicsSolveError> {
    solve_cancellable(
        ChromophoreCatalogue::global(),
        &job.host,
        job.target_lab,
        job.reference_path_mm,
        PickSearch {
            locked: &job.locked,
            fermi: job.fermi,
            max_evals: job.max_evals,
            max_items: job.max_items,
            progress: Some(&job.progress),
        },
        &job.cancel,
    )
}

impl SolverWorker {
    /// A worker that calls `on_end`, on its own thread, for every job that was not cancelled.
    #[must_use]
    pub fn new(on_end: impl Fn(SolveOutcome) + Send + Sync + 'static) -> Self {
        Self::with_solver(solve_real, on_end)
    }

    /// [`Self::new`] with an injectable solve function (tests).
    #[must_use]
    fn with_solver(
        solve: impl Fn(&SolveJob) -> Result<SolveResult, PhysicsSolveError> + Send + 'static,
        on_end: impl Fn(SolveOutcome) + Send + Sync + 'static,
    ) -> Self {
        let on_end = Arc::new(on_end);
        let on_lost = Arc::clone(&on_end);
        let worker = LatestWorker::new(
            "physics-color-solver",
            |job: &SolveJob| job.generation,
            // The turn is not asked: `PhysicsState::begin_solve` raises the flag of the older
            // job before it hands out a newer one.
            move |job, _| {
                if job.cancel.load(Ordering::SeqCst) {
                    return;
                }
                let result = solve(&job).map_err(SolveFailure::from);
                if job.cancel.load(Ordering::SeqCst) {
                    return;
                }
                on_end(SolveOutcome {
                    generation: job.generation,
                    result,
                });
            },
            move |generation, _| {
                on_lost(SolveOutcome {
                    generation,
                    result: Err(SolveFailure::Lost(Lost::Panicked)),
                });
            },
        );
        Self {
            worker,
            last_cancel: Mutex::new(None),
        }
    }

    /// Queues `job` in the place of a waiting one. Never blocks. Cancelling older jobs is the
    /// caller's `cancel` token (`PhysicsState` flips the previous job's token when it issues a
    /// new one).
    ///
    /// # Errors
    ///
    /// [`Lost::NotStarted`] when the thread cannot start; the next submit tries again.
    pub fn submit(&self, job: SolveJob) -> Result<(), Lost> {
        *self
            .last_cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&job.cancel));
        self.worker
            .submit(job)
            .map(drop)
            .map_err(|refused| Lost::NotStarted(refused.error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;
    use pleochroma::{color::body_color::BodyColor, optics::chromophore::ColorRecipe};
    use std::{sync::mpsc, time::Duration};

    fn job(generation: u64) -> SolveJob {
        SolveJob {
            generation,
            host: "h".to_string(),
            target_lab: [50.0, 0.0, 0.0],
            reference_path_mm: 5.0,
            locked: Vec::new(),
            fermi: None,
            max_evals: pleochroma::optics::chromophore::MAX_EVALS,
            max_items: pleochroma::optics::chromophore::DEFAULT_MAX_ITEMS,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(pleochroma::optics::chromophore::SolveProgress::new()),
        }
    }

    fn fake_result(tag: &str) -> SolveResult {
        SolveResult {
            recipe: ColorRecipe::new(tag, 1),
            achieved: BodyColor {
                xyz: [0.0; 3],
                lab: [0.0; 3],
                srgb: [0; 3],
                out_of_gamut: false,
            },
            delta_e: 0.0,
            delta_e_a: None,
            reachable: true,
            capped: false,
            evals: 0,
            alternatives: Vec::new(),
        }
    }

    #[test]
    fn current_failure_reaches_callback_and_next_success_is_delivered() {
        let (done_tx, done_rx) = mpsc::channel();
        let worker = SolverWorker::with_solver(
            |job| {
                if job.generation == 1 {
                    solve_real(job)
                } else {
                    Ok(fake_result(&job.host))
                }
            },
            move |outcome| done_tx.send(outcome).unwrap(),
        );
        let mut bad = job(1);
        bad.host = "missing-test-host".to_string();
        worker.submit(bad).unwrap();
        let failure = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(failure.generation, 1);
        assert!(matches!(
            failure.result,
            Err(SolveFailure::Solver(PhysicsSolveError::UnknownHost))
        ));

        worker.submit(job(2)).unwrap();
        let success = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(success.generation, 2);
        assert_eq!(success.result.unwrap().recipe.host, "h");
    }

    #[test]
    fn a_refused_solver_thread_is_an_answer_and_the_next_pick_runs() {
        let (done_tx, done_rx) = mpsc::channel();
        let worker = SolverWorker::with_solver(
            |j| Ok(fake_result(&j.host)),
            move |outcome| done_tx.send(outcome).unwrap(),
        );
        let fault = refuse_next_thread("physics-color-solver");
        let refused = worker.submit(job(1));
        assert_eq!(
            refused,
            Err(Lost::NotStarted("refused by the UI harness".into()))
        );
        assert!(fault.reached());
        assert_eq!(worker.submit(job(2)), Ok(()));
        let outcome = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(outcome.generation, 2);
        assert!(outcome.result.is_ok());
        assert!(done_rx.try_recv().is_err(), "nothing for the refused job");
    }

    #[test]
    fn a_panicking_solver_reports_its_own_job_and_goes_on() {
        let (done_tx, done_rx) = mpsc::channel();
        let worker = SolverWorker::with_solver(
            |j| {
                assert!(j.generation != 1, "wanted by the test");
                Ok(fake_result("h"))
            },
            move |outcome| done_tx.send(outcome).unwrap(),
        );
        worker.submit(job(1)).unwrap();
        let lost = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(lost.generation, 1);
        assert!(matches!(
            lost.result,
            Err(SolveFailure::Lost(Lost::Panicked))
        ));
        worker.submit(job(2)).unwrap();
        let next = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next.generation, 2);
        assert!(next.result.is_ok());
    }

    #[test]
    fn a_job_cancelled_before_or_during_its_solve_reports_nothing() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&ran);
        let (done_tx, done_rx) = mpsc::channel();
        let worker = SolverWorker::with_solver(
            move |j| {
                seen.lock().unwrap().push(j.generation);
                if j.generation == 2 {
                    j.cancel.store(true, Ordering::SeqCst);
                }
                Ok(fake_result(&j.host))
            },
            move |outcome| done_tx.send(outcome).unwrap(),
        );
        let cancelled = job(1);
        cancelled.cancel.store(true, Ordering::SeqCst);
        worker.submit(cancelled).unwrap();
        worker.submit(job(2)).unwrap();
        worker.submit(job(3)).unwrap();
        let only = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(only.generation, 3);
        assert!(done_rx.try_recv().is_err());
        let ran = ran.lock().unwrap().clone();
        assert!(ran.contains(&3) && !ran.contains(&1), "{ran:?}");
    }

    /// A closed window stops the search that runs, and no outcome is reported.
    #[test]
    fn dropping_the_worker_ends_the_running_search() {
        let (started_tx, started_rx) = mpsc::channel();
        let (ended_tx, ended_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel::<u64>();
        let worker = SolverWorker::with_solver(
            move |j| {
                started_tx.send(()).unwrap();
                while !j.cancel.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
                ended_tx.send(()).unwrap();
                Ok(fake_result("h"))
            },
            move |outcome| {
                let _ = done_tx.send(outcome.generation);
            },
        );
        worker.submit(job(1)).unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(worker);
        assert_eq!(ended_rx.recv_timeout(Duration::from_secs(5)), Ok(()));
        assert_eq!(
            done_rx.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn the_worker_raises_the_flag_of_its_last_job_only() {
        drop(SolverWorker::with_solver(
            |j| Ok(fake_result(&j.host)),
            |_| {},
        ));

        let (done_tx, done_rx) = mpsc::channel();
        let worker = SolverWorker::with_solver(
            |j| Ok(fake_result(&j.host)),
            move |outcome| done_tx.send(outcome.generation).unwrap(),
        );
        let (first, second) = (job(1), job(2));
        let flags = [Arc::clone(&first.cancel), Arc::clone(&second.cancel)];
        worker.submit(first).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(1));
        worker.submit(second).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(2));
        drop(worker);
        assert!(!flags[0].load(Ordering::SeqCst));
        assert!(flags[1].load(Ordering::SeqCst));
    }

    /// Two quick picks: the first is cancelled mid-solve and dropped, the latest wins, and the
    /// submitting side never blocks while the solver is busy: both calls return while job 1 is
    /// held at the gate, which opens only after them.
    #[test]
    fn the_latest_request_wins_and_stale_results_are_dropped() {
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel();
        let gate_rx = Mutex::new(gate_rx);
        let (done_tx, done_rx) = mpsc::channel::<u64>();
        let worker = SolverWorker::with_solver(
            move |j| {
                // Job 1 blocks until released, simulating a slow solve.
                if j.generation == 1 {
                    started_tx.send(()).unwrap();
                    gate_rx
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap();
                    return Err(PhysicsSolveError::InvalidReferencePath);
                }
                Ok(fake_result(&j.host))
            },
            move |outcome| {
                let _ = done_tx.send(outcome.generation);
            },
        );
        let first = job(1);
        let first_cancel = Arc::clone(&first.cancel);
        worker.submit(first).unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // A newer job supersedes the running one (what `PhysicsState` does).
        first_cancel.store(true, Ordering::SeqCst);
        assert_eq!(worker.submit(job(2)), Ok(()));
        assert_eq!(worker.submit(job(3)), Ok(()));
        gate_tx.send(()).unwrap();
        // Job 1 was cancelled and job 2 replaced while it waited.
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(3));
        assert!(done_rx.try_recv().is_err(), "nothing else is reported");
    }
}
