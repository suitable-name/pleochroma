//! The dispatcher loop, over a scripted remote and a scripted clock.

use super::*;
use crate::gui::batch::{design_tally::Counts, scripted_clock::ScriptedClock};
use std::sync::{Mutex, atomic::AtomicUsize};

/// What one run of the loop left behind.
struct Run {
    sent: Vec<i64>,
    waits: Vec<u64>,
    counts: Counts,
    shared: Vec<i64>,
    local: Vec<i64>,
    told: Vec<Notice>,
    ended: Option<String>,
    moved: usize,
}

/// Runs one dispatcher over `ids`; `answer` is given the number of the request and the design.
fn run(local_lanes: bool, ids: &[i64], answer: &dyn Fn(usize, i64) -> RemoteStep) -> Run {
    let queue = WorkQueue::new(ids.to_vec());
    let peer = RemotePeer::new(local_lanes);
    let tally = Tally::default();
    let cancel = AtomicBool::new(false);
    let failures = BatchFailures::default();
    let clock = ScriptedClock::new();
    let now = || clock.now();
    let wait = |total: Duration, stop: &dyn Fn() -> bool| clock.wait(total, stop);
    let sent = Mutex::new(Vec::new());
    let told = Mutex::new(Vec::new());
    let moved = AtomicUsize::new(0);
    let shared = Dispatch {
        queue: &queue,
        peer: &peer,
        tally: &tally,
        cancel: &cancel,
        clock: LaneClock {
            now: &now,
            wait: &wait,
        },
        failures: &failures,
    };
    run_dispatcher(
        &shared,
        &|id| {
            let request = {
                let mut sent = sent.lock().unwrap();
                sent.push(id);
                sent.len() - 1
            };
            answer(request, id)
        },
        &|notice| told.lock().unwrap().push(notice),
        &|| {
            moved.fetch_add(1, Ordering::Relaxed);
        },
    );
    assert_eq!(peer.in_flight(), 0);
    let shared_left: Vec<i64> = std::iter::from_fn(|| queue.claim_shared()).collect();
    let local_left: Vec<i64> = std::iter::from_fn(|| queue.claim_local()).collect();
    Run {
        sent: sent.into_inner().unwrap(),
        waits: clock.waits().iter().map(Duration::as_secs).collect(),
        counts: tally.counts(),
        shared: shared_left,
        local: local_left,
        told: told.into_inner().unwrap(),
        ended: peer.ended(),
        moved: moved.load(Ordering::Relaxed),
    }
}

fn done() -> RemoteStep {
    RemoteStep::Answered(Outcome::Computed)
}

fn short(short: Shortfall) -> RemoteStep {
    RemoteStep::Short {
        title: "T".to_owned(),
        short,
    }
}

fn busy() -> RemoteStep {
    short(Shortfall::Busy("no idle worker".into()))
}

fn refused() -> RemoteStep {
    short(Shortfall::Refused("x".into()))
}

fn unreachable() -> RemoteStep {
    short(Shortfall::Unreachable("could not connect".into()))
}

fn lost() -> RemoteStep {
    short(Shortfall::Lost("cut off".into()))
}

#[test]
fn a_busy_coordinator_is_waited_for_and_no_design_fails() {
    for local_lanes in [false, true] {
        let run = run(local_lanes, &[1, 2, 3], &|request, _| {
            if request < 2 { busy() } else { done() }
        });
        assert_eq!(run.sent, [1, 1, 1, 2, 3]);
        assert_eq!(run.waits, [15, 15]);
        assert_eq!((run.counts.computed, run.counts.failed), (3, 0));
        assert!(run.shared.is_empty() && run.local.is_empty());
        assert_eq!(run.told, [] as [Notice; 0]);
        assert_eq!(run.ended, None);
    }
}

/// The number of the request, what the remote answers, and what is left after it.
struct Ending {
    answer: fn(usize) -> RemoteStep,
    sent: &'static [i64],
    waits: &'static [u64],
    shared: &'static [i64],
    computed: u32,
    failed: u32,
    ended: Option<&'static str>,
}

