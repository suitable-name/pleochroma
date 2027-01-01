//! The shared sweep worker pool: which order items are claimed in, which threads a row's
//! tilt average gets, the stop flag a panicking worker sets, the refused-thread fallback
//! and the panic a worker raises.

#[cfg(not(target_arch = "wasm32"))]
use super::workers::{Spawner, run_with_spawner};
use super::{
    estimate_seconds, format_duration_estimate, test_support::near,
    workers::{StopOnPanic, claim_order, run_claimed, tilt_threads_for},
};
use crate::solve_policy::SolveCostEstimate;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    Mutex,
    atomic::AtomicUsize,
    mpsc::{self, Sender},
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicBool, Ordering},
};

#[test]
fn the_tilt_average_uses_the_tracer_pool_only_for_a_lone_worker() {
    let lone_worker = if cfg!(target_arch = "wasm32") { Some(1) } else { None };
    assert_eq!(tilt_threads_for(0), lone_worker);
    assert_eq!(tilt_threads_for(1), lone_worker);
    assert_eq!(tilt_threads_for(2), Some(1));
    assert_eq!(tilt_threads_for(15), Some(1));
}

#[test]
fn tilt_estimates_use_the_actual_row_concurrency() {
    let cost = SolveCostEstimate {
        planes: 100,
        meet_derived_tiers: 0,
        has_tier_targets: false,
    };
    let expected = if cfg!(target_arch = "wasm32") {
        // Both loops are serial even if the caller offers several workers.
        [0.0, 252.102_911, 252.102_911, 504.205_822, 1_260.514_555, 2_016.823_288]
    } else {
        // One active worker uses the tracer pool. Two active workers each trace serially
        // even with idle lanes requested. Five rows on four workers need two waves.
        // Eight rows on four workers are instead limited by the 80% efficiency.
        [0.0, 29.57, 29.57, 315.128_638_75, 504.205_822, 630.257_277_5]
    };
    for ((rows, workers), seconds) in [(0, 8), (1, 0), (1, 16), (2, 16), (5, 4), (8, 4)]
        .into_iter()
        .zip(expected)
    {
        let actual = estimate_seconds(rows, true, workers, cost);
        assert!(near(actual, seconds), "{rows} rows on {workers} workers: {actual} vs {seconds}");
    }
    let short = estimate_seconds(1, false, 16, cost);
    assert!(near(short, 0.07), "{short}");
    assert_eq!(format_duration_estimate(short), "under a second");
}

#[test]
fn the_stop_guard_sets_the_flag_only_on_panic() {
    let flag = AtomicBool::new(false);
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let _guard = StopOnPanic(&flag);
        panic!("worker panic");
    }));
    assert!(panicked.is_err());
    assert!(
        flag.load(Ordering::Relaxed),
        "a panicking worker stops the others"
    );
    let clear = AtomicBool::new(false);
    {
        let _guard = StopOnPanic(&clear);
    }
    assert!(
        !clear.load(Ordering::Relaxed),
        "a normal return leaves the flag clear"
    );
}

