//! The shared worker pool of the one-tier and the two-tier sweep: items are claimed from
//! one counter and each finished item comes back with its plan index whatever the number
//! of workers. The item named `first` (the design's current row or cell) is claimed
//! before the rest, so a stopped sweep keeps its baseline; the others follow in plan order.
//!
//! Native builds run the claim loop on the calling thread, which is always one worker, and
//! start up to `workers - 1` more threads best effort: a thread the OS refuses is skipped
//! and the work goes on with the workers that started. A panic in a worker is a bug: a
//! drop guard sets a stop flag so every other worker stops claiming at once, and the
//! original panic is raised again on the calling thread. A `wasm32` build cannot spawn a
//! thread and runs the same loop on the calling thread alone.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Most worker threads a sweep starts, whatever the machine has.
#[cfg(not(target_arch = "wasm32"))]
pub const MAX_WORKERS: usize = 16;

/// How many worker threads a sweep uses unless told otherwise: one fewer than the
/// machine has (the window keeps one), at least 1 and at most 16. Always 1 on `wasm32`.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn default_worker_count() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |cores| cores.get().saturating_sub(1).max(1))
        .min(MAX_WORKERS)
}

/// How many worker threads a sweep uses unless told otherwise: `wasm32` cannot spawn
/// one.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub const fn default_worker_count() -> usize {
    1
}

/// The workers that can take a row. The calling thread is always available.
pub(super) fn active_workers(rows: usize, requested: usize) -> usize {
    if cfg!(target_arch = "wasm32") {
        1
    } else {
        requested.clamp(1, rows.max(1))
    }
}

/// How many threads a row's tilt average gets inside a sweep of `workers` workers.
///
/// Several native sweep workers each trace their own rows without a nested pool (`Some(1)`).
/// One native worker uses the tracer's pool (`None`). On `wasm32` both loops run inline.
pub(super) const fn tilt_threads_for(workers: usize) -> Option<usize> {
    if cfg!(target_arch = "wasm32") || workers > 1 {
        Some(1)
    } else {
        None
    }
}

/// The work one sweep hands out to its workers: the item count, the caller's callbacks,
/// the next item to claim, the finished count and the stop flag a panicking worker sets.
struct Jobs<'a, T> {
    total: usize,
    /// The item claimed before the rest (the design's current row or cell), when it is a
    /// real item of the plan.
    first: Option<usize>,
    cancel: &'a AtomicBool,
    progress: &'a (dyn Fn(usize, usize) + Sync),
    evaluate: &'a (dyn Fn(usize) -> Option<T> + Sync),
    /// The next item (index into the plan) to claim.
    next: AtomicUsize,
    /// How many items are finished.
    done: AtomicUsize,
    /// Set by a panicking worker as it unwinds; the other workers stop claiming at once.
    stop: AtomicBool,
}

/// A fresh set of jobs over `total` items.
fn jobs<'a, T>(
    total: usize,
    first: Option<usize>,
    cancel: &'a AtomicBool,
    progress: &'a (dyn Fn(usize, usize) + Sync),
    evaluate: &'a (dyn Fn(usize) -> Option<T> + Sync),
) -> Jobs<'a, T> {
    Jobs {
        total,
        first,
        cancel,
        progress,
        evaluate,
        next: AtomicUsize::new(0),
        done: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
    }
}

/// Stops the other workers when the worker holding it panics: its drop sets the stop flag
/// during an unwind and leaves the flag clear on a normal return.
pub(super) struct StopOnPanic<'a>(pub(super) &'a AtomicBool);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

/// Runs the claim loop for `total` items on up to `workers` workers and returns the
/// finished `(index, item)` pairs; `first` is claimed before the rest (see [`claim_order`]).
/// `evaluate` returns `None` to stop the sweep, for a cancellation. A panic in a worker
/// stops the sweep and is raised again on the calling thread.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn run_claimed<T: Send + 'static>(
    total: usize,
    workers: usize,
    first: Option<usize>,
    cancel: &AtomicBool,
    progress: &(dyn Fn(usize, usize) + Sync),
    evaluate: &(dyn Fn(usize) -> Option<T> + Sync),
) -> Vec<(usize, T)> {
    run_with_spawner(
        total,
        workers,
        first,
        cancel,
        progress,
        evaluate,
        &ThreadSpawner,
    )
}

/// The `wasm32` arm of [`run_claimed`]: no thread to spawn, the same loop inline.
#[cfg(target_arch = "wasm32")]
pub(super) fn run_claimed<T: Send + 'static>(
    total: usize,
    _workers: usize,
    first: Option<usize>,
    cancel: &AtomicBool,
    progress: &(dyn Fn(usize, usize) + Sync),
    evaluate: &(dyn Fn(usize) -> Option<T> + Sync),
) -> Vec<(usize, T)> {
    claim_loop(&jobs(total, first, cancel, progress, evaluate))
}

