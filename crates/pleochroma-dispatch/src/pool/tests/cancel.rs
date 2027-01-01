//! A cancel at every point of a lane's life: before the run starts, in the pause after a
//! failure, while the feeder polls, while a lane waits for work, and at the very end.
//!
//! Each test raises the token at the point it names, from a signal or an event, so the
//! outcome never depends on the clock; a run that ignores the token hangs until the
//! watchdog ends it and fails the test.

use super::{
    fake::{Failure, FnLane, Signal, Values, scene, span},
    live::run_fed,
    rules::{good, pool_with},
    *,
};
use crate::ChunkResult;

/// A token that was raised before the run: nothing is traced, every lane starts and ends
/// with an empty share, and all of the range is missing.
#[test]
fn a_run_cancelled_before_it_starts_traces_nothing() {
    let lane = fake("a", Values::Integer, Duration::ZERO, Failure::Never);
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), std::slice::from_ref(&lane));
    let cancel = CancelToken::new();
    cancel.cancel();
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), span(0, 40), &cancel);
    assert_eq!(outcome.status, PoolStatus::Cancelled { missing: 40 });
    assert_eq!(outcome.count, 0);
    assert_eq!(lane.traced(), Vec::<u32>::new());
    assert_eq!(
        events,
        [
            PoolEvent::LaneStarted { lane: 0 },
            PoolEvent::LaneFinished {
                lane: 0,
                chunks: 0,
                samples: 0
            }
        ]
    );
}

/// A cancel during the pause after a failure ends the pause: with a pause of a minute the
/// run would hit the watchdog if the lane slept it out. The canceller waits for the
/// failure event, so the lane is at (or about to enter) its pause.
#[test]
fn a_cancel_during_a_long_backoff_pause_ends_the_run_at_once() {
    let minute = Duration::from_secs(60);
    let slow = PoolConfig::new(
        ChunkPolicy::fixed(10),
        nz(1),
        Some(nz(3)),
        minute,
        minute,
        DEFAULT_MAX_DEFERRALS,
    );
    let lane = FnLane::new("down", |_, _, _| ChunkResult::failed("down".to_owned()));
    let mut pool = pool_with(lane, slow);
    let failed = Signal::new();
    let cancel = CancelToken::new();
    let events = Mutex::new(Vec::new());
    let outcome = std::thread::scope(|scope| {
        scope.spawn(|| {
            if failed.wait() {
                cancel.cancel();
            }
        });
        run_pool(&mut pool, &scene(2, 2), span(0, 30), &cancel, &|event| {
            if matches!(event, PoolEvent::LaneFailed { .. }) {
                failed.raise();
            }
            events.lock().unwrap().push(event);
        })
    });
    assert_eq!(outcome.status, PoolStatus::Cancelled { missing: 30 });
    let events = events.into_inner().unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRetired { .. })),
        "a cancelled pause is no retirement"
    );
    assert!(matches!(
        events.last(),
        Some(PoolEvent::LaneFinished { .. })
    ));
}

/// A feed that says when it is polled and otherwise waits for the end of the run.
struct Polled(Signal);

impl LaneFeed for Polled {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        self.0.raise();
        let _ = over.wait(wait);
        Vec::new()
    }
}

/// A cancel while the feeder thread polls ends the run: the feeder checks the token
/// between two polls. The lane cancels only once the feed was polled.
#[test]
fn a_cancel_while_the_feeder_polls_ends_the_run() {
    let feed = Arc::new(Polled(Signal::new()));
    let polled = Arc::clone(&feed);
    let lane = FnLane::new("canceller", move |_, _, cancel| {
        assert!(polled.0.wait(), "the feeder never polled");
        cancel.cancel();
        ChunkResult::failed("cancelled".to_owned())
    });
    let mut pool = pool_with(lane, config(ChunkPolicy::fixed(10)));
    let (status, _, events) = run_fed(&mut pool, span(0, 20), &*feed);
    assert_eq!(status, PoolStatus::Cancelled { missing: 20 });
    assert!(matches!(
        events.last(),
        Some(PoolEvent::LaneFinished { .. })
    ));
}

/// A token raised while the last chunk is traced does not turn a finished run into a
/// cancelled one: the chunk is merged, nothing is missing, the run is `Complete`.
#[test]
fn a_run_that_traced_everything_is_complete_even_with_the_token_raised() {
    let calls = AtomicU32::new(0);
    let lane = FnLane::new("last", move |_, range, cancel| {
        if calls.fetch_add(1, Ordering::Relaxed) == 1 {
            cancel.cancel();
        }
        good(range)
    });
    let mut pool = pool_with(lane, config(ChunkPolicy::fixed(10)));
    let cancel = CancelToken::new();
    let range = span(0, 20);
    let (outcome, _) = run_recording(&mut pool, &scene(2, 2), range, &cancel);
    assert!(cancel.is_cancelled(), "the lane raised it");
    assert_eq!(outcome.status, PoolStatus::Complete);
    assert_eq!(outcome.count, 20);
}
