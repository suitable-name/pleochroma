//! What the coordinator does when the pool ends, declines or refuses a lane or a run: the
//! slot, frames and connection a late lane holds come back exactly once, the
//! pool's events are logged at their severity, and the run's refusals reach the
//! viewer as their own errors. Chunks a merger still holds parked keep their
//! memory charged after the late lane that brought the room for them ended. The
//! workers are loopback fakes; nothing here sleeps to order events.

use super::{
    Coordinator, LaneKey, OwnLaneSetup,
    acquire::{TakenLane, own_lane_of},
    errors::{failure_of, image_refused, lane_refused},
    finish::finish_reclaim,
    late::LaneTable,
    limits::{Admission, JobParkedBudget, LaneFrames, lane_bytes, parked_bytes},
    plan::WorkerPick,
    producer::{
        Job, PoolEnd, RunState, Severity, event_line, finish_run, on_pool_event, pixel_counts, run,
        run_pool, scene_pixels, status_of,
    },
    stream_tests::{Wire, job_on, request},
    waiting_tests::{add_worker, feed_over, job_over, plain, take_any},
};
use crate::{
    coordinator::{JobLanes, LaneTimeouts, LivenessConfig, Registry},
    stream_emit::{
        Output, ProducerOutcome, ProducerSink, StreamOutcome, StreamSpec, run_stream_with,
    },
};
use glam::Vec3;
use pleochroma_dispatch::{
    CancelToken, LaneFeed, Merger, ParkedBudget, PoolEvent, PoolStatus, RunOver, RunRefused,
    SampleRange, WorkerLane,
};
use pleochroma_net::messages::{PayloadEncoding, RequestIntent, error_codes};
use std::{sync::Arc, time::Duration};

/// How long a look of the feed may wait for a registry change: a bound, never an ordering.
const LOOK: Duration = Duration::from_millis(1);

fn range() -> SampleRange {
    SampleRange::new(0, 4).expect("a valid range")
}

/// A `Fastest(1)` job holds one slot. The lane it took holds the worker's frames in the
/// budget; while the pool has not ended the lane, a second idle worker is not taken (the
/// slot is full, whatever the lane's own `lost` says); the end event frees slot and frames,
/// and the next look takes exactly one lane. A feed that counted the slot early would hand
/// out the second worker at once, one that never freed it would never hand out another.
#[test]
fn a_fastest_one_job_holds_its_slot_and_frames_until_the_lane_ends() {
    let registry = Registry::new(LivenessConfig::default());
    let first_far = add_worker(&registry, false);
    let mut job = job_over(&registry);
    job.plan.workers = WorkerPick::Fastest(1);
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let table = LaneTable::default();
    let parked = Arc::new(JobParkedBudget::new(0));
    let feed = feed_over(&job, (&shared, &table), &parked);
    let over = RunOver::new(false);
    let (width, height) = (job.scene.width, job.scene.height);
    let charged = lane_bytes(width, height, 1) + parked_bytes(width, height, 0);

    let first = feed.next(1, LOOK, &over);
    assert_eq!(first.len(), 1, "the slot takes one lane");
    assert_eq!(job.coordinator.budget().in_use(), charged);
    // The lane's connection is lost (its worker hangs up) and a second worker is idle: the
    // pool has not ended the lane, and a lane that merely reports itself lost may recover,
    // so the slot stays taken and the second worker is not taken.
    drop(first_far);
    let _second_far = add_worker(&registry, false);
    let none = feed.next(2, LOOK, &over);
    assert!(none.is_empty(), "the slot is full: no second lane");
    assert_eq!(job.coordinator.budget().in_use(), charged, "nothing more");

    feed.lane_ended(1);
    assert_eq!(
        job.coordinator.budget().in_use(),
        0,
        "the end frees the frames"
    );
    let again = feed.next(2, LOOK, &over);
    assert_eq!(again.len(), 1, "exactly one lane takes the freed slot");
    assert_eq!(job.coordinator.budget().in_use(), charged);
    drop((first, again));
}

