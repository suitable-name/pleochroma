//! A lane that gives its resource up between chunks: [`WorkerLane::should_yield`] and
//! [`PoolEvent::LaneYielded`] (a connection goes to the request that waits for it).
//!
//! The order of every scenario is scripted with signals and the events callback, as in
//! `live.rs`.

use super::{
    fake::{FnLane, Signal, span},
    live::{NoLanes, reported_samples, run_fed_watching},
    rules::{assert_lifecycle, good},
    *,
};
use crate::ChunkResult;

/// A lane that traces every chunk correctly and, from its `yield_after`th chunk on, asks to
/// give its resource up.
struct Yielding {
    renders: AtomicU32,
    yield_after: u32,
}

impl Yielding {
    const fn new(yield_after: u32) -> Self {
        Self {
            renders: AtomicU32::new(0),
            yield_after,
        }
    }
}

impl WorkerLane for Yielding {
    fn name(&self) -> &'static str {
        "yielding"
    }

    fn render_chunk(
        &self,
        _scene: &SceneState,
        range: SampleRange,
        _cancel: &CancelToken,
    ) -> ChunkResult {
        self.renders.fetch_add(1, Ordering::Relaxed);
        good(range)
    }

    fn should_yield(&self) -> bool {
        self.renders.load(Ordering::Relaxed) >= self.yield_after
    }
}

fn count(events: &[PoolEvent], wanted: fn(&PoolEvent) -> bool) -> usize {
    events.iter().filter(|event| wanted(event)).count()
}

/// With two lanes, the one whose owner wants its resource back leaves after the chunk it
/// has just merged: `LaneYielded` carries its share, nothing is a failure (retirement is
/// set to the first failure, so a miscount would show) and the other lane traces the rest, so
/// every sample is merged once.
#[test]
fn a_lane_asked_to_yield_leaves_between_chunks_and_the_run_goes_on() {
    let yielded = Arc::new(Signal::new());
    let first_chunk = Arc::new(AtomicU32::new(0));
    let (waiting, started) = (Arc::clone(&yielded), Arc::clone(&first_chunk));
    // The steady lane holds its first chunk until the other lane has yielded, so the yielding
    // lane really takes part in the run whatever the speeds.
    let steady = FnLane::new("steady", move |_, range, _| {
        if started.fetch_add(1, Ordering::Relaxed) == 0 {
            assert!(waiting.wait(), "the other lane never yielded");
        }
        good(range)
    });
    let mut pool = LanePool::new(PoolConfig {
        retire_after_failures: Some(nz(1)),
        ..config(ChunkPolicy::fixed(10))
    });
    pool.add_lane(Arc::new(steady), RateModel::new(1000.0));
    pool.add_lane(Arc::new(Yielding::new(1)), RateModel::new(1000.0));
    let range = span(0, 100);
    let (status, merger, events) = run_fed_watching(&mut pool, range, &NoLanes, &|event| {
        if matches!(event, PoolEvent::LaneYielded { .. }) {
            yielded.raise();
        }
    });
    assert_eq!(status, PoolStatus::Complete);
    assert!(
        events.contains(&PoolEvent::LaneYielded {
            lane: 1,
            chunks: 1,
            samples: 10,
        }),
        "the yielding lane leaves with its share: {events:?}"
    );
    assert_eq!(
        count(&events, |e| matches!(
            e,
            PoolEvent::LaneFailed { .. } | PoolEvent::LaneRetired { .. }
        )),
        0,
        "a yield is no failure and counts toward no retirement: {events:?}"
    );
    assert_lifecycle(&events, 2);
    assert_eq!(reported_samples(&events), 100);
    let (_image, merged_samples) = merger.into_parts();
    assert_eq!(merged_samples, 100, "every sample once");
}

/// A run is never left without a lane: a lane that wants to yield but is the only one keeps
/// going and finishes the run.
#[test]
fn the_only_lane_of_a_run_does_not_yield() {
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(Arc::new(Yielding::new(0)), RateModel::new(1000.0));
    let (status, merger, events) = run_fed_watching(&mut pool, span(0, 50), &NoLanes, &|_| {});
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(
        count(&events, |e| matches!(e, PoolEvent::LaneYielded { .. })),
        0
    );
    assert_eq!(
        count(&events, |e| matches!(e, PoolEvent::LaneFinished { .. })),
        1
    );
    assert_eq!(merger.into_parts().1, 50);
}

/// Two lanes that both want to yield: exactly one leaves (check and count-out are one
/// step), the other is the last lane and finishes the run.
#[test]
fn of_two_lanes_that_both_ask_to_yield_one_stays() {
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    for _ in 0..2 {
        pool.add_lane(Arc::new(Yielding::new(1)), RateModel::new(1000.0));
    }
    let (status, merger, events) = run_fed_watching(&mut pool, span(0, 100), &NoLanes, &|_| {});
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(
        count(&events, |e| matches!(e, PoolEvent::LaneYielded { .. })),
        1
    );
    assert_eq!(
        count(&events, |e| matches!(e, PoolEvent::LaneFinished { .. })),
        1
    );
    assert_lifecycle(&events, 2);
    assert_eq!(merger.into_parts().1, 100);
}
