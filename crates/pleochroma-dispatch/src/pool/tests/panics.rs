//! Caller code that panics inside the pool's own threads: a waker of the run-over signal and
//! the lane feed. Neither may unwind a thread of the pool, and the one report on
//! stderr is once per run whatever mix of caller code panics.
//!
//! Orders between threads are made with signals: the lane holds its first chunk until the
//! feeder is inside its first `next`.

use super::{
    fake::{Signal, span},
    live::run_fed,
    over::pool_held_until,
    resilience::with_epoch_of,
    rules::good,
    *,
};
use crate::ChunkResult;
use std::sync::atomic::{AtomicU32, Ordering};

/// Registers a waker that panics, once, and then waits for the end of the run.
struct PanickingWaker {
    inside: Arc<Signal>,
    asked: AtomicU32,
}

impl LaneFeed for PanickingWaker {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        if self.asked.fetch_add(1, Ordering::SeqCst) == 0 {
            over.notify_on_over(|| panic!("a waker panics"));
            self.inside.raise();
        }
        let _ = over.wait(wait);
        Vec::new()
    }
}

/// A chunk that fails with nothing traced.
fn down(_range: SampleRange) -> ChunkResult {
    ChunkResult::failed("connection closed".to_owned())
}

/// A feed whose `next` panics; it raises `inside` first, so the lane (held until then)
/// cannot end the run before the feeder asked.
struct PanickingFeed {
    inside: Arc<Signal>,
    asked: AtomicU32,
}

impl LaneFeed for PanickingFeed {
    fn next(
        &self,
        _first_index: usize,
        _wait: Duration,
        _over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.inside.raise();
        panic!("a feed panics");
    }
}

/// A waker of the run-over signal runs inside the roster's `leave`, on the lane's own
/// thread: a panic in it is contained. A lane that ends normally returns the run's
/// `Complete`, and a lane that retires (the retire path counts it out by hand, with its
/// guard still armed) returns `LanesExhausted`; before, the waker's panic unwound the lane
/// thread, the armed guard counted the lane out a second time and the pool panicked.
#[test]
fn a_run_with_a_panicking_waker_returns_its_status() {
    for (answer, status) in [
        (good as fn(SampleRange) -> ChunkResult, PoolStatus::Complete),
        (down, PoolStatus::LanesExhausted { missing: 20 }),
    ] {
        let inside = Arc::new(Signal::new());
        let feed = PanickingWaker {
            inside: Arc::clone(&inside),
            asked: AtomicU32::new(0),
        };
        let mut pool = pool_held_until(&inside, answer);
        let (got, _, events) = run_fed(&mut pool, span(0, 20), &feed);
        assert_eq!(got, status);
        assert!(
            events.iter().any(|event| matches!(
                event,
                PoolEvent::LaneFinished { .. } | PoolEvent::LaneRetired { .. }
            )),
            "the lane ended and said so: {events:?}"
        );
    }
}

/// A panic in `LaneFeed::next` ends the feeder, not the run: the run returns its status
/// (before, the feeder thread's panic made the thread scope panic) and the feed is asked
/// once.
#[test]
fn a_run_with_a_panicking_feed_returns_its_status() {
    let inside = Arc::new(Signal::new());
    let feed = PanickingFeed {
        inside: Arc::clone(&inside),
        asked: AtomicU32::new(0),
    };
    let mut pool = pool_held_until(&inside, good);
    let (status, merger, _) = run_fed(&mut pool, span(0, 20), &feed);
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(merger.total(), 20);
    assert_eq!(
        feed.asked.load(Ordering::SeqCst),
        1,
        "a feed that panicked is not asked again"
    );
}

/// The panic report is once per run: a sink, a feed and a waker that all panic in one run
/// are reported once together, and each of them is contained (the roster closes, the feeder
/// ends, the event call returns).
#[test]
fn the_panics_of_every_kind_of_caller_code_are_reported_once_per_run() {
    let config = config(ChunkPolicy::fixed(4));
    let sink = |_: PoolEvent| panic!("a sink panics");
    with_epoch_of(10, &config, Vec::new(), 1, &sink, |epoch| {
        assert_eq!(epoch.contained.reports(), 0);
        epoch.emit(PoolEvent::LaneStarted { lane: 0 });
        assert_eq!(epoch.contained.reports(), 1, "the sink's panic is reported");

        let panicking = PanickingFeed {
            inside: Arc::new(Signal::new()),
            asked: AtomicU32::new(0),
        };
        std::thread::scope(|scope| feed::feed_lanes(scope, epoch, &panicking));
        assert_eq!(
            panicking.asked.load(Ordering::SeqCst),
            1,
            "asked once, then ended"
        );
        assert_eq!(
            epoch.contained.reports(),
            1,
            "the feed's panic is not another report"
        );

        epoch
            .roster
            .over()
            .notify_on_over(|| panic!("a waker panics"));
        epoch.roster.leave();
        assert!(
            epoch.roster.is_closed(),
            "the roster closed despite the waker"
        );
        assert_eq!(
            epoch.contained.reports(),
            1,
            "the waker's panic is not another report"
        );
    });
}
