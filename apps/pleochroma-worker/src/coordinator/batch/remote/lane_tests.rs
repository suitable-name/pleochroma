//! The remote batch lane over a scripted connection: how `Stop` and `Release`
//! end it, and how often it looks at its socket.
//!
//! The lane thread body runs on the test thread, so nothing depends on scheduling. The fake
//! connection keeps an injected clock: a read that times out advances it by the read timeout
//! that is set, so a span of lane life is measured in socket polls and no test sleeps.

use super::{
    super::lane::{LaneCommand, LaneEvent, LaneRequest, LaneSink},
    prepare_remote,
};
use crate::coordinator::{LaneKey, LaneTimeouts, LivenessConfig, Registry, WorkerConn, WorkerInfo};
use pleochroma_net::messages::{
    Backend, BatchDone, PayloadEncoding, RenderCapability, StreamEvent, write_stream_event,
};
use std::{
    io::{self, ErrorKind, Read, Write},
    sync::{Arc, Mutex},
    time::Duration,
};

/// What the fake connection saw and what it will say.
#[derive(Default)]
struct Script {
    /// Bytes the worker sends once the coordinator has written something (its answer to the
    /// request or to the `CANCEL`).
    answer: Vec<u8>,
    /// Everything written to the connection.
    written: Vec<u8>,
    /// Reads asked of the connection.
    read_calls: u32,
    /// The read timeout that is set now.
    read_timeout: Duration,
    /// The injected clock: the sum of the read timeouts of the reads that timed out.
    clock: Duration,
    /// When the clock passes this, the next read fails (the connection resets): the end of
    /// the span a polling test measures.
    reset_after: Option<Duration>,
}

#[derive(Clone, Default)]
struct FakeConn(Arc<Mutex<Script>>);

impl FakeConn {
    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        crate::blocks::lock::lock(&self.0)
    }
}

impl Read for FakeConn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut script = self.script();
        script.read_calls += 1;
        if !script.answer.is_empty() && !script.written.is_empty() {
            let n = script.answer.len().min(buf.len());
            buf[..n].copy_from_slice(&script.answer[..n]);
            script.answer.drain(..n);
            return Ok(n);
        }
        let waited = script.read_timeout;
        script.clock += waited;
        let reset = script.reset_after.is_some_and(|limit| script.clock > limit);
        drop(script);
        if reset {
            return Err(ErrorKind::ConnectionReset.into());
        }
        Err(ErrorKind::WouldBlock.into())
    }
}

impl Write for FakeConn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.script().written.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl WorkerConn for FakeConn {
    fn set_timeouts(&mut self, read: Option<Duration>, _: Option<Duration>) -> io::Result<()> {
        self.script().read_timeout = read.unwrap_or_default();
        Ok(())
    }
}

/// Records what the lane reports.
#[derive(Default)]
struct Recorder(Mutex<Vec<String>>, Mutex<Vec<String>>);

impl Recorder {
    fn events(&self) -> Vec<String> {
        crate::blocks::lock::lock(&self.0).clone()
    }

    /// The reasons of the `Lost` reports.
    fn reasons(&self) -> Vec<String> {
        crate::blocks::lock::lock(&self.1).clone()
    }
}

impl LaneSink for Recorder {
    fn on_lane_event(&self, _key: &LaneKey, event: LaneEvent) {
        let name = match &event {
            LaneEvent::Item(StreamEvent::BatchDone(_), _) => "BatchDone".to_owned(),
            LaneEvent::Item(..) => "Item".to_owned(),
            LaneEvent::Error(..) => "Error".to_owned(),
            LaneEvent::Lost(why) => {
                crate::blocks::lock::lock(&self.1).push(why.clone());
                "Lost".to_owned()
            }
            LaneEvent::Released => "Released".to_owned(),
        };
        crate::blocks::lock::lock(&self.0).push(name);
    }
}

/// A registry with one batch computer on `conn`, and the lane thread's body for it with its
/// command channel.
struct Rig {
    registry: Arc<Registry>,
    sink: Arc<Recorder>,
    cmd: crate::blocks::wake::WakingSender<LaneCommand>,
    body: Box<dyn FnOnce() + Send>,
}

fn rig(conn: &FakeConn) -> Rig {
    rig_with(
        conn,
        LaneTimeouts {
            first_event: Duration::from_secs(30),
            liveness: Duration::from_secs(8),
            // Short, so a lane that waits for an answer that never comes gives up and fails
            // the test instead of holding it.
            cancel_wait: Duration::from_millis(50),
        },
    )
}

/// [`rig`] with the lane's deadlines given.
fn rig_with(conn: &FakeConn, timeouts: LaneTimeouts) -> Rig {
    let registry = Registry::new(LivenessConfig::default());
    let info = WorkerInfo {
        worker_id: registry.allocate_id(),
        capability: RenderCapability {
            backend: Backend::Cpu { threads: 1 },
            max_pixels: 1 << 20,
            min_cadence_ms: 100,
            hdr: false,
        },
        peer: None,
        label: Some("lane".to_owned()),
        fingerprint: Some(crate::coordinator::test_fingerprint("lane")),
        payload_encoding: PayloadEncoding::Raw,
        source_differs: false,
        batch_credits: 4,
    };
    let key = LaneKey::for_worker(&info);
    registry.insert(info, Box::new(conn.clone()), None);
    let sink = Arc::new(Recorder::default());
    let lane_sink: Arc<dyn LaneSink> = Arc::<Recorder>::clone(&sink);
    let pending = prepare_remote(&registry, &key, timeouts, lane_sink)
        .expect("the computer has an idle connection with batch credits");
    Rig {
        registry,
        sink,
        cmd: pending.spec.cmd,
        body: pending.body,
    }
}