#[test]
fn remote_only_gives_up_with_the_reason_and_keeps_the_design() {
    let rows = [
        Ending {
            answer: |_| unreachable(),
            sent: &[1, 1],
            waits: &[1],
            shared: &[1, 2, 3],
            computed: 0,
            failed: 0,
            ended: Some("could not connect"),
        },
        Ending {
            answer: |request| if request == 0 { done() } else { unreachable() },
            sent: &[1, 2, 2, 2, 2, 2],
            waits: &[1, 2, 4, 8],
            shared: &[2, 3],
            computed: 1,
            failed: 0,
            ended: Some("could not connect"),
        },
        Ending {
            answer: |request| if request == 0 { lost() } else { unreachable() },
            sent: &[1, 1, 1, 1, 1],
            waits: &[1, 2, 4, 8],
            shared: &[1, 2, 3],
            computed: 0,
            failed: 0,
            ended: Some("could not connect"),
        },
        Ending {
            answer: |request| if request < 2 { lost() } else { done() },
            sent: &[1, 1, 2, 3],
            waits: &[1, 2],
            shared: &[],
            computed: 2,
            failed: 1,
            ended: None,
        },
        Ending {
            answer: |_| short(Shortfall::Unfit("another build".into())),
            sent: &[1],
            waits: &[],
            shared: &[1, 2, 3],
            computed: 0,
            failed: 0,
            ended: Some("another build"),
        },
    ];
    for (row, expected) in rows.iter().enumerate() {
        let run = run(false, &[1, 2, 3], &|request, _| (expected.answer)(request));
        assert_eq!(run.sent, expected.sent, "row {row}");
        assert_eq!(run.waits, expected.waits, "row {row}");
        assert_eq!(run.shared, expected.shared, "row {row}");
        assert_eq!(run.counts.computed, expected.computed, "row {row}");
        assert_eq!(run.counts.failed, expected.failed, "row {row}");
        assert_eq!(run.ended.as_deref(), expected.ended, "row {row}");
        assert!(run.told.is_empty(), "row {row}");
    }
}

/// Runs one dispatcher over `ids` with its own `send`, `wait` and `cancel`.
fn run_until(
    queue: &WorkQueue<i64>,
    local_lanes: bool,
    cancel: &AtomicBool,
    send: &dyn Fn(i64) -> RemoteStep,
    wait: &(dyn Fn(Duration, &dyn Fn() -> bool) + Sync),
) -> Counts {
    let peer = RemotePeer::new(local_lanes);
    let tally = Tally::default();
    let failures = BatchFailures::default();
    let shared = Dispatch {
        queue,
        peer: &peer,
        tally: &tally,
        cancel,
        clock: LaneClock {
            wait,
            ..LaneClock::real()
        },
        failures: &failures,
    };
    run_dispatcher(&shared, send, &|_| {}, &|| {});
    assert_eq!(peer.in_flight(), 0);
    tally.counts()
}

