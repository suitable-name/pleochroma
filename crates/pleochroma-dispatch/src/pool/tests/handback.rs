//! What a lane hands back: the thread of a lane the pool removed ends while the run goes
//! on, and a chunk the merger deferred is traced once and merged once.
//!
//! Every order between threads is made with signals and the events callback.

use super::{
    fake::{
        DyingLane, Failure, FakeLane, FnLane, Rendezvous, Signal, Values, scene, span, watched,
    },
    live::{NoLanes, assert_exact, run_fed_watching},
    rules::{NoRoom, good},
    *,
};
use crate::{ChunkResult, ParkedBudget};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, AtomicU32, Ordering as AtomicOrdering},
};

/// Raises its signal when it is dropped: stands for what a lane's thread owns (a
/// connection) and gives back when the thread ends.
struct EndsWithThread(Arc<Signal>);

impl Drop for EndsWithThread {
    fn drop(&mut self) {
        self.0.raise();
    }
}

thread_local! {
    /// What the calling lane thread owns; dropped by the thread's own end.
    static OWNED: RefCell<Option<EndsWithThread>> = const { RefCell::new(None) };
}

/// A lane the pool removed ends its thread at once, while the run goes on: the steady lane
/// holds its first chunk until the removal was announced and then until the removed
/// lane's thread has dropped what it owned. The thread is not kept until the run's end.
#[test]
fn a_removed_lanes_thread_has_ended_while_the_run_goes_on() {
    let removed = Arc::new(Signal::new());
    let ended = Arc::new(Signal::new());
    let ended_while_running = Arc::new(AtomicBool::new(false));
    let (after_removal, after_end, seen) = (
        Arc::clone(&removed),
        Arc::clone(&ended),
        Arc::clone(&ended_while_running),
    );
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    let observed = after_removal.wait() && after_end.wait();
                    seen.store(observed, AtomicOrdering::SeqCst);
                }
            },
        ),
    );
    let owner = Arc::clone(&ended);
    let dying = Arc::new(DyingLane::new(1, 2).on_start(move |number, _| {
        if number == 0 {
            OWNED.with(|owned| *owned.borrow_mut() = Some(EndsWithThread(Arc::clone(&owner))));
        }
    }));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::clone(&steady) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    pool.add_lane(
        Arc::clone(&dying) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let range = span(0, 200);
    let (status, merger, events) = run_fed_watching(&mut pool, range, &NoLanes, &|event| {
        if matches!(event, PoolEvent::LaneRemoved { lane: 1, .. }) {
            removed.raise();
        }
    });
    assert_eq!(status, PoolStatus::Complete);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRemoved { lane: 1, .. })),
        "the dying lane was removed: {events:?}"
    );
    assert!(
        ended_while_running.load(AtomicOrdering::SeqCst),
        "the removed lane's thread ended before the run did"
    );
    let all: Vec<u32> = steady.traced().into_iter().chain(dying.traced()).collect();
    assert_exact(merger, &all, range);
}

