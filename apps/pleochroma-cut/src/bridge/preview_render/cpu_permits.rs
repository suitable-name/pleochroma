//! A process-wide permit pool bounding the tracer threads a preview batch starts on the
//! processor.
//!
//! Two kinds of pictures are traced there: every Ray-Traced one, and a path-traced one the
//! graphics card does not draw. Both split one picture over threads. Unbounded, every lane spawns
//! `available_parallelism` threads: on a 16-core host, 15 lanes ran 240 threads that
//! thrash each other's caches.
//!
//! The same design as the worker's `THREAD_PERMITS`
//! (`apps/pleochroma-worker/src/render_core/mod.rs`): a counting semaphore sized to
//! `available_parallelism`, released by an RAII guard so a panicking tracer never leaks
//! permits. A lane asks for its fair share, `cores / lanes_in_the_fallback`, and the renderer
//! spawns exactly as many threads as it was granted, so lanes share the pool instead of
//! queueing behind one another. Per-row results are independent of which thread claims a
//! row, so the output is bit-identical.

use std::{
    sync::{
        Condvar, LazyLock, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

/// A counting semaphore over CPU tracer threads.
struct CpuPermits {
    /// Total capacity, fixed at construction.
    capacity: usize,
    /// Permits currently unclaimed, guarded by the mutex the condvar waits on.
    available: Mutex<usize>,
    /// Notified whenever permits come back, so a blocked acquire re-checks.
    freed: Condvar,
    /// Lanes currently inside (or waiting for) a fallback render; the divisor of the
    /// fair share.
    lanes: AtomicUsize,
}

impl CpuPermits {
    fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            available: Mutex::new(capacity),
            freed: Condvar::new(),
            lanes: AtomicUsize::new(0),
        }
    }

    /// Blocks until at least one permit is free, then claims up to `wanted` (clamped to
    /// `1..=capacity`) of what is free; returns how many were claimed.
    fn acquire(&self, wanted: usize) -> usize {
        let wanted = wanted.clamp(1, self.capacity);
        let mut available = self
            .available
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while *available == 0 {
            available = self
                .freed
                .wait(available)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let taken = wanted.min(*available);
        *available -= taken;
        drop(available);
        taken
    }

    /// Returns `held` permits and wakes every waiter.
    fn release(&self, held: usize) {
        let mut available = self
            .available
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *available += held;
        drop(available);
        self.freed.notify_all();
    }

    /// Registers this lane, then blocks until at least one permit is free and claims up to
    /// `min(cores, max(1, cores / lanes))` of them.
    ///
    /// Called around one CPU-fallback render. The grant shrinks as lanes arrive and grows as
    /// they leave: one active lane gets every core, and 15 lanes on 16 cores get one thread
    /// each.
    fn share(&self) -> CpuPermitGuard<'_> {
        let lanes = self.lanes.fetch_add(1, Ordering::AcqRel) + 1;
        let share = (self.capacity / lanes).max(1);
        CpuPermitGuard {
            pool: self,
            held: self.acquire(share),
        }
    }
}

/// The pool, sized once to this machine's `available_parallelism`.
static CPU_PERMITS: LazyLock<CpuPermits> = LazyLock::new(|| {
    CpuPermits::new(thread::available_parallelism().map_or(8, std::num::NonZero::get))
});

/// RAII guard returning its permits to the pool on drop, including on an unwind.
pub(super) struct CpuPermitGuard<'a> {
    /// The pool the permits came from and go back to.
    pool: &'a CpuPermits,
    held: usize,
}

impl CpuPermitGuard<'_> {
    /// How many tracer threads the holder may run.
    pub(super) const fn threads(&self) -> usize {
        self.held
    }
}

impl Drop for CpuPermitGuard<'_> {
    fn drop(&mut self) {
        self.pool.release(self.held);
        self.pool.lanes.fetch_sub(1, Ordering::AcqRel);
    }
}

/// [`CpuPermits::share`] of the program's one pool.
pub(super) fn acquire_share() -> CpuPermitGuard<'static> {
    CPU_PERMITS.share()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        panic::{self, AssertUnwindSafe},
        sync::mpsc::{self, TryRecvError},
        time::Duration,
    };

    /// The free permits and the registered lanes of `pool`.
    fn books(pool: &CpuPermits) -> (usize, usize) {
        let available = *pool.available.lock().unwrap_or_else(PoisonError::into_inner);
        (available, pool.lanes.load(Ordering::Acquire))
    }

    #[test]
    fn a_lane_gets_its_fair_share_of_the_cores() {
        for (capacity, lanes, expected) in [(8, 0, 8), (8, 3, 2), (16, 38, 1), (0, 0, 1)] {
            let pool = CpuPermits::new(capacity);
            pool.lanes.store(lanes, Ordering::Release);
            let before = books(&pool);
            let guard = pool.share();
            assert_eq!(guard.threads(), expected, "{capacity} cores, {lanes} lanes");
            drop(guard);
            assert_eq!(books(&pool), before, "{capacity} cores, {lanes} lanes");
        }

        let pool = CpuPermits::new(8);
        assert_eq!(pool.acquire(0), 1);
        assert_eq!(pool.acquire(99), 7, "what is left");

        let pool = CpuPermits::new(8);
        assert_eq!(pool.acquire(7), 7);
        assert_eq!(pool.share().threads(), 1, "the only free one");
        assert_eq!(books(&pool), (1, 0));
    }

    #[test]
    fn a_lane_waits_for_a_free_permit_and_is_woken() {
        let pool = CpuPermits::new(2);
        let first = pool.share();
        assert_eq!(first.threads(), 2);
        let (tx, rx) = mpsc::channel();
        thread::scope(|scope| {
            let waiting = &pool;
            scope.spawn(move || {
                let guard = waiting.share();
                tx.send(guard.threads()).expect("the test listens");
            });
            while pool.lanes.load(Ordering::Acquire) != 2 {
                thread::yield_now();
            }
            assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
            drop(first);
            // The minute only turns a hang into a failure.
            assert_eq!(rx.recv_timeout(Duration::from_secs(60)), Ok(1));
        });
    }

    #[test]
    fn a_panic_gives_the_permits_back() {
        let pool = CpuPermits::new(4);
        let ended = panic::catch_unwind(AssertUnwindSafe(|| {
            let _guard = pool.share();
            panic!("the tracer died");
        }));
        assert!(ended.is_err());
        assert_eq!(books(&pool), (4, 0));
        assert_eq!(pool.share().threads(), 4);
    }
}
