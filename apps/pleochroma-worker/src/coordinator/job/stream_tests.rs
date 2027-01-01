//! A coordinator job through the emitter (`stream_emit::run_stream_with`) on a scripted
//! connection: the heartbeats of a request that waits for a worker, the end of a
//! waiting request by a hang-up with nothing polling, and the newest live view of a viewer
//! replacing the older one. The workers are fakes that never speak.

use super::{
    JobConfig, ViewerSession,
    acquire::job_lanes,
    final_image::serve_final_image,
    finish::reclaim,
    limits::Admission,
    plan::{JobPlan, WorkerPick},
    producer::{Job, RunState, run},
    served::LanesRun,
};
use crate::{
    coordinator::{Coordinator, LivenessConfig, Registry, WorkerHandle, WorkerInfo},
    stream_emit::{Output, StreamOutcome, StreamSpec, TimeoutRead, TimeoutWrite, run_stream_with},
};
use pleochroma_dispatch::{CancelToken, Merger, SampleRange};
use pleochroma_net::messages::{
    Backend, Cancel, ClientMessage, FinalImageRequest, FinalOutput, PayloadEncoding,
    RenderCapability, RenderRequest, RequestIntent, StreamConfig, StreamEvent, TransferMode,
    WireColorSpace, read_message, read_stream_event,
};
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

/// How long a test waits for something that must happen.
const LONG: Duration = Duration::from_secs(20);

/// A fake idle worker in `registry`; the far end of its connection must be kept alive.
pub(super) fn add_worker(registry: &Registry) -> TcpStream {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
    let near = TcpStream::connect(listener.local_addr().expect("a bound address"))
        .expect("connect to the listener");
    let far = listener.accept().expect("accept the connection").0;
    registry.insert(
        WorkerInfo {
            worker_id: registry.allocate_id(),
            capability: RenderCapability {
                backend: Backend::Cpu { threads: 1 },
                max_pixels: 1 << 20,
                min_cadence_ms: 100,
                hdr: false,
            },
            peer: None,
            label: None,
            fingerprint: None,
            payload_encoding: PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        },
        Box::new(near),
        None,
    );
    far
}

/// The viewer's connection: nothing to read until it hangs up (a read then reports
/// end-of-file); everything written is kept, and `first_progress` is told when the first
/// `PROGRESS` heartbeat has been written.
pub(super) struct Wire {
    hang_up: Arc<AtomicBool>,
    pub(super) written: Vec<u8>,
    first_progress: Option<mpsc::Sender<()>>,
}

impl Wire {
    pub(super) fn new(first_progress: Option<mpsc::Sender<()>>) -> (Self, Arc<AtomicBool>) {
        let hang_up = Arc::new(AtomicBool::new(false));
        (
            Self {
                hang_up: Arc::clone(&hang_up),
                written: Vec::new(),
                first_progress,
            },
            hang_up,
        )
    }
}

