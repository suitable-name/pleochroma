//! Lanes joining and leaving a running epoch: [`LaneFeed`] and [`WorkerLane::lost`].
//!
//! The order of every scenario is scripted: a lane holds its chunk on a [`Signal`] that
//! an event of the run raises, and a feed hands its lane out when the test releases it, so
//! no outcome depends on how fast a lane traces or how long a feed sleeps.

use super::{
    fake::{
        DyingLane, Failure, FakeLane, FnLane, Rendezvous, Signal, Values, chunk_sum, scene, span,
        watched,
    },
    rules::assert_lifecycle,
    *,
};
use crate::ChunkResult;

/// Hands out its lane, once, after [`Self::release`]; until then it has nothing.
pub(super) struct LateFeed {
    go: Signal,
    late: Mutex<Option<Arc<dyn WorkerLane>>>,
}

impl LateFeed {
    /// A feed that hands out `late` once it was released.
    pub(super) fn new(late: Arc<FakeLane>) -> Self {
        Self {
            go: Signal::new(),
            late: Mutex::new(Some(late as Arc<dyn WorkerLane>)),
        }
    }

    /// Lets the next poll deliver the lane.
    pub(super) fn release(&self) {
        self.go.raise();
    }
}

impl LaneFeed for LateFeed {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        if !self.go.wait_for(wait) {
            return Vec::new();
        }
        let late = self.late.lock().unwrap().take();
        if let Some(lane) = late {
            return vec![(lane, RateModel::new(1000.0))];
        }
        // Delivered: wait for the end of the run instead of polling in a loop.
        let _ = over.wait(wait);
        Vec::new()
    }
}

/// A lane that joins a run late and the lane it joins: `first` merges `after` chunks, then
/// holds its next one until `late` has started a chunk of its own, so the late lane takes
/// part in the epoch whatever the speeds. [`Self::watch`] releases the feed after the
/// `after`th merged chunk of `first`.
pub(super) struct LateJoin {
    pub(super) first: Arc<FakeLane>,
    pub(super) late: Arc<FakeLane>,
    pub(super) feed: LateFeed,
    merged: AtomicU32,
    after: u32,
}

impl LateJoin {
    pub(super) fn new(after: u32) -> Self {
        let started = Arc::new(Signal::new());
        let waiting = Arc::clone(&started);
        let first = Arc::new(
            FakeLane::new("first", Values::Integer, Duration::ZERO, Failure::Never).on_start(
                move |number, _| {
                    if number == after {
                        assert!(waiting.wait(), "the late lane never started a chunk");
                    }
                },
            ),
        );
        let late = Arc::new(
            FakeLane::new("late", Values::Integer, Duration::ZERO, Failure::Never).on_start(
                move |number, _| {
                    if number == 0 {
                        started.raise();
                    }
                },
            ),
        );
        Self {
            first,
            feed: LateFeed::new(Arc::clone(&late)),
            late,
            merged: AtomicU32::new(0),
            after,
        }
    }

    /// The events callback of the run: releases the feed when `first` has merged its
    /// `after`th chunk.
    pub(super) fn watch(&self, event: &PoolEvent) {
        if matches!(event, PoolEvent::ChunkMerged { lane: 0, .. })
            && self.merged.fetch_add(1, Ordering::Relaxed) + 1 == self.after
        {
            self.feed.release();
        }
    }
}

pub(super) fn run_fed(
    pool: &mut LanePool,
    range: SampleRange,
    feed: &dyn LaneFeed,
) -> (PoolStatus, Merger, Vec<PoolEvent>) {
    run_fed_watching(pool, range, feed, &|_| {})
}

/// [`run_fed`], and `watch` sees every event right after it was recorded.
pub(super) fn run_fed_watching(
    pool: &mut LanePool,
    range: SampleRange,
    feed: &dyn LaneFeed,
    watch: &(dyn Fn(&PoolEvent) + Sync),
) -> (PoolStatus, Merger, Vec<PoolEvent>) {
    let merger = Merger::new(4, range);
    let events = Mutex::new(Vec::new());
    let cancel = CancelToken::new();
    // The watchdog cancels a run that hangs (a roster miscount leaves the feeder polling
    // for ever) and the test then fails instead of hanging the suite.
    let status = watched(&cancel, || {
        pool.run_into_fed(
            &scene(2, 2),
            range,
            &merger,
            &cancel,
            &|event| {
                events.lock().unwrap().push(event.clone());
                watch(&event);
            },
            Some(feed),
        )
    })
    .expect("a fresh merger for this image");
    (status, merger, events.into_inner().unwrap())
}

