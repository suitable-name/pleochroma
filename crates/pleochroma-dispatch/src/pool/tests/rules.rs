//! The rules of a run, one test each: what a lane that breaks its contract costs, what a
//! merger refusal does, the failure streak, the fields of every event and the life of a
//! lane from its start to its one end event.
//!
//! Every order between threads is made with signals and the events callback; the only
//! waits left are the pool's own pauses, which a test never depends on for an outcome.

use super::{
    fake::{Failure, FakeLane, FnLane, Signal, Values, chunk_sum, scene, span, watched},
    *,
};
use crate::{ChunkResult, ParkedBudget};

/// The pixel count of every scene in this file (`scene(2, 2)`).
const PIXELS: usize = 4;

/// A chunk traced completely and correctly.
pub(super) fn good(range: SampleRange) -> ChunkResult {
    ChunkResult::complete(
        chunk_sum(Values::Integer, PIXELS, range, range.samples()),
        range.samples(),
        None,
    )
}

/// A pool of the one lane `lane`, uncalibrated.
pub(super) fn pool_with(lane: impl WorkerLane + 'static, config: PoolConfig) -> LanePool {
    let mut pool = LanePool::new(config);
    pool.add_lane(Arc::new(lane), RateModel::new(1000.0));
    pool
}

/// The run merged every sample of `range` exactly once.
fn assert_whole(outcome: &Outcome, range: SampleRange) {
    assert_eq!(outcome.status, PoolStatus::Complete);
    assert_eq!(outcome.count, range.samples());
    let samples: Vec<u32> = (range.first_sample()..range.end()).collect();
    assert_eq!(outcome.sum, reference(PIXELS, &samples));
}

/// The fields of one [`PoolEvent::LaneFailed`].
#[derive(Debug, PartialEq, Eq)]
struct Failed {
    error: String,
    returned: SampleRange,
    consecutive_failures: u32,
    pause: Option<Duration>,
}

fn lane_failures(events: &[PoolEvent]) -> Vec<Failed> {
    events
        .iter()
        .filter_map(|event| match event {
            PoolEvent::LaneFailed {
                error,
                returned,
                consecutive_failures,
                pause,
                ..
            } => Some(Failed {
                error: error.clone(),
                returned: *returned,
                consecutive_failures: *consecutive_failures,
                pause: *pause,
            }),
            _ => None,
        })
        .collect()
}

/// A lane that answers its first chunk with `bad(range)` and every later one correctly.
fn bad_first(bad: impl Fn(SampleRange) -> ChunkResult + Send + Sync + 'static) -> FnLane {
    let calls = AtomicU32::new(0);
    FnLane::new("bad first", move |_, range, _| {
        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
            bad(range)
        } else {
            good(range)
        }
    })
}

/// A lane that answers every chunk with `error`, having traced nothing.
fn always_down(error: &'static str) -> FnLane {
    FnLane::new("down", move |_, _, _| ChunkResult::failed(error.to_owned()))
}

const fn lane_of(event: &PoolEvent) -> usize {
    match event {
        PoolEvent::LaneStarted { lane }
        | PoolEvent::ChunkMerged { lane, .. }
        | PoolEvent::ChunkDeferred { lane, .. }
        | PoolEvent::ChunkError { lane, .. }
        | PoolEvent::LaneFailed { lane, .. }
        | PoolEvent::LaneRetired { lane, .. }
        | PoolEvent::LaneRemoved { lane, .. }
        | PoolEvent::LaneYielded { lane, .. }
        | PoolEvent::LaneFinished { lane, .. } => *lane,
    }
}

const fn ends_a_lane(event: &PoolEvent) -> bool {
    matches!(
        event,
        PoolEvent::LaneFinished { .. }
            | PoolEvent::LaneRetired { .. }
            | PoolEvent::LaneRemoved { .. }
            | PoolEvent::LaneYielded { .. }
    )
}

