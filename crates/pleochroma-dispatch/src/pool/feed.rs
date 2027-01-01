//! Lanes that join a run already in progress: [`LaneFeed`] and the thread that polls it.
//!
//! A late lane claims from the same [`crate::SampleCursor`] as the lanes that started
//! with the run (a requeued range first, fresh samples after) and merges into the same
//! [`crate::Merger`], so it takes part in the epoch exactly like any other lane. The
//! merger folds chunks in ascending `first_sample` order whichever lane traced them, so a
//! lane's start time cannot change which samples end up in the image, only which lane
//! traced which chunk.

use super::{
    LaneSlot, PoolEvent,
    epoch::{Contained, Epoch},
    lane_loop::{self, LaneExit},
};
use crate::{RateModel, SampleRange, WorkerLane};
use std::{
    io,
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::Duration,
};

/// How long the feeder thread waits inside one [`LaneFeed::next`] call at most: the
/// upper bound for a feed that ignores its [`RunOver`] signal.
const FEED_WAIT: Duration = Duration::from_millis(50);

/// A wake-up for the thread that polls a [`LaneFeed`]: raised once the run is over (the
/// last lane has left, so lanes offered from now on are dropped unused).
///
/// A feed waits on it together with its own source, so the run does not have to wait
/// for the end of a whole [`LaneFeed::next`] wait before it can return.
pub struct RunOver {
    state: Mutex<OverState>,
    changed: Condvar,
    /// The containment the wakers run under: a waker is caller code, and it runs inside
    /// the roster's `leave`, where a panic must not unwind.
    contained: Arc<Contained>,
    /// How many times [`Self::wait_while`] went to sleep: lets a test see that the feeder
    /// is blocked without guessing at the clock.
    #[cfg(test)]
    sleeps: std::sync::atomic::AtomicU32,
}

struct OverState {
    over: bool,
    /// Called once when the signal is raised.
    wakers: Vec<Box<dyn Fn() + Send + Sync>>,
}

impl RunOver {
    /// A signal that is raised already when `over`, for driving a [`LaneFeed`] by hand
    /// (the test of a feed): a run's own signal is made and raised by the pool, and a
    /// signal made here is never raised by anyone.
    #[must_use]
    pub fn new(over: bool) -> Self {
        Self::in_run(over, Arc::new(Contained::new()))
    }

