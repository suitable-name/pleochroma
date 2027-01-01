//! End-to-end tests for the producer-stall watchdog through [`run_stream_with`].
//!
//! A producer that never adds a chunk must fail the request with `PRODUCER_STALLED` (and no
//! `DONE`) once `StreamSpec::stall_timeout` passes, while the `PROGRESS` heartbeat keeps going.

use super::fixtures::{decode_events, render_request_with_preview, tiny_scene};
use crate::stream_emit::{
    Output, ProducerOutcome, ProducerSink, StreamOutcome, StreamSpec, TimeoutRead, TimeoutWrite,
    emitter::test_clock::{self, StepClock},
    run_stream_with,
};
use pleochroma_net::messages::{PayloadEncoding, RenderRequest, StreamEvent, error_codes};
use std::{
    io::{ErrorKind, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// The stall window of these tests, as long as the one a plain worker gets in production. No
/// test waits for it: the loop reads the time through the clock of [`StepClock`], which moves
/// by counting reads.
const WINDOW: Duration = Duration::from_secs(120);

/// How far each read of the test clock moves it once the connection has ended: more than half
/// the window, so a deadline of the wind-down passes within two reads.
const AFTER_THE_END: Duration = Duration::from_secs(100);

/// A connection double: nothing to read (a poll times out) for `polls_before_hang_up` polls,
/// then end-of-file (the peer closing); everything written is kept. Counted in polls, not in
/// time, so a test does not depend on how fast the machine runs the loop. When the peer hangs
/// up, the test clock (if one is installed) starts to move.
pub(super) struct QuietWire {
    polls_left: u32,
    pub(super) written: Vec<u8>,
}

impl QuietWire {
    pub(super) const fn new(polls_before_hang_up: u32) -> Self {
        Self {
            polls_left: polls_before_hang_up,
            written: Vec::new(),
        }
    }
}

impl Read for QuietWire {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        if self.polls_left == 0 {
            test_clock::set_step(AFTER_THE_END);
            return Ok(0);
        }
        self.polls_left -= 1;
        Err(std::io::Error::new(
            ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for QuietWire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for QuietWire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for QuietWire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// A producer that never calls `add_chunk` and returns only once the emitter cancels it.
fn wedged_producer(sink: ProducerSink) {
    // The cancel flag has no wake-up to wait on, so this yields instead of sleeping.
    while !sink.is_cancelled() {
        std::thread::yield_now();
    }
    sink.finish(ProducerOutcome::Cancelled);
}

fn spec(request: &RenderRequest, stall_timeout: Option<Duration>) -> StreamSpec<'_> {
    StreamSpec {
        request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout,
        final_total_supplied: false,
        final_encoder: None,
    }
}

#[test]
fn a_wedged_producer_fails_the_request_with_producer_stalled_and_no_done() {
    let request = render_request_with_preview(tiny_scene());
    // The peer never hangs up: only the watchdog can end this request. Each read of the clock
    // moves it 10 s, so the window passes after a few passes of the loop (each of which writes
    // its tick) and nothing waits for it.
    let _clock = StepClock::stepping(Duration::from_secs(10));
    let mut wire = QuietWire::new(u32::MAX);

    let (outcome, next) =
        run_stream_with(&mut wire, &spec(&request, Some(WINDOW)), wedged_producer)
            .expect("the stream ends cleanly");

    assert!(next.is_none());
    let StreamOutcome::Failed(error) = outcome else {
        panic!("expected a stall failure, got {outcome:?}");
    };
    assert_eq!(error.code, error_codes::PRODUCER_STALLED);
    assert_eq!(error.request_id, Some(request.request_id));
    let events = decode_events(&wire.written);
    assert!(
        events.iter().any(|e| matches!(e, StreamEvent::Progress(_))),
        "the emitter heartbeats until it gives up: {events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e, StreamEvent::Done(_))),
        "a stalled request ends with an ERROR and no DONE: {events:?}"
    );
}

/// Without a stall window nothing fails a quiet producer: the request runs until the peer hangs
/// up (after a thousand polls), which cancels the producer and completes the call. A watchdog
/// wrongly armed would have ended it as `Failed`.
#[test]
fn without_a_stall_timeout_a_quiet_producer_is_left_alone() {
    let request = render_request_with_preview(tiny_scene());
    let mut wire = QuietWire::new(1000);

    let (outcome, _next) = run_stream_with(&mut wire, &spec(&request, None), wedged_producer)
        .expect("the stream ends cleanly");

    assert_eq!(outcome, StreamOutcome::Completed);
    assert_eq!(wire.polls_left, 0, "the request ran until the peer hung up");
}

/// A connection whose reads time out and whose writes fail: the transport is dead.
struct DeadWire;

impl Read for DeadWire {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for DeadWire {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        // The connection has ended: the test clock (if one is installed) starts to move.
        test_clock::set_step(AFTER_THE_END);
        Err(std::io::Error::new(ErrorKind::BrokenPipe, "peer is gone"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for DeadWire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for DeadWire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// A producer that ignores `cancel` and returns only once `release` is sent to or dropped:
/// the wedged dispatch the stall watchdog exists for.
fn stuck_producer(release: mpsc::Receiver<()>) -> impl FnOnce(ProducerSink) + Send + 'static {
    move |sink| {
        let _ = release.recv();
        sink.finish(ProducerOutcome::Cancelled);
    }
}

/// Runs `work` on its own thread and fails the test when it has not returned within `limit`.
fn returns_within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    crate::blocks::thread_start::spawn_named("test-stream-call", move || {
        let _ = tx.send(work());
    })
    .expect("the test thread starts");
    rx.recv_timeout(limit)
        .expect("run_stream_with did not return: its wind-down is not bounded")
}

/// The peer closes while the producer is wedged. The wind-down stops at the request's
/// stall window and detaches the producer; it does not wait for ever (nor join it for ever), which
/// would pin the connection thread.
#[test]
fn a_wedged_producer_does_not_pin_the_wind_down_after_the_peer_closes() {
    let (release, wedged) = mpsc::channel::<()>();
    let result = returns_within(Duration::from_secs(20), move || {
        // Frozen until the peer hangs up, so the watchdog cannot end the request before the
        // peer does; then it moves and the wind-down deadline passes by counting reads.
        let _clock = StepClock::frozen();
        let request = render_request_with_preview(tiny_scene());
        let mut wire = QuietWire::new(3);
        run_stream_with(
            &mut wire,
            &spec(&request, Some(WINDOW)),
            stuck_producer(wedged),
        )
        .map(|(outcome, next)| (outcome, next.is_none()))
    });
    drop(release);
    assert_eq!(
        result.expect("the stream ends cleanly"),
        (StreamOutcome::Completed, true)
    );
}

/// A transport error (the first write fails) while the producer is wedged ends the call
/// with that error after the stall window instead of joining the producer for ever.
#[test]
fn a_wedged_producer_does_not_pin_the_call_after_a_transport_error() {
    let (release, wedged) = mpsc::channel::<()>();
    let result = returns_within(Duration::from_secs(20), move || {
        // Frozen until the first write fails, then moving (see `DeadWire::write`).
        let _clock = StepClock::frozen();
        let request = render_request_with_preview(tiny_scene());
        run_stream_with(
            &mut DeadWire,
            &spec(&request, Some(WINDOW)),
            stuck_producer(wedged),
        )
        .map(|(outcome, _next)| outcome)
    });
    drop(release);
    assert!(result.is_err(), "the write error is reported: {result:?}");
}

/// A producer that honours `cancel` is still joined: when the call returns, its thread is over.
#[test]
fn a_producer_that_stops_after_cancel_is_joined() {
    let done = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&done);
    let request = render_request_with_preview(tiny_scene());
    let mut wire = QuietWire::new(3);
    let (outcome, _next) = run_stream_with(
        &mut wire,
        &spec(&request, Some(Duration::from_secs(60))),
        move |sink: ProducerSink| {
            wedged_producer(sink);
            flag.store(true, Ordering::SeqCst);
        },
    )
    .expect("the stream ends cleanly");
    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(
        done.load(Ordering::SeqCst),
        "the producer thread was joined, not left running"
    );
}