/// Signals on drop, so the test learns when the worker thread has run to its end, after the
/// worker's panic has unwound through the stop guard or the worker returned normally.
#[cfg(not(target_arch = "wasm32"))]
struct SignalOnDrop(Sender<()>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for SignalOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// A spawner that starts a real thread around the work and reports when that thread's work
/// ends.
#[cfg(not(target_arch = "wasm32"))]
struct WatchingSpawner {
    finished: Mutex<Sender<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Spawner for WatchingSpawner {
    fn launch<'scope, 'env, F, R>(
        &self,
        scope: &'scope std::thread::Scope<'scope, 'env>,
        name: &str,
        work: F,
    ) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, R>>
    where
        F: FnOnce() -> R + Send + 'scope,
        R: Send + 'scope,
    {
        let finished = self.finished.lock().expect("lock").clone();
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn_scoped(scope, move || {
                let _signal = SignalOnDrop(finished);
                work()
            })
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_panicking_item_stops_the_others_and_keeps_its_message() {
    let total = 4;
    let caller = std::thread::current().id();
    let evaluated = AtomicUsize::new(0);
    let waited = AtomicBool::new(false);
    let cancel = AtomicBool::new(false);
    let progress = |_: usize, _: usize| {};
    let (finished_tx, finished_rx) = mpsc::channel();
    let finished_rx = Mutex::new(finished_rx);
    let evaluate = |index: usize| -> Option<usize> {
        evaluated.fetch_add(1, Ordering::SeqCst);
        if std::thread::current().id() == caller {
            // The calling worker waits here until the extra worker's panic has run its
            // course, so its next claim comes strictly after the stop flag is set.
            if !waited.swap(true, Ordering::SeqCst) {
                finished_rx
                    .lock()
                    .expect("lock")
                    .recv()
                    .expect("the worker finished");
            }
            Some(index)
        } else {
            panic!("item zero");
        }
    };
    let spawner = WatchingSpawner {
        finished: Mutex::new(finished_tx),
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        run_with_spawner(total, 2, None, &cancel, &progress, &evaluate, &spawner)
    }));
    let payload = outcome.expect_err("the panic reaches the caller");
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
    assert_eq!(message, Some("item zero"));
    let ran = evaluated.load(Ordering::SeqCst);
    assert!(
        ran < total,
        "the other workers stop once one panics: {ran} of {total} items ran"
    );
}

/// A spawner whose threads the OS always refuses.
#[cfg(not(target_arch = "wasm32"))]
struct RefusingSpawner;

#[cfg(not(target_arch = "wasm32"))]
impl Spawner for RefusingSpawner {
    fn launch<'scope, 'env, F, R>(
        &self,
        _scope: &'scope std::thread::Scope<'scope, 'env>,
        _name: &str,
        _work: F,
    ) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, R>>
    where
        F: FnOnce() -> R + Send + 'scope,
        R: Send + 'scope,
    {
        Err(std::io::Error::other("no thread for this worker"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_refused_thread_leaves_the_work_to_the_calling_thread() {
    let cancel = AtomicBool::new(false);
    let finished = AtomicUsize::new(0);
    let progress = |_: usize, _: usize| {
        finished.fetch_add(1, Ordering::Relaxed);
    };
    let evaluate = |index: usize| Some(index * 10);
    let found = run_with_spawner(10, 3, None, &cancel, &progress, &evaluate, &RefusingSpawner);
    assert_eq!(finished.load(Ordering::Relaxed), 10);
    let expected: Vec<(usize, usize)> = (0..10).map(|index| (index, index * 10)).collect();
    assert_eq!(
        found, expected,
        "the calling thread does every item, in order"
    );
}

#[test]
fn the_first_claim_is_the_named_item() {
    let named: Vec<Option<usize>> = (0..=5).map(|k| claim_order(k, 5, Some(2))).collect();
    assert_eq!(
        named,
        vec![Some(2), Some(0), Some(1), Some(3), Some(4), None],
        "the named item first, then the rest in order without it"
    );
    let plain: Vec<Option<usize>> = (0..=5).map(|k| claim_order(k, 5, None)).collect();
    assert_eq!(
        plain,
        vec![Some(0), Some(1), Some(2), Some(3), Some(4), None],
        "without a named item the plan order stands"
    );
    assert_eq!(
        claim_order(0, 5, Some(5)),
        Some(0),
        "outside the plan is no item"
    );
    assert_eq!(claim_order(0, 0, Some(0)), None);
}

#[test]
fn the_runner_returns_every_item_in_order_for_any_worker_count() {
    let expected: Vec<(usize, usize)> = (0..37).map(|index| (index, index * 2)).collect();
    for workers in [1, 3, 16] {
        let cancel = AtomicBool::new(false);
        let progress = |_: usize, _: usize| {};
        let evaluate = |index: usize| Some(index * 2);
        let mut found = run_claimed(37, workers, None, &cancel, &progress, &evaluate);
        found.sort_by_key(|(index, _)| *index);
        assert_eq!(found, expected, "{workers} workers");
    }
}
