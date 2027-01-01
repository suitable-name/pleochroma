//! The background thread that turns picked `[L*, C*, h]` colors into the band rows a pattern
//! stores.
//!
//! The swatches, the solve cache and their rules are `pleochroma_editor::color_pattern::colors`,
//! shared with the browser; only the thread is the desktop's own. A solve is
//! `pleochroma_editor::lch_color::solve_lch`, the cancellable solver the body-color editor uses.

use crate::gui::{
    background::guarded, latest_worker::LatestWorker, thread_start::refusal_sentence,
};
use pleochroma_editor::lch_color::solve_lch;
use std::{
    cell::Cell,
    sync::{Arc, atomic::AtomicBool},
};

pub(super) use pleochroma_editor::color_pattern::colors::{
    Solved, SwatchStone, ZoneSwatch, cache_key, color_swatch, lch_of_rows, lch_to_rgb,
    pattern_swatches, zone_swatch,
};

/// What a solve is for: the pattern's missing colors, or the color picked in the open picker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SolveFor {
    /// The colors the pattern is missing.
    Pattern,
    /// The color picked in the open picker.
    Pick([f64; 3]),
}

/// The colors and light path of one solve.
struct SolveJob {
    colors: Vec<[f64; 3]>,
    path_mm: f64,
    purpose: SolveFor,
}

/// The one background thread that solves colors. A new request supersedes the one before it: the
/// older solve is cancelled and its result never delivered.
pub(super) struct SolveWorker {
    worker: LatestWorker<SolveJob>,
    /// The request that runs, with its light path.
    works_for: Cell<Option<(SolveFor, f64)>>,
    /// How many requests were asked for.
    #[cfg(test)]
    pub(super) asked: Cell<u32>,
}

impl SolveWorker {
    /// Starts the thread.
    ///
    /// `deliver` runs ON THE WORKER THREAD with each finished request: the colors solved,
    /// whether a solve failed for a reason other than a cancel, and what the request was for. It
    /// must hop to the UI thread itself and recheck the supplied cancellation token there, since a
    /// close or a newer request may cancel a result already queued for UI delivery.
    pub(super) fn new(
        deliver: impl Fn(Solved, bool, SolveFor, Arc<AtomicBool>) + Send + Sync + 'static,
    ) -> Self {
        Self::with_solver(deliver, |lch, path_mm, cancel| {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::wait_color_solve_gate();
            solve_lch(lch, path_mm, cancel).map(|solve| solve.bands)
        })
    }

    /// [`Self::new`] with the solver that works one color out (`None`: a cancel, or a solve that
    /// could not finish). The production solver is `solve_lch`; a test passes its own.
    pub(super) fn with_solver(
        deliver: impl Fn(Solved, bool, SolveFor, Arc<AtomicBool>) + Send + Sync + 'static,
        solver: impl Fn([f64; 3], f64, &AtomicBool) -> Option<Vec<[f32; 3]>> + Send + 'static,
    ) -> Self {
        let worker = LatestWorker::new(
            "color-pattern-solve",
            |job: &SolveJob| job.purpose,
            move |job: SolveJob, turn| {
                let purpose = job.purpose;
                let outcome = guarded("color-pattern-solve", || {
                    let mut finished = Solved::new();
                    for lch in job.colors {
                        if turn.superseded() {
                            break;
                        }
                        let Some(bands) = solver(lch, job.path_mm, turn.flag()) else {
                            return (finished, true);
                        };
                        finished.push((lch, bands));
                    }
                    (finished, false)
                });
                if !turn.superseded() {
                    let (answers, failed) = outcome.unwrap_or_else(|_| (Solved::new(), true));
                    deliver(answers, failed, purpose, turn.shared());
                }
            },
            |_, _| {},
        );
        Self::of(worker)
    }

    const fn of(worker: LatestWorker<SolveJob>) -> Self {
        Self {
            worker,
            works_for: Cell::new(None),
            #[cfg(test)]
            asked: Cell::new(0),
        }
    }

    /// A worker whose thread is always refused, so no solve runs.
    #[cfg(test)]
    pub(super) fn without_thread() -> Self {
        Self::of(LatestWorker::without_thread())
    }

    /// Solves `colors` for the light path `path_mm`, cancelling the request before it.
    ///
    /// # Errors
    ///
    /// The sentence for a thread that cannot start.
    pub(super) fn submit(
        &self,
        colors: Vec<[f64; 3]>,
        path_mm: f64,
        purpose: SolveFor,
    ) -> Result<(), String> {
        #[cfg(test)]
        self.asked.set(self.asked.get() + 1);
        match self.worker.submit(SolveJob {
            colors,
            path_mm,
            purpose,
        }) {
            Ok(_) => {
                self.works_for.set(Some((purpose, path_mm)));
                Ok(())
            }
            Err(refused) => {
                tracing::warn!(error = %refused.error, "Could not start the color pattern solve worker.");
                Err(refusal_sentence(
                    "The colors could not be worked out",
                    &refused.error,
                ))
            }
        }
    }