/// [`run_claimed`] with an explicit spawner, so a test can hand in one whose threads the OS
/// always refuses or one that reports when its worker has finished.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn run_with_spawner<T: Send + 'static, S: Spawner>(
    total: usize,
    workers: usize,
    first: Option<usize>,
    cancel: &AtomicBool,
    progress: &(dyn Fn(usize, usize) + Sync),
    evaluate: &(dyn Fn(usize) -> Option<T> + Sync),
    spawner: &S,
) -> Vec<(usize, T)> {
    run_scoped(
        &jobs(total, first, cancel, progress, evaluate),
        workers,
        spawner,
    )
}

/// The item claimed by the `k`-th claim of a sweep over `total` items: `first` when it is a
/// real item of the plan, then the others in plan order skipping `first`; `None` once every
/// item is claimed.
pub(super) fn claim_order(k: usize, total: usize, first: Option<usize>) -> Option<usize> {
    let Some(first) = first.filter(|&index| index < total) else {
        return (k < total).then_some(k);
    };
    if k == 0 {
        return Some(first);
    }
    let index = if k <= first { k - 1 } else { k };
    (index < total).then_some(index)
}

/// The name of the extra worker threads.
#[cfg(not(target_arch = "wasm32"))]
const THREAD_NAME: &str = "angle-sweep-worker";

/// Starts the thread of one extra sweep worker; the production one is a named standard
/// thread joined through the sweep's scope.
#[cfg(not(target_arch = "wasm32"))]
pub(super) trait Spawner {
    /// Starts `work` on a new thread of the given `name`, joined through the returned
    /// handle; `Err` when the OS refuses a thread.
    fn launch<'scope, 'env, F, R>(
        &self,
        scope: &'scope std::thread::Scope<'scope, 'env>,
        name: &str,
        work: F,
    ) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, R>>
    where
        F: FnOnce() -> R + Send + 'scope,
        R: Send + 'scope;
}

/// The production spawner.
#[cfg(not(target_arch = "wasm32"))]
struct ThreadSpawner;

#[cfg(not(target_arch = "wasm32"))]
impl Spawner for ThreadSpawner {
    #[cfg(not(target_arch = "wasm32"))]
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
        let builder = std::thread::Builder::new().name(name.to_owned());
        builder.spawn_scoped(scope, work)
    }
}

/// Runs the jobs on scoped threads: the calling thread is always one worker, the others are
/// started best effort, and the first panic a worker raises is resumed here after every
/// thread has finished.
#[cfg(not(target_arch = "wasm32"))]
fn run_scoped<T: Send + 'static, S: Spawner>(
    jobs: &Jobs<'_, T>,
    workers: usize,
    spawner: &S,
) -> Vec<(usize, T)> {
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
        for _ in 1..workers {
            let work = || claim_loop(jobs);
            if let Some(handle) = spawn_extra(scope, spawner, work) {
                handles.push(handle);
            }
        }
        let mut found = claim_loop(jobs);
        let mut panicked = None;
        for handle in handles {
            match handle.join() {
                Ok(batch) => found.extend(batch),
                Err(payload) => {
                    if panicked.is_none() {
                        panicked = Some(payload);
                    }
                }
            }
        }
        if let Some(payload) = panicked {
            std::panic::resume_unwind(payload);
        }
        found
    })
}

/// Starts one more worker thread through `spawner`; `None` when the OS refuses a thread, so
/// the sweep goes on with the workers that started (the calling thread is always one).
#[cfg(not(target_arch = "wasm32"))]
fn spawn_extra<'scope, 'env, T: Send + 'static, S: Spawner>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    spawner: &S,
    work: impl FnOnce() -> Vec<(usize, T)> + Send + 'scope,
) -> Option<std::thread::ScopedJoinHandle<'scope, Vec<(usize, T)>>> {
    spawner.launch(scope, THREAD_NAME, work).ok()
}

/// One worker: claims the next item until none is left, the sweep is cancelled or another
/// worker panicked, and returns the finished `(index, item)` pairs.
fn claim_loop<T>(jobs: &Jobs<'_, T>) -> Vec<(usize, T)> {
    let _stop_on_panic = StopOnPanic(&jobs.stop);
    let mut finished = Vec::new();
    loop {
        if jobs.cancel.load(Ordering::Relaxed) || jobs.stop.load(Ordering::Relaxed) {
            break;
        }
        let k = jobs.next.fetch_add(1, Ordering::Relaxed);
        let Some(index) = claim_order(k, jobs.total, jobs.first) else {
            break;
        };
        let Some(item) = (jobs.evaluate)(index) else {
            break;
        };
        finished.push((index, item));
        let done = jobs.done.fetch_add(1, Ordering::Relaxed) + 1;
        (jobs.progress)(done, jobs.total);
    }
    finished
}
