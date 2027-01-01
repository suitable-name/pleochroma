//! [`LanePool`] tests with in-process fake lanes (see [`fake`]).

mod api;
mod backoff;
mod cancel;
mod declined;
mod fake;
mod fatal;
mod handback;
mod hook;
mod live;
mod lost;
mod over;
mod panics;
mod rerun;
mod resilience;
mod rules;
mod scheduling;
mod tail;
mod yielding;

use super::*;
use crate::ChunkResult;
use fake::{
    Failure, FakeLane, FnLane, Rendezvous, Signal, SizeRecorder, Values, chunk_sum, scene, span,
    value, watched,
};
use glam::Vec3;
use std::sync::{Mutex, atomic::AtomicU32};

const MS: Duration = Duration::from_millis(1);

fn nz(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).expect("a non-zero test count")
}

/// The merger mismatch a refused run reports; any other refusal fails the test.
fn mismatch_of(refused: RunRefused) -> MergerMismatch {
    match refused {
        RunRefused::MergerMismatch(mismatch) => mismatch,
        other => panic!("expected a merger mismatch, got {other:?}"),
    }
}

/// Short pauses so failure tests run fast; pause after every failure, retire after 3.
fn config(policy: ChunkPolicy) -> PoolConfig {
    PoolConfig::new(
        policy,
        nz(1),
        Some(nz(3)),
        Duration::from_millis(5),
        Duration::from_millis(20),
        DEFAULT_MAX_DEFERRALS,
    )
}

fn fake(name: &str, values: Values, per_sample: Duration, failure: Failure) -> Arc<FakeLane> {
    Arc::new(FakeLane::new(name, values, per_sample, failure))
}

fn pool_of(config: PoolConfig, lanes: &[Arc<FakeLane>]) -> LanePool {
    let mut pool = LanePool::new(config);
    for lane in lanes {
        pool.add_lane(
            Arc::clone(lane) as Arc<dyn WorkerLane>,
            RateModel::new(1000.0),
        );
    }
    pool
}

/// The result of one run into a fresh merger over `range`.
struct Outcome {
    /// Merged per-pixel radiance sum, `width * height` long.
    sum: Vec<Vec3>,
    /// Exact number of samples in `sum`.
    count: u32,
    status: PoolStatus,
}

/// Runs `pool` once over `range` into a fresh merger, without a feed.
fn run_pool(
    pool: &mut LanePool,
    scene: &SceneState,
    range: SampleRange,
    cancel: &CancelToken,
    events: &(dyn Fn(PoolEvent) + Sync),
) -> Outcome {
    let merger = Merger::new(scene.width as usize * scene.height as usize, range);
    let status = watched(cancel, || {
        pool.run_into_fed(scene, range, &merger, cancel, events, None)
    })
    .expect("a fresh merger for this image");
    let (sum, count) = merger.into_parts();
    Outcome { sum, count, status }
}

/// Runs `pool` and records every event.
fn run_recording(
    pool: &mut LanePool,
    scene: &SceneState,
    range: SampleRange,
    cancel: &CancelToken,
) -> (Outcome, Vec<PoolEvent>) {
    let events = Mutex::new(Vec::new());
    let outcome = run_pool(pool, scene, range, cancel, &|event| {
        events.lock().unwrap().push(event);
    });
    (outcome, events.into_inner().unwrap())
}

/// `samples`, sorted; panics on a duplicate.
fn sorted_once(mut samples: Vec<u32>) -> Vec<u32> {
    samples.sort_unstable();
    for pair in samples.windows(2) {
        assert_ne!(pair[0], pair[1], "sample {} was traced twice", pair[0]);
    }
    samples
}

/// Every sample any lane delivered, sorted; panics on a duplicate.
fn traced_once(lanes: &[Arc<FakeLane>]) -> Vec<u32> {
    sorted_once(lanes.iter().flat_map(|lane| lane.traced()).collect())
}