/// The merged buffer equals the exact reference over `samples`, each index once.
pub(super) fn assert_exact(merger: Merger, samples: &[u32], range: SampleRange) {
    let sorted = sorted_once(samples.to_vec());
    let (sum, count) = merger.into_parts();
    assert_eq!(
        count,
        u32::try_from(sorted.len()).expect("a test sample count fits u32")
    );
    let expected: Vec<u32> = (range.first_sample()..range.end()).collect();
    if sorted.len() == expected.len() {
        assert_eq!(sorted, expected);
    }
    assert_eq!(sum, reference(4, &sorted));
}

/// The samples the end events of every lane report, added up: each lane reports its
/// share exactly once, whichever of the three events ends it.
pub(super) fn reported_samples(events: &[PoolEvent]) -> u32 {
    events
        .iter()
        .filter_map(|event| match event {
            PoolEvent::LaneFinished { samples, .. }
            | PoolEvent::LaneRetired { samples, .. }
            | PoolEvent::LaneYielded { samples, .. }
            | PoolEvent::LaneRemoved { samples, .. } => Some(*samples),
            _ => None,
        })
        .sum()
}

/// How many events that satisfy `count` come before the first event equal to `stop`.
fn before(events: &[PoolEvent], stop: &PoolEvent, count: fn(&PoolEvent) -> bool) -> usize {
    events
        .iter()
        .take_while(|event| *event != stop)
        .filter(|event| count(event))
        .count()
}

/// A lane added after three chunks joins the epoch: it starts after exactly those three
/// merged chunks of the first lane (which holds its fourth until the late lane has begun
/// one), takes chunks, is registered, calibrated, and every sample is traced once.
#[test]
fn a_lane_added_after_some_chunks_joins_the_epoch_and_every_sample_is_traced_once() {
    let join = LateJoin::new(3);
    let mut pool = pool_of(
        config(ChunkPolicy::fixed(10)),
        std::slice::from_ref(&join.first),
    );
    let range = span(0, 300);
    let (status, merger, events) =
        run_fed_watching(&mut pool, range, &join.feed, &|event| join.watch(event));
    assert_eq!(status, PoolStatus::Complete);
    assert!(events.contains(&PoolEvent::LaneStarted { lane: 1 }));
    assert_eq!(
        before(
            &events,
            &PoolEvent::LaneStarted { lane: 1 },
            |event| matches!(event, PoolEvent::ChunkMerged { lane: 0, .. })
        ),
        3,
        "the first lane had merged exactly its three chunks when the late lane started"
    );
    assert!(
        !join.late.traced().is_empty(),
        "the late lane received chunks"
    );
    assert_eq!(pool.lane_count(), 2, "the late lane is registered");
    assert!(pool.rate(1).is_some_and(|rate| rate.is_calibrated()));
    assert_eq!(reported_samples(&events), 300);
    assert_lifecycle(&events, 2);
    let all: Vec<u32> = join
        .first
        .traced()
        .into_iter()
        .chain(join.late.traced())
        .collect();
    assert_exact(merger, &all, range);
}

/// a feed that never delivers lets the run finish on its own lanes. This pins the
/// finish, not the refusal of a late lane: that is the next test.
#[test]
fn a_feed_that_never_delivers_lets_the_run_finish() {
    let first = fake("first", Values::Integer, Duration::ZERO, Failure::Never);
    let late = fake("late", Values::Integer, Duration::ZERO, Failure::Never);
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), std::slice::from_ref(&first));
    let feed = LateFeed::new(Arc::clone(&late));
    let range = span(0, 40);
    let (status, merger, _) = run_fed(&mut pool, range, &feed);
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(late.traced(), Vec::<u32>::new());
    assert_eq!(pool.lane_count(), 1);
    assert_exact(merger, &first.traced(), range);
}

/// Offers its lane only once the run is over, from inside `next`, after the first lane has
/// finished; remembers that it did.
struct AfterTheRun {
    /// Raised when the feeder thread is inside `next`.
    inside: Arc<Signal>,
    late: Mutex<Option<Arc<dyn WorkerLane>>>,
    offered: AtomicBool,
}