impl Read for Wire {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        if self.hang_up.load(Ordering::Acquire) {
            return Ok(0);
        }
        // A socket read that times out: it models the clock of the connection, it orders
        // nothing in the test.
        thread::sleep(Duration::from_millis(2));
        Err(std::io::Error::new(
            ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.written.extend_from_slice(buf);
        if self.first_progress.is_some()
            && events(&self.written)
                .iter()
                .any(|event| matches!(event, StreamEvent::Progress(_)))
            && let Some(tell) = self.first_progress.take()
        {
            let _ = tell.send(());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Wire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for Wire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// Every whole event in `bytes`, in order.
pub(super) fn events(bytes: &[u8]) -> Vec<StreamEvent> {
    let mut cursor = bytes;
    let mut all = Vec::new();
    while !cursor.is_empty() {
        let Ok((event, _payload)) = read_stream_event(&mut cursor) else {
            break;
        };
        all.push(event);
    }
    all
}

pub(super) fn request(intent: RequestIntent) -> RenderRequest {
    RenderRequest {
        intent,
        request_id: 1,
        scene: crate::test_support::tiny_scene(),
        first_sample: 0,
        samples: 4,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 100,
            preview: None,
        },
    }
}

/// A job of `intent` that takes every worker and starts with none, on `coordinator`.
pub(super) fn job_on(coordinator: &Arc<Coordinator>, intent: RequestIntent) -> Job {
    Job {
        coordinator: Arc::clone(coordinator),
        viewer: Arc::from("laptop"),
        rates: Arc::default(),
        scene: crate::test_support::tiny_scene(),
        range: SampleRange::new(0, 4).expect("a valid range"),
        intent,
        plan: JobPlan {
            own: false,
            workers: WorkerPick::All,
            fifo: intent != RequestIntent::Interactive,
            whole_image: false,
            pool: JobConfig::default().batch,
        },
        asset: None,
        contribution: None,
        lanes_run: Arc::new(LanesRun::default()),
    }
}

pub(super) fn coordinator_over(registry: &Arc<Registry>) -> Arc<Coordinator> {
    Arc::new(Coordinator::new(
        Some(Arc::clone(registry)),
        None,
        0,
        1 << 30,
    ))
}

/// Streams `job` for `request` over `wire` on a thread of its own.
pub(super) fn stream<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    mut wire: Wire,
    request: &'scope RenderRequest,
    job: Job,
) -> thread::ScopedJoinHandle<'scope, (StreamOutcome, Vec<StreamEvent>)> {
    scope.spawn(move || {
        let spec = StreamSpec {
            request,
            payload_encoding: PayloadEncoding::Raw,
            link: None,
            output: Output::Radiance,
            contribution: None,
            stall_timeout: None,
            final_total_supplied: false,
            final_encoder: None,
        };
        let (outcome, _next) = run_stream_with(&mut wire, &spec, move |sink| run(&job, sink))
            .expect("the stream ends cleanly");
        (outcome, events(&wire.written))
    })
}

pub(super) fn take_any(registry: &Arc<Registry>) -> Option<WorkerHandle> {
    Registry::checkout(registry, |_| true)
}

/// The next message a lane sends the fake worker on `far`, liveness `PING`s skipped.
pub(super) fn next_to_worker(far: &mut TcpStream) -> ClientMessage {
    loop {
        match read_message::<_, ClientMessage>(far).expect("the lane writes a whole message") {
            ClientMessage::Ping { .. } => {}
            message => return message,
        }
    }
}

/// The request id of the chunk a lane sends the fake worker on `far`: the lane is then
/// inside that chunk, waiting for a reply that never comes.
pub(super) fn chunk_sent(far: &mut TcpStream) -> u32 {
    match next_to_worker(far) {
        ClientMessage::RenderRequest(chunk) => chunk.request_id,
        other => panic!("the lane sends its chunk first: {other:?}"),
    }
}

/// Asserts that the lane's next message to the fake worker on `far` cancels chunk `id`.
fn assert_chunk_cancelled(far: &mut TcpStream, id: u32) {
    assert_eq!(
        next_to_worker(far),
        ClientMessage::Cancel(Cancel { request_id: id }),
        "the lane cancels the chunk it is waiting in"
    );
}

/// A request that finds the only connection busy is
/// heartbeated with `PROGRESS` while it waits, before any frame (the worker is still busy, so
/// there is none), and the hang-up that ends it reaches the waiting producer through the
/// cancel hook: there is no timed recheck in the wait to find it. The call returns without a
/// `DONE`: the emitter writes nothing more to a viewer that hung up.
#[test]
fn a_request_waiting_for_a_connection_is_heartbeated_and_a_hang_up_ends_it() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry);
    let _busy = take_any(&registry).expect("the one connection is idle");
    let coordinator = coordinator_over(&registry);
    let request = request(RequestIntent::Batch);
    let (told, first_progress) = mpsc::channel();
    let (wire, hang_up) = Wire::new(Some(told));
    thread::scope(|scope| {
        let call = stream(
            scope,
            wire,
            &request,
            job_on(&coordinator, RequestIntent::Batch),
        );
        first_progress
            .recv_timeout(LONG)
            .expect("a heartbeat is written while the request waits");
        assert!(!call.is_finished(), "the request waits, it did not fail");
        hang_up.store(true, Ordering::Release);
        let (outcome, written) = call.join().expect("the call ends");
        assert_eq!(outcome, StreamOutcome::Completed);
        assert!(
            written
                .iter()
                .any(|e| matches!(e, StreamEvent::Progress(_))),
            "heartbeats were written: {written:?}"
        );
        assert!(
            !written
                .iter()
                .any(|e| matches!(e, StreamEvent::Done(_) | StreamEvent::Error(_))),
            "nothing ends the stream of a viewer that hung up: {written:?}"
        );
        let first_frame = written
            .iter()
            .position(|e| matches!(e, StreamEvent::Frame(_)));
        let first_progress = written
            .iter()
            .position(|e| matches!(e, StreamEvent::Progress(_)));
        assert!(
            first_frame.is_none() || first_frame > first_progress,
            "no frame before the first heartbeat: {written:?}"
        );
    });
}