/// Each of the `lanes` lanes starts once, first, and ends once, last: nothing follows a
/// retirement or a removal (a `LaneFinished` after one, say).
pub(super) fn assert_lifecycle(events: &[PoolEvent], lanes: usize) {
    for lane in 0..lanes {
        let own: Vec<&PoolEvent> = events.iter().filter(|e| lane_of(e) == lane).collect();
        let starts = own
            .iter()
            .filter(|event| matches!(event, PoolEvent::LaneStarted { .. }))
            .count();
        assert_eq!(starts, 1, "lane {lane} starts once: {own:?}");
        assert!(
            matches!(own.first(), Some(PoolEvent::LaneStarted { .. })),
            "lane {lane} starts first: {own:?}"
        );
        assert_eq!(
            own.iter().filter(|event| ends_a_lane(event)).count(),
            1,
            "lane {lane} ends once: {own:?}"
        );
        assert!(
            own.last().is_some_and(|event| ends_a_lane(event)),
            "nothing follows the end of lane {lane}: {own:?}"
        );
    }
}

/// Runs `pool` into `merger` over `range` under the watchdog.
fn run_with(
    pool: &mut LanePool,
    range: SampleRange,
    merger: &Merger,
    events: &(dyn Fn(PoolEvent) + Sync),
) -> PoolStatus {
    let cancel = CancelToken::new();
    watched(&cancel, || {
        pool.run_into_fed(&scene(2, 2), range, merger, &cancel, events, None)
    })
    .expect("a fresh merger for this image")
}

/// A lane that reports more samples than its chunk has is not believed: the result is
/// discarded as a failed chunk with nothing merged, and the range is traced again.
#[test]
fn a_lane_reporting_more_samples_than_its_chunk_has_is_discarded_and_retried() {
    let lane = bad_first(|range| {
        ChunkResult::complete(
            chunk_sum(Values::Integer, PIXELS, range, range.samples()),
            range.samples() + 1,
            None,
        )
    });
    let mut pool = pool_with(lane, config(ChunkPolicy::fixed(10)));
    let range = span(0, 30);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_whole(&outcome, range);
    assert_eq!(
        lane_failures(&events),
        [Failed {
            error: "lane reported 11 samples for a 10-sample chunk; result discarded".to_owned(),
            returned: span(0, 10),
            consecutive_failures: 1,
            pause: Some(5 * MS),
        }]
    );
}

/// The same for a sum of the wrong length: the merger never sees it.
#[test]
fn a_lane_returning_the_wrong_number_of_pixels_is_discarded_and_retried() {
    let lane = bad_first(|range| {
        ChunkResult::complete(vec![Vec3::ONE; PIXELS - 1], range.samples(), None)
    });
    let mut pool = pool_with(lane, config(ChunkPolicy::fixed(10)));
    let range = span(0, 20);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_whole(&outcome, range);
    let failures = lane_failures(&events);
    assert_eq!(failures.len(), 1);
    assert_eq!(
        failures[0].error,
        "lane returned 3 pixels for a 4-pixel image; result discarded"
    );
    assert_eq!(failures[0].returned, span(0, 10));
}

/// A chunk of no samples and no error text is still a failure, with the pool's own text.
#[test]
fn a_chunk_of_nothing_without_an_error_is_a_failure_with_a_default_text() {
    let lane = bad_first(|_| ChunkResult {
        sum: Vec::new(),
        done: 0,
        rate: None,
        error: None,
        lost: pleochroma_net::messages::LostLight::NONE,
    });
    let mut pool = pool_with(lane, config(ChunkPolicy::fixed(10)));
    let range = span(0, 20);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_whole(&outcome, range);
    let failures = lane_failures(&events);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].error, "chunk ended early");
    assert_eq!(failures[0].consecutive_failures, 1);
}

/// A merger that panics ends the run as `MergeFailed`: a retry would panic the same way.
#[derive(Debug)]
struct PanicsOnPark;

impl ParkedBudget for PanicsOnPark {
    fn reserve(&self, _bytes: u64) -> bool {
        panic!("a budget that panics");
    }