/// A lane that costs `per_sample` per sample and whose first chunk waits at `gate` until
/// every lane sharing it holds a chunk of its own, so each of them takes part in the run
/// whatever its speed.
fn meeting(per_sample: Duration, gate: &Arc<Rendezvous>) -> Arc<FakeLane> {
    let gate = Arc::clone(gate);
    Arc::new(
        FakeLane::new("lane", Values::Integer, per_sample, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    assert!(gate.meet(), "another lane never claimed its first chunk");
                }
            },
        ),
    )
}

/// The exact reference sum over `samples` (integer values: order-independent).
fn reference(pixels: usize, samples: &[u32]) -> Vec<Vec3> {
    let mut sum = vec![Vec3::ZERO; pixels];
    for &sample in samples {
        for (pixel, dst) in sum.iter_mut().enumerate() {
            *dst += value(
                Values::Integer,
                u32::try_from(pixel).expect("a test pixel index fits u32"),
                sample,
            );
        }
    }
    sum
}

/// Asserts a complete run: every index of `range` traced exactly once, count exact,
/// merged buffer exactly the reference.
fn assert_complete(outcome: &Outcome, lanes: &[Arc<FakeLane>], range: SampleRange, pixels: usize) {
    assert_eq!(outcome.status, PoolStatus::Complete);
    assert_eq!(outcome.count, range.samples());
    let traced = traced_once(lanes);
    let expected: Vec<u32> = (range.first_sample()..range.end()).collect();
    assert_eq!(traced, expected, "every sample index traced exactly once");
    assert_eq!(outcome.sum, reference(pixels, &traced));
}

fn failures_of(events: &[PoolEvent], lane: usize) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, PoolEvent::LaneFailed { lane: l, .. } if *l == lane))
        .count()
}

#[test]
fn one_lane_traces_every_sample_exactly_once() {
    let lanes = [fake("a", Values::Integer, Duration::ZERO, Failure::Never)];
    let mut pool = pool_of(config(ChunkPolicy::fixed(9)), &lanes);
    let range = span(5, 200);
    let (outcome, _) = run_recording(&mut pool, &scene(4, 2), range, &CancelToken::new());
    assert_complete(&outcome, &lanes, range, 8);
}

#[test]
fn two_lanes_of_different_speeds_trace_every_sample_exactly_once() {
    // Both lanes hold a first chunk before either finishes one: the fast lane cannot
    // trace the run alone, and the slow lane really takes part.
    let gate = Arc::new(Rendezvous::new(2));
    let lanes = [
        meeting(Duration::ZERO, &gate),
        meeting(Duration::from_micros(100), &gate),
    ];
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), &lanes);
    let range = span(0, 300);
    let (outcome, events) = run_recording(&mut pool, &scene(3, 3), range, &CancelToken::new());
    assert_complete(&outcome, &lanes, range, 9);
    for lane in &lanes {
        assert!(!lane.traced().is_empty(), "every lane traced a chunk");
    }
    rules::assert_lifecycle(&events, 2);
}

#[test]
fn four_lanes_with_rate_sized_chunks_trace_every_sample_exactly_once() {
    // All four lanes hold a first chunk before any of them finishes one.
    let gate = Arc::new(Rendezvous::new(4));
    let lanes = [
        meeting(Duration::ZERO, &gate),
        meeting(Duration::from_micros(200), &gate),
        meeting(MS, &gate),
        meeting(2 * MS, &gate),
    ];
    let policy = ChunkPolicy {
        target: Duration::from_millis(15),
        min_samples: 2,
        max_samples: 50,
        calibration_samples: 3,
    };
    let mut pool = pool_of(config(policy), &lanes);
    let range = span(100, 600);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert_complete(&outcome, &lanes, range, 4);
    let finished = events
        .iter()
        .filter(|event| matches!(event, PoolEvent::LaneFinished { .. }))
        .count();
    assert_eq!(finished, 4);
    for lane in &lanes {
        assert!(!lane.traced().is_empty(), "every lane traced a chunk");
    }
    rules::assert_lifecycle(&events, 4);
}