/// A lane blocked in a chunk (the fake worker took the request and never
/// answers) ends through the pool's `CancelToken` alone when the emitter's cancel hook is
/// raised by a hang-up. `run_pool` has no watcher thread and nothing polls the sink: the
/// order is made by the messages that reach the worker (the lane is inside the chunk) and by
/// the hang-up flag. The lane then cancels its chunk on the worker, and the call returns with
/// neither a `DONE` nor an `ERROR`: nobody is left to read them.
#[test]
fn a_hang_up_ends_a_pool_run_blocked_in_a_chunk_through_the_cancel_token() {
    let registry = Registry::new(LivenessConfig::default());
    let mut far = add_worker(&registry);
    let coordinator = coordinator_over(&registry);
    let request = request(RequestIntent::Batch);
    let (wire, hang_up) = Wire::new(None);
    far.set_read_timeout(Some(LONG))
        .expect("arm the worker's read deadline");
    thread::scope(|scope| {
        let call = stream(
            scope,
            wire,
            &request,
            job_on(&coordinator, RequestIntent::Batch),
        );
        let chunk = chunk_sent(&mut far);
        assert!(!call.is_finished(), "the run waits for the chunk");
        hang_up.store(true, Ordering::Release);
        assert_chunk_cancelled(&mut far, chunk);
        let (outcome, written) = call.join().expect("the call ends");
        assert_eq!(outcome, StreamOutcome::Completed);
        assert!(
            !written
                .iter()
                .any(|e| matches!(e, StreamEvent::Done(_) | StreamEvent::Error(_))),
            "nothing ends the stream of a viewer that hung up: {written:?}"
        );
    });
}

/// The reclaim of a viewer's tail runs on the job's own stop token and books the
/// tail's work, not the job's share. The fake worker takes the tail's chunk and never
/// answers, so the reclaim is blocked in the pool; the book then holds exactly one picture,
/// of `pixels * 3` (the tail), not `pixels * 4` (the share). Raising the job's token, with
/// the viewer's connection untouched, makes the reclaim's lane cancel its chunk and ends the
/// reclaim; a reclaim on a token of its own would never see it. Nobody asked the viewer's
/// side to stop (no `CANCEL`, no hang-up, no newer request), so the request ends as one that
/// stopped before it completed, never with a picture or a `DONE`.
#[test]
fn a_reclaim_runs_on_the_jobs_stop_token_and_books_the_tails_work() {
    let registry = Registry::new(LivenessConfig::default());
    let mut far = add_worker(&registry);
    far.set_read_timeout(Some(LONG))
        .expect("arm the worker's read deadline");
    let coordinator = coordinator_over(&registry);
    let request = request(RequestIntent::Batch);
    let mut job = job_on(&coordinator, RequestIntent::Batch);
    job.plan.whole_image = true;
    job.plan.fifo = false;
    let reserved = SampleRange::new(4, 3).expect("a valid range");
    let pixels = f64::from(job.scene.width) * f64::from(job.scene.height);
    let stop = CancelToken::new();
    let jobs_stop = stop.clone();
    let (mut wire, _hang_up) = Wire::new(None);
    thread::scope(|scope| {
        let call = scope.spawn(|| {
            let spec = StreamSpec {
                request: &request,
                payload_encoding: PayloadEncoding::Raw,
                link: None,
                output: Output::Radiance,
                contribution: None,
                stall_timeout: None,
                final_total_supplied: false,
                final_encoder: None,
            };
            let (outcome, _next) = run_stream_with(&mut wire, &spec, move |sink| {
                let shared = job_lanes(&job);
                let image = job.scene.width as usize * job.scene.height as usize;
                let merger = Merger::new(image, SampleRange::new(0, 7).expect("a valid range"));
                let state = RunState {
                    shared: &shared,
                    stop: &stop,
                };
                reclaim(&job, sink, merger, (Admission::default(), &state), reserved);
            })
            .expect("the stream ends cleanly");
            (outcome, events(&wire.written))
        });
        let chunk = chunk_sent(&mut far);
        assert_eq!(coordinator.load().booked_work(), vec![pixels * 3.0]);
        jobs_stop.cancel();
        assert_chunk_cancelled(&mut far, chunk);
        let (outcome, written) = call
            .join()
            .expect("the reclaim ends once the job's token is raised");
        let StreamOutcome::Failed(error) = outcome else {
            panic!("a stop nobody asked for is a failure: {outcome:?}");
        };
        assert_eq!(
            (error.code, error.message.as_str(), error.request_id),
            (
                pleochroma_net::messages::error_codes::TRACE_PANIC,
                "internal error: the request stopped before it completed",
                Some(1)
            )
        );
        assert!(
            !written
                .iter()
                .any(|e| matches!(e, StreamEvent::Frame(_) | StreamEvent::Done(_))),
            "no picture and no DONE: {written:?}"
        );
    });
}