/// The producer's event handler on a real feed. A failure and a chunk error of
/// the lane leave its slot, frames and worker where they are; its retirement gives all three
/// back; the removal that may follow changes nothing more.
#[test]
fn the_producers_event_handler_frees_a_late_lane_on_its_end_event_only() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let mut job = job_over(&registry);
    job.plan.workers = WorkerPick::Fastest(1);
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let table = LaneTable::default();
    let parked = Arc::new(JobParkedBudget::new(0));
    let feed = feed_over(&job, (&shared, &table), &parked);
    let over = RunOver::new(false);
    let lanes = feed.next(0, LOOK, &over);
    assert_eq!(lanes.len(), 1);
    let held = job.coordinator.budget().in_use();
    assert!(held > 0);
    let handle = |event| on_pool_event(&event, Some(&feed), &table, &job.lanes_run);

    handle(PoolEvent::LaneFailed {
        lane: 0,
        error: "broken".to_owned(),
        returned: range(),
        consecutive_failures: 1,
        pause: None,
    });
    handle(PoolEvent::ChunkError {
        lane: 0,
        range: range(),
        done: 2,
        error: "broken".to_owned(),
    });
    assert_eq!(job.coordinator.budget().in_use(), held, "still charged");
    assert!(take_any(&registry).is_none(), "the worker is still held");

    handle(PoolEvent::LaneRetired {
        lane: 0,
        consecutive_failures: 3,
        chunks: 0,
        samples: 0,
    });
    assert_eq!(job.coordinator.budget().in_use(), 0, "the frames went back");
    assert!(take_any(&registry).is_some(), "the worker went back");

    handle(PoolEvent::LaneRemoved {
        lane: 0,
        chunks: 0,
        samples: 0,
    });
    assert_eq!(
        job.coordinator.budget().in_use(),
        0,
        "released exactly once"
    );
    drop(lanes);
}

/// A lane the pool declined (it was offered when nothing was left to claim) has
/// never run and never will, so no end event follows: the feed's `declined` gives back its
/// slot, its frames and its worker connection, which `lane_ended` alone would leak.
#[test]
fn a_declined_late_lane_gives_back_its_slot_frames_and_connection() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let mut job = job_over(&registry);
    job.plan.workers = WorkerPick::Fastest(1);
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let table = LaneTable::default();
    let parked = Arc::new(JobParkedBudget::new(0));
    let feed = feed_over(&job, (&shared, &table), &parked);
    let over = RunOver::new(false);

    let offered = feed.next(5, LOOK, &over);
    assert_eq!(offered.len(), 1);
    assert!(job.coordinator.budget().in_use() > 0);
    assert!(table.key_of(5).is_some(), "registered under its index");
    assert!(take_any(&registry).is_none(), "its worker is checked out");

    // The pool drops the lane it did not start, then tells the feed.
    drop(offered);
    feed.declined(5);
    assert_eq!(job.coordinator.budget().in_use(), 0, "the frames went back");
    assert!(table.key_of(5).is_none(), "an unstarted lane has no key");
    assert!(take_any(&registry).is_some(), "the worker went back");
    assert_eq!(feed.next(5, LOOK, &over).len(), 1, "and the slot is free");
}

/// How the pool ends the late lane, and how the merger then gives its parked chunks up.
#[derive(Clone, Copy)]
struct Ending {
    yields: bool,
    folds: bool,
}

/// The event that ends pool lane 0.
const fn end_event(yields: bool) -> PoolEvent {
    if yields {
        PoolEvent::LaneYielded {
            lane: 0,
            chunks: 0,
            samples: 0,
        }
    } else {
        PoolEvent::LaneRetired {
            lane: 0,
            consecutive_failures: 3,
            chunks: 0,
            samples: 0,
        }
    }
}