    fn release(&self, _bytes: u64) {}
}

/// A merge that panics is contained: no lane thread dies, the run is cancelled and ends as
/// `MergeFailed` with the panic text. The chunk at the frontier waits for the cancel, the
/// chunk after it has to be parked, and parking panics.
#[test]
fn a_panic_inside_the_merge_ends_the_run_as_merge_failed() {
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    for name in ["a", "b"] {
        let lane = FnLane::new(name, |_, range, cancel| {
            if range.first_sample() == 0 {
                while !cancel.is_cancelled() {
                    std::thread::yield_now();
                }
                return ChunkResult::failed("cancelled".to_owned());
            }
            good(range)
        });
        pool.add_lane(Arc::new(lane), RateModel::new(1000.0));
    }
    let range = span(0, 20);
    let merger = Merger::new(PIXELS, range).with_parked_budget(Arc::new(PanicsOnPark));
    let status = run_with(&mut pool, range, &merger, &|_| {});
    let PoolStatus::MergeFailed { error } = status else {
        panic!("expected MergeFailed, got {status:?}");
    };
    assert!(
        error.contains("merging a chunk panicked: a budget that panics"),
        "{error}"
    );
}

/// A budget that never has room: every chunk that is not at the frontier is refused.
#[derive(Debug)]
pub(super) struct NoRoom;

impl ParkedBudget for NoRoom {
    fn reserve(&self, _bytes: u64) -> bool {
        false
    }

    fn release(&self, _bytes: u64) {}
}

/// `max_deferrals` bounds the waits for a frontier that does not move: the chunk the
/// budget refuses is reported deferred once, waits `max_deferrals` times, and then goes
/// back to the cursor. That is back-pressure, not a lane fault: the lane is not
/// failed, not paused and not counted toward retirement. The chunk at the frontier is
/// released only once the given-up chunk is traced again, so the give-up is the way on.
#[test]
fn a_lane_that_waited_max_deferrals_times_at_one_frontier_requeues_the_chunk_without_a_failure() {
    let gave_up = Arc::new(Signal::new());
    let renders = Arc::new(Mutex::new(Vec::<u32>::new()));
    let mut pool = LanePool::new(PoolConfig {
        max_deferrals: 2,
        ..config(ChunkPolicy::fixed(10))
    });
    for name in ["a", "b"] {
        let (gave_up, renders) = (Arc::clone(&gave_up), Arc::clone(&renders));
        let lane = FnLane::new(name, move |_, range, _| {
            let first = range.first_sample();
            let times = {
                let mut seen = renders.lock().unwrap();
                seen.push(first);
                seen.iter().filter(|&&other| other == first).count()
            };
            // The same chunk traced a second time is the proof that it was given up.
            if first == 10 && times >= 2 {
                gave_up.raise();
            }
            if first == 0 {
                assert!(gave_up.wait(), "the other lane never gave its chunk up");
            }
            good(range)
        });
        pool.add_lane(Arc::new(lane), RateModel::new(1000.0));
    }
    let range = span(0, 20);
    let merger = Merger::new(PIXELS, range).with_parked_budget(Arc::new(NoRoom));
    let events = Mutex::new(Vec::new());
    let status = run_with(&mut pool, range, &merger, &|event| {
        events.lock().unwrap().push(event);
    });
    assert_eq!(status, PoolStatus::Complete);
    let events = events.into_inner().unwrap();
    let first_deferral = events.iter().find_map(|event| match event {
        PoolEvent::ChunkDeferred {
            range,
            frontier,
            total_done,
            deferrals,
            ..
        } => Some((*range, *frontier, *total_done, *deferrals)),
        _ => None,
    });
    assert_eq!(
        first_deferral,
        Some((span(10, 10), 0, 0, 1)),
        "the first wait is reported"
    );
    assert_eq!(
        lane_failures(&events),
        Vec::<Failed>::new(),
        "a deferral give-up is no failure: nothing counts toward retirement"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRetired { .. })),
        "and no lane is retired: {events:?}"
    );
    let renders = renders.lock().unwrap().clone();
    assert!(
        renders.iter().filter(|&&first| first == 10).count() >= 2,
        "the given-up chunk is traced again: {renders:?}"
    );
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 20);
    assert_eq!(sum, reference(PIXELS, &(0..20).collect::<Vec<u32>>()));
}