impl LaneFeed for AfterTheRun {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        self.inside.raise();
        // Bounded, so a pool that never raises the signal ends the test instead of hanging.
        for _ in 0..600 {
            if over.wait(wait) {
                let lane = self.late.lock().unwrap().take();
                self.offered.store(lane.is_some(), Ordering::Relaxed);
                return lane
                    .map(|lane| (lane, RateModel::new(1000.0)))
                    .into_iter()
                    .collect();
            }
        }
        Vec::new()
    }
}

/// a lane offered after the run finished (every sample claimed and merged) is never
/// started. Here the empty cursor already turns it away (`wants_lanes`); the roster's own
/// refusal is pinned by the next test, where samples are still unclaimed. The first lane
/// holds its chunk until the feeder is inside `next`, so the offer really happens, and `next`
/// only answers once the run is over: the refusal path is executed, not skipped.
#[test]
fn a_lane_offered_after_every_sample_was_claimed_is_declined_and_never_started() {
    let inside = Arc::new(Signal::new());
    let waiting = Arc::clone(&inside);
    let first = Arc::new(FnLane::new("first", move |_, range, _| {
        assert!(waiting.wait(), "the feeder never reached `next`");
        ChunkResult::complete(
            chunk_sum(Values::Integer, 4, range, range.samples()),
            range.samples(),
            None,
        )
    }));
    let late = fake("late", Values::Integer, Duration::ZERO, Failure::Never);
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::clone(&first) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let feed = AfterTheRun {
        inside,
        late: Mutex::new(Some(Arc::clone(&late) as Arc<dyn WorkerLane>)),
        offered: AtomicBool::new(false),
    };
    let (status, merger, events) = run_fed(&mut pool, span(0, 20), &feed);
    assert_eq!(status, PoolStatus::Complete);
    assert!(feed.offered.load(Ordering::Relaxed), "the lane was offered");
    assert_eq!(late.traced(), Vec::<u32>::new(), "and never started");
    assert!(!events.contains(&PoolEvent::LaneStarted { lane: 1 }));
    assert_eq!(pool.lane_count(), 1, "a refused lane is not registered");
    assert_eq!(merger.total(), 20);
}

/// a lane offered after every lane retired is refused by the roster itself (`try_join`
/// on the closed roster): the retired lane gave its chunks back, so unclaimed samples remain
/// and `wants_lanes` would accept the lane; only the closed roster turns it away. The lane
/// holds its first chunk until the feeder is inside `next`, so the run cannot end before the
/// offer, and `next` answers only once the run is over.
#[test]
fn a_lane_offered_after_every_lane_retired_is_refused_by_the_roster() {
    let inside = Arc::new(Signal::new());
    let waiting = Arc::clone(&inside);
    let first_chunk = AtomicBool::new(true);
    let down = Arc::new(FnLane::new("down", move |_, _, _| {
        if first_chunk.swap(false, Ordering::SeqCst) {
            assert!(waiting.wait(), "the feeder never reached `next`");
        }
        ChunkResult::failed("down".to_owned())
    }));
    let late = fake("late", Values::Integer, Duration::ZERO, Failure::Never);
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(down as Arc<dyn WorkerLane>, RateModel::new(1000.0));
    let feed = AfterTheRun {
        inside,
        late: Mutex::new(Some(Arc::clone(&late) as Arc<dyn WorkerLane>)),
        offered: AtomicBool::new(false),
    };
    let (status, merger, events) = run_fed(&mut pool, span(0, 30), &feed);
    assert_eq!(status, PoolStatus::LanesExhausted { missing: 30 });
    assert!(feed.offered.load(Ordering::Relaxed), "the lane was offered");
    assert_eq!(late.traced(), Vec::<u32>::new(), "and never started");
    assert!(!events.contains(&PoolEvent::LaneStarted { lane: 1 }));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRetired { lane: 0, .. })),
        "the only lane retired: {events:?}"
    );
    assert_eq!(pool.lane_count(), 1, "a refused lane is not registered");
    assert_eq!(merger.total(), 0);
}

/// A feed that remembers the `first_index` of every poll and hands out all its lanes in
/// one call once released.
struct Batch {
    go: Signal,
    seen: Mutex<Vec<usize>>,
    lanes: Mutex<Vec<Arc<dyn WorkerLane>>>,
}

