//! `serve::analysis`: the scaffolding the tilt, RI-range and pattern-score handlers share.

use super::fixtures::DuplexHalf;
use crate::{
    blocks::{clock::SystemClock, thread_start::RefusingThreads},
    serve::{
        ConnectionTimeouts,
        analysis::{Outcome, Replies, answer, run, run_with},
    },
};
use pleochroma_net::messages::{
    Cancel, ClientMessage, TiltCurvesResponse, error_codes, write_message,
};
use std::sync::atomic::Ordering;

/// A bound on how long a test waits for a flag nobody raises (a failure, not a pause): spins
/// counted, not time measured.
const GIVE_UP_AFTER_SPINS: u32 = 20_000_000;

/// The work receives the permits the pool granted, never the count it asked for: a
/// request for far more threads than any pool has is clamped, and the work sees the clamp.
#[test]
fn the_work_gets_the_granted_thread_count_not_the_asked_one() {
    let asked = 1_000_000;
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::new(Vec::new());

    let outcome = run(
        &mut stream,
        1,
        (None, &timeouts),
        asked,
        |granted, _cancel| Some(granted),
    );

    let Outcome::Done(granted) = outcome else {
        panic!("expected the work's result, got {outcome:?}");
    };
    assert!(granted >= 1, "a granted hold is never empty");
    assert!(
        granted < asked,
        "the work was handed the asked count ({asked}) instead of the grant ({granted})"
    );
}

/// One permit asked for is one permit granted: the single-threaded tilt sweep keeps its count.
#[test]
fn one_permit_asked_is_one_granted() {
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::new(Vec::new());

    let outcome = run(&mut stream, 1, (None, &timeouts), 1, |granted, _cancel| {
        Some(granted)
    });

    assert!(matches!(outcome, Outcome::Done(1)), "{outcome:?}");
}

/// The analysis work (tilt curves, RI range, pattern score) runs on a helper thread, not
/// inline on the connection thread, which only polls the socket. Fails when `run` calls the
/// work on the caller's thread.
#[test]
fn the_work_runs_on_a_helper_thread_not_the_connection_thread() {
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::new(Vec::new());
    let connection = std::thread::current().id();

    let outcome = run(&mut stream, 1, (None, &timeouts), 1, |_granted, _cancel| {
        Some(std::thread::current().id())
    });

    let Outcome::Done(worked_on) = outcome else {
        panic!("expected the work's result, got {outcome:?}");
    };
    assert_ne!(
        worked_on, connection,
        "the work ran on the connection thread"
    );
}

/// A refused helper thread ends in one answer, and the connection goes on.
#[test]
fn a_request_without_a_thread_is_refused_as_busy() {
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::new(Vec::new());
    let ran = std::sync::atomic::AtomicBool::new(false);

    let outcome: Outcome<()> = run_with(
        &RefusingThreads::always(),
        &mut stream,
        7,
        (None, &timeouts),
        1,
        |_, _| {
            ran.store(true, Ordering::SeqCst);
            Some(())
        },
    );

    assert!(matches!(outcome, Outcome::NotStarted(_)), "{outcome:?}");
    assert!(!ran.load(Ordering::SeqCst), "the work ran");

    let replies: Replies<TiltCurvesResponse, ()> = Replies {
        what: "tilt curves",
        cancelled: |request_id| TiltCurvesResponse::Cancelled { request_id },
        error: TiltCurvesResponse::Error,
        done: |()| TiltCurvesResponse::Cancelled { request_id: 0 },
        panic_message: "panic",
        no_result_message: "no result",
    };
    answer(
        &mut stream,
        7,
        &replies,
        outcome,
        (&timeouts, SystemClock),
    )
    .expect("the refusal is written");
    let mut rest = stream.out.as_slice();
    let reply: TiltCurvesResponse = crate::test_support::wire::read_reply(&mut rest);
    let TiltCurvesResponse::Error(error) = reply else {
        panic!("expected a refusal, got {reply:?}");
    };
    assert_eq!(
        (error.code, error.request_id),
        (error_codes::NO_RENDER_CAPACITY, Some(7))
    );
    assert_eq!(
        error.message,
        "this computer has no thread free for the tilt curves right now (the system refused to \
         start thread `analysis`); try again in a moment"
    );
    assert_eq!(rest, [] as [u8; 0]);

    let next = run(&mut stream, 8, (None, &timeouts), 1, |_, _| Some(()));
    assert!(matches!(next, Outcome::Done(())), "{next:?}");
}

/// A panic of the work is an outcome, not a torn-down connection.
#[test]
fn a_panicking_work_is_reported_as_panicked() {
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::new(Vec::new());

    let outcome: Outcome<()> = run(&mut stream, 1, (None, &timeouts), 1, |_granted, _cancel| {
        panic!("scripted failure of the work")
    });

    assert!(matches!(outcome, Outcome::Panicked), "{outcome:?}");
}

/// A work that gives up although nothing cancelled it is `NoResult`, never a silent success.
#[test]
fn a_work_that_stops_without_a_cancel_gives_no_result() {
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::new(Vec::new());

    let outcome: Outcome<()> = run(&mut stream, 1, (None, &timeouts), 1, |_granted, _cancel| {
        None
    });

    assert!(matches!(outcome, Outcome::NoResult), "{outcome:?}");
}

/// A peer that hangs up raises the flag the work reads and ends the run without a reply: the work
/// below only returns `None` once it sees the flag (or gives up after [`GIVE_UP_AFTER_SPINS`] with
/// a result, which fails the test).
#[test]
fn a_hung_up_peer_raises_the_flag_and_ends_the_run() {
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::hung_up();

    let outcome: Outcome<()> = run(&mut stream, 1, (None, &timeouts), 1, |_granted, cancel| {
        for _ in 0..GIVE_UP_AFTER_SPINS {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            std::thread::yield_now();
        }
        Some(())
    });

    assert!(matches!(outcome, Outcome::Closed), "{outcome:?}");
    assert!(stream.out.is_empty(), "a hung-up peer is written nothing");
}

/// A `CANCEL` for the request raises the flag the work reads: the work (the RI-range trace and the
/// pattern measurement stop on this same flag) sees it, stops, and the run is `Cancelled`. The work
/// only returns early once it sees the flag; without it, it finishes with a result after
/// [`GIVE_UP_AFTER_SPINS`], which fails the test. Fails when the matching cancel stops reaching the
/// work.
#[test]
fn a_matching_cancel_raises_the_flag_the_work_reads() {
    let mut cancel_bytes = Vec::new();
    write_message(
        &mut cancel_bytes,
        &ClientMessage::Cancel(Cancel { request_id: 7 }),
    )
    .unwrap();
    let timeouts = ConnectionTimeouts::default();
    let mut stream = DuplexHalf::new(cancel_bytes);
    let mut saw_the_flag = false;

    let outcome: Outcome<()> = run(&mut stream, 7, (None, &timeouts), 1, |_granted, cancel| {
        for _ in 0..GIVE_UP_AFTER_SPINS {
            if cancel.load(Ordering::Relaxed) {
                saw_the_flag = true;
                return None;
            }
            std::thread::yield_now();
        }
        Some(())
    });

    assert!(matches!(outcome, Outcome::Cancelled), "{outcome:?}");
    assert!(saw_the_flag, "the work never saw the cancel flag");
}
