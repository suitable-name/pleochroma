//! The two hand-off queues of the Stream pipeline (finished GPU results waiting for the encode
//! pool, declined pictures waiting for the CPU workers), bounded so a slow consumer pushes back on
//! the router and the producers instead of letting finished pictures pile up.
//!
//! A push waits while the queue is over its bound and goes on as soon as a worker pops, or when
//! the batch is cancelled (the queue then drains: the workers keep running until it is closed).
//! Workers never push, so a full queue always drains and the wait cannot become a cycle.
//!
//! A push also stops waiting when the queue is closed or when no worker of its kind is alive any
//! more (a worker counts itself out through a [`ConsumerGuard`], also on a panic): it then hands
//! the item back to the caller to finish, so a dead consumer can never strand a producer.

use glam::Vec3;
use std::{
    collections::VecDeque,
    mem::size_of,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The most bytes of finished accumulators (`Vec3` per pixel) that wait for the encode pool. A
/// result that is alone in the queue is always admitted, whatever its size.
pub(super) const MAX_ENCODE_BYTES: usize = 256 << 20;
/// The most pictures that wait for the CPU workers.
pub(super) const MAX_CPU_WAITING: usize = 8;
/// How often a blocked push looks at the cancel flag.
const ROOM_POLL: Duration = Duration::from_millis(50);

/// Work waiting for the encode pool and for the CPU workers.
pub(super) struct PostState<P> {
    encode: VecDeque<(P, Vec<Vec3>)>,
    encode_bytes: usize,
    cpu: VecDeque<P>,
    closed: bool,
    /// Encode workers that hold their guard.
    encode_consumers: usize,
    /// CPU workers still alive.
    cpu_consumers: usize,
    /// Pushes waiting for room right now.
    #[cfg(test)]
    waiters: usize,
    /// The most pictures that ever waited for the CPU workers.
    #[cfg(test)]
    peak_cpu: usize,
}

/// The two hand-off queues behind one lock.
pub(super) struct PostQueue<P> {
    state: Mutex<PostState<P>>,
    ready: Condvar,
    max_encode_bytes: usize,
    max_cpu: usize,
}

impl<P> Default for PostQueue<P> {
    fn default() -> Self {
        Self::with_limits(MAX_ENCODE_BYTES, MAX_CPU_WAITING)
    }
}

impl<P> PostQueue<P> {
    /// A queue that holds at most `max_encode_bytes` of results and `max_cpu` declined pictures.
    pub(super) const fn with_limits(max_encode_bytes: usize, max_cpu: usize) -> Self {
        Self {
            state: Mutex::new(PostState {
                encode: VecDeque::new(),
                encode_bytes: 0,
                cpu: VecDeque::new(),
                closed: false,
                encode_consumers: 0,
                cpu_consumers: 0,
                #[cfg(test)]
                waiters: 0,
                #[cfg(test)]
                peak_cpu: 0,
            }),
            ready: Condvar::new(),
            max_encode_bytes,
            max_cpu,
        }
    }

    /// Counts one worker of `kind` in; it holds the guard for as long as it runs. Take it
    /// before the worker's thread starts: a refused start drops it.
    #[must_use = "the worker is counted out when the guard drops"]
    pub(super) fn consumer(&self, kind: Consumer) -> ConsumerGuard<'_, P> {
        let mut state = self.lock();
        match kind {
            Consumer::Encode => state.encode_consumers += 1,
            Consumer::Cpu => state.cpu_consumers += 1,
        }
        drop(state);
        ConsumerGuard { queue: self, kind }
    }

    fn lock(&self) -> MutexGuard<'_, PostState<P>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits once for a worker to make room, or for `ROOM_POLL` to pass.
    fn wait_for_room<'a>(
        &self,
        state: MutexGuard<'a, PostState<P>>,
    ) -> MutexGuard<'a, PostState<P>> {
        #[cfg(test)]
        let state = {
            let mut state = state;
            state.waiters += 1;
            state
        };
        let (state, _) = self
            .ready
            .wait_timeout(state, ROOM_POLL)
            .unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        let state = {
            let mut state = state;
            state.waiters -= 1;
            state
        };
        state
    }

    /// Queues a finished result for the encode pool, waiting while the queue holds its byte limit
    /// (unless the batch is cancelled). Gives the result back when the queue is closed or no
    /// encode worker is alive: the caller must finish it itself.
    #[must_use]
    pub(super) fn push_encode(
        &self,
        item: P,
        accum: Vec<Vec3>,
        cancel: &AtomicBool,
    ) -> Option<(P, Vec<Vec3>)> {
        let bytes = accum.len() * size_of::<Vec3>();
        let mut state = self.lock();
        while !state.closed
            && state.encode_consumers > 0
            && !state.encode.is_empty()
            && state.encode_bytes + bytes > self.max_encode_bytes
            && !cancel.load(Ordering::Relaxed)
        {
            state = self.wait_for_room(state);
        }
        if state.closed || state.encode_consumers == 0 {
            return Some((item, accum));
        }
        state.encode_bytes += bytes;
        state.encode.push_back((item, accum));
        drop(state);
        self.ready.notify_all();
        None
    }

    /// Queues a picture for the CPU workers, waiting while the queue is full (unless the batch is
    /// cancelled). Gives the picture back when the queue is closed or no CPU worker is alive:
    /// the caller must finish it itself.
    #[must_use]
    pub(super) fn push_cpu(&self, item: P, cancel: &AtomicBool) -> Option<P> {
        let mut state = self.lock();
        while !state.closed
            && state.cpu_consumers > 0
            && state.cpu.len() >= self.max_cpu
            && !cancel.load(Ordering::Relaxed)
        {
            state = self.wait_for_room(state);
        }
        if state.closed || state.cpu_consumers == 0 {
            return Some(item);
        }
        state.cpu.push_back(item);
        #[cfg(test)]
        {
            state.peak_cpu = state.peak_cpu.max(state.cpu.len());
        }
        drop(state);
        self.ready.notify_all();
        None
    }

    /// No more work comes: the workers leave once their queue is empty.
    pub(super) fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }

    /// Pictures waiting for a worker.
    pub(super) fn waiting(&self) -> usize {
        let state = self.lock();
        state.encode.len() + state.cpu.len()
    }

    /// The next result to encode, blocking; `None` once the queue is closed and empty.
    pub(super) fn next_encode(&self) -> Option<(P, Vec<Vec3>)> {
        let mut state = self.lock();
        loop {
            if let Some((item, accum)) = state.encode.pop_front() {
                state.encode_bytes = state
                    .encode_bytes
                    .saturating_sub(accum.len() * size_of::<Vec3>());
                drop(state);
                self.ready.notify_all();
                return Some((item, accum));
            }
            if state.closed {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The next declined picture for the CPU, blocking; `None` once closed and empty.
    pub(super) fn next_cpu(&self) -> Option<P> {
        let mut state = self.lock();
        loop {
            if let Some(item) = state.cpu.pop_front() {
                drop(state);
                self.ready.notify_all();
                return Some(item);
            }
            if state.closed {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Which pool a worker belongs to.
#[derive(Debug, Clone, Copy)]
pub(super) enum Consumer {
    Encode,
    Cpu,
}

/// Counts a worker out of its pool when dropped (it ended or panicked) and wakes the pushes that
/// waited for it.
pub(super) struct ConsumerGuard<'a, P> {
    queue: &'a PostQueue<P>,
    kind: Consumer,
}

impl<P> Drop for ConsumerGuard<'_, P> {
    fn drop(&mut self) {
        let mut state = self.queue.lock();
        let alive = match self.kind {
            Consumer::Encode => &mut state.encode_consumers,
            Consumer::Cpu => &mut state.cpu_consumers,
        };
        *alive = alive.saturating_sub(1);
        drop(state);
        self.queue.ready.notify_all();
    }
}

/// Closes the queue when dropped, so its workers leave whatever ended the scope that runs them
/// (a thread that failed to start, a panic).
pub(super) struct CloseOnDrop<'a, P>(pub(super) &'a PostQueue<P>);

impl<P> Drop for CloseOnDrop<'_, P> {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
mod tests;