impl LaneFeed for Batch {
    fn next(
        &self,
        first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        self.seen.lock().unwrap().push(first_index);
        if !self.go.wait_for(wait) {
            return Vec::new();
        }
        let lanes = std::mem::take(&mut *self.lanes.lock().unwrap());
        if lanes.is_empty() {
            let _ = over.wait(wait);
        }
        lanes
            .into_iter()
            .map(|lane| (lane, RateModel::new(1000.0)))
            .collect()
    }
}

/// `first_index` is the index the first lane of a call gets, a call may return several
/// lanes (they get the following indices) and the next poll sees the grown count. The
/// first lane holds its chunk until both late lanes have started.
#[test]
fn a_feed_gets_the_first_index_and_may_hand_out_several_lanes_at_once() {
    let both = Arc::new(Signal::new());
    let waiting = Arc::clone(&both);
    let first = Arc::new(
        FakeLane::new("first", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    assert!(waiting.wait(), "the late lanes never started");
                }
            },
        ),
    );
    let (b, c) = (
        fake("b", Values::Integer, Duration::ZERO, Failure::Never),
        fake("c", Values::Integer, Duration::ZERO, Failure::Never),
    );
    let feed = Batch {
        go: Signal::new(),
        seen: Mutex::new(Vec::new()),
        lanes: Mutex::new(vec![
            Arc::clone(&b) as Arc<dyn WorkerLane>,
            Arc::clone(&c) as Arc<dyn WorkerLane>,
        ]),
    };
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), std::slice::from_ref(&first));
    let range = span(0, 200);
    let (status, merger, events) =
        run_fed_watching(&mut pool, range, &feed, &|event| match event {
            PoolEvent::LaneStarted { lane: 0 } => feed.go.raise(),
            PoolEvent::LaneStarted { lane: 2 } => both.raise(),
            _ => {}
        });
    assert_eq!(status, PoolStatus::Complete);
    assert_eq!(pool.lane_count(), 3);
    for lane in [1, 2] {
        assert!(
            events.contains(&PoolEvent::LaneStarted { lane }),
            "lane {lane}"
        );
    }
    let seen = feed.seen.lock().unwrap().clone();
    assert_eq!(
        seen.first(),
        Some(&1),
        "the first poll sees one lane registered"
    );
    assert!(
        seen.iter().all(|&index| index == 1 || index == 3),
        "a poll sees 1 lane before the delivery and 3 after it: {seen:?}"
    );
    assert_lifecycle(&events, 3);
    let all: Vec<u32> = [&first, &b, &c]
        .into_iter()
        .flat_map(|lane| lane.traced())
        .collect();
    assert_exact(merger, &all, range);
}

/// Is asked for lanes while the run's only lane has not claimed anything yet, lets that lane
/// claim the whole range, and only then hands its own lane out, once; tells the lane when the
/// pool declined it. Nothing here waits for a time: every signal is raised by the pool's own
/// calls.
struct OffersOnce {
    /// Raised when the feed is first asked, with every sample still unclaimed.
    asked: Signal,
    /// Raised by the run's lane once its chunk (the whole range) is claimed.
    claimed: Signal,
    declined_at: Signal,
    late: Mutex<Option<Arc<dyn WorkerLane>>>,
    declined: Mutex<Vec<usize>>,
}

impl LaneFeed for OffersOnce {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        self.asked.raise();
        if !self.claimed.wait() {
            return Vec::new();
        }
        let late = self.late.lock().unwrap().take();
        if let Some(lane) = late {
            return vec![(lane, RateModel::new(1000.0))];
        }
        let _ = over.wait(wait);
        Vec::new()
    }

    fn declined(&self, index: usize) {
        self.declined.lock().unwrap().push(index);
        self.declined_at.raise();
    }
}