/// A merger that starts at another sample than the run, or that already holds samples, is
/// refused before anything is rendered; the refusal says which, and prints it.
#[test]
fn a_merger_that_starts_elsewhere_or_is_not_fresh_is_refused_and_nothing_is_rendered() {
    let lane = fake("a", Values::Integer, Duration::ZERO, Failure::Never);
    let mut pool = pool_of(config(ChunkPolicy::fixed(4)), std::slice::from_ref(&lane));
    let scene = scene(2, 2);
    let range = span(8, 40);
    let mut run = |merger: &Merger| {
        pool.run_into_fed(&scene, range, merger, &CancelToken::new(), &|_| {}, None)
    };
    let elsewhere = Merger::new(PIXELS, span(9, 40));
    let mismatch = mismatch_of(run(&elsewhere).unwrap_err());
    assert_eq!(mismatch.merger_range, span(9, 40));
    assert_eq!(mismatch.expected_range, range);
    assert_eq!(mismatch.merger_samples, 0);
    let used = Merger::new(PIXELS, range);
    used.add(8, 5, vec![Vec3::ZERO; PIXELS])
        .expect("the first chunk merges");
    let mismatch = mismatch_of(run(&used).unwrap_err());
    assert_eq!(mismatch.merger_samples, 5);
    assert_eq!(mismatch.merger_range, range);
    let text = mismatch.to_string();
    assert!(text.contains("holding 5 samples"), "{text}");
    assert!(text.contains("[8, 48)"), "{text}");
    assert_eq!(lane.traced(), Vec::<u32>::new(), "nothing was rendered");
}

/// A chunk that delivered samples resets the streak: two failures, a success, two more
/// failures never reach the third failure in a row that retires a lane.
#[test]
fn a_delivering_chunk_resets_the_failure_streak() {
    let calls = AtomicU32::new(0);
    let lane = FnLane::new("flaky", move |_, range, _| {
        if calls.fetch_add(1, Ordering::Relaxed) % 3 == 2 {
            good(range)
        } else {
            ChunkResult::failed("down".to_owned())
        }
    });
    let mut pool = pool_with(lane, config(ChunkPolicy::fixed(10)));
    let range = span(0, 40);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_whole(&outcome, range);
    let streaks: Vec<(u32, Option<Duration>)> = lane_failures(&events)
        .iter()
        .map(|failed| (failed.consecutive_failures, failed.pause))
        .collect();
    let cycle = [(1, Some(5 * MS)), (2, Some(10 * MS))];
    assert_eq!(streaks, cycle.repeat(4));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRetired { .. }))
    );
    assert_lifecycle(&events, 1);
}

/// The failures of a lane that never delivers: the lane's own error text, the whole
/// chunk back, the streak counting up, the pauses doubling, and no pause at the failure
/// that retires it, which is followed by the retirement and nothing else.
#[test]
fn a_lane_failing_every_chunk_reports_its_failures_and_retires_without_a_last_pause() {
    let mut pool = pool_with(always_down("boom"), config(ChunkPolicy::fixed(10)));
    let range = span(0, 30);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::LanesExhausted { missing: 30 });
    let failed = |consecutive_failures, pause| Failed {
        error: "boom".to_owned(),
        returned: span(0, 10),
        consecutive_failures,
        pause,
    };
    assert_eq!(
        lane_failures(&events),
        [
            failed(1, Some(5 * MS)),
            failed(2, Some(10 * MS)),
            failed(3, None)
        ]
    );
    assert_eq!(
        events.last(),
        Some(&PoolEvent::LaneRetired {
            lane: 0,
            consecutive_failures: 3,
            chunks: 0,
            samples: 0
        })
    );
    assert_lifecycle(&events, 1);
}