/// A job of one started lane (`2F` of parked allowance) whose late lane took the last `5F`
/// of the budget, parks `parks` chunks behind the missing first one, loses the late lane
/// and then gives the parked chunks up. `F` is one frame.
fn retire_a_late_lane(parks: u32, ending: Ending) {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let job = job_over(&registry);
    let (width, height) = (job.scene.width, job.scene.height);
    let frame = parked_bytes(width, height, 0);
    let pixels = width as usize * height as usize;
    let budget = job.coordinator.budget();
    let LaneFrames {
        lanes: started,
        parked: base,
    } = LaneFrames::charge(budget, (width, height), 1).expect("one lane fits");
    let _rest = budget
        .try_reserve(budget.cap() - budget.in_use() - 5 * frame)
        .expect("all but five frames");
    let before = budget.in_use();
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let table = LaneTable::default();
    let parked = Arc::new(JobParkedBudget::new(parked_bytes(width, height, 1)));
    let feed = feed_over(&job, (&shared, &table), &parked);
    let lanes = feed.next(0, LOOK, &RunOver::new(false));
    assert_eq!(lanes.len(), 1);
    assert_eq!(
        budget.in_use(),
        budget.cap(),
        "the late lane took five frames"
    );
    let merger = Merger::new(pixels, SampleRange::new(0, 100).expect("a valid range"))
        .with_parked_budget(Arc::clone(&parked) as Arc<dyn ParkedBudget>);
    let chunk = || vec![Vec3::ONE; pixels];
    for first in 1..=parks {
        merger.add(first, 1, chunk()).expect("within the allowance");
    }
    let event = end_event(ending.yields);
    on_pool_event(&event, Some(&feed), &table, &job.lanes_run);

    let kept = if parks > 2 { frame } else { 0 };
    assert_eq!(budget.in_use(), before + kept, "after the lane ended");
    if parks > 2 {
        assert!(
            budget.try_reserve(5 * frame).is_err(),
            "one frame is parked in"
        );
        let others = budget.try_reserve(4 * frame).expect("the lane's own four");
        assert!(
            merger.add(parks + 1, 1, chunk()).is_err(),
            "nothing parks beyond the smaller allowance"
        );
        drop(others);
    }
    on_pool_event(&event, Some(&feed), &table, &job.lanes_run);
    assert_eq!(
        budget.in_use(),
        before + kept,
        "a repeated end frees nothing"
    );

    if ending.folds {
        merger.add(0, 1, chunk()).expect("the frontier chunk folds");
        assert_eq!(budget.in_use(), before, "folding frees the fifth frame");
    }
    drop(merger);
    assert_eq!(budget.in_use(), before, "freed exactly once");
    assert_eq!(parked.parked(), 0);
    assert!(budget.try_reserve(5 * frame).is_ok());
    drop((lanes, feed, started, base));
}

/// A late lane that retires or yields while three chunks are parked behind a stalled
/// frontier frees its four frames and leaves the fifth charged until those chunks are folded
/// or their merger is dropped; with nothing parked above the base allowance all five are
/// free at once.
#[test]
fn parked_frames_stay_charged_after_their_late_lane_ended() {
    for yields in [false, true] {
        for folds in [false, true] {
            retire_a_late_lane(3, Ending { yields, folds });
            retire_a_late_lane(0, Ending { yields, folds });
        }
    }
}

/// A late lane that replaces an ended one while chunks are still parked in the ended
/// lane's frame shares that frame's charge: no frame is charged twice, nothing parks beyond
/// the allowance, and both go back once.
#[test]
fn a_replacement_lane_takes_over_the_parked_frames_charge() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let mut job = job_over(&registry);
    job.plan.workers = WorkerPick::Fastest(1);
    let (width, height) = (job.scene.width, job.scene.height);
    let frame = parked_bytes(width, height, 0);
    let pixels = width as usize * height as usize;
    let budget = job.coordinator.budget();
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let table = LaneTable::default();
    let parked = Arc::new(JobParkedBudget::new(parked_bytes(width, height, 1)));
    let feed = feed_over(&job, (&shared, &table), &parked);
    let over = RunOver::new(false);
    let first = feed.next(0, LOOK, &over);
    let merger = Merger::new(pixels, SampleRange::new(0, 100).expect("a valid range"))
        .with_parked_budget(Arc::clone(&parked) as Arc<dyn ParkedBudget>);
    let chunk = || vec![Vec3::ONE; pixels];
    for start in 1..=3 {
        merger.add(start, 1, chunk()).expect("within the allowance");
    }
    on_pool_event(&end_event(false), Some(&feed), &table, &job.lanes_run);
    assert_eq!(budget.in_use(), frame);

    let second = feed.next(1, LOOK, &over);
    assert_eq!(second.len(), 1, "the slot and the worker are free again");
    assert_eq!(
        budget.in_use(),
        5 * frame,
        "one charge for the parked frame"
    );
    assert!(merger.add(4, 1, chunk()).is_err(), "the allowance is full");
    feed.lane_ended(1);
    assert_eq!(budget.in_use(), frame);
    merger.add(0, 1, chunk()).expect("the frontier chunk folds");
    assert_eq!(budget.in_use(), 0);
    drop((first, second));
}