/// a lane offered while every sample is already claimed (the run's tail, or a run
/// that was cancelled) is dropped, not started: it would find nothing to claim and hold its
/// worker idle until the last chunk in flight was done.
///
/// The order is fixed by the run's own signals: the only lane is held when it starts (before
/// it claims) until the feeder has asked the feed, with every sample unclaimed; the feed lets
/// the lane claim the whole range and offers its lane after that; the lane then holds its chunk
/// until the pool declined the offered lane, so the offer and its refusal both happen before
/// the run can end. No wait is a duration. A pool that started every lane it was offered (or
/// that stopped asking `wants_lanes` before it started one) would show `LaneStarted { lane: 1 }`.
#[test]
fn a_lane_offered_when_nothing_is_left_to_claim_is_dropped_not_started() {
    let late = fake("late", Values::Integer, Duration::ZERO, Failure::Never);
    let feed = Arc::new(OffersOnce {
        asked: Signal::new(),
        claimed: Signal::new(),
        declined_at: Signal::new(),
        late: Mutex::new(Some(Arc::clone(&late) as Arc<dyn WorkerLane>)),
        declined: Mutex::new(Vec::new()),
    });
    let handed_out = Arc::new(AtomicBool::new(false));
    let first = {
        let (feed, handed_out) = (Arc::clone(&feed), Arc::clone(&handed_out));
        Arc::new(FnLane::new("first", move |_, range, _| {
            // This chunk is the whole range: nothing is left unclaimed.
            feed.claimed.raise();
            handed_out.store(feed.declined_at.wait(), Ordering::SeqCst);
            ChunkResult::complete(
                chunk_sum(Values::Integer, 4, range, range.samples()),
                range.samples(),
                None,
            )
        }))
    };
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(first as Arc<dyn WorkerLane>, RateModel::new(1000.0));
    let (status, merger, events) = run_fed_watching(&mut pool, span(0, 10), &*feed, &|event| {
        if matches!(event, PoolEvent::LaneStarted { lane: 0 }) {
            // Held before the claim: the feeder asks the feed first.
            assert!(feed.asked.wait(), "the feed was never asked");
        }
    });
    assert_eq!(status, PoolStatus::Complete);
    assert!(
        handed_out.load(Ordering::SeqCst),
        "the feed's lane was offered and declined while the chunk was held"
    );
    assert_eq!(*feed.declined.lock().unwrap(), [1]);
    assert!(!events.contains(&PoolEvent::LaneStarted { lane: 1 }));
    assert_eq!(late.traced(), Vec::<u32>::new());
    assert_eq!(pool.lane_count(), 1, "a dropped lane is not registered");
    assert_eq!(merger.total(), 10);
}

/// A pool without lanes is over before it starts: the feed is never asked, the lane it
/// would have offered is never started and all of the range is missing.
#[test]
fn a_feed_on_a_pool_without_lanes_is_never_polled() {
    struct Counting(AtomicU32);
    impl LaneFeed for Counting {
        fn next(
            &self,
            _first_index: usize,
            _wait: Duration,
            _over: &RunOver,
        ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Vec::new()
        }
    }
    let feed = Counting(AtomicU32::new(0));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    let (status, _, events) = run_fed(&mut pool, span(0, 20), &feed);
    assert_eq!(status, PoolStatus::LanesExhausted { missing: 20 });
    assert_eq!(feed.0.load(Ordering::Relaxed), 0);
    assert_eq!(events, Vec::<PoolEvent>::new());
    assert_eq!(pool.lane_count(), 0);
}

/// A lane that is lost is removed at once: the steady lane holds its first chunk until the
/// removal was announced, so the dying lane is handed its three chunks (two whole, three
/// samples of the third) and removed with exactly that share; its tail goes back and the
/// steady lane traces it, every sample once.
#[test]
fn a_lost_lane_is_removed_at_once_and_its_tail_is_traced_exactly_once() {
    let removed = Arc::new(Signal::new());
    let waiting = Arc::clone(&removed);
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    assert!(waiting.wait(), "the dying lane was never removed");
                }
            },
        ),
    );
    let dying = Arc::new(DyingLane::new(2, 3));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::clone(&steady) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    pool.add_lane(
        Arc::clone(&dying) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let range = span(0, 600);
    let (status, merger, events) = run_fed_watching(&mut pool, range, &NoLanes, &|event| {
        if matches!(event, PoolEvent::LaneRemoved { lane: 1, .. }) {
            removed.raise();
        }
    });
    assert_eq!(status, PoolStatus::Complete);
    // The dying lane merged 2 whole chunks and 3 samples of its third before it was lost.
    assert!(events.contains(&PoolEvent::LaneRemoved {
        lane: 1,
        chunks: 3,
        samples: 23,
    }));
    assert_eq!(dying.chunks(), 3, "no retry after the connection was lost");
    assert!(
        !events.iter().any(|event| matches!(
            event,
            PoolEvent::LaneRetired { .. } | PoolEvent::LaneFailed { lane: 1, .. }
        )),
        "removal is neither a retry nor a retirement"
    );
    // every lane reports its share exactly once, and the shares add up.
    assert_eq!(reported_samples(&events), 600);
    assert_lifecycle(&events, 2);
    let all: Vec<u32> = steady.traced().into_iter().chain(dying.traced()).collect();
    assert_exact(merger, &all, range);
}

