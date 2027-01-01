//! What a lane that was lost reports: the error of its last chunk is an event of its
//! own, in front of the removal, even when the chunk delivered nothing.

use super::{
    fake::{Failure, FakeLane, FnLane, Rendezvous, Signal, Values, scene, span},
    *,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

/// Lane 1 fails its first chunk without a sample ("connection closed") and is lost. The
/// lane's error is reported as `ChunkError` before `LaneRemoved`; before, a lane lost on a
/// chunk that delivered nothing was removed without any word of why. Both lanes hold their
/// first chunk until the other holds its own, so both take part whatever their speed.
#[test]
fn a_lost_lane_that_delivered_nothing_reports_its_error_before_it_is_removed() {
    let gate = Arc::new(Rendezvous::new(2));
    let waiting = Arc::clone(&gate);
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    assert!(waiting.meet(), "the dying lane never held a chunk");
                }
            },
        ),
    );
    let dead = Arc::new(AtomicBool::new(false));
    let (own_dead, meeting) = (Arc::clone(&dead), gate);
    let dying = FnLane::new("dying", move |_, _, _| {
        assert!(meeting.meet(), "the steady lane never held a chunk");
        own_dead.store(true, Ordering::SeqCst);
        ChunkResult::failed("connection closed".to_owned())
    })
    .with_lost(move || dead.load(Ordering::SeqCst));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::clone(&steady) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    pool.add_lane(Arc::new(dying), RateModel::new(1000.0));
    let (outcome, events) =
        run_recording(&mut pool, &scene(1, 1), span(0, 40), &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::Complete);
    let own: Vec<&PoolEvent> = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                PoolEvent::ChunkError { lane: 1, .. } | PoolEvent::LaneRemoved { lane: 1, .. }
            )
        })
        .collect();
    let [
        PoolEvent::ChunkError { done, error, .. },
        PoolEvent::LaneRemoved { .. },
    ] = own[..]
    else {
        panic!(
            "expected the error and then the removal of lane 1: {own:?}; all events: {events:?}"
        );
    };
    assert_eq!((*done, error.as_str()), (0, "connection closed"));
}

/// A lost lane is removed with its
/// error even when the other lane could finish its requeued chunk first. Here `lost` only
/// answers once the steady lane has finished, or after a short wait. The pool settled the
/// short chunk before it asked `lost`, so the steady lane traced the requeued range and left,
/// and the lost lane counted itself the last one: no `ChunkError`, no `LaneRemoved`. The pool
/// now asks while the chunk is in flight, when the steady lane waits on it.
#[test]
fn a_lost_lane_is_removed_even_when_the_other_lane_could_finish_its_chunk() {
    let gate = Arc::new(Rendezvous::new(2));
    let waiting = Arc::clone(&gate);
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    assert!(waiting.meet(), "the dying lane never held a chunk");
                }
            },
        ),
    );
    let steady_finished = Arc::new(Signal::new());
    let dead = Arc::new(AtomicBool::new(false));
    let (own_dead, meeting) = (Arc::clone(&dead), gate);
    let finished = Arc::clone(&steady_finished);
    let dying = FnLane::new("dying", move |_, _, _| {
        assert!(meeting.meet(), "the steady lane never held a chunk");
        own_dead.store(true, Ordering::SeqCst);
        ChunkResult::failed("connection closed".to_owned())
    })
    .with_lost(move || {
        if !dead.load(Ordering::SeqCst) {
            return false;
        }
        // Give the steady lane every chance to finish and leave before the answer.
        if finished.wait_for(Duration::from_millis(300)) {
            thread::sleep(Duration::from_millis(50));
        }
        true
    });
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::clone(&steady) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    pool.add_lane(Arc::new(dying), RateModel::new(1000.0));
    let events = Mutex::new(Vec::new());
    let outcome = run_pool(
        &mut pool,
        &scene(1, 1),
        span(0, 40),
        &CancelToken::new(),
        &|event| {
            if matches!(event, PoolEvent::LaneFinished { lane: 0, .. }) {
                steady_finished.raise();
            }
            events.lock().unwrap().push(event);
        },
    );
    let events = events.into_inner().unwrap();
    assert_eq!(outcome.status, PoolStatus::Complete);
    let own: Vec<&PoolEvent> = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                PoolEvent::ChunkError { lane: 1, .. } | PoolEvent::LaneRemoved { lane: 1, .. }
            )
        })
        .collect();
    assert!(
        matches!(
            own[..],
            [
                PoolEvent::ChunkError { done: 0, .. },
                PoolEvent::LaneRemoved { .. }
            ]
        ),
        "expected the error and then the removal of lane 1: {own:?}; all events: {events:?}"
    );
}
