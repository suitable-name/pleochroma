//! How far a running solve is, and its caller's way to end it early.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// How far a running solve is, and its caller's way to end it early: shared between the thread
/// that solves and the one that shows it.
///
/// The solver writes the counters as it goes and decides nothing by them, so a watched solve
/// gives the result of an unwatched one. [`Self::stop`] is the one thing that changes a solve:
/// the search ends where it is and answers with the closest recipe it has found.
#[derive(Debug)]
pub struct SolveProgress {
    search: AtomicUsize,
    with_co_dopant: AtomicBool,
    stage_items: AtomicUsize,
    stage_done: AtomicUsize,
    stage_total: AtomicUsize,
    evals: AtomicUsize,
    /// The bits of the smallest accept metric a search has held (infinite before the first).
    closest: AtomicU64,
    stop: AtomicBool,
}

/// What a [`SolveProgress`] held when it was read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressSnapshot {
    /// The search the solve is in, counted from 1 (0: none has begun).
    ///
    /// A solve without growth chemistry is one search; one whose Fermi level follows the dopants
    /// runs a search a round and, for a color the rounds do not reach, one more with a co-dopant.
    pub search: usize,
    /// Whether that search is the one with a co-dopant.
    pub with_co_dopant: bool,
    /// The items one recipe of the running stage combines (0: no stage has begun).
    pub stage_items: usize,
    /// The combinations of the stage that are done.
    pub stage_done: usize,
    /// All combinations of the stage.
    pub stage_total: usize,
    /// The evaluations the solve has spent.
    pub evals: usize,
    /// The smallest color difference a search has held so far, `None` before the first.
    ///
    /// It is the accept metric: with a second target the weighted combination of the two.
    pub closest_delta_e: Option<f64>,
}

impl Default for SolveProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl SolveProgress {
    /// The progress of a solve that has not begun.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            search: AtomicUsize::new(0),
            with_co_dopant: AtomicBool::new(false),
            stage_items: AtomicUsize::new(0),
            stage_done: AtomicUsize::new(0),
            stage_total: AtomicUsize::new(0),
            evals: AtomicUsize::new(0),
            closest: AtomicU64::new(f64::INFINITY.to_bits()),
            stop: AtomicBool::new(false),
        }
    }

    /// Asks the solve to end where it is and answer with the closest recipe it has found.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether [`Self::stop`] was called.
    #[must_use]
    pub fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The counters as they are now.
    #[must_use]
    pub fn snapshot(&self) -> ProgressSnapshot {
        let closest = f64::from_bits(self.closest.load(Ordering::Relaxed));
        ProgressSnapshot {
            search: self.search.load(Ordering::Relaxed),
            with_co_dopant: self.with_co_dopant.load(Ordering::Relaxed),
            stage_items: self.stage_items.load(Ordering::Relaxed),
            stage_done: self.stage_done.load(Ordering::Relaxed),
            stage_total: self.stage_total.load(Ordering::Relaxed),
            evals: self.evals.load(Ordering::Relaxed),
            closest_delta_e: closest.is_finite().then_some(closest),
        }
    }

    /// A search begins: one more, with no stage yet.
    pub(super) fn begin_search(&self, with_co_dopant: bool) {
        self.search.fetch_add(1, Ordering::Relaxed);
        self.with_co_dopant.store(with_co_dopant, Ordering::Relaxed);
        self.begin_stage(0, 0);
    }

    /// A stage begins: recipes of `items` items, `total` combinations of them.
    pub(super) fn begin_stage(&self, items: usize, total: usize) {
        self.stage_items.store(items, Ordering::Relaxed);
        self.stage_done.store(0, Ordering::Relaxed);
        self.stage_total.store(total, Ordering::Relaxed);
    }

    /// One combination of the stage is done, after `evals` evaluations of the whole solve.
    pub(super) fn combination_done(&self, evals: usize) {
        self.stage_done.fetch_add(1, Ordering::Relaxed);
        self.evals.store(evals, Ordering::Relaxed);
    }

    /// A search holds a recipe whose accept metric is `metric`.
    pub(super) fn found(&self, metric: f64) {
        if metric < f64::from_bits(self.closest.load(Ordering::Relaxed)) {
            self.closest.store(metric.to_bits(), Ordering::Relaxed);
        }
    }
}
