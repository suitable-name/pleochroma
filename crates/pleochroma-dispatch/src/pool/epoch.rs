//! [`Epoch`]: the state one [`super::LanePool`] run shares between its lane threads,
//! and the claim / settle / pause steps that keep the in-flight bookkeeping consistent.
//!
//! A claimed chunk is a [`Claim`] guard: dropping it without settling (a panic unwinding
//! out of the lane's loop) returns the range to the cursor, minus the prefix already
//! recorded as merged ([`Claim::record_merged`]: merged samples never go back), and
//! decrements the in-flight count, so a panicking lane can never leave the others
//! waiting for a chunk that no longer has an owner. A lane thread is counted out of the
//! [`Roster`] by a [`LeaveGuard`], so even a panic that escapes the lane's loop cannot
//! leave the run waiting for a lane that is gone.

use super::{LaneSlot, PoolConfig, PoolEvent, PoolStatus, feed::RunOver};
use crate::{CancelToken, Merger, RateModel, SampleCursor, SampleRange};
use pleochroma_net::SceneState;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// How often a waiting lane re-checks the cancel token even without a wake-up.
const POLL: Duration = Duration::from_millis(25);

/// The containment of the caller code one run calls: a panic in it (the event observer, a
/// lane's merge hook, a waker of [`RunOver`], the lane feed) is caught and reported once per
/// run on stderr, and the run goes on. Shared by the epoch and the run's [`RunOver`] signal,
/// so the one report covers every kind of caller code.
pub(super) struct Contained {
    reported: AtomicBool,
    /// How many reports were written: lets a test see that there is one per run.
    #[cfg(test)]
    reports: std::sync::atomic::AtomicU32,
}

