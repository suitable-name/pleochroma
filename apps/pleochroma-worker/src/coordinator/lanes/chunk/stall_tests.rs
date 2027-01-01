//! The chunk lane's stall rule: what the reader fails and what it lets be.
//!
//! The reader runs on a made-up clock over a scripted connection, so these tests neither
//! sleep nor read the wall clock: a step of the script that "waits" moves the clock.

use super::{Exchange, Reply, read_reply, worker_request};
use crate::{
    coordinator::{
        WorkerConn,
        lanes::{
            reader::{LaneTimeouts, PROGRESS_STALL, PatientReader},
            stall::StallClock,
        },
    },
    serve::warmup::RemotePreparing,
};
use pleochroma_dispatch::CancelToken;
use pleochroma_net::{
    framing::FramingError,
    messages::{
        FrameHeader, NetError, Preparing, Progress, RequestIntent, StreamEvent,
        write_control_message, write_stream_event,
    },
    radiance::PayloadDecoder,
};
use std::{
    cell::Cell,
    collections::VecDeque,
    io::{Read, Write},
    time::{Duration, Instant},
};

thread_local! {
    static T0: Instant = Instant::now();
    static OFFSET: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

fn fake_now() -> Instant {
    T0.with(|t0| *t0 + OFFSET.get())
}

fn advance(by: Duration) {
    OFFSET.set(OFFSET.get() + by);
}

/// One step of a worker's scripted behavior.
enum Step {
    /// The socket read times out after `Duration` of silence.
    Idle(Duration),
    /// These bytes arrive at once.
    Bytes(Vec<u8>),
    /// These bytes arrive in small pieces, each after `Duration` of silence (a slow link).
    Trickle(Vec<u8>, Duration),
    /// This one event again and again, `Duration` of the clock passing after each copy and
    /// never a socket timeout: a peer that keeps the socket continuously readable. After the
    /// given number of copies the script ends.
    Endless(Vec<u8>, Duration, u64),
}

/// A worker connection that plays a script; at its end it reports EOF.
struct Scripted {
    steps: VecDeque<Step>,
    /// A trickle's next piece waits behind its silence.
    waited: bool,
    /// How far into the current copy of an endless event the reads have got.
    sent: usize,
}

impl Scripted {
    fn new(steps: Vec<Step>) -> Self {
        Self {
            steps: steps.into(),
            waited: false,
            sent: 0,
        }
    }
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let piece = buf.len().min(16);
        match self.steps.front_mut() {
            None => Ok(0),
            Some(Step::Idle(silence)) => {
                advance(*silence);
                self.steps.pop_front();
                Err(std::io::ErrorKind::TimedOut.into())
            }
            Some(Step::Bytes(bytes)) => {
                let n = buf.len().min(bytes.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                bytes.drain(..n);
                if bytes.is_empty() {
                    self.steps.pop_front();
                }
                Ok(n)
            }
            Some(Step::Endless(bytes, tick, copies)) => {
                if *copies == 0 {
                    self.steps.pop_front();
                    return Ok(0);
                }
                let n = buf.len().min(bytes.len() - self.sent);
                buf[..n].copy_from_slice(&bytes[self.sent..self.sent + n]);
                self.sent += n;
                if self.sent == bytes.len() {
                    self.sent = 0;
                    *copies -= 1;
                    advance(*tick);
                }
                Ok(n)
            }
            Some(Step::Trickle(bytes, silence)) => {
                if !self.waited {
                    self.waited = true;
                    advance(*silence);
                    return Err(std::io::ErrorKind::TimedOut.into());
                }
                self.waited = false;
                let n = piece.min(bytes.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                bytes.drain(..n);
                if bytes.is_empty() {
                    self.steps.pop_front();
                }
                Ok(n)
            }
        }
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl WorkerConn for Scripted {
    fn set_timeouts(&mut self, _: Option<Duration>, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

const HOUR: Duration = Duration::from_secs(3600);
const SECOND: Duration = Duration::from_secs(1);

/// A reader on the made-up clock, with no deadline but the stall rule in the way.
fn reader(conn: &mut Scripted) -> PatientReader<'_, impl FnMut() -> bool> {
    let timeouts = LaneTimeouts {
        first_event: HOUR,
        liveness: HOUR,
        cancel_wait: HOUR,
    };
    let mut reader = PatientReader::new(conn, 1, timeouts, || false);
    reader.now = fake_now;
    reader.last_traffic = fake_now();
    reader.stall = StallClock::new(PROGRESS_STALL, fake_now());
    reader
}

fn heartbeat(samples_done: u32, rows_done: u64) -> Step {
    let event = StreamEvent::Progress(Progress {
        request_id: 1,
        samples_done,
        rows_done,
    });
    let mut bytes = Vec::new();
    write_stream_event(&mut bytes, &event, None).expect("a heartbeat encodes");
    Step::Bytes(bytes)
}

/// Reads events until the script ends; the first error ends the read. The events of request 1
/// are noted the way `read_reply` notes them.
fn read_until_end(reader: &mut PatientReader<'_, impl FnMut() -> bool>) -> Result<usize, String> {
    let mut count = 0;
    loop {
        match reader.read_event() {
            Ok((event, _)) => {
                count += 1;
                match event {
                    StreamEvent::Progress(p) if p.request_id == 1 => {
                        reader.note_progress(p.samples_done, p.rows_done);
                    }
                    StreamEvent::Preparing(p) if p.request_id == 1 => {
                        reader.note_preparing(p.done);
                    }
                    _ => {}
                }
            }
            Err(NetError::Framing(FramingError::Io(e)))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                return Ok(count);
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// A worker that heartbeats every second for far longer than the stall window, its rows
/// growing the whole time (a long CPU sub-batch), is not failed.
#[test]
fn a_worker_whose_rows_grow_past_the_stall_window_is_not_failed() {
    let beats = PROGRESS_STALL.as_secs() * 2;
    let mut steps = vec![heartbeat(5, 0)];
    for row in 1..=beats {
        steps.push(Step::Idle(SECOND));
        steps.push(heartbeat(5, row));
    }
    let mut conn = Scripted::new(steps);
    let mut reader = reader(&mut conn);
    let count = read_until_end(&mut reader).expect("a worker that advances is never stalled");
    assert_eq!(Some(count), usize::try_from(beats + 1).ok());
    // The script's silences on the made-up clock: one second per beat, twice the window.
    assert_eq!(fake_now() - T0.with(|t0| *t0), PROGRESS_STALL * 2);
}

/// The same heartbeats with the rows standing still are a stall, failed once the window has
/// passed.
#[test]
fn a_worker_that_only_repeats_its_heartbeat_is_failed_after_the_stall_window() {
    let mut steps = vec![heartbeat(5, 3)];
    for _ in 0..PROGRESS_STALL.as_secs() * 2 {
        steps.push(Step::Idle(SECOND));
        steps.push(heartbeat(5, 3));
    }
    let mut conn = Scripted::new(steps);
    let mut reader = reader(&mut conn);
    let why = read_until_end(&mut reader).expect_err("a wedged worker must fail");
    assert!(why.contains("no progress"), "{why}");
    let waited = fake_now() - T0.with(|t0| *t0);
    assert!(
        waited > PROGRESS_STALL && waited <= PROGRESS_STALL + Duration::from_secs(2),
        "failed at the first tick past the window, not later: {waited:?}"
    );
}

/// The payload of a `FRAME` crossing a slow link is progress while it arrives, even when it
/// takes longer than the stall window.
#[test]
fn frame_payload_bytes_count_as_progress() {
    let samples = [0u8; 64];
    let header = FrameHeader::for_payload_sized(1, 0, 4, (2, 2), &samples);
    let event = StreamEvent::Frame(header);
    let mut whole = Vec::new();
    write_stream_event(&mut whole, &event, Some(&samples)).expect("a frame encodes");
    let mut control = Vec::new();
    write_control_message(&mut control, &event).expect("the header encodes");
    let rest = whole.split_off(control.len());
    let slow = PROGRESS_STALL / 3;
    let mut conn = Scripted::new(vec![
        heartbeat(5, 0),
        Step::Bytes(whole),
        Step::Trickle(rest, slow),
    ]);
    let mut reader = reader(&mut conn);
    let count = read_until_end(&mut reader).expect("a payload that keeps arriving is progress");
    assert_eq!(count, 2);
    assert!(
        fake_now() - T0.with(|t0| *t0) > PROGRESS_STALL,
        "the payload took longer than the window"
    );
}

/// Before any heartbeat the stall rule is not armed, however long the wait.
#[test]
fn nothing_stalls_before_the_first_heartbeat() {
    let mut conn = Scripted::new(vec![Step::Idle(PROGRESS_STALL * 3), heartbeat(0, 0)]);
    let mut reader = reader(&mut conn);
    assert_eq!(read_until_end(&mut reader), Ok(1));
}

/// Once `CANCEL` has gone out, the stall check steps aside for `cancel_wait`: a
/// stalled-then-cancelled chunk is still bounded, just by the cancel deadline.
#[test]
fn a_cancelled_chunk_defers_to_cancel_wait_instead_of_the_stall_rule() {
    let mut conn = Scripted::new(vec![
        heartbeat(5, 0),
        Step::Idle(PROGRESS_STALL * 2),
        Step::Idle(PROGRESS_STALL * 2),
    ]);
    let timeouts = LaneTimeouts {
        first_event: HOUR,
        liveness: HOUR,
        cancel_wait: HOUR,
    };
    let mut reader = PatientReader::new(&mut conn, 1, timeouts, || true);
    reader.now = fake_now;
    reader.last_traffic = fake_now();
    reader.stall = StallClock::new(PROGRESS_STALL, fake_now());
    assert_eq!(read_until_end(&mut reader), Ok(1));
    assert!(reader.cancel_sent_at.is_some());
}

fn event_step(event: &StreamEvent) -> Step {
    let mut bytes = Vec::new();
    write_stream_event(&mut bytes, event, None).expect("an event encodes");
    Step::Bytes(bytes)
}

fn preparing(request_id: u32, done: u32) -> Step {
    event_step(&StreamEvent::Preparing(Preparing {
        request_id,
        done,
        total: 100,
    }))
}

/// The script of a worker that repeats `beat` every second for twice the stall window.
fn repeated(beat: impl Fn(u64) -> Step) -> Scripted {
    let mut steps = vec![beat(0)];
    for n in 1..=PROGRESS_STALL.as_secs() * 2 {
        steps.push(Step::Idle(SECOND));
        steps.push(beat(n));
    }
    Scripted::new(steps)
}

/// A worker whose shader warm-up hangs keeps sending `PREPARING` with the same count and
/// never a `PROGRESS`; the first byte armed the clock, so it is failed once the window passed.
#[test]
fn a_preparing_count_that_never_grows_is_failed_after_the_stall_window() {
    let mut conn = repeated(|_| preparing(1, 2));
    let mut reader = reader(&mut conn);
    let why = read_until_end(&mut reader).expect_err("a hung warm-up must fail");
    assert!(why.contains("no progress"), "{why}");
    let waited = fake_now() - T0.with(|t0| *t0);
    assert!(
        waited > PROGRESS_STALL && waited <= PROGRESS_STALL + Duration::from_secs(2),
        "failed at the first tick past the window: {waited:?}"
    );
}

/// A warm-up whose count really grows is progress, however long it takes.
#[test]
fn a_preparing_count_that_grows_is_never_failed() {
    let mut conn = repeated(|n| preparing(1, u32::try_from(n).expect("a small count")));
    let mut reader = reader(&mut conn);
    let events = read_until_end(&mut reader).expect("a growing warm-up is progress");
    assert_eq!(
        events,
        usize::try_from(PROGRESS_STALL.as_secs() * 2 + 1).expect("a small count")
    );
    // The script's silences on the made-up clock: one second per beat, twice the window.
    assert_eq!(fake_now() - T0.with(|t0| *t0), PROGRESS_STALL * 2);
}

/// Events of another request, endlessly, satisfy the liveness deadline but never move
/// the stall clock: the request is failed.
#[test]
fn events_of_another_request_do_not_keep_a_worker_alive() {
    let mut conn = repeated(|n| {
        event_step(&StreamEvent::Progress(Progress {
            request_id: 99,
            samples_done: u32::try_from(n).expect("a small count"),
            rows_done: n,
        }))
    });
    let mut reader = reader(&mut conn);
    let why = read_until_end(&mut reader).expect_err("a worker answering another request fails");
    assert!(why.contains("no progress"), "{why}");
}

/// A worker that keeps the socket readable with events of another request, never a quiet
/// moment for an idle tick, is failed all the same once the stall window has passed: the
/// stall rule is judged on every event, not only on a socket timeout.
#[test]
fn a_worker_that_never_lets_the_socket_idle_is_still_failed_after_the_stall_window() {
    let mut bytes = Vec::new();
    let other = StreamEvent::Progress(Progress {
        request_id: 99,
        samples_done: 1,
        rows_done: 1,
    });
    write_stream_event(&mut bytes, &other, None).expect("an event encodes");
    let mut conn = Scripted::new(vec![
        heartbeat(5, 0),
        Step::Endless(bytes, SECOND, PROGRESS_STALL.as_secs() * 2),
    ]);
    let mut reader = reader(&mut conn);
    let why = read_until_end(&mut reader).expect_err("an endless stream of nothing must fail");
    assert!(why.contains("no progress"), "{why}");
    let waited = fake_now() - T0.with(|t0| *t0);
    assert!(
        waited > PROGRESS_STALL && waited <= PROGRESS_STALL + Duration::from_secs(2),
        "failed at the first event past the window: {waited:?}"
    );
}

/// Why the chunk's own read loop gave up on the worker `conn` plays.
fn through_the_reply_loop(mut conn: Scripted) -> String {
    let mut scene = crate::serve::tests::fixtures::tiny_scene();
    scene.width = 2;
    scene.height = 2;
    let request = worker_request(1, &scene, (0, 4), RequestIntent::Batch);
    let cancel = CancelToken::new();
    let preparing = RemotePreparing::default();
    let exchange = Exchange {
        worker_id: 7,
        cancel: &cancel,
        timeouts: LaneTimeouts::default(),
        asset: None,
        preparing: &preparing,
    };
    let mut reader = reader(&mut conn);
    let reply = read_reply(
        &mut reader,
        exchange,
        &request,
        &mut PayloadDecoder::new(),
        Reply::new(4),
    );
    reply.broken.expect("the chunk failed")
}

/// The chunk's read loop itself runs the stall clock down on a warm-up that never
/// grows, on events of another request and on `PONG`s. Fails when the loop notes every
/// `PREPARING` as progress, or notes an event before it has skipped a foreign one.
#[test]
fn the_reply_loop_fails_a_worker_whose_events_move_nothing() {
    let hung = through_the_reply_loop(repeated(|_| preparing(1, 2)));
    assert!(hung.contains("no progress"), "{hung}");
    let foreign = through_the_reply_loop(repeated(|n| {
        event_step(&StreamEvent::Progress(Progress {
            request_id: 99,
            samples_done: u32::try_from(n).expect("a small count"),
            rows_done: n,
        }))
    }));
    assert!(foreign.contains("no progress"), "{foreign}");
    let pongs = through_the_reply_loop(repeated(|n| event_step(&StreamEvent::Pong { nonce: n })));
    assert!(pongs.contains("no progress"), "{pongs}");
}

/// The cancel check polls the viewer's socket and may take far longer than the worker's
/// liveness deadline; the worker's heartbeats waited unread meanwhile, so the time it took is
/// not the worker's silence. Silence is judged at the instant the tick began.
#[test]
fn a_slow_cancel_check_is_not_counted_as_the_workers_silence() {
    let mut conn = Scripted::new(vec![heartbeat(5, 0), Step::Idle(SECOND), heartbeat(5, 1)]);
    let timeouts = LaneTimeouts {
        first_event: HOUR,
        liveness: Duration::from_secs(8),
        cancel_wait: HOUR,
    };
    let mut reader = PatientReader::new(&mut conn, 1, timeouts, || {
        advance(Duration::from_secs(30));
        false
    });
    reader.now = fake_now;
    reader.last_traffic = fake_now();
    reader.stall = StallClock::new(PROGRESS_STALL, fake_now());
    assert_eq!(read_until_end(&mut reader), Ok(2));
}

/// A header that declares a payload over the bound of the exchange is refused before
/// the payload is read.
#[test]
fn a_payload_over_the_bound_is_refused_unread() {
    let payload = [0u8; 64];
    let header = FrameHeader::for_payload_sized(1, 0, 4, (2, 2), &payload);
    let mut bytes = Vec::new();
    write_stream_event(&mut bytes, &StreamEvent::Frame(header), Some(&payload))
        .expect("a frame encodes");
    let mut conn = Scripted::new(vec![Step::Bytes(bytes.clone())]);
    let mut bounded = reader(&mut conn);
    bounded.max_payload = 32;
    let refused = bounded
        .read_event()
        .expect_err("64 bytes are over a bound of 32");
    assert!(
        matches!(
            refused,
            NetError::Framing(FramingError::FrameTooLarge { max: 32, .. })
        ),
        "{refused}"
    );
    let mut conn = Scripted::new(vec![Step::Bytes(bytes)]);
    let mut reader = reader(&mut conn);
    reader.max_payload = 64;
    assert!(
        reader.read_event().is_ok(),
        "the same frame within its bound"
    );
}