/// A lane that traces some samples of a chunk before it fails delivers
/// progress each time, so its failures are not "in a row": only chunks without progress
/// count. The tail goes back to the cursor and another lane (or the lane itself) traces it.
#[test]
fn a_lane_failing_mid_chunk_has_its_remainder_retraced() {
    let flaky = fake(
        "flaky",
        Values::Integer,
        Duration::ZERO,
        Failure::First {
            chunks: 2,
            after: 3,
        },
    );
    // The steady lane starts only once the flaky one was handed the two chunks that fail,
    // so both failures happen whatever the lanes' speeds.
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never)
            .after_chunks_of(Arc::clone(&flaky), 2),
    );
    let lanes = [flaky, steady];
    let mut pool = pool_of(config(ChunkPolicy::fixed(10)), &lanes);
    let range = span(0, 150);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 3), range, &CancelToken::new());
    assert_complete(&outcome, &lanes, range, 6);
    assert_eq!(failures_of(&events, 0), 2);
    for event in &events {
        if let PoolEvent::LaneFailed {
            returned,
            pause,
            consecutive_failures,
            ..
        } = event
        {
            assert!(!returned.is_empty());
            assert_eq!(
                (*consecutive_failures, *pause),
                (0, Some(Duration::ZERO)),
                "a chunk with progress resets the streak and retries at once"
            );
        }
    }
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneRetired { .. }))
    );
}

#[test]
fn a_lane_that_keeps_failing_is_retired_and_the_others_finish() {
    // The steady lane holds its first chunk until the broken lane was retired, so the
    // retirement cannot be pre-empted by the run finishing (a lane pausing after a failure
    // stops when nothing is left to claim).
    let retired = Arc::new(Signal::new());
    let waiting = Arc::clone(&retired);
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never).on_start(
            move |number, _| {
                if number == 0 {
                    assert!(waiting.wait(), "the broken lane was never retired");
                }
            },
        ),
    );
    let broken = fake(
        "broken",
        Values::Integer,
        Duration::ZERO,
        Failure::Always { after: 0 },
    );
    let lanes = [broken, steady];
    let mut pool = pool_of(config(ChunkPolicy::fixed(8)), &lanes);
    let range = span(0, 240);
    let events = Mutex::new(Vec::new());
    let outcome = run_pool(
        &mut pool,
        &scene(2, 2),
        range,
        &CancelToken::new(),
        &|event| {
            if matches!(event, PoolEvent::LaneRetired { lane: 0, .. }) {
                retired.raise();
            }
            events.lock().unwrap().push(event);
        },
    );
    let events = events.into_inner().unwrap();
    assert_complete(&outcome, &lanes, range, 4);
    rules::assert_lifecycle(&events, 2);
    assert!(events.contains(&PoolEvent::LaneRetired {
        lane: 0,
        consecutive_failures: 3,
        chunks: 0,
        samples: 0,
    }));
    assert_eq!(failures_of(&events, 0), 3);
    assert!(
        pool.rate(1).unwrap().is_calibrated(),
        "rate models persist after a run"
    );
}

#[test]
fn a_panicking_lane_is_a_failure_not_a_crash() {
    let pool_config = config(ChunkPolicy::fixed(6));
    let panics = fake("panics", Values::Integer, Duration::ZERO, Failure::Panic);
    // The steady lane's first chunk waits until the panicking lane has been handed as
    // many chunks as it takes to retire it, so the retirement never depends on how long
    // a panic takes (with RUST_BACKTRACE=1 the panic hook symbolizes a backtrace first).
    let steady = Arc::new(
        FakeLane::new("steady", Values::Integer, Duration::ZERO, Failure::Never)
            .after_chunks_of(Arc::clone(&panics), 3),
    );
    let lanes = [panics, steady];
    let mut pool = pool_of(pool_config, &lanes);
    let range = span(0, 60);
    let (outcome, events) = run_recording(&mut pool, &scene(1, 2), range, &CancelToken::new());
    assert_complete(&outcome, &lanes, range, 2);
    assert!(events.iter().any(|event| matches!(
        event,
        PoolEvent::LaneRetired {
            lane: 0,
            consecutive_failures: 3,
            ..
        }
    )));
    assert_eq!(failures_of(&events, 0), 3);
}