/// the progress rule's give-up. Three lanes hold [0, 10), [10, 20) and [20, 30) and
/// the budget has no room for a chunk behind the frontier. The lane that holds the frontier
/// chunk dies (its connection is lost) only after the second deferral was announced, so
/// both others wait for a frontier nobody traces. The highest of them, the one holding
/// [20, 30), gives its chunk up (`Wake::GiveUp`, the `Merged::GaveUp` arm), traces the
/// frontier range [0, 10) that the dead lane handed back, and then [20, 30) again; the lane
/// holding [10, 20) keeps its chunk and merges it once the frontier moved. So [0, 10) and
/// [20, 30) are rendered twice and [10, 20) once, and no waiting lane is failed.
#[test]
fn the_give_up_arm_traces_the_frontier_range_after_its_lane_was_removed() {
    let gate = Arc::new(Rendezvous::new(3));
    let second_deferral = Arc::new(Signal::new());
    let died = Arc::new(AtomicBool::new(false));
    let renders = Arc::new(Mutex::new(Vec::<u32>::new()));
    let mut pool = LanePool::new(PoolConfig {
        max_deferrals: u32::MAX,
        ..config(ChunkPolicy::fixed(10))
    });
    for name in ["a", "b", "c"] {
        let dead = Arc::new(AtomicBool::new(false));
        let own_dead = Arc::clone(&dead);
        let (gate, second_deferral, died, renders) = (
            Arc::clone(&gate),
            Arc::clone(&second_deferral),
            Arc::clone(&died),
            Arc::clone(&renders),
        );
        let first = AtomicBool::new(true);
        let lane = FnLane::new(name, move |_, range, _| {
            renders.lock().unwrap().push(range.first_sample());
            if first.swap(false, AtomicOrdering::SeqCst) {
                assert!(gate.meet(), "a lane never held its first chunk");
            }
            if range.first_sample() == 0 && !died.swap(true, AtomicOrdering::SeqCst) {
                assert!(second_deferral.wait(), "no second chunk was deferred");
                own_dead.store(true, AtomicOrdering::SeqCst);
                return ChunkResult::failed("connection closed".to_owned());
            }
            good(range)
        })
        .with_lost(move || dead.load(AtomicOrdering::SeqCst));
        pool.add_lane(Arc::new(lane), RateModel::new(1000.0));
    }
    let range = span(0, 30);
    let merger = Merger::new(4, range).with_parked_budget(Arc::new(NoRoom));
    let events = Mutex::new(Vec::new());
    let deferrals = AtomicU32::new(0);
    let cancel = CancelToken::new();
    let status = watched(&cancel, || {
        pool.run_into_fed(
            &scene(2, 2),
            range,
            &merger,
            &cancel,
            &|event| {
                if matches!(event, PoolEvent::ChunkDeferred { .. })
                    && deferrals.fetch_add(1, AtomicOrdering::SeqCst) == 1
                {
                    second_deferral.raise();
                }
                events.lock().unwrap().push(event);
            },
            None,
        )
    })
    .expect("a fresh merger for this image");
    assert_eq!(status, PoolStatus::Complete);
    let events = events.into_inner().unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRemoved { .. })),
        "the lane that held the frontier chunk was removed: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneFailed { .. })),
        "a lane that gives its chunk up is no failure: {events:?}"
    );
    let renders = renders.lock().unwrap().clone();
    let rendered = |first: u32| renders.iter().filter(|&&other| other == first).count();
    assert_eq!(
        (rendered(0), rendered(10), rendered(20)),
        (2, 1, 2),
        "{renders:?}"
    );
    assert_exact(merger, &(0..30).collect::<Vec<u32>>(), range);
}

/// A merger budget that refuses its first request and accepts every later one.
#[derive(Debug, Default)]
struct RefuseOnce(AtomicBool);

impl ParkedBudget for RefuseOnce {
    fn reserve(&self, _bytes: u64) -> bool {
        self.0.swap(true, AtomicOrdering::SeqCst)
    }

    fn release(&self, _bytes: u64) {}
}

/// A chunk the merger deferred (its budget refused it behind a frontier still in flight)
/// is kept, offered again once the frontier moved, and so traced exactly once and merged
/// exactly once: one deferral is reported and no chunk is rendered twice.
#[test]
fn a_deferred_chunk_is_traced_once_and_merged_once() {
    let deferred = Arc::new(Signal::new());
    let renders = Arc::new(Mutex::new(Vec::<u32>::new()));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    for name in ["a", "b"] {
        let (deferred, renders) = (Arc::clone(&deferred), Arc::clone(&renders));
        let lane = FnLane::new(name, move |_, range, _| {
            renders.lock().unwrap().push(range.first_sample());
            // The frontier chunk is held until the other chunk was refused.
            if range.first_sample() == 0 {
                assert!(deferred.wait(), "the other chunk was never deferred");
            }
            good(range)
        });
        pool.add_lane(Arc::new(lane), RateModel::new(1000.0));
    }
    let range = span(0, 20);
    let merger = Merger::new(4, range).with_parked_budget(Arc::new(RefuseOnce::default()));
    let events = Mutex::new(Vec::new());
    let cancel = CancelToken::new();
    let status = watched(&cancel, || {
        pool.run_into_fed(
            &scene(2, 2),
            range,
            &merger,
            &cancel,
            &|event| {
                if matches!(event, PoolEvent::ChunkDeferred { .. }) {
                    deferred.raise();
                }
                events.lock().unwrap().push(event);
            },
            None,
        )
    })
    .expect("a fresh merger for this image");
    assert_eq!(status, PoolStatus::Complete);
    let events = events.into_inner().unwrap();
    let deferrals = events
        .iter()
        .filter(|event| matches!(event, PoolEvent::ChunkDeferred { .. }))
        .count();
    assert_eq!(deferrals, 1, "one refusal, one deferral: {events:?}");
    let mut traced = renders.lock().unwrap().clone();
    traced.sort_unstable();
    assert_eq!(traced, [0, 10], "no chunk is traced twice");
    assert_exact(merger, &(0..20).collect::<Vec<u32>>(), range);
}
