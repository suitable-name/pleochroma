//! The wake-up of a feed by the end of a run: [`RunOver::notify_on_over`] is the
//! only path a feed that waits on something of its own (a channel) has to learn that the
//! run is over, so it is tested through a real run, and the signal on its own.
//!
//! Every wait of a feed here is 30 s long, far above the pool's own 50 ms: a feed that is
//! woken at all was woken by the end of the run, never by its wait running out.

use super::{
    fake::{FnLane, Signal, span},
    live::run_fed,
    rules::good,
    *,
};
use crate::ChunkResult;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The longest a probing feed waits for the end of the run.
const LONG: Duration = Duration::from_secs(30);

/// What a probing feed saw when its wait ended: whether it was woken, and whether the run
/// was over by then.
type Seen = Mutex<Option<(bool, bool)>>;

/// A feed that asks the run's signal to raise `gate` when the run ends and then blocks on
/// that gate, which is a wait of its own, never on the signal.
struct Registered {
    inside: Arc<Signal>,
    gate: Arc<Signal>,
    seen: Seen,
    asked: AtomicU32,
}

impl LaneFeed for Registered {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        if self.asked.fetch_add(1, Ordering::SeqCst) > 0 {
            let _ = over.wait(wait);
            return Vec::new();
        }
        let gate = Arc::clone(&self.gate);
        over.notify_on_over(move || gate.raise());
        self.inside.raise();
        let woke = self.gate.wait_for(LONG);
        *self.seen.lock().unwrap() = Some((woke, over.is_over()));
        Vec::new()
    }
}

/// A feed that blocks in the signal's own wait.
struct Waiting {
    inside: Arc<Signal>,
    seen: Seen,
    asked: AtomicU32,
}

impl LaneFeed for Waiting {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        if self.asked.fetch_add(1, Ordering::SeqCst) > 0 {
            let _ = over.wait(wait);
            return Vec::new();
        }
        self.inside.raise();
        let woke = over.wait(LONG);
        *self.seen.lock().unwrap() = Some((woke, over.is_over()));
        Vec::new()
    }
}

/// A pool of one lane that holds its first chunk until `inside` is raised (the feeder is
/// inside its first `next`), so the run cannot end before the feed was asked, and answers
/// every chunk with `answer`.
pub(super) fn pool_held_until(
    inside: &Arc<Signal>,
    answer: fn(SampleRange) -> ChunkResult,
) -> LanePool {
    let inside = Arc::clone(inside);
    let first = AtomicBool::new(true);
    let lane = FnLane::new("held", move |_, range, _| {
        if first.swap(false, Ordering::SeqCst) {
            assert!(inside.wait(), "the feeder never reached `next`");
        }
        answer(range)
    });
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(Arc::new(lane), RateModel::new(1000.0));
    pool
}

/// The waker a feed registers with `notify_on_over` is what ends its own wait when the run
/// ends: the feed blocks on a gate of its own for 30 s and is woken by the end of the run,
/// with the run already over. A `raise` that only set the flag would leave it waiting out
/// the 30 s and record `(false, true)`.
#[test]
fn the_waker_of_a_feed_runs_when_the_run_ends() {
    let inside = Arc::new(Signal::new());
    let feed = Registered {
        inside: Arc::clone(&inside),
        gate: Arc::new(Signal::new()),
        seen: Mutex::new(None),
        asked: AtomicU32::new(0),
    };
    let mut pool = pool_held_until(&inside, good);
    let (status, merger, _) = run_fed(&mut pool, span(0, 20), &feed);
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(merger.total(), 20);
    assert_eq!(*feed.seen.lock().unwrap(), Some((true, true)));
}

/// The signal's own wait ends with the run too.
#[test]
fn the_wait_of_a_feed_on_the_signal_ends_with_the_run() {
    let inside = Arc::new(Signal::new());
    let feed = Waiting {
        inside: Arc::clone(&inside),
        seen: Mutex::new(None),
        asked: AtomicU32::new(0),
    };
    let mut pool = pool_held_until(&inside, good);
    let (status, _, _) = run_fed(&mut pool, span(0, 20), &feed);
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(*feed.seen.lock().unwrap(), Some((true, true)));
}

/// A waker on a signal that is over already runs at once; on one that is not, it runs once,
/// however often the signal is raised, and never before.
#[test]
fn a_waker_runs_at_once_when_over_and_exactly_once_when_raised() {
    let counted = || {
        let count = Arc::new(AtomicU32::new(0));
        let tick = Arc::clone(&count);
        (count, move || {
            tick.fetch_add(1, Ordering::SeqCst);
        })
    };
    let contained = || Arc::new(epoch::Contained::new());

    let (count, waker) = counted();
    RunOver::in_run(true, contained()).notify_on_over(waker);
    assert_eq!(count.load(Ordering::SeqCst), 1, "a finished run: at once");

    let (count, waker) = counted();
    let open = RunOver::in_run(false, contained());
    open.notify_on_over(waker);
    assert_eq!(count.load(Ordering::SeqCst), 0, "not before the run ends");
    open.raise();
    open.raise();
    assert_eq!(count.load(Ordering::SeqCst), 1, "exactly once");
    assert!(open.is_over());
}