#[test]
fn every_lane_retired_reports_the_missing_samples() {
    let lanes = [
        fake(
            "a",
            Values::Integer,
            Duration::ZERO,
            Failure::Always { after: 0 },
        ),
        fake(
            "b",
            Values::Integer,
            Duration::ZERO,
            Failure::Always { after: 0 },
        ),
    ];
    let mut pool = pool_of(config(ChunkPolicy::fixed(5)), &lanes);
    let range = span(0, 50);
    let (outcome, _) = run_recording(&mut pool, &scene(2, 1), range, &CancelToken::new());
    let PoolStatus::LanesExhausted { missing } = outcome.status else {
        panic!("expected LanesExhausted, got {:?}", outcome.status);
    };
    assert!(missing > 0);
    assert_eq!(outcome.count + missing, range.samples());
    let traced = traced_once(&lanes);
    assert_eq!(traced.len(), outcome.count as usize);
    assert_eq!(outcome.sum, reference(2, &traced));
}

#[test]
fn cancel_mid_epoch_stops_every_lane_and_keeps_the_count_exact() {
    // The order is driven by the lanes, not by the clock: the 25th chunk handed out raises
    // the token while it traces, and every later chunk waits for the token before it
    // returns, so the run is cancelled whatever the lanes' speed and the machine's load.
    let handed = Arc::new(AtomicU32::new(0));
    let traced = Arc::new(Mutex::new(Vec::<u32>::new()));
    let mut pool = LanePool::new(config(ChunkPolicy::fixed(4)));
    for name in ["a", "b", "c"] {
        let (handed, traced) = (Arc::clone(&handed), Arc::clone(&traced));
        let lane = FnLane::new(name, move |_, range, cancel| {
            let number = handed.fetch_add(1, Ordering::SeqCst) + 1;
            if number == 25 {
                cancel.cancel();
            } else if number > 25 {
                while !cancel.is_cancelled() {
                    std::thread::yield_now();
                }
                return ChunkResult::failed("cancelled".to_owned());
            }
            traced
                .lock()
                .unwrap()
                .extend(range.first_sample()..range.end());
            ChunkResult::complete(
                chunk_sum(Values::Integer, 4, range, range.samples()),
                range.samples(),
                None,
            )
        });
        pool.add_lane(
            Arc::new(lane) as Arc<dyn WorkerLane>,
            RateModel::new(1000.0),
        );
    }
    let range = span(0, 100_000);
    let (outcome, events) = run_recording(&mut pool, &scene(2, 2), range, &CancelToken::new());
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PoolEvent::LaneFailed { .. })),
        "a cancelled chunk is no lane failure"
    );
    let PoolStatus::Cancelled { missing } = outcome.status else {
        panic!("expected Cancelled, got {:?}", outcome.status);
    };
    assert_eq!(outcome.count + missing, range.samples());
    let traced = traced.lock().unwrap().clone();
    assert_eq!(traced.len(), outcome.count as usize);
    assert_eq!(outcome.sum, reference(4, &traced));
}