/// `ChunkMerged` carries the lane that merged, the chunk as claimed, how many of its
/// samples were merged and the exact total: a chunk that stops after 3 of 10 samples
/// reports `done: 3` for its whole range, and its tail comes back as a chunk of its own.
#[test]
fn chunk_merged_reports_the_lane_the_claimed_range_and_what_was_merged() {
    let lane = fake(
        "flaky",
        Values::Integer,
        Duration::ZERO,
        Failure::First {
            chunks: 1,
            after: 3,
        },
    );
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), std::slice::from_ref(&lane));
    let range = span(0, 20);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::Complete);
    let merged: Vec<(usize, SampleRange, u32, u32, u32)> = events
        .iter()
        .filter_map(|event| match event {
            PoolEvent::ChunkMerged {
                lane,
                range,
                done,
                total_done,
                target,
            } => Some((*lane, *range, *done, *total_done, *target)),
            _ => None,
        })
        .collect();
    assert_eq!(
        merged,
        [
            (0, span(0, 10), 3, 3, 20),
            (0, span(3, 7), 7, 10, 20),
            (0, span(10, 10), 10, 20, 20),
        ]
    );
}

/// With several lanes, the lane of a `ChunkMerged` is the lane that traced the range.
#[test]
fn chunk_merged_names_the_lane_that_traced_the_chunk() {
    let lanes = [
        fake("a", Values::Integer, Duration::ZERO, Failure::Never),
        fake("b", Values::Integer, Duration::ZERO, Failure::Never),
        fake("c", Values::Integer, Duration::ZERO, Failure::Never),
    ];
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), &lanes);
    let range = span(0, 300);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_complete(&outcome, &lanes, range, PIXELS);
    let mut checked = 0;
    for event in &events {
        if let PoolEvent::ChunkMerged {
            lane, range, done, ..
        } = event
        {
            assert_eq!(*done, range.samples());
            let traced = lanes[*lane].traced();
            assert!(
                (range.first_sample()..range.end()).all(|sample| traced.contains(&sample)),
                "lane {lane} did not trace {range:?}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 30, "one event per chunk");
    assert_lifecycle(&events, 3);
}

/// A lane that is lost before it claims anything is removed at the top of its loop: no
/// chunk is ever rendered on it, it reports an empty share, and nothing else follows.
/// The other lane holds its first chunk until the removal was announced, so the lost
/// lane is never the last one.
#[test]
fn a_lane_lost_before_its_first_claim_is_removed_at_the_top_of_its_loop() {
    let removed = Arc::new(Signal::new());
    let renders = Arc::new(AtomicU32::new(0));
    let gone = {
        let renders = Arc::clone(&renders);
        FnLane::new("gone", move |_, _, _| {
            renders.fetch_add(1, Ordering::Relaxed);
            ChunkResult::failed("not asked".to_owned())
        })
        .with_lost(|| true)
    };
    let waiting = Arc::clone(&removed);
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    assert!(waiting.wait(), "the lost lane was never removed");
                }
            },
        ),
    );
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
    pool.add_lane(Arc::new(gone), RateModel::new(1000.0));
    pool.add_lane(
        Arc::clone(&steady) as Arc<dyn WorkerLane>,
        RateModel::new(1000.0),
    );
    let range = span(0, 60);
    let events = Mutex::new(Vec::new());
    let outcome = run_pool(
        &mut pool,
        &scene(2, 2),
        range,
        &CancelToken::new(),
        &|event| {
            if matches!(event, PoolEvent::LaneRemoved { .. }) {
                removed.raise();
            }
            events.lock().unwrap().push(event);
        },
    );
    let events = events.into_inner().unwrap();
    assert_complete(&outcome, std::slice::from_ref(&steady), range, PIXELS);
    assert_eq!(renders.load(Ordering::Relaxed), 0);
    assert!(events.contains(&PoolEvent::LaneRemoved {
        lane: 0,
        chunks: 0,
        samples: 0
    }));
    assert!(lane_failures(&events).is_empty(), "a removal is no failure");
    assert_lifecycle(&events, 2);
}