/// Two lanes that both die: the first to be lost is removed, the second is the last lane
/// and stays, going through the failure schedule until it retires; the run ends with the
/// samples that were merged and the rest missing. Each lane merged one whole chunk and two
/// samples of its second, and the merger holds exactly those.
///
/// Both lanes hold their first chunk until the other has one too. Without that gate a lane
/// that starts late can be handed the returned tail of the first lane to die (8 samples) as
/// its whole chunk, and the run merges 22 samples instead of 24: the clock, not the test,
/// would pick the outcome.
#[test]
fn the_last_lane_is_never_removed_so_only_an_empty_pool_fails_the_run() {
    let gate = Arc::new(Rendezvous::new(2));
    let dying = || {
        let gate = Arc::clone(&gate);
        Arc::new(DyingLane::new(1, 2).on_start(move |number, _| {
            if number == 0 {
                assert!(gate.meet(), "both lanes hold a first chunk");
            }
        }))
    };
    let a = dying();
    let b = dying();
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    for lane in [&a, &b] {
        pool.add_lane(
            Arc::clone(lane) as Arc<dyn WorkerLane>,
            RateModel::new(1000.0),
        );
    }
    let range = span(0, 500);
    let (status, merger, events) = run_fed(&mut pool, range, &NoLanes);
    assert_eq!(status, PoolStatus::LanesExhausted { missing: 476 });
    let count = |wanted: fn(&PoolEvent) -> bool| events.iter().filter(|e| wanted(e)).count();
    assert_eq!(count(|e| matches!(e, PoolEvent::LaneRemoved { .. })), 1);
    assert_eq!(count(|e| matches!(e, PoolEvent::LaneRetired { .. })), 1);
    assert_eq!(reported_samples(&events), 24, "12 samples each");
    assert_lifecycle(&events, 2);
    let all: Vec<u32> = a.traced().into_iter().chain(b.traced()).collect();
    assert_exact(merger, &all, range);
}

/// A replacement fed in after a removal finishes the run: the steady lane holds its first
/// chunk until the dying lane is removed (which releases the feed) and its third until the
/// replacement has started a chunk, so the replacement takes part whatever the speeds.
#[test]
fn a_replacement_fed_in_after_a_removal_finishes_the_run() {
    let removed = Arc::new(Signal::new());
    let replaced = Arc::new(Signal::new());
    let (after_removal, after_replacement) = (Arc::clone(&removed), Arc::clone(&replaced));
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| match number {
                0 => assert!(after_removal.wait(), "the dying lane was never removed"),
                2 => assert!(after_replacement.wait(), "the replacement never started"),
                _ => {}
            },
        ),
    );
    let dying = Arc::new(DyingLane::new(1, 2));
    let replacement = Arc::new(
        FakeLane::new("again", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    replaced.raise();
                }
            },
        ),
    );
    let feed = LateFeed::new(Arc::clone(&replacement));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(
        Arc::clone(&steady) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    pool.add_lane(
        Arc::clone(&dying) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let range = span(0, 400);
    let (status, merger, events) = run_fed_watching(&mut pool, range, &feed, &|event| {
        if matches!(event, PoolEvent::LaneRemoved { lane: 1, .. }) {
            removed.raise();
            feed.release();
        }
    });
    assert_eq!(status, PoolStatus::Complete);
    assert!(events.contains(&PoolEvent::LaneRemoved {
        lane: 1,
        chunks: 2,
        samples: 12,
    }));
    assert!(events.contains(&PoolEvent::LaneStarted { lane: 2 }));
    assert_ne!(replacement.traced(), Vec::<u32>::new());
    assert_lifecycle(&events, 3);
    let all: Vec<u32> = steady
        .traced()
        .into_iter()
        .chain(dying.traced())
        .chain(replacement.traced())
        .collect();
    assert_exact(merger, &all, range);
}

/// A feed with nothing to add: it waits for the end of the run.
pub(super) struct NoLanes;

impl LaneFeed for NoLanes {
    fn next(
        &self,
        _first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        let _ = over.wait(wait);
        Vec::new()
    }
}