/// Same fixed chunk partition, different lane counts and speeds (so different lanes
/// trace different chunks and finish in different orders): the merged buffer is
/// bit-identical, and equals the chunk-start-ordered fold.
#[test]
fn merge_is_bit_identical_regardless_of_lane_timing() {
    let range = span(3, 400);
    let pixels = 6;
    let scene = scene(3, 2);
    let bits = |sum: &[Vec3]| -> Vec<u32> {
        sum.iter()
            .flat_map(|p| p.to_array().map(f32::to_bits))
            .collect()
    };
    let chunks: Vec<SampleRange> = (range.first_sample()..range.end())
        .step_by(5)
        .map(|start| span(start, 5.min(range.end() - start)))
        .collect();
    let fold = |order: &mut dyn Iterator<Item = &SampleRange>| {
        let mut merged = vec![Vec3::ZERO; pixels];
        for chunk in order {
            for (dst, src) in merged.iter_mut().zip(chunk_sum(
                Values::Fractional,
                pixels,
                *chunk,
                chunk.samples(),
            )) {
                *dst += src;
            }
        }
        merged
    };
    let expected = bits(&fold(&mut chunks.iter()));
    assert_ne!(
        expected,
        bits(&fold(&mut chunks.iter().rev())),
        "the test values must make summation order observable"
    );
    // Lane counts, and the chunk (by its first sample) that is held back until a chunk
    // after it has been merged: the held chunk then reaches the merger out of order,
    // whatever the lanes' speeds. One lane has nobody to merge past it.
    let scenarios: [(usize, Option<u32>); 3] = [(1, None), (3, Some(3)), (4, Some(13))];
    for (lane_count, held) in scenarios {
        let passed = Arc::new(Signal::new());
        let arrivals = Arc::new(Mutex::new(Vec::<u32>::new()));
        let lanes: Vec<_> = (0..lane_count)
            .map(|_| {
                let (waiting, passed, arrivals) = (
                    Arc::clone(&passed),
                    Arc::clone(&passed),
                    Arc::clone(&arrivals),
                );
                Arc::new(
                    FakeLane::new("lane", Values::Fractional, Duration::ZERO, Failure::Never)
                        .on_start(move |_, range| {
                            if Some(range.first_sample()) == held {
                                assert!(waiting.wait(), "no chunk was merged past the held one");
                            }
                        })
                        .on_merged(move |range| {
                            arrivals.lock().unwrap().push(range.first_sample());
                            if held.is_some_and(|held| range.first_sample() > held) {
                                passed.raise();
                            }
                        }),
                )
            })
            .collect();
        let mut pool = pool_of(config(ChunkPolicy::fixed(5)), &lanes);
        let (outcome, _) = run_recording(&mut pool, &scene, range, &CancelToken::new());
        assert_eq!(outcome.status, PoolStatus::Complete);
        assert_eq!(bits(&outcome.sum), expected, "{lane_count} lanes");
        let arrivals = arrivals.lock().unwrap().clone();
        assert_eq!(arrivals.len(), chunks.len());
        assert_eq!(
            arrivals.windows(2).any(|pair| pair[0] > pair[1]),
            held.is_some(),
            "arrival order with {lane_count} lanes: {arrivals:?}"
        );
    }
}

#[test]
fn events_report_start_progress_and_finish() {
    let lanes = [fake(
        "solo",
        Values::Integer,
        Duration::ZERO,
        Failure::Never,
    )];
    let mut pool = pool_of(config(ChunkPolicy::fixed(7)), &lanes);
    let range = span(0, 30);
    let (_, events) = run_recording(&mut pool, &scene(1, 1), range, &CancelToken::new());
    assert_eq!(events.first(), Some(&PoolEvent::LaneStarted { lane: 0 }));
    assert_eq!(
        events.last(),
        Some(&PoolEvent::LaneFinished {
            lane: 0,
            chunks: 5,
            samples: 30
        })
    );
    let totals: Vec<u32> = events
        .iter()
        .filter_map(|event| match event {
            PoolEvent::ChunkMerged {
                total_done, target, ..
            } => {
                assert_eq!(*target, 30);
                Some(*total_done)
            }
            _ => None,
        })
        .collect();
    assert_eq!(totals, [7, 14, 21, 28, 30]);
}

#[test]
fn a_pool_without_lanes_traces_nothing_and_an_empty_range_is_complete() {
    let mut pool = LanePool::new(PoolConfig::INTERACTIVE);
    let scene = scene(2, 2);
    let (outcome, _) = run_recording(&mut pool, &scene, span(0, 16), &CancelToken::new());
    assert_eq!(outcome.status, PoolStatus::LanesExhausted { missing: 16 });
    assert_eq!(outcome.count, 0);
    assert_eq!(outcome.sum, vec![Vec3::ZERO; 4]);
    let (empty, _) = run_recording(&mut pool, &scene, span(9, 0), &CancelToken::new());
    assert_eq!(empty.status, PoolStatus::Complete);
}