/// The reclaim of a viewer's tail uses the main run's shared lane state, so a worker
/// that refused the job's HDR map (kept out of the job by that state) is not asked again. The
/// only worker is excluded on the shared state the way a refusal does it; the reclaim then finds
/// no computer to take the tail, ends with the lost-every-lane failure (which the caller writes
/// as the `ERROR`) and never sends the worker a chunk. With a fresh state of its own the
/// reclaim would place the tail on that worker.
#[test]
fn a_reclaim_does_not_ask_workers_that_refused_the_hdr_map_again() {
    let registry = Registry::new(LivenessConfig::default());
    let mut far = add_worker(&registry);
    let (refuser, _idle) = registry.workers().remove(0);
    let coordinator = coordinator_over(&registry);
    let request = request(RequestIntent::Batch);
    let mut job = job_on(&coordinator, RequestIntent::Batch);
    job.plan.whole_image = true;
    job.plan.fifo = false;
    let reserved = SampleRange::new(4, 3).expect("a valid range");
    let stop = CancelToken::new();
    let (mut wire, _hang_up) = Wire::new(None);
    let (outcome, written) = thread::scope(|scope| {
        scope
            .spawn(|| {
                let spec = StreamSpec {
                    request: &request,
                    payload_encoding: PayloadEncoding::Raw,
                    link: None,
                    output: Output::Radiance,
                    contribution: None,
                    stall_timeout: None,
                    final_total_supplied: false,
                    final_encoder: None,
                };
                // The producer runs on a thread of its own that may outlive this scope's
                // borrows, so it owns what it uses.
                let (outcome, _next) = run_stream_with(&mut wire, &spec, move |sink| {
                    let shared = job_lanes(&job);
                    shared.exclude(refuser.worker_id);
                    let image = job.scene.width as usize * job.scene.height as usize;
                    let merger = Merger::new(image, SampleRange::new(0, 7).expect("a valid range"));
                    let state = RunState {
                        shared: &shared,
                        stop: &stop,
                    };
                    reclaim(&job, sink, merger, (Admission::default(), &state), reserved);
                })
                .expect("the stream ends cleanly");
                (outcome, events(&wire.written))
            })
            .join()
            .expect("the reclaim ends without a lane")
    });
    let StreamOutcome::Failed(error) = outcome else {
        panic!("no computer may take the tail: {outcome:?}");
    };
    assert_eq!(
        (error.code, error.message.as_str()),
        (
            pleochroma_net::messages::error_codes::ALL_WORKERS_LOST,
            "the coordinator lost every lane that could finish this request: no joined worker \
             is connected that can reclaim the viewer's share"
        )
    );
    assert!(
        !written
            .iter()
            .any(|e| matches!(e, StreamEvent::Frame(_) | StreamEvent::Done(_))),
        "no picture and no DONE: {written:?}"
    );
    far.set_nonblocking(true)
        .expect("the worker's end can be polled");
    let mut byte = [0_u8; 1];
    let error = far
        .read(&mut byte)
        .expect_err("the refusing worker was sent nothing");
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
}