impl Contained {
    pub(super) const fn new() -> Self {
        Self {
            reported: AtomicBool::new(false),
            #[cfg(test)]
            reports: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Runs `call`, which is caller code: its value, or `None` when it panicked (the first
    /// panic of the run is reported on stderr, later ones are not).
    pub(super) fn call<T>(&self, call: impl FnOnce() -> T) -> Option<T> {
        if let Ok(value) = catch_unwind(AssertUnwindSafe(call)) {
            return Some(value);
        }
        if !self.reported.swap(true, Ordering::Relaxed) {
            #[cfg(test)]
            self.reports.fetch_add(1, Ordering::SeqCst);
            eprintln!(
                "pleochroma-dispatch: caller code (the event sink, a lane's merge hook, a \
                 wake-up of the run's end or the lane feed) panicked; the run continues and \
                 further such panics of this run are not reported"
            );
        }
        None
    }

    /// How many panics of caller code were reported on stderr.
    #[cfg(test)]
    pub(super) fn reports(&self) -> u32 {
        self.reports.load(Ordering::SeqCst)
    }
}

/// What the idle lanes' lock guards: how many chunks are in flight and which of them
/// wait for the merge frontier.
pub(super) struct SchedState {
    /// Chunks claimed and not yet settled. Guarded together with every claim, so an
    /// idle lane never sees "nothing claimable and nothing in flight" while a claim is
    /// between the cursor and this counter.
    in_flight: u32,
    /// The first sample of every in-flight chunk whose lane waits for the frontier
    /// ([`Epoch::wait_for_frontier`]): the lane holds a traced chunk the merger refused.
    waiting: Vec<u32>,
}

impl SchedState {
    /// How many lanes are tracing: in flight and not waiting for the frontier.
    fn tracing(&self) -> usize {
        usize::try_from(self.in_flight)
            .unwrap_or(usize::MAX)
            .saturating_sub(self.waiting.len())
    }
}

/// The in-flight bookkeeping and the condition variable idle lanes wait on.
pub(super) struct Sched {
    state: Mutex<SchedState>,
    wake: Condvar,
    /// How many times a lane went to sleep on `wake`: lets a test see that a lane is
    /// waiting without guessing at the clock.
    #[cfg(test)]
    sleeps: std::sync::atomic::AtomicU32,
}

impl Sched {
    pub(super) const fn new() -> Self {
        Self {
            state: Mutex::new(SchedState {
                in_flight: 0,
                waiting: Vec::new(),
            }),
            wake: Condvar::new(),
            #[cfg(test)]
            sleeps: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// How many waits on the condition variable were started so far.
    #[cfg(test)]
    pub(super) fn sleeps(&self) -> u32 {
        self.sleeps.load(Ordering::SeqCst)
    }

    fn lock(&self) -> MutexGuard<'_, SchedState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'g>(
        &self,
        guard: MutexGuard<'g, SchedState>,
        timeout: Duration,
    ) -> MutexGuard<'g, SchedState> {
        #[cfg(test)]
        self.sleeps.fetch_add(1, Ordering::SeqCst);
        self.wake
            .wait_timeout(guard, timeout)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }
}

/// How many lane threads of a run are still going, and whether the roster is closed to
/// newcomers. The roster closes the moment the last lane leaves, so a lane fed in after
/// the run has finished is refused (and dropped) instead of starting. Closing raises the
/// run's [`RunOver`] signal for the feed.
pub(super) struct Roster {
    state: Mutex<RosterState>,
    over: RunOver,
}

struct RosterState {
    active: usize,
    closed: bool,
}

/// Counts one lane out of `state`; a lane that leaves an empty roster is a bug (debug
/// builds say so), and the count stays at zero.
fn count_out(state: &mut RosterState) {
    debug_assert!(state.active > 0, "a lane left a roster that was empty");
    state.active = state.active.saturating_sub(1);
}

impl Roster {
    /// A roster with `active` lanes about to start (closed already when there are none);
    /// the wakers of its [`RunOver`] signal are caller code run under `contained`.
    pub(super) fn new(active: usize, contained: Arc<Contained>) -> Self {
        Self {
            state: Mutex::new(RosterState {
                active,
                closed: active == 0,
            }),
            over: RunOver::in_run(active == 0, contained),
        }
    }

    fn lock(&self) -> MutexGuard<'_, RosterState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether every lane has left.
    pub(super) fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// The signal that is raised when the roster closes.
    pub(super) const fn over(&self) -> &RunOver {
        &self.over
    }

    /// Counts one more lane in; `false` when the run has already ended.
    pub(super) fn try_join(&self) -> bool {
        let mut state = self.lock();
        if state.closed {
            return false;
        }
        state.active += 1;
        true
    }

    /// A lane thread finished: counts it out and closes the roster with the last one.
    pub(super) fn leave(&self) {
        let mut state = self.lock();
        count_out(&mut state);
        let closes = state.active == 0 && !state.closed;
        if closes {
            state.closed = true;
        }
        drop(state);
        if closes {
            self.over.raise();
        }
    }

    /// Counts the calling lane out unless it is the only one left (`true`: it left).
    /// Check and decrement are one step, so two lanes removed together can never empty
    /// the pool between them. A lane that is retiring counts itself out with
    /// [`Self::leave`] before it announces the retirement, so this check never counts a
    /// lane that is on its way out as one that stays.
    pub(super) fn leave_unless_last(&self) -> bool {
        let mut state = self.lock();
        let leave = state.active > 1;
        if leave {
            count_out(&mut state);
        }
        drop(state);
        leave
    }

    /// A guard that counts the calling lane thread out when it is dropped, unless it was
    /// disarmed because the lane already left on its own, and marks the lane's `left`
    /// flag either way.
    pub(super) const fn guard<'r>(&'r self, left: &'r AtomicBool) -> LeaveGuard<'r> {
        LeaveGuard {
            roster: self,
            left,
            armed: true,
        }
    }
}

/// Counts a lane thread out of its [`Roster`] on drop, panic or not.
pub(super) struct LeaveGuard<'r> {
    roster: &'r Roster,
    left: &'r AtomicBool,
    armed: bool,
}

impl LeaveGuard<'_> {
    /// The lane has left already: dropping the guard does not count it out again.
    pub(super) const fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for LeaveGuard<'_> {
    fn drop(&mut self) {
        self.left.store(true, Ordering::Relaxed);
        if self.armed {
            self.roster.leave();
        }
    }
}

/// A chunk claimed from the cursor and not yet settled; see the module doc of this file.
pub(super) struct Claim<'e> {
    epoch: &'e Epoch<'e>,
    range: SampleRange,
    /// The prefix of `range` the merger already holds; it never goes back to the cursor.
    merged: u32,
    settled: bool,
}

impl Claim<'_> {
    /// The claimed sample range.
    pub(super) const fn range(&self) -> SampleRange {
        self.range
    }