#[test]
fn a_run_refuses_a_merger_for_another_image_or_range_and_merges_into_a_fresh_one() {
    let lanes = [fake("a", Values::Integer, Duration::ZERO, Failure::Never)];
    let mut pool = pool_of(config(ChunkPolicy::fixed(4)), &lanes);
    let scene = scene(2, 2);
    let range = span(8, 40);
    let run = |pool: &mut LanePool, merger: &Merger| {
        pool.run_into_fed(&scene, range, merger, &CancelToken::new(), &|_| {}, None)
    };
    let wrong_pixels = Merger::new(5, range);
    let refused = run(&mut pool, &wrong_pixels).unwrap_err();
    assert_eq!(mismatch_of(refused).merger_pixels, 5);
    // The range is checked in full: its end counts too (the merger refuses a chunk past it).
    let wrong_end = Merger::new(4, span(8, 30));
    let mismatch = mismatch_of(run(&mut pool, &wrong_end).unwrap_err());
    assert_eq!(mismatch.merger_range, span(8, 30));
    assert_eq!(mismatch.expected_range, range);
    assert!(mismatch.to_string().contains("[8, 38)"), "{mismatch}");
    let merger = Merger::new(4, range);
    assert_eq!(run(&mut pool, &merger), Ok(PoolStatus::Complete));
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 40);
    let samples: Vec<u32> = (8..48).collect();
    assert_eq!(sum, reference(4, &samples));
}

/// A merger over a longer range that starts where the run starts is accepted: the run
/// traces its own range only, and a share traced elsewhere is added at the frontier after
/// it. A merger that starts elsewhere is still refused.
#[test]
fn a_merger_over_a_longer_range_takes_the_run_and_then_the_tail_share() {
    let lanes = [fake("a", Values::Integer, Duration::ZERO, Failure::Never)];
    let mut pool = pool_of(config(ChunkPolicy::fixed(4)), &lanes);
    let scene = scene(2, 2);
    let run = span(8, 40);
    let merger = Merger::new(4, span(8, 60));
    let status = pool.run_into_fed(&scene, run, &merger, &CancelToken::new(), &|_| {}, None);
    assert_eq!(status, Ok(PoolStatus::Complete));
    assert_eq!(merger.total(), 40);
    assert_eq!(merger.frontier(), 48);
    let tail: Vec<u32> = (48..68).collect();
    merger
        .add(48, 20, reference(4, &tail))
        .expect("the tail share joins at the frontier");
    let (sum, count) = merger.into_parts();
    assert_eq!(count, 60);
    let all: Vec<u32> = (8..68).collect();
    assert_eq!(sum, reference(4, &all));

    let elsewhere = Merger::new(4, span(0, 100));
    let refused = pool
        .run_into_fed(&scene, run, &elsewhere, &CancelToken::new(), &|_| {}, None)
        .unwrap_err();
    assert_eq!(mismatch_of(refused).merger_range, span(0, 100));
}

/// Two lanes at a 10:1 rate ratio on a small tail, both calibrated to their true cost.
/// Tail-aware sizing (`Epoch::want`, `ChunkPolicy::tail_aware_samples`) caps each lane's
/// chunk to its proportional share of what is left, so neither takes an oversized tail
/// chunk while the other waits. The lanes report their rate (`SizeRecorder`) and meet in
/// their first chunk, so both have claimed before either finishes: the sizes of those
/// chunks are exact whichever lane claimed first, and no timer is involved.
#[test]
fn two_lanes_at_a_ten_to_one_rate_are_sized_in_proportion() {
    let gate = Arc::new(Rendezvous::new(2));
    let fast = Arc::new(SizeRecorder::new(500.0).meeting_at(Arc::clone(&gate)));
    let slow = Arc::new(SizeRecorder::new(50.0).meeting_at(gate));
    let policy = ChunkPolicy {
        target: Duration::from_millis(200),
        min_samples: 1,
        max_samples: 100_000,
        calibration_samples: 1,
    };
    let mut pool = LanePool::new(config(policy));
    pool.add_lane(
        Arc::clone(&fast) as Arc<dyn WorkerLane>,
        RateModel::calibrated(500.0),
    );
    pool.add_lane(
        Arc::clone(&slow) as Arc<dyn WorkerLane>,
        RateModel::calibrated(50.0),
    );
    let range = span(0, 55);
    let outcome = run_pool(&mut pool, &scene(1, 1), range, &CancelToken::new(), &|_| {});
    assert_eq!(outcome.status, PoolStatus::Complete);
    let (fast_sizes, slow_sizes) = (fast.sizes(), slow.sizes());
    assert_eq!(
        fast_sizes.iter().chain(&slow_sizes).sum::<u32>(),
        55,
        "every sample traced exactly once"
    );
    // The tail is shorter than either lane's target chunk (100 and 10 samples), so the
    // proportional share binds: 50 and 1 when the fast lane claims first (5 are left for
    // the slow one, whose share of them is 1), 46 and 5 when the slow one does. A pool
    // without tail awareness would hand out 55 and 10.
    let firsts = (fast_sizes[0], slow_sizes[0]);
    assert!(
        firsts == (50, 1) || firsts == (46, 5),
        "the first chunks (fast, slow) were {firsts:?}"
    );
}