fn request() -> LaneCommand {
    LaneCommand::Send(LaneRequest {
        lane_request_id: 7,
        items: Vec::new(),
    })
}

fn batch_done_bytes() -> Vec<u8> {
    let done = StreamEvent::BatchDone(BatchDone {
        request_id: 7,
        cancelled: true,
    });
    let mut bytes = Vec::new();
    write_stream_event(&mut bytes, &done, None).expect("a batch end encodes");
    bytes
}

/// `Stop` ends the lane at once: with a request outstanding it neither cancels nor
/// reads for the answers (the socket is never polled), it discards the connection and reports
/// `Released`.
///
/// Fails when `Stop` is handled like `Release`: the lane then writes `CANCEL`, polls its socket
/// for the `BATCH_DONE` that never comes and ends `Lost` after the cancel wait.
#[test]
fn a_stop_discards_the_connection_without_waiting_for_the_cancel_answers() {
    let conn = FakeConn::default();
    let rig = rig(&conn);
    rig.cmd.send(request()).expect("the lane's channel is open");
    rig.cmd
        .send(LaneCommand::Stop)
        .expect("the lane's channel is open");
    (rig.body)();
    assert_eq!(
        conn.script().read_calls,
        0,
        "no read for an answer after a Stop"
    );
    assert_eq!(rig.sink.events(), ["Released"]);
    assert!(
        rig.registry.workers().is_empty(),
        "the connection of a stopped lane is discarded, not given back"
    );
}

/// `Release` cancels what is outstanding, waits for the `BATCH_DONE` and gives the
/// connection back: the computer is idle in the registry again and the answer reached the
/// router before `Released`.
///
/// Fails when `Release` ends like `Stop` (the connection is discarded) or does not wait.
#[test]
fn a_release_waits_for_the_cancel_answers_and_gives_the_connection_back() {
    let conn = FakeConn::default();
    conn.script().answer = batch_done_bytes();
    let rig = rig(&conn);
    rig.cmd.send(request()).expect("the lane's channel is open");
    rig.cmd
        .send(LaneCommand::Release)
        .expect("the lane's channel is open");
    (rig.body)();
    assert_eq!(rig.sink.events(), ["BatchDone", "Released"]);
    let workers = rig.registry.workers();
    assert_eq!(workers.len(), 1, "the connection is still registered");
    assert!(workers[0].1, "and idle again");
    assert!(conn.script().read_calls >= 1, "it read the answer");
}

/// The lane applies its own deadlines: a worker that answers nothing to a request is lost
/// once the first-reply deadline has passed (here no time at all), with that reason.
///
/// Fails when the lane never checks its deadlines: the connection then resets after an hour of
/// injected time, with another reason.
#[test]
fn a_lane_whose_worker_stays_silent_is_lost_by_its_deadline() {
    let conn = FakeConn::default();
    conn.script().reset_after = Some(Duration::from_secs(3600));
    let rig = rig_with(
        &conn,
        LaneTimeouts {
            first_event: Duration::ZERO,
            liveness: Duration::from_secs(3600),
            cancel_wait: Duration::from_secs(3600),
        },
    );
    rig.cmd.send(request()).expect("the lane's channel is open");
    (rig.body)();
    assert_eq!(rig.sink.events(), ["Lost"]);
    let reasons = rig.sink.reasons();
    assert!(reasons[0].contains("no reply"), "{reasons:?}");
}

/// How many times the lane looks at its socket while `span` of injected time passes: the lane
/// runs on a connection that resets once the span is over, with a request outstanding when
/// `busy`.
fn polls_over(span: Duration, busy: bool) -> u32 {
    let conn = FakeConn::default();
    conn.script().reset_after = Some(span);
    let rig = rig(&conn);
    if busy {
        rig.cmd.send(request()).expect("the lane's channel is open");
    }
    (rig.body)();
    assert_eq!(rig.sink.events().last().map(String::as_str), Some("Lost"));
    conn.script().read_calls
}

/// Over the same span of injected time an idle lane (nothing outstanding: only a
/// command can give it work) looks at its socket far less often than one that has a request
/// outstanding.
///
/// Fails when both poll at the same rate, as when the idle lane keeps the short poll.
#[test]
fn an_idle_lane_polls_its_socket_less_often_than_a_busy_one() {
    let span = Duration::from_secs(2);
    let idle = polls_over(span, false);
    let busy = polls_over(span, true);
    assert!(idle > 0 && busy > 0, "both lanes poll: {idle} and {busy}");
    assert!(
        idle * 2 < busy,
        "the idle lane polled {idle} times and the busy one {busy} over the same span"
    );
}