/// A lane's last words are logged as a warning, with the lane, the chunk, the samples
/// it delivered and its own text; a failure is information and an unremarkable event is a
/// trace.
#[test]
fn a_chunk_error_is_a_warning_with_the_lanes_own_words() {
    let (severity, line) = event_line(&PoolEvent::ChunkError {
        lane: 3,
        range: SampleRange::new(8, 4).expect("a valid range"),
        done: 2,
        error: "connection closed".to_owned(),
    });
    assert_eq!(severity, Severity::Warn);
    for part in [
        "lane 3",
        "[8, +4)",
        "after 2 sample(s)",
        "connection closed",
    ] {
        assert!(line.contains(part), "`{part}` missing from `{line}`");
    }
    let failed = PoolEvent::LaneFailed {
        lane: 1,
        error: "broken".to_owned(),
        returned: range(),
        consecutive_failures: 1,
        pause: None,
    };
    assert_eq!(event_line(&failed).0, Severity::Info);
    assert_eq!(
        event_line(&PoolEvent::LaneStarted { lane: 0 }).0,
        Severity::Trace
    );
}

/// A run the pool ended because a lane's backend refused the job is answered with
/// the refusal, not the internal merge error; the lane's own text stays in the log.
#[test]
fn a_refused_run_is_answered_as_the_workers_refusal_not_a_merge_error() {
    let error = lane_refused("joined worker #4 refused the job (worker error code 2): bad scene");
    assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
    assert!(
        !error.message.contains("bad scene") && !error.message.contains("merg"),
        "{}",
        error.message
    );
    assert!(error.message.contains("refused"), "{}", error.message);
}

/// The status mapping the run and the reclaim both finish with answers a lane's
/// refusal as `UNSUPPORTED_REQUEST`, a failed merge as the internal error and exhausted
/// lanes as `ALL_WORKERS_LOST`; a status the code does not know is the internal error.
/// Without the `LaneRefused` arm the refusal falls into the internal-error catch-all.
#[test]
fn a_pool_status_without_a_picture_is_answered_with_its_own_stream_error() {
    let words = |missing: u32| format!("{missing} left");
    let refused = failure_of(
        &PoolStatus::LaneRefused {
            error: "bad scene".to_owned(),
        },
        words,
    );
    assert_eq!(refused.code, error_codes::UNSUPPORTED_REQUEST);
    let merge = failure_of(
        &PoolStatus::MergeFailed {
            error: "overlap".to_owned(),
        },
        words,
    );
    assert_eq!(merge.code, error_codes::TRACE_PANIC);
    let lost = failure_of(&PoolStatus::LanesExhausted { missing: 7 }, words);
    assert_eq!(lost.code, error_codes::ALL_WORKERS_LOST);
    assert!(lost.message.contains("7 left"), "{}", lost.message);
    let unknown = failure_of(&PoolStatus::Complete, words);
    assert_eq!(unknown.code, error_codes::TRACE_PANIC);
}

/// Runs `act` as the producer of a small request and returns how the viewer's stream ended.
fn stream_end(act: impl FnOnce(ProducerSink) + Send + 'static) -> StreamOutcome {
    let request = request(RequestIntent::Batch);
    let spec = StreamSpec {
        request: &request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: true,
        final_encoder: None,
    };
    let (mut wire, _hang_up) = Wire::new(None);
    let (outcome, _next) = run_stream_with(&mut wire, &spec, act).expect("the stream ends cleanly");
    outcome
}