#[test]
fn the_loop_ends_with_a_cancel_and_with_an_empty_pool() {
    let no_wait = |_: Duration, _: &dyn Fn() -> bool| panic!("no wait is expected");

    let cancel = AtomicBool::new(true);
    let queue = WorkQueue::new([1]);
    run_until(
        &queue,
        false,
        &cancel,
        &|_| panic!("nothing is sent"),
        &no_wait,
    );
    assert_eq!(queue.claim_shared(), Some(1));

    let cancel = AtomicBool::new(false);
    let queue = WorkQueue::new(Vec::<i64>::new());
    run_until(
        &queue,
        false,
        &cancel,
        &|_| panic!("nothing is sent"),
        &no_wait,
    );

    let queue = WorkQueue::new([1, 2]);
    let calls = AtomicUsize::new(0);
    let counts = run_until(
        &queue,
        false,
        &cancel,
        &|_| {
            calls.fetch_add(1, Ordering::Relaxed);
            cancel.store(true, Ordering::Relaxed);
            RemoteStep::Unsent(Outcome::Cancelled)
        },
        &no_wait,
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(counts, Counts::default());
    assert_eq!(queue.claim_shared(), Some(2));

    let cancel = AtomicBool::new(false);
    let queue = WorkQueue::new([1]);
    let calls = AtomicUsize::new(0);
    run_until(
        &queue,
        false,
        &cancel,
        &|_| {
            calls.fetch_add(1, Ordering::Relaxed);
            busy()
        },
        &|_, _| cancel.store(true, Ordering::Relaxed),
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(queue.claim_shared(), Some(1));

    let cancel = AtomicBool::new(false);
    let queue = WorkQueue::new([1]);
    let calls = AtomicUsize::new(0);
    let counts = run_until(
        &queue,
        true,
        &cancel,
        &|_| {
            calls.fetch_add(1, Ordering::Relaxed);
            busy()
        },
        &|_, _| {
            queue.claim_local();
        },
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(counts, Counts::default());

    (LaneClock::real().wait)(Duration::from_secs(3600), &|| true);
}

#[test]
fn each_answer_goes_to_its_place() {
    for local_lanes in [false, true] {
        for (outcome, expected) in [
            (
                Outcome::UpToDate,
                Counts {
                    up_to_date: 1,
                    ..Counts::default()
                },
            ),
            (
                Outcome::Skipped,
                Counts {
                    skipped: 1,
                    ..Counts::default()
                },
            ),
            (
                Outcome::Gone,
                Counts {
                    gone: 1,
                    ..Counts::default()
                },
            ),
            (
                Outcome::Failed,
                Counts {
                    failed: 1,
                    ..Counts::default()
                },
            ),
            (
                Outcome::Stale,
                Counts {
                    stale: 1,
                    ..Counts::default()
                },
            ),
        ] {
            let run = run(local_lanes, &[1], &|_, _| RemoteStep::Unsent(outcome));
            assert_eq!(run.counts, expected, "{outcome:?} {local_lanes}");
            assert!(run.shared.is_empty() && run.local.is_empty());
            assert_eq!(run.moved, 1);
        }

        let failed = run(local_lanes, &[1], &|_, _| {
            RemoteStep::Answered(Outcome::Failed)
        });
        assert_eq!(failed.counts.failed, 1);

        let stale = run(local_lanes, &[1], &|_, _| {
            RemoteStep::Answered(Outcome::Stale)
        });
        assert_eq!(stale.local, if local_lanes { vec![1] } else { Vec::new() });
        assert_eq!(stale.counts.stale, u32::from(!local_lanes));

        let refusal = run(local_lanes, &[1], &|_, _| refused());
        assert_eq!(refusal.local, if local_lanes { vec![1] } else { Vec::new() });
        assert_eq!(refusal.counts.failed, u32::from(!local_lanes));
        assert_eq!(refusal.moved, 1);

        let panicked = run(local_lanes, &[1, 2, 3], &|_, id| {
            assert_ne!(id, 2, "the dispatch of design 2 dies");
            done()
        });
        assert_eq!(
            panicked.local,
            if local_lanes { vec![2] } else { Vec::new() }
        );
        assert_eq!(panicked.counts.computed, 2);
        assert_eq!(panicked.counts.failed, u32::from(!local_lanes));
        assert_eq!(panicked.waits, [] as [u64; 0]);
        assert_eq!(panicked.moved, 3);
    }

    let unfit = run(true, &[1], &|_, _| short(Shortfall::Unfit("x".into())));
    assert_eq!(unfit.local, [1]);
    assert_eq!(unfit.told, [Notice::GivenUp("x".into())]);
}

#[test]
fn a_sit_out_is_told_once_and_only_with_a_local_lane() {
    let ids: Vec<i64> = (1..=10).collect();
    let with = run(true, &ids, &|_, _| lost());
    assert_eq!(with.told, [Notice::SittingOut("cut off".into())]);
    assert_eq!(with.waits, [1, 2, 4, 8, 120, 120, 120, 120, 120]);
    assert_eq!(with.local, ids);

    let without = run(false, &ids, &|_, _| lost());
    assert_eq!(without.told, [] as [Notice; 0]);
    assert_eq!(without.counts.failed, 2);
    assert_eq!(without.ended.as_deref(), Some("cut off"));
    assert_eq!(without.shared, [3, 4, 5, 6, 7, 8, 9, 10]);
}

#[test]
fn ten_refusals_never_pause_the_remote_and_a_failure_does() {
    let ids: Vec<i64> = (1..=12).collect();
    let run = run(true, &ids, &|request, _| match request {
        0..=9 => refused(),
        10 => lost(),
        _ => done(),
    });
    assert_eq!(run.sent, ids);
    assert_eq!(run.waits, [1]);
    assert_eq!(run.local, (1..=11).collect::<Vec<i64>>());
    assert_eq!(run.counts.computed, 1);
    assert_eq!(run.told, [] as [Notice; 0]);
}