    /// The signal of one run, whose wakers run under the run's `contained` caller code.
    pub(super) fn in_run(over: bool, contained: Arc<Contained>) -> Self {
        Self {
            state: Mutex::new(OverState {
                over,
                wakers: Vec::new(),
            }),
            changed: Condvar::new(),
            contained,
            #[cfg(test)]
            sleeps: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Blocks, without a timeout, while `blocked` holds and the run is not over. `blocked`
    /// is checked under the signal's lock, so a change made before [`Self::poke`] cannot
    /// be missed; whatever makes it false must call `poke` afterwards.
    pub(super) fn wait_while(&self, mut blocked: impl FnMut() -> bool) {
        let mut state = self.lock();
        while !state.over && blocked() {
            #[cfg(test)]
            self.sleeps
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(state);
    }

    /// Wakes the threads in [`Self::wait_while`] to check their condition again.
    pub(super) fn poke(&self) {
        drop(self.lock());
        self.changed.notify_all();
    }

    /// How many times a thread went to sleep in [`Self::wait_while`] so far.
    #[cfg(test)]
    pub(super) fn sleeps(&self) -> u32 {
        self.sleeps.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, OverState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the run is over.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.lock().over
    }

    /// Blocks until the run is over or `timeout` has passed; whether it is over.
    #[must_use]
    pub fn wait(&self, timeout: Duration) -> bool {
        let (guard, _) = self
            .changed
            .wait_timeout_while(self.lock(), timeout, |state| !state.over)
            .unwrap_or_else(PoisonError::into_inner);
        let over = guard.over;
        drop(guard);
        over
    }

    /// Registers `waker`, which is called once when the run is over (at once when it
    /// already is): for a feed that waits on something other than this signal, such as a
    /// channel, and wakes that wait from here.
    ///
    /// A waker is caller code and runs where the last lane leaves the run: a panic in it is
    /// caught and reported once per run, and the run goes on.
    pub fn notify_on_over(&self, waker: impl Fn() + Send + Sync + 'static) {
        let mut state = self.lock();
        if state.over {
            drop(state);
            self.contained.call(waker);
        } else {
            state.wakers.push(Box::new(waker));
        }
    }

    /// Raises the signal: wakes every waiter and calls the registered wakers, each one
    /// under the run's containment of caller code.
    pub(super) fn raise(&self) {
        let mut state = self.lock();
        state.over = true;
        let wakers = std::mem::take(&mut state.wakers);
        drop(state);
        self.changed.notify_all();
        for waker in wakers {
            self.contained.call(waker);
        }
    }
}

/// A source of lanes that join a run in progress (see
/// [`LanePool::run_into_fed`](super::LanePool::run_into_fed)).
pub trait LaneFeed: Sync {
    /// Waits up to `wait` for lanes to add and returns them with their starting rate
    /// models, or an empty list. The first returned lane gets the event index
    /// `first_index`, the next one `first_index + 1`, and so on, so an implementation
    /// can set up whatever it keys by lane index before the lane starts.
    ///
    /// `over` is raised when the run ends: a feed that would otherwise block for the whole
    /// `wait` returns at once when it is ([`RunOver::wait`], or
    /// [`RunOver::notify_on_over`] to wake another kind of wait). A feed that ignores it is
    /// noticed to be late only after `wait`, which the pool keeps at 50 ms.
    ///
    /// Called repeatedly from one thread until the run ends; lanes returned after the
    /// last lane has left are dropped unused. A panic in it is caught and reported once per
    /// run; the feed is not asked again then, and the run goes on without late lanes.
    fn next(
        &self,
        first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)>;

    /// The pool did not start the lane it was given under event index `index` (the run was
    /// cancelled, the last unclaimed samples were taken while the feed looked, or the last
    /// lane had left): the lane is dropped unused. Every lane [`Self::next`] returns is
    /// either started under `first_index + i` or reported here with that same `index`, so
    /// a feed that keyed state by the index (a connection it checked out, a slot, a memory
    /// reservation) releases it here. Once a lane of a call is declined, every later lane
    /// of that call is declined too, so the lanes that did start are always the first ones.
    ///
    /// Called from the feeder thread, once per declined lane, before the next call of
    /// [`Self::next`]. Does nothing by default.
    fn declined(&self, index: usize) {
        let _ = index;
    }
}

/// Starts lane `index` on its own named scoped thread; the roster counts it out when it
/// ends. A thread the system refuses to spawn is a lane failure.
pub(super) fn spawn_lane<'scope, 'env>(
    scope: &'scope thread::Scope<'scope, 'env>,
    epoch: &'env Epoch<'env>,
    index: usize,
    slot: &Arc<LaneSlot>,
) {
    let running = Arc::clone(slot);
    let spawned = thread::Builder::new()
        .name(format!("dispatch-lane-{index}"))
        .spawn_scoped(scope, move || {
            // Counts the lane out however the thread ends: a panic that escapes the loop
            // must not leave the roster one lane too long (the run, and a feed's poll
            // loop, would wait for a lane that is gone).
            let mut guard = epoch.roster.guard(&running.left);
            if lane_loop::run_lane(epoch, index, &running) == LaneExit::Left {
                guard.disarm();
            }
        });
    if let Err(error) = spawned {
        start_refused(epoch, index, slot, &error);
    }
}

/// The lane's thread could not be started: the lane counts itself out and is reported as
/// failed and retired, without having claimed anything. It never ran, so it has no
/// [`PoolEvent::LaneStarted`]: its two events are the only ones it gets.
pub(super) fn start_refused(epoch: &Epoch<'_>, index: usize, slot: &LaneSlot, error: &io::Error) {
    slot.left.store(true, std::sync::atomic::Ordering::Relaxed);
    epoch.roster.leave();
    epoch.emit(PoolEvent::LaneFailed {
        lane: index,
        error: format!("the lane's thread could not be started: {error}"),
        returned: SampleRange::clamped(0, 0),
        consecutive_failures: 1,
        pause: None,
    });
    epoch.emit(PoolEvent::LaneRetired {
        lane: index,
        consecutive_failures: 1,
        chunks: 0,
        samples: 0,
    });
}

/// The feeder thread's body: asks `feed` for lanes until the run ends or is cancelled and
/// starts each one that arrives while the roster is still open.
pub(super) fn feed_lanes<'scope, 'env>(
    scope: &'scope thread::Scope<'scope, 'env>,
    epoch: &'env Epoch<'env>,
    feed: &'env dyn LaneFeed,
) {
    while !epoch.roster.is_closed() && !epoch.cancel.is_cancelled() {
        // Nothing unclaimed: the feed is not asked, so no worker is checked out only to
        // sit idle for the tail of the run. The wait has no timeout: a failed lane's
        // range coming back, or the end of the run, wakes it.
        if !epoch.wait_until_lanes_wanted() {
            continue;
        }
        let first_index = epoch.lane_count();
        // The feed is caller code: a panic in it is contained, and a feed that panicked
        // once is not asked again (the run goes on without late lanes).
        let Some(late) = epoch
            .contained
            .call(|| feed.next(first_index, FEED_WAIT, epoch.roster.over()))
        else {
            return;
        };
        let mut starting = true;
        for (offset, (lane, rate)) in late.into_iter().enumerate() {
            let index = first_index + offset;
            // A lane offered when the run was cancelled, or its last samples were claimed
            // while the feed looked, is dropped: its worker goes back to its owner. Every
            // lane after the first declined one is declined too, so a lane that starts has
            // exactly the index `first_index + offset` the feed was promised.
            starting = starting && epoch.wants_lanes() && epoch.roster.try_join();
            if !starting {
                drop((lane, rate));
                epoch.contained.call(|| feed.declined(index));
                continue;
            }
            let slot = Arc::new(LaneSlot::new(lane, rate));
            let pushed = epoch.push_lane(Arc::clone(&slot));
            debug_assert_eq!(pushed, index, "only the feeder registers late lanes");
            spawn_lane(scope, epoch, pushed, &slot);
        }
    }
}