/// The error code a stream that failed carried.
fn failed_code(outcome: StreamOutcome) -> u32 {
    match outcome {
        StreamOutcome::Failed(error) => error.code,
        StreamOutcome::Completed => panic!("the request completed"),
        StreamOutcome::TracePanicked => panic!("the trace panicked"),
    }
}

/// The pool ends a run can have without a picture, each with the code the viewer must get.
fn ends_without_a_picture() -> [(PoolStatus, u32); 3] {
    [
        (
            PoolStatus::LaneRefused {
                error: "bad scene".to_owned(),
            },
            error_codes::UNSUPPORTED_REQUEST,
        ),
        (
            PoolStatus::MergeFailed {
                error: "overlap".to_owned(),
            },
            error_codes::TRACE_PANIC,
        ),
        (
            PoolStatus::LanesExhausted { missing: 4 },
            error_codes::ALL_WORKERS_LOST,
        ),
    ]
}

/// A small job on the coordinator's own lane, with a budget of 1 GiB.
fn own_job() -> Job {
    let coordinator = Coordinator::new(None, Some(OwnLaneSetup::idle()), 0, 1 << 30);
    let mut job = job_on(&Arc::new(coordinator), RequestIntent::Batch);
    job.plan.own = true;
    job.plan.workers = WorkerPick::None;
    job.plan.fifo = false;
    job
}

/// The job's completion handler answers a lane's refusal
/// as `UNSUPPORTED_REQUEST` at the viewer's stream, a failed merge as the internal error and
/// exhausted lanes as `ALL_WORKERS_LOST`; a run through the entry point completes. Fails when
/// `finish_run` answers every stopped run as a merge failure.
#[test]
fn finish_run_answers_each_end_of_the_pool_with_its_own_error() {
    for (status, code) in ends_without_a_picture() {
        let job = own_job();
        let ended = stream_end(move |sink| {
            let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
            let stop = CancelToken::new();
            let state = RunState {
                shared: &shared,
                stop: &stop,
            };
            finish_run(
                &job,
                Admission::default(),
                &state,
                None,
                PoolEnd::Incomplete(status),
                sink,
            );
        });
        assert_eq!(failed_code(ended), code);
    }
    let job = own_job();
    let ended = stream_end(move |sink| run(&job, sink));
    assert!(matches!(ended, StreamOutcome::Completed), "{ended:?}");
}

/// The reclaim of the viewer's share answers the same ends the
/// same way, and a complete reclaim finishes the picture. Fails when `finish_reclaim`
/// answers every stopped run as a merge failure.
#[test]
fn a_reclaim_answers_each_end_of_the_pool_with_its_own_error() {
    let pixels = {
        let scene = crate::test_support::tiny_scene();
        scene.width as usize * scene.height as usize
    };
    let tail = SampleRange::new(4, 4).expect("a valid range");
    let server_share = move || {
        let merger = Merger::new(pixels, SampleRange::new(0, 8).expect("a valid range"));
        merger
            .add(0, 4, vec![Vec3::ONE; pixels])
            .expect("the server's share");
        merger
    };
    for (status, code) in ends_without_a_picture() {
        let merger = server_share();
        let ended = stream_end(move |sink| {
            finish_reclaim(sink, merger, tail, PoolEnd::Incomplete(status));
        });
        assert_eq!(failed_code(ended), code);
    }
    let merger = server_share();
    let extra = Merger::new(pixels, tail);
    extra
        .add(4, 4, vec![Vec3::ONE; pixels])
        .expect("the reclaimed tail");
    let ended = stream_end(move |sink| {
        finish_reclaim(sink, merger, tail, PoolEnd::Complete(extra));
    });
    assert!(matches!(ended, StreamOutcome::Completed), "{ended:?}");
}