    /// Records that the prefix `done` of the range is merged, right after the merger
    /// accepted it: whatever happens to the claim from here on, only the tail goes back.
    pub(super) const fn record_merged(&mut self, done: u32) {
        self.merged = done;
    }

    /// Exchange an unmerged waiting chunk for the next retry without dropping the
    /// in-flight count. Otherwise another waiter can see nobody tracing and give up too.
    ///
    /// An idle lane may already have taken the retry. In that case dropping this guard
    /// returns its original chunk as usual, without waiting on our own claim.
    pub(super) fn exchange(mut self, want: u32) -> Option<Self> {
        let epoch = self.epoch;
        let state = epoch.sched.lock();
        if self.merged != 0 || epoch.cancel.is_cancelled() {
            return None;
        }
        let next = epoch.cursor.claim_any(want)?;
        epoch.cursor.requeue(self.range);
        self.range = next;
        drop(state);
        epoch.sched.wake.notify_all();
        epoch.roster.over().poke();
        Some(self)
    }

    /// Settles the chunk: the prefix `done` was merged, the tail goes back to the cursor.
    pub(super) fn settle(mut self, done: u32) {
        self.settled = true;
        self.epoch.release(self.range, done);
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if !self.settled {
            self.epoch.release(self.range, self.merged);
        }
    }
}

/// What a lane that holds a chunk the merger refused does after waiting once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wake {
    /// Offer the chunk to the merger again: the frontier moved, or the wait ran its poll
    /// interval.
    Retry,
    /// The progress rule: give the chunk up and trace the range at the frontier.
    GiveUp,
    /// The run was cancelled.
    Cancelled,
}

/// Everything one run's lanes share. Built by `LanePool::run_unchecked`.
pub(super) struct Epoch<'a> {
    pub(super) scene: &'a SceneState,
    pub(super) cursor: SampleCursor,
    pub(super) merger: &'a Merger,
    pub(super) cancel: &'a CancelToken,
    pub(super) events: &'a (dyn Fn(PoolEvent) + Sync),
    pub(super) config: &'a PoolConfig,
    /// The run's sample count.
    pub(super) target: u32,
    /// `width * height`.
    pub(super) pixels: usize,
    pub(super) sched: Sched,
    /// Every registered lane (this one included), for [`Self::want`]'s
    /// share-of-what-is-left computation. Starts as the pool's lanes and grows when lanes
    /// join the running epoch (a lane's index never changes); the pool takes it back when
    /// the run ends.
    pub(super) lanes: Mutex<Vec<Arc<LaneSlot>>>,
    /// Which lane threads are still going.
    pub(super) roster: Roster,
    /// How the run was ended by a failure that no retry can fix, if it was (the first one
    /// wins); see [`Self::fail_run`] and [`Self::fail_lane`].
    pub(super) fatal: Mutex<Option<PoolStatus>>,
    /// The containment of the caller code of this run (the panic report is once per run).
    pub(super) contained: Arc<Contained>,
}

