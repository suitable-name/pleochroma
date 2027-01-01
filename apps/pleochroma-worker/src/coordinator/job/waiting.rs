//! A request that finds every worker connection busy waits for its turn.
//!
//! [`WaitQueue`] is one first-come-first-served queue of the requests that have no lane yet.
//! A waiting request fails only when no worker that could take it is joined at all
//! ([`Waited::NoWorkers`]) or when it is cancelled itself ([`Waited::Cancelled`]); every
//! other case is a wait for its turn. The emitter keeps heartbeating the viewer
//! with `PROGRESS` meanwhile, so the client does not time out.
//!
//! The wait sleeps on the registry's change counter ([`Registry::wait_changed`]): a
//! connection that comes back idle, registers or leaves moves it, and so does a request that
//! leaves the queue. Nothing polls: the request's own cancel flag has a wake-up too, the
//! hook the producer registers on its sink (`ProducerSink::on_cancel`, it calls
//! [`Registry::wake`]), so a wait has no time limit and no recheck.
//!
//! The turn is judged per worker, at the moment it is checked out ([`Place::may_take`]): a
//! request takes a connection only when no request that came earlier could take it. A
//! judgement over a list of idle workers read before the checkout would let a later request
//! overtake an earlier one whenever a connection came back idle in between.
//!
//! Late workers: a running job's feed ([`super::late::LateLanes`]) takes an idle connection
//! only when no waiting request could use it ([`WaitQueue::wants`]), so a job that is
//! running cannot starve the ones that wait.
//!
//! Lock order: the registry's entries, then the queue, then whatever an [`Eligible`] reads
//! (a job's excluded workers). The checks run inside the registry's checkout filters.

use crate::coordinator::{Registry, WorkerInfo};
use std::sync::{Arc, Mutex, MutexGuard};

/// What a waiting request could take: a worker its job accepts now (its need, less the
/// workers the job excluded). It must be quick and take no registry or queue lock.
pub(super) type Eligible = Arc<dyn Fn(&WorkerInfo) -> bool + Send + Sync>;

/// What a waiting request ended with.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Waited<T> {
    /// It got its turn and what it took.
    Got(T),
    /// No joined worker could take it any more.
    NoWorkers,
    /// The request was cancelled while it waited.
    Cancelled,
}

/// The requests waiting for a worker, in arrival order.
#[derive(Default)]
pub struct WaitQueue {
    state: Mutex<Waiting>,
}

#[derive(Default)]
struct Waiting {
    next: u64,
    /// `(ticket, what the request could take)`, oldest first.
    waiters: Vec<(u64, Eligible)>,
}

/// A request's place in the queue, given up when dropped (and the others told).
pub(super) struct Place<'a> {
    queue: &'a WaitQueue,
    registry: &'a Arc<Registry>,
    ticket: u64,
}

impl WaitQueue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        crate::blocks::lock::lock(&self.state)
    }

    /// Puts a request that could take the workers `eligible` passes at the back of the queue.
    pub(super) fn join<'a>(&'a self, registry: &'a Arc<Registry>, eligible: Eligible) -> Place<'a> {
        let mut state = self.lock();
        let ticket = state.next;
        state.next += 1;
        state.waiters.push((ticket, eligible));
        drop(state);
        Place {
            queue: self,
            registry,
            ticket,
        }
    }

    /// Whether a request that waits could take the worker `info`: a running job leaves such
    /// a worker to the queue.
    pub(super) fn wants(&self, info: &WorkerInfo) -> bool {
        self.lock()
            .waiters
            .iter()
            .any(|(_, eligible)| eligible(info))
    }

    /// How many requests wait.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.lock().waiters.len()
    }
}

impl Place<'_> {
    /// Whether this request may take `worker`: no request that came earlier could take it. A
    /// request behind one that needs something else (a worker that renders HDR, a larger
    /// image) is not held up by it.
    ///
    /// Asked inside the checkout filter, so it judges the connection being checked out, not
    /// a list read earlier. A `true` stays true until the checkout: requests that join later
    /// are behind this one, and the earlier ones can only leave.
    pub(super) fn may_take(&self, worker: &WorkerInfo) -> bool {
        self.queue
            .lock()
            .waiters
            .iter()
            .take_while(|(ticket, _)| *ticket < self.ticket)
            .all(|(_, eligible)| !eligible(worker))
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.queue
            .lock()
            .waiters
            .retain(|(ticket, _)| *ticket != self.ticket);
        // The next request in line looks again.
        self.registry.wake();
    }
}

/// Waits, first come first served, until `take` returns what the request runs on.
///
/// `take` is given the filter a connection it checks out must pass: one `eligible` accepts
/// and no earlier request could take ([`Place::may_take`]). It checks out only through that
/// filter and answers `None` when nothing passes; the wait then goes on. Returns
/// [`Waited::NoWorkers`] as soon as no registered worker is `eligible`, and
/// [`Waited::Cancelled`] when `cancelled` says so. `cancelled` is read before every look; the
/// sleep ends only on a registry change, so whatever sets the flag must call
/// [`Registry::wake`] after it (the producer's cancel hook does).
pub(super) fn wait_for_workers<T>(
    queue: &WaitQueue,
    registry: &Arc<Registry>,
    eligible: &Eligible,
    cancelled: impl Fn() -> bool,
    mut take: impl FnMut(&dyn Fn(&WorkerInfo) -> bool) -> Option<T>,
) -> Waited<T> {
    let place = queue.join(registry, Arc::clone(eligible));
    let mine = |worker: &WorkerInfo| eligible(worker) && place.may_take(worker);
    loop {
        // Read before looking: a change after this point is seen by the wait below.
        let seen = registry.generation();
        if cancelled() {
            return Waited::Cancelled;
        }
        if let Some(got) = take(&mine) {
            return Waited::Got(got);
        }
        if !registry
            .workers()
            .iter()
            .any(|(worker, _)| eligible(worker))
        {
            return Waited::NoWorkers;
        }
        registry.wait_until_changed(seen);
    }
}