    /// The request that was running has ended.
    pub(super) fn ended(&self) {
        self.works_for.set(None);
    }

    /// Whether a running request is the pick of `lch` at the light path `path_mm`.
    pub(super) fn works_on(&self, lch: [f64; 3], path_mm: f64) -> bool {
        matches!(
            self.works_for.get(),
            Some((SolveFor::Pick(picked), path))
                if cache_key(picked, path) == cache_key(lch, path_mm)
        )
    }

    /// Cancels the request that is running, if any.
    pub(super) fn cancel(&self) {
        self.worker.cancel();
        self.works_for.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A solve that panics still ends in one failed delivery that names its request, so the
    /// window's busy state never stays on.
    #[test]
    fn a_solve_that_panics_still_delivers_a_failure() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let worker = SolveWorker::with_solver(
            move |solved, failed, purpose, _| {
                let _ = sender
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .send((solved, failed, purpose));
            },
            |_, _, _| panic!("the solver broke"),
        );
        let pick = SolveFor::Pick([50.0, 30.0, 100.0]);
        assert!(worker.submit(vec![[50.0, 30.0, 100.0]], 7.0, pick).is_ok());
        let (solved, failed, purpose) = receiver
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the failure is delivered");
        assert!(solved.is_empty() && failed);
        assert_eq!(purpose, pick);
    }

    #[test]
    fn the_worker_knows_what_it_works_on() {
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let worker = SolveWorker::with_solver(
            |_, _, _, _| {},
            move |_, _, _| {
                let _ = gate.recv();
                None
            },
        );
        let lch = [45.0, 55.0, 20.0];
        assert!(worker.submit(vec![lch], 7.0, SolveFor::Pick(lch)).is_ok());
        assert!(worker.works_on(lch, 7.0));
        assert!(!worker.works_on([45.0, 55.0, 21.0], 7.0));
        assert!(!worker.works_on(lch, 9.0));
        worker.ended();
        assert!(!worker.works_on(lch, 7.0));
        assert!(worker.submit(vec![lch], 7.0, SolveFor::Pattern).is_ok());
        assert!(!worker.works_on(lch, 7.0));
        assert!(worker.submit(vec![lch], 7.0, SolveFor::Pick(lch)).is_ok());
        worker.cancel();
        assert!(!worker.works_on(lch, 7.0));
        drop(release);

        let refused = SolveWorker::without_thread();
        assert!(refused.submit(vec![lch], 7.0, SolveFor::Pick(lch)).is_err());
        assert!(!refused.works_on(lch, 7.0));
    }

    const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

    #[test]
    fn a_refused_thread_is_asked_for_again_by_the_next_request() {
        let (post, answer) = std::sync::mpsc::channel();
        let worker = SolveWorker::with_solver(
            move |solved, failed, _, _| { let _ = post.send((solved.len(), failed)); },
            |_, _, _| Some(vec![[550.0, 10.0, 0.1]]),
        );
        let fault = crate::harness_support::refuse_next_thread("color-pattern-solve");
        assert!(worker.submit(vec![[50.0, 30.0, 100.0]], 7.0, SolveFor::Pattern).is_err());
        assert!(fault.reached());
        assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        assert!(worker.submit(vec![[51.0, 30.0, 100.0]], 7.0, SolveFor::Pattern).is_ok());
        assert_eq!(answer.recv_timeout(WAIT), Ok((1, false)));
    }

    #[test]
    fn cancellation_covers_a_running_solve_and_a_queued_delivery() {
        use std::{sync::mpsc, sync::atomic::Ordering};

        let (post, answer) = mpsc::channel();
        let (solving, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (observe, cancelled) = mpsc::channel();
        let worker = SolveWorker::with_solver(
            move |solved, failed, _, flag| { let _ = post.send((solved, failed, flag)); },
            move |lch, _, flag| {
                if lch[0] < 51.0 {
                    let _ = solving.send(());
                    gate.recv_timeout(WAIT).ok()?;
                    let _ = observe.send(flag.load(Ordering::Acquire));
                }
                Some(vec![[550.0, 10.0, 0.1]])
            },
        );
        assert!(worker.submit(vec![[50.0, 30.0, 100.0]], 7.0, SolveFor::Pattern).is_ok());
        assert_eq!(started.recv_timeout(WAIT), Ok(()));
        worker.cancel();
        release.send(()).expect("release the cancelled solver");
        assert_eq!(cancelled.recv_timeout(WAIT), Ok(true));

        assert!(worker.submit(vec![[51.0, 30.0, 100.0]], 7.0, SolveFor::Pattern).is_ok());
        let (solved, failed, flag) = answer.recv_timeout(WAIT).expect("the current solve");
        assert!(!failed);
        assert_eq!(solved[0].0[0].to_bits(), 51.0_f64.to_bits());
        assert!(!flag.load(Ordering::Acquire));
        worker.cancel();
        assert!(flag.load(Ordering::Acquire));
    }
}