impl Epoch<'_> {
    fn lock_lanes(&self) -> MutexGuard<'_, Vec<Arc<LaneSlot>>> {
        self.lanes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many lanes are registered so far.
    pub(super) fn lane_count(&self) -> usize {
        self.lock_lanes().len()
    }

    /// Whether a lane that joins now would have anything to claim: the run is not cancelled
    /// and samples are left unclaimed (never claimed, or a failed lane's range given back).
    /// A lane added while this is false only waits for chunks in flight, holding its worker
    /// idle for the tail of the run.
    pub(super) fn wants_lanes(&self) -> bool {
        !self.cancel.is_cancelled() && !self.cursor.fully_claimed()
    }

    /// Blocks, with no timeout, until [`Self::wants_lanes`] holds or the run is over;
    /// whether lanes are wanted. [`Self::release`] wakes it when a range goes back to the
    /// cursor, and [`RunOver::raise`] when the run ends (a cancelled run ends once its
    /// lanes have left).
    pub(super) fn wait_until_lanes_wanted(&self) -> bool {
        self.roster.over().wait_while(|| !self.wants_lanes());
        !self.roster.over().is_over() && self.wants_lanes()
    }

    /// Registers a lane that joins the running epoch and returns its index.
    pub(super) fn push_lane(&self, slot: Arc<LaneSlot>) -> usize {
        let mut lanes = self.lock_lanes();
        lanes.push(slot);
        lanes.len() - 1
    }

    /// Delivers `event` to the run's observer. The observer is caller code: a panic in
    /// it is caught (reported once per run on stderr) and the run goes on.
    pub(super) fn emit(&self, event: PoolEvent) {
        self.contain(|| (self.events)(event));
    }

    /// Runs `call`, which is caller code (the event observer, or a lane's
    /// [`crate::WorkerLane::chunk_merged`]): a panic in it is caught and reported once per
    /// run on stderr, and the run goes on.
    pub(super) fn contain(&self, call: impl FnOnce()) {
        self.contained.call(call);
    }

    /// Ends the run because a merge failed in a way no retry can fix (an overlap, a range
    /// outside the merger's range, a panic inside the merger): records `error` (the first
    /// one wins), raises the cancel token so every lane stops, and wakes the idle ones.
    pub(super) fn fail_run(&self, error: String) {
        self.end_run(PoolStatus::MergeFailed { error });
    }

    /// Ends the run because a lane gave a reason no retry can fix
    /// ([`crate::WorkerLane::fatal`]); otherwise like [`Self::fail_run`].
    pub(super) fn fail_lane(&self, error: String) {
        self.end_run(PoolStatus::LaneRefused { error });
    }

    fn end_run(&self, status: PoolStatus) {
        let mut fatal = self.fatal.lock().unwrap_or_else(PoisonError::into_inner);
        if fatal.is_none() {
            *fatal = Some(status);
        }
        drop(fatal);
        self.cancel.cancel();
        self.sched.wake.notify_all();
    }

    /// How the run was ended by [`Self::fail_run`] or [`Self::fail_lane`], if it was.
    pub(super) fn take_fatal(&self) -> Option<PoolStatus> {
        self.fatal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// The next chunk size for a lane whose own rate model is `rate`: the policy's
    /// calibration chunk while uncalibrated, otherwise a tail-aware, share-aware size
    /// (see [`crate::ChunkPolicy::tail_aware_samples`]) from this lane's current rate,
    /// the samples not claimed yet ([`SampleCursor::unclaimed`]: what other lanes hold in
    /// flight is theirs already), and the summed rate of the lanes still on the roster.
    ///
    /// A [`RateModel::staggered`] lane's first calibrated size is scaled by its one-shot
    /// factor ([`RateModel::take_first_chunk_scale`], clamped to the policy's bounds), so
    /// it starts out of phase with the other lanes of its worker; every later size is
    /// the plain one.
    pub(super) fn want(&self, rate: &Mutex<RateModel>) -> u32 {
        let (current, scale) = {
            let mut model = rate.lock().unwrap_or_else(PoisonError::into_inner);
            if !model.is_calibrated() {
                return self.config.policy.first_chunk_samples();
            }
            (model.rate(), model.take_first_chunk_scale())
        };
        let size = self.config.policy.tail_aware_samples(
            current,
            self.cursor.unclaimed(),
            self.sum_rates(),
        );
        scale.map_or(size, |scale| self.config.policy.scaled_samples(size, scale))
    }

    /// Sum of the current rate (guess or calibrated estimate) of every lane still on the
    /// roster -- cheap for the handful of lanes one job has. A lane that left (retired,
    /// removed or finished) shares nothing of what is left, so it is skipped.
    fn sum_rates(&self) -> f64 {
        self.lock_lanes()
            .iter()
            .filter(|slot| !slot.has_left())
            .map(|slot| {
                slot.rate
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .rate()
            })
            .sum()
    }

    /// Claims up to `want` samples, waiting while nothing is claimable but another
    /// lane still has a chunk in flight (it may fail and return a remainder). `None`
    /// when cancelled or when nothing is left and nothing can come back.
    ///
    /// The lanes claim through [`Self::claim_sized`]; this fixed-size form is the tests'.
    #[cfg(test)]
    pub(super) fn claim(&self, want: u32) -> Option<Claim<'_>> {
        let state = self.sched.lock();
        self.claim_locked(state, want)
    }

    /// [`Self::claim`] for a lane whose own rate model is `rate`, with the chunk size
    /// ([`Self::want`]) worked out under the scheduler lock.
    ///
    /// Two lanes that size their chunks before either claims both see the same unclaimed
    /// count, so each takes a full share of it (two equal lanes of a
    /// 240-sample run claimed 100 and 100, not 100 and 70). Sizing and claiming under one lock
    /// makes the second lane see what the first took.
    pub(super) fn claim_sized(&self, rate: &Mutex<RateModel>) -> Option<Claim<'_>> {
        let state = self.sched.lock();
        let want = self.want(rate);
        self.claim_locked(state, want)
    }

    /// The loop of [`Self::claim`], entered with the scheduler lock held.
    fn claim_locked(&self, mut state: MutexGuard<'_, SchedState>, want: u32) -> Option<Claim<'_>> {
        loop {
            if self.cancel.is_cancelled() {
                return None;
            }
            if let Some(range) = self.cursor.claim_any(want) {
                state.in_flight += 1;
                return Some(Claim {
                    epoch: self,
                    range,
                    merged: 0,
                    settled: false,
                });
            }
            if state.in_flight == 0 {
                return None;
            }
            state = self.sched.wait(state, POLL);
        }
    }

    /// Ends a claimed chunk of which the prefix `done` was merged: returns the tail to
    /// the cursor for any lane and wakes every waiting lane.
    fn release(&self, range: SampleRange, done: u32) {
        let tail = range.after_prefix(done);
        let mut state = self.sched.lock();
        if !tail.is_empty() {
            self.cursor.requeue(tail);
        }
        state.in_flight = state.in_flight.saturating_sub(1);
        drop(state);
        self.sched.wake.notify_all();
        if !tail.is_empty() {
            // The cursor has samples again: the feeder may ask for lanes.
            self.roster.over().poke();
        }
    }

    /// One wait of a lane that holds the traced chunk starting at `held_first`, which the
    /// merger refused while its frontier stood at `seen`. Returns when the frontier moved
    /// or one poll interval passed ([`Wake::Retry`]: offer the chunk again), when the run
    /// was cancelled, or by the progress rule ([`Wake::GiveUp`]): no lane is tracing, work
    /// is claimable and this lane holds the highest waiting range, so it gives its chunk
    /// up and the frontier range gets traced. The lane's claim settling (or any lane
    /// failing a chunk) wakes the wait early.
    pub(super) fn wait_for_frontier(&self, seen: u32, held_first: u32) -> Wake {
        let deadline = Instant::now() + POLL;
        let mut state = self.sched.lock();
        state.waiting.push(held_first);
        let wake = loop {
            if self.cancel.is_cancelled() {
                break Wake::Cancelled;
            }
            if self.merger.frontier() != seen {
                break Wake::Retry;
            }
            let highest = state.waiting.iter().all(|&first| first <= held_first);
            if state.tracing() == 0 && highest && !self.cursor.fully_claimed() {
                break Wake::GiveUp;
            }
            let now = Instant::now();
            if now >= deadline {
                break Wake::Retry;
            }
            state = self.sched.wait(state, deadline - now);
        };
        if let Some(at) = state.waiting.iter().position(|&first| first == held_first) {
            state.waiting.swap_remove(at);
        }
        drop(state);
        wake
    }

    /// A failed lane's pause. `true` when the full pause elapsed and work may still
    /// come; `false` (stop now) when cancelled, or when nothing is claimable and no
    /// chunk is in flight -- the other lanes finished everything meanwhile.
    ///
    /// A pause too long to be an [`Instant`] (a backoff near [`Duration::MAX`]) waits for
    /// one of those two conditions only.
    pub(super) fn pause(&self, total: Duration) -> bool {
        let deadline = Instant::now().checked_add(total);
        let mut state = self.sched.lock();
        loop {
            if self.cancel.is_cancelled() || (state.in_flight == 0 && self.cursor.fully_claimed()) {
                return false;
            }
            let slice = match deadline {
                Some(deadline) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return true;
                    }
                    (deadline - now).min(POLL)
                }
                None => POLL,
            };
            state = self.sched.wait(state, slice);
        }
    }
}

#[cfg(test)]
mod tests;
