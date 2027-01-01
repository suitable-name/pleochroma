//! The one background queue for path cache maintenance (limit enforcement and "Clear").
//!
//! With one eviction thread per change, a stale lower limit of a burst of changes could
//! finish last and win, so every operation runs on one thread, in submit
//! order; a pending limit is replaced by a newer limit, and a limit that is no longer the
//! current one is skipped when its turn comes. "Clear" keeps its place in the order.

use crate::gui::{background::guarded, thread_start::start_thread};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

/// The name of the thread that runs the operations.
const THREAD: &str = "path-cache-maintenance";

/// One maintenance operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CacheOp {
    /// Evict the least recently used caches until the folder fits this many gigabytes.
    Limit(u32),
    /// Delete every kept path cache.
    Clear,
}

/// The queue contents, guarded by one mutex.
struct State {
    queue: VecDeque<CacheOp>,
    closed: bool,
}

/// What the owner and the worker thread share.
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    /// The newest limit submitted; an older one is skipped before it deletes anything.
    current_limit: AtomicU32,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A single worker thread running [`CacheOp`]s in order. Dropping it lets the thread end
/// after the operation it is running; operations still queued are dropped.
pub(super) struct CacheQueue {
    shared: Arc<Shared>,
}

impl CacheQueue {
    /// Starts the thread, which hands each operation to `run`. When the thread cannot start,
    /// every [`Self::submit`] reports `false`.
    pub(super) fn spawn(mut run: impl FnMut(CacheOp) + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                closed: false,
            }),
            wake: Condvar::new(),
            current_limit: AtomicU32::new(0),
        });
        let thread_shared = Arc::clone(&shared);
        let spawned = start_thread(THREAD, move || {
            while let Some(op) = next_op(&thread_shared) {
                if let CacheOp::Limit(gb) = op
                    && gb != thread_shared.current_limit.load(Ordering::Acquire)
                {
                    // A newer limit was submitted behind this one.
                    continue;
                }
                // An operation that panics does not end the queue.
                let _ = guarded(THREAD, || run(op));
            }
        });
        if let Err(error) = spawned {
            tracing::error!("Could not start the {THREAD} thread: {error}");
            shared.lock().closed = true;
        }
        Self { shared }
    }

    /// Queues `op`. A limit directly behind a pending limit replaces it. Returns `false`
    /// when the thread is gone, so nothing will run the operation.
    pub(super) fn submit(&self, op: CacheOp) -> bool {
        let mut state = self.shared.lock();
        if state.closed {
            return false;
        }
        match op {
            CacheOp::Limit(gb) => {
                self.shared.current_limit.store(gb, Ordering::Release);
                if let Some(back @ CacheOp::Limit(_)) = state.queue.back_mut() {
                    *back = op;
                } else {
                    state.queue.push_back(op);
                }
            }
            CacheOp::Clear => state.queue.push_back(op),
        }
        drop(state);
        self.shared.wake.notify_one();
        true
    }
}

impl Drop for CacheQueue {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
    }
}

/// Blocks until an operation is queued; `None` once the queue is closed.
fn next_op(shared: &Shared) -> Option<CacheOp> {
    let mut state = shared.lock();
    loop {
        if state.closed {
            return None;
        }
        if let Some(op) = state.queue.pop_front() {
            return Some(op);
        }
        state = shared
            .wake
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

#[cfg(test)]
mod tests;