/// One second of a 100 samples/s lane is a 100-sample chunk, so a calibrated lane over
/// 1000 samples gets ten of them while a staggered one starts with half a chunk, then
/// runs full chunks, and only the run's tail (what is left, 50) is short again.
#[test]
fn a_staggered_lanes_first_chunk_is_half_the_size_and_the_second_is_full() {
    let policy = ChunkPolicy {
        target: Duration::from_secs(1),
        min_samples: 1,
        max_samples: 100_000,
        calibration_samples: 1,
    };
    let sizes_of = |model: RateModel| {
        let lane = Arc::new(SizeRecorder::new(100.0));
        let mut pool = LanePool::new(config(policy));
        pool.add_lane(Arc::clone(&lane) as Arc<dyn WorkerLane>, model);
        let range = span(0, 1000);
        let outcome = run_pool(&mut pool, &scene(1, 1), range, &CancelToken::new(), &|_| {});
        assert_eq!(outcome.status, PoolStatus::Complete);
        lane.sizes()
    };
    assert_eq!(sizes_of(RateModel::calibrated(100.0)), vec![100; 10]);
    let staggered = sizes_of(RateModel::staggered(100.0));
    assert_eq!(staggered.iter().sum::<u32>(), 1000);
    assert_eq!(staggered[0], 50);
    assert_eq!(staggered[1], 100);
    assert_eq!(staggered[2], 100);
    // The pool's copy of the model has already consumed its one-shot scale.
    let mut pool = LanePool::new(config(policy));
    pool.add_lane(
        Arc::new(SizeRecorder::new(100.0)) as Arc<dyn WorkerLane>,
        RateModel::staggered(100.0),
    );
    let _ = run_pool(
        &mut pool,
        &scene(1, 1),
        span(0, 400),
        &CancelToken::new(),
        &|_| {},
    );
    assert_eq!(pool.rate(0).unwrap().take_first_chunk_scale(), None);
}

/// Two lanes of equal speed, one plain and one staggered, both holding their first chunk
/// until the other has claimed one: the plain lane's first chunk is its full 100 samples
/// (its half of the 1000 left would be 500) and the staggered lane's is half of that.
#[test]
fn a_staggered_lane_starts_half_a_chunk_behind_its_plain_twin() {
    let policy = ChunkPolicy {
        target: Duration::from_secs(1),
        min_samples: 1,
        max_samples: 100_000,
        calibration_samples: 1,
    };
    let gate = Arc::new(Rendezvous::new(2));
    let plain = Arc::new(SizeRecorder::new(100.0).meeting_at(Arc::clone(&gate)));
    let staggered = Arc::new(SizeRecorder::new(100.0).meeting_at(gate));
    let mut pool = LanePool::new(config(policy));
    pool.add_lane(
        Arc::clone(&plain) as Arc<dyn WorkerLane>,
        RateModel::calibrated(100.0),
    );
    pool.add_lane(
        Arc::clone(&staggered) as Arc<dyn WorkerLane>,
        RateModel::staggered(100.0),
    );
    let range = span(0, 1000);
    let outcome = run_pool(&mut pool, &scene(1, 1), range, &CancelToken::new(), &|_| {});
    assert_eq!(outcome.status, PoolStatus::Complete);
    assert_eq!(plain.sizes().first(), Some(&100));
    assert_eq!(staggered.sizes().first(), Some(&50));
}