/// The merge hook and the events agree on a lane's share when several lanes run: every
/// lane's end event carries what it merged, and the shares add up to the run.
#[test]
fn the_end_events_of_all_lanes_add_up_to_the_run() {
    let lanes = [
        fake("a", Values::Integer, Duration::ZERO, Failure::Never),
        fake("b", Values::Integer, Duration::ZERO, Failure::Never),
    ];
    let mut pool = pool_of(config(ChunkPolicy::fixed(7)), &lanes);
    let range = span(5, 100);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_complete(&outcome, &lanes, range, PIXELS);
    assert_eq!(super::live::reported_samples(&events), 100);
    assert_lifecycle(&events, 2);
}

/// A chunk that is complete but carries an error (the connection broke right after
/// the last frame) is merged and reported as [`PoolEvent::ChunkError`], is no failure, and
/// is no evidence of the lane's throughput: the rate model stays exactly as it was, an
/// uncalibrated guess and a calibrated estimate alike. Counted as a clean
/// success it would feed its wall time (the lane sleeps, so that time is not zero).
#[test]
fn a_complete_chunk_with_an_error_is_reported_and_leaves_the_rate_alone() {
    for model in [RateModel::new(1000.0), RateModel::calibrated(50.0)] {
        let lane = FnLane::new("late error", |_, range, _| {
            std::thread::sleep(2 * MS);
            ChunkResult {
                error: Some("closed after the last frame".to_owned()),
                ..good(range)
            }
        });
        let mut pool = LanePool::new(config(ChunkPolicy::fixed(10)));
        pool.add_lane(Arc::new(lane), model);
        let range = span(0, 10);
        let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
        assert_whole(&outcome, range);
        assert!(
            events.contains(&PoolEvent::ChunkError {
                lane: 0,
                range,
                done: 10,
                error: "closed after the last frame".to_owned(),
            }),
            "{events:?}"
        );
        assert!(lane_failures(&events).is_empty(), "the chunk is no failure");
        assert_eq!(pool.rate(0), Some(model), "no rate evidence");
    }
}

/// a short chunk whose reported rate is no measurement (not a number, zero, infinite,
/// negative) does not feed its wall time to the rate model, which is dominated by however
/// the chunk failed; a usable reported rate does (the last case, so the test cannot pass
/// by the model never observing anything). The lane cancels the run inside the chunk, so
/// no later clean chunk can move the model.
#[test]
fn a_short_chunk_with_an_unusable_rate_does_not_feed_the_rate_model() {
    let after_short_chunk = |reported: f64| {
        let lane = FnLane::new("short", move |_, range, cancel| {
            std::thread::sleep(2 * MS);
            cancel.cancel();
            ChunkResult {
                rate: Some(reported),
                ..ChunkResult::partial(
                    chunk_sum(Values::Integer, PIXELS, range, 4),
                    4,
                    "dropped".to_owned(),
                )
            }
        });
        let mut pool = pool_with(lane, config(ChunkPolicy::fixed(10)));
        let (outcome, _) = run_recording(&mut pool, &scene(2, 2), span(0, 10), &CancelToken::new());
        assert_eq!(outcome.status, PoolStatus::Cancelled { missing: 6 });
        assert_eq!(outcome.count, 4);
        pool.rate(0).expect("lane 0 is registered")
    };
    for reported in [f64::NAN, 0.0, f64::INFINITY, -1.0] {
        let model = after_short_chunk(reported);
        assert!(!model.is_calibrated(), "reported {reported}");
        assert_eq!(model.rate(), 1000.0, "reported {reported}");
    }
    assert_eq!(after_short_chunk(250.0).estimate(), Some(250.0));
}