/// A 65536 x 65536 request through the entry point is
/// refused as `VALIDATION_FAILED` before it reserves memory or starts a lane. Fails when the
/// size is checked after the reservation (the viewer then hears that the coordinator is out
/// of memory) or not at all.
#[test]
fn an_oversized_image_is_refused_by_the_run_before_memory_or_lanes() {
    let mut job = own_job();
    job.scene.width = 1 << 16;
    job.scene.height = 1 << 16;
    let coordinator = Arc::clone(&job.coordinator);
    let lanes_run = Arc::clone(&job.lanes_run);
    let ended = stream_end(move |sink| run(&job, sink));
    assert_eq!(failed_code(ended), error_codes::VALIDATION_FAILED);
    assert_eq!(lanes_run.count(), 0, "no lane was started");
    assert_eq!(coordinator.budget().in_use(), 0);
}

/// The pool run itself, which a reclaim enters without `run`,
/// ends an oversized image before it seeds a lane, and gives the lane's frames back.
#[test]
fn the_pool_run_seeds_no_lane_for_an_oversized_image() {
    let mut job = own_job();
    job.scene.width = 1 << 16;
    job.scene.height = 1 << 16;
    let coordinator = Arc::clone(&job.coordinator);
    let lanes_run = Arc::clone(&job.lanes_run);
    let (told, heard) = std::sync::mpsc::channel();
    let _ = stream_end(move |sink| {
        let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
        let stop = CancelToken::new();
        let state = RunState {
            shared: &shared,
            stop: &stop,
        };
        let lanes = vec![TakenLane {
            key: LaneKey::Own,
            lane: Arc::new(own_lane_of(&OwnLaneSetup::idle(), RequestIntent::Batch))
                as Arc<dyn WorkerLane>,
            joined: None,
        }];
        let frames = LaneFrames::charge(job.coordinator.budget(), (1, 1), 1).expect("one lane");
        let sink = Arc::new(sink);
        let end = run_pool(&job, (lanes, frames), (&state, &sink), (range(), range()));
        let refused = match end {
            PoolEnd::Incomplete(PoolStatus::MergeFailed { error }) => error,
            _ => String::new(),
        };
        let _ = told.send(refused);
        if let Ok(sink) = Arc::try_unwrap(sink) {
            sink.finish(ProducerOutcome::Cancelled);
        }
    });
    let refused = heard
        .recv_timeout(Duration::from_secs(10))
        .expect("the pool run returned");
    assert!(refused.contains("65536 x 65536"), "{refused}");
    assert_eq!(lanes_run.count(), 0, "no lane was started");
    assert_eq!(
        coordinator.budget().in_use(),
        0,
        "the lane's frames went back"
    );
}

/// The pixel count the lanes' need and the load book take is the saturated
/// product, never the wrapped one (2^32 pixels would wrap to 0 and fit every worker).
#[test]
fn the_pixels_a_lane_must_hold_do_not_wrap_for_a_huge_image() {
    let mut scene = crate::test_support::tiny_scene();
    assert_eq!(scene_pixels(&scene), scene.width * scene.height);
    scene.width = 1 << 16;
    scene.height = 1 << 16;
    assert_eq!(scene_pixels(&scene), u32::MAX);
}

/// The pixel count is checked: an image whose width times height does not
/// fit is the request's own refusal (naming its size), never a wrapped count; the pool's
/// refusal becomes a merge failure only where a merger could have been wrong.
#[test]
fn an_image_whose_pixel_count_overflows_is_refused_with_its_size() {
    let mut scene = crate::test_support::tiny_scene();
    let expected = (
        scene.width as usize * scene.height as usize,
        scene.width * scene.height,
    );
    assert_eq!(pixel_counts(&scene), Ok(expected));
    scene.width = 1 << 16;
    scene.height = 1 << 16;
    let refused = pixel_counts(&scene).expect_err("2^32 pixels do not fit u32");
    assert_eq!(
        refused,
        RunRefused::ImageTooLarge {
            width: 1 << 16,
            height: 1 << 16
        }
    );
    let error = image_refused(&refused);
    assert_eq!(error.code, error_codes::VALIDATION_FAILED);
    assert!(error.message.contains("65536 x 65536"), "{}", error.message);
    let PoolStatus::MergeFailed { error } = status_of(Err(refused)) else {
        panic!("a refusal of the run is a merge failure status");
    };
    assert!(error.contains("65536 x 65536"), "{error}");
}