/// A `FinalImageRequest` whose output size differs from its scene is refused with
/// the text a viewer reads, and the request goes no further (nothing is rendered, the call
/// returns no follow-up request). The text names no protocol version and says why.
#[test]
fn a_final_image_request_with_a_different_output_size_is_refused_with_its_text() {
    let registry = Registry::new(LivenessConfig::default());
    let coordinator = coordinator_over(&registry);
    let session = ViewerSession {
        coordinator,
        viewer: Arc::from("laptop"),
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        advertised: None,
        own_capability: None,
        own_generation: None,
        timeouts: crate::serve::ConnectionTimeouts::default(),
    };
    let scene = crate::test_support::tiny_scene();
    let (width, height) = (scene.width, scene.height);
    let request = FinalImageRequest {
        request_id: 5,
        scene,
        first_sample: 0,
        samples: 2,
        width: width + 1,
        height,
        color_space: WireColorSpace::Srgb,
        output: FinalOutput::PngRgba8,
        viewer_samples: 0,
    };
    let (mut wire, _hang_up) = Wire::new(None);
    let next = serve_final_image(&mut wire, &request, &session, None)
        .expect("the refusal is written to the viewer");
    assert!(next.is_none(), "a refused request has no follow-up");
    let written = events(&wire.written);
    let [StreamEvent::Error(error)] = written.as_slice() else {
        panic!("exactly one ERROR is written: {written:?}");
    };
    assert_eq!(error.request_id, Some(5));
    assert_eq!(
        error.message,
        format!(
            "FinalImageRequest output {}x{} must equal the scene's {width}x{height} (the server \
             does not scale the picture)",
            width + 1,
            height
        )
    );
    assert!(
        !error.message.contains("v14"),
        "no protocol version: {}",
        error.message
    );
}

/// The newest live view of a viewer replaces the older one. The older
/// request waits for a worker (all are busy); when the newer one of the same viewer starts,
/// the coordinator ends the older itself and the emitter answers it as for a viewer `CANCEL`:
/// a cancelled `DONE`, no `ERROR`. Nobody cancelled it and nobody hung up its connection.
#[test]
fn a_newer_live_view_request_ends_the_older_one_with_a_cancelled_done() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry);
    let _busy = take_any(&registry).expect("the one connection is idle");
    let coordinator = coordinator_over(&registry);
    let request = request(RequestIntent::Interactive);
    let (older_wire, _older_hang_up) = Wire::new(None);
    let (newer_wire, newer_hang_up) = Wire::new(None);
    thread::scope(|scope| {
        let older = stream(
            scope,
            older_wire,
            &request,
            job_on(&coordinator, RequestIntent::Interactive),
        );
        // The older request has claimed and now waits in the queue.
        while coordinator.waiting.len() < 1 {
            assert!(!older.is_finished(), "the older request ended too early");
            thread::yield_now();
        }
        let newer = stream(
            scope,
            newer_wire,
            &request,
            job_on(&coordinator, RequestIntent::Interactive),
        );
        let (outcome, written) = older.join().expect("the older call ends on its own");
        assert_eq!(outcome, StreamOutcome::Completed);
        let dones: Vec<bool> = written
            .iter()
            .filter_map(|event| match event {
                StreamEvent::Done(done) => Some(done.cancelled),
                _ => None,
            })
            .collect();
        assert_eq!(dones, vec![true], "answered as cancelled: {written:?}");
        assert!(
            !written.iter().any(|e| matches!(e, StreamEvent::Error(_))),
            "no error: {written:?}"
        );
        assert!(!newer.is_finished(), "the newer request goes on waiting");
        newer_hang_up.store(true, Ordering::Release);
        newer.join().expect("the newer call ends");
    });
}
