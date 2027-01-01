use super::*;
use crate::{
    control::renders,
    serve::zoning::{ConnectionGuard, take},
    test_support::{clock::ManualClock, tiny_scene},
};
use pleochroma_net::messages::{
    AssetHeader, BatchReply, Cancel, ClientMessage, JobRequest, JobResponse, LostLight,
    RenderRequest, RequestIntent, StreamConfig, TiltCurvesRequest, TiltCurvesResponse,
    TransferMode, ZoningPayload,
};
use std::{io::Cursor, sync::Mutex};

fn item(item_id: u32) -> BatchItem {
    BatchItem {
        item_id,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 2,
        width: 4,
        height: 4,
    }
}

fn request(request_id: u32, ids: &[u32]) -> BatchRenderRequest {
    BatchRenderRequest {
        request_id,
        reply: BatchReply::FinalPng,
        items: ids.iter().map(|&id| item(id)).collect(),
    }
}

/// A pipeline double without threads: its events come through the channel the test feeds, it
/// records every cancel the session passes on and every shutdown (with its `join`), and it
/// reports a fixed total. With `panics` it panics when the session waits for an event.
struct FakePipeline {
    outgoing: mpsc::Receiver<Outgoing>,
    cancels: Arc<Mutex<Vec<u32>>>,
    shutdowns: Arc<Mutex<Vec<bool>>>,
    total: u32,
    panics: bool,
    /// The cancel flags of the session's batches, read at each [`BatchPipeline::flags_raised`].
    watched: Vec<Arc<AtomicBool>>,
    /// What `watched` held at each `flags_raised`, one entry per call.
    wakes: Arc<Mutex<Vec<Vec<bool>>>>,
}

impl BatchPipeline for FakePipeline {
    fn submit(&mut self, _batch: QueuedBatch) {}

    fn cancel(&mut self, request_id: u32) {
        self.cancels.lock().unwrap().push(request_id);
    }

    fn flags_raised(&self) {
        let seen = self
            .watched
            .iter()
            .map(|flag| flag.load(Ordering::Relaxed))
            .collect();
        self.wakes.lock().unwrap().push(seen);
    }

    fn recv_timeout(&self, wait: Duration) -> Result<Outgoing, RecvTimeoutError> {
        assert!(!self.panics, "the pipeline double panics on request");
        self.outgoing.recv_timeout(wait)
    }

    fn try_recv(&self) -> Option<Outgoing> {
        self.outgoing.try_recv().ok()
    }

    fn heartbeat_total(&self) -> u32 {
        self.total
    }

    fn status_total(&self) -> u32 {
        self.total
    }

    fn shutdown(self: Box<Self>, join: bool) {
        self.shutdowns.lock().unwrap().push(join);
    }
}

/// The test's side of a [`FakePipeline`]: the sender that keeps its channel open, and the
/// cancels and shutdowns it recorded.
struct FakeHandle {
    events: mpsc::Sender<Outgoing>,
    cancels: Arc<Mutex<Vec<u32>>>,
    shutdowns: Arc<Mutex<Vec<bool>>>,
    wakes: Arc<Mutex<Vec<Vec<bool>>>>,
}

/// A session over a [`FakePipeline`] reporting `total` samples.
fn fake_session(unfinished: Vec<Unfinished>, credits: u16, total: u32) -> (Session, FakeHandle) {
    let (events, outgoing) = mpsc::channel::<Outgoing>();
    let cancels = Arc::new(Mutex::new(Vec::new()));
    let shutdowns = Arc::new(Mutex::new(Vec::new()));
    let wakes = Arc::new(Mutex::new(Vec::new()));
    let pipeline = FakePipeline {
        outgoing,
        cancels: Arc::clone(&cancels),
        shutdowns: Arc::clone(&shutdowns),
        total,
        panics: false,
        watched: unfinished
            .iter()
            .map(|batch| Arc::clone(&batch.cancel))
            .collect(),
        wakes: Arc::clone(&wakes),
    };
    let mut session = Session::new(Box::new(pipeline), credits);
    session.unfinished = unfinished;
    (
        session,
        FakeHandle {
            events,
            cancels,
            shutdowns,
            wakes,
        },
    )
}

/// A session of [`fake_session`] that reads a hand-driven clock, standing at the clock's now.
fn timed_session(
    unfinished: Vec<Unfinished>,
    total: u32,
) -> (Session, FakeHandle, Arc<ManualClock>) {
    let (mut session, handle) = fake_session(unfinished, 8, total);
    let clock = Arc::new(ManualClock::new());
    session.clock = clock.clone();
    session.last_write = clock.now();
    (session, handle, clock)
}

fn session_with(unfinished: Vec<Unfinished>, credits: u16) -> Session {
    fake_session(unfinished, credits, 0).0
}

/// A batch of `items` items the session still waits for.
fn unfinished(request_id: u32, items: usize) -> Unfinished {
    Unfinished {
        request_id,
        cancel: Arc::new(AtomicBool::new(false)),
        items,
        answered: 0,
        started: Instant::now(),
    }
}

/// A scripted peer: the session reads `input`, then "nothing yet" (never EOF, unless the peer
/// `closes`), and writes to `out`.
struct Wire {
    input: Cursor<Vec<u8>>,
    out: Vec<u8>,
    closes: bool,
    /// Runs each time the session finds the script exhausted (a test moves its clock here).
    when_exhausted: Option<Box<dyn Fn()>>,
}

impl Wire {
    fn new(messages: &[ClientMessage]) -> Self {
        let mut input = Vec::new();
        for message in messages {
            pleochroma_net::messages::write_message(&mut input, message).unwrap();
        }
        Self {
            input: Cursor::new(input),
            out: Vec::new(),
            closes: false,
            when_exhausted: None,
        }
    }

    /// A peer that sends `messages` and then closes the connection.
    fn closing(messages: &[ClientMessage]) -> Self {
        Self {
            closes: true,
            ..Self::new(messages)
        }
    }

    /// Every event the session wrote.
    fn written(&self) -> Vec<StreamEvent> {
        let mut events = Cursor::new(self.out.as_slice());
        let mut found = Vec::new();
        while let Ok((event, _)) = pleochroma_net::messages::read_stream_event(&mut events) {
            found.push(event);
        }
        found
    }
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.input.read(buf)? {
            0 if self.closes => Ok(0),
            0 if self.when_exhausted.is_some() => {
                if let Some(hook) = &self.when_exhausted {
                    hook();
                }
                Err(std::io::ErrorKind::WouldBlock.into())
            }
            0 => Err(std::io::ErrorKind::WouldBlock.into()),
            n => Ok(n),
        }
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.write(buf)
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

fn render_message(request_id: u32) -> ClientMessage {
    ClientMessage::RenderRequest(Box::new(RenderRequest {
        request_id,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 1,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 0,
            preview: None,
        },
        intent: RequestIntent::Batch,
    }))
}

#[test]
fn a_render_request_during_the_linger_ends_the_session_and_is_handed_back() {
    let message = render_message(9);
    let mut wire = Wire::new(std::slice::from_ref(&message));
    let (mut session, _fake, clock) = timed_session(Vec::new(), 0);
    session.idle_since = Some(clock.now());

    let handed_back = session.serve_loop(&mut wire).unwrap();

    assert_eq!(handed_back, Some(message));
    assert_eq!(wire.out.len(), 0, "the session wrote nothing");
}

#[test]
fn a_render_request_while_a_batch_is_in_flight_is_still_refused() {
    let mut session = session_with(vec![unfinished(7, 2)], 8);
    let mut wire = Wire::new(&[]);

    let handled = session.handle(&mut wire, render_message(9)).unwrap();

    assert!(matches!(handled, Handled::Continue), "the session goes on");
    let events = wire.written();
    let [StreamEvent::Error(error)] = events.as_slice() else {
        panic!("expected exactly one error event");
    };
    // The code is REQUEST_IN_FLIGHT since the in-flight decision (the test pinned the older
    // UNSUPPORTED_REQUEST, which says "never served"; this one says "try again later").
    assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
    assert_eq!(error.request_id, Some(9));
    assert!(error.message.contains("RenderRequest"), "{}", error.message);
}

/// A pipeline whose thread the system refused ends at once, so the session tells the viewer
/// (`helpers_lost`) instead of waiting on batches that nothing traces.
#[test]
fn a_refused_pipeline_thread_ends_the_pipeline_instead_of_hanging_it() {
    let env = PipelineEnv {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 1,
        compute_mode: crate::cli::ComputeMode::OnlyCpu,
    };
    let pipeline = Pipeline::start_with(
        &crate::blocks::thread_start::RefusingThreads::always(),
        env,
        &BatchSetup::default(),
        8,
    );

    assert!(matches!(
        pipeline.recv_timeout(Duration::from_millis(1)),
        Err(RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn a_ping_while_a_batch_is_in_flight_is_answered_with_its_pong() {
    let mut session = session_with(vec![unfinished(7, 2)], 8);
    let mut wire = Wire::new(&[]);

    session
        .handle(&mut wire, ClientMessage::Ping { nonce: 17 })
        .unwrap();

    assert_eq!(wire.written(), [StreamEvent::Pong { nonce: 17 }]);
}

#[test]
fn a_one_shot_request_while_a_batch_is_in_flight_is_refused_in_its_own_envelope() {
    let mut session = session_with(vec![unfinished(7, 2)], 8);

    let mut wire = Wire::new(&[]);
    let tilt = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
        request_id: 12,
        scene: tiny_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    }));
    session.handle(&mut wire, tilt).unwrap();
    let response: TiltCurvesResponse =
        crate::test_support::wire::read_reply(&mut Cursor::new(wire.out.clone()));
    let TiltCurvesResponse::Error(error) = response else {
        panic!("expected the tilt envelope's error");
    };
    assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
    assert_eq!(error.request_id, Some(12));

    let mut wire = Wire::new(&[]);
    let job = ClientMessage::Job(Box::new(JobRequest::List));
    session.handle(&mut wire, job).unwrap();
    let response: JobResponse =
        crate::test_support::wire::read_reply(&mut Cursor::new(wire.out.clone()));
    assert!(
        matches!(response, JobResponse::Error(error) if error.code == error_codes::REQUEST_IN_FLIGHT),
        "a job request is answered, not dropped"
    );
}

#[test]
fn a_ping_or_zones_during_the_linger_keep_the_session() {
    let _guard = ConnectionGuard::new();
    let zones = ZoningPayload {
        request_id: 31,
        materials: Vec::new(),
    };
    let mut wire = Wire::new(&[
        ClientMessage::Ping { nonce: 5 },
        ClientMessage::ZoningPayload(Box::new(zones)),
    ]);
    let (mut session, _fake, clock) = timed_session(Vec::new(), 0);
    session.idle_since = Some(clock.now());
    // The linger runs out the moment the session finds nothing more to read.
    let linger = session.linger;
    let ticking = Arc::clone(&clock);
    wire.when_exhausted = Some(Box::new(move || ticking.advance(linger)));

    let handed_back = session.serve_loop(&mut wire).unwrap();

    assert_eq!(handed_back, None, "only the linger ended the session");
    assert!(!session.within_linger());
    assert_eq!(wire.written(), [StreamEvent::Pong { nonce: 5 }]);
    assert!(
        take(31).is_some(),
        "the zones are stashed for the next batch"
    );
}

#[test]
fn a_job_during_the_linger_is_handed_back_with_its_payload_unread() {
    let put = ClientMessage::Job(Box::new(JobRequest::PutAsset(AssetHeader {
        content_hash: [0; 32],
        len: 12,
    })));
    let mut wire = Wire::new(std::slice::from_ref(&put));
    let header_len = wire.input.get_ref().len();
    // Stands in for the payload frame that follows the header on the wire.
    wire.input.get_mut().extend_from_slice(&[7; 16]);
    let (mut session, _fake, clock) = timed_session(Vec::new(), 0);
    session.idle_since = Some(clock.now());

    let handed_back = session.serve_loop(&mut wire).unwrap();

    assert_eq!(handed_back, Some(put));
    assert_eq!(
        usize::try_from(wire.input.position()).unwrap(),
        header_len,
        "only the header was read"
    );
    assert_eq!(wire.out.len(), 0);
}

#[test]
fn a_cancel_reaches_the_pipeline() {
    let batch = unfinished(7, 2);
    let flag = Arc::clone(&batch.cancel);
    let (mut session, fake) = fake_session(vec![batch], 8, 0);
    let mut wire = Wire::new(&[]);

    let known = ClientMessage::Cancel(Cancel { request_id: 7 });
    assert!(matches!(
        session.handle(&mut wire, known).unwrap(),
        Handled::Continue
    ));
    // A batch that is not in flight is ignored.
    let unknown = ClientMessage::Cancel(Cancel { request_id: 99 });
    assert!(matches!(
        session.handle(&mut wire, unknown).unwrap(),
        Handled::Continue
    ));

    assert!(flag.load(Ordering::Relaxed), "the flag was raised");
    assert_eq!(fake.cancels.lock().unwrap().as_slice(), [7]);
}

/// Fails if the heartbeat stops carrying the pipeline's total, or fires before
/// `HEARTBEAT_INTERVAL` of silence (the clock is hand-driven, so the assertions always run).
#[test]
fn the_heartbeat_carries_the_pipelines_heartbeat_total_after_the_interval_of_silence() {
    let (mut session, _fake, clock) = timed_session(vec![unfinished(7, 2)], 42);
    let mut wire = Wire::new(&[]);

    clock.advance(HEARTBEAT_INTERVAL / 2);
    session.heartbeat(&mut wire).unwrap();
    assert!(
        wire.written().is_empty(),
        "no heartbeat inside the interval"
    );

    clock.advance(HEARTBEAT_INTERVAL);
    session.heartbeat(&mut wire).unwrap();
    let events = wire.written();
    let [StreamEvent::Progress(progress)] = events.as_slice() else {
        panic!("expected exactly one heartbeat, got {events:?}");
    };
    assert_eq!((progress.request_id, progress.samples_done), (7, 42));

    session.heartbeat(&mut wire).unwrap();
    assert_eq!(
        wire.written().len(),
        1,
        "the heartbeat restarts the silence"
    );
}

#[test]
fn an_answered_item_gives_its_credit_back_and_the_batch_end_starts_the_linger() {
    let batch = Unfinished {
        request_id: 7,
        cancel: Arc::new(AtomicBool::new(false)),
        items: 3,
        answered: 0,
        started: Instant::now(),
    };
    let mut session = session_with(vec![batch], 8);
    let mut wire = Vec::new();
    assert_eq!(session.outstanding(), 3);
    assert!(!session.within_linger());

    let done = StreamEvent::BatchItemDone(BatchItemDoneHeader {
        request_id: 7,
        item_id: 0,
        samples_done: 2,
        payload_len: 3,
        lost: LostLight::NONE,
    });
    session
        .write(&mut wire, (done, Some(vec![1, 2, 3])))
        .unwrap();
    assert_eq!(session.outstanding(), 2);

    let failed = StreamEvent::BatchItemFailed(BatchItemFailed {
        request_id: 7,
        item_id: 1,
        reason: "bad".to_owned(),
    });
    session.write(&mut wire, (failed, None)).unwrap();
    assert_eq!(session.outstanding(), 1);

    // A cancelled batch's unanswered item returns its credit with the batch.
    let end = StreamEvent::BatchDone(BatchDone {
        request_id: 7,
        cancelled: true,
    });
    session.write(&mut wire, (end, None)).unwrap();
    assert_eq!(session.outstanding(), 0);
    assert!(session.unfinished.is_empty());
    assert!(session.within_linger(), "the session lingers");
}

/// Fails if the linger is read from the system clock instead of the session's, or ends at any
/// other moment than `linger` after the last batch.
#[test]
fn a_session_lingers_only_while_idle_and_stops_after_the_linger() {
    let (mut session, _fake, clock) = timed_session(Vec::new(), 0);
    assert!(!session.within_linger(), "not idle yet: no batch has ended");
    session.idle_since = Some(clock.now());
    assert!(session.within_linger());
    // The linger is a configured value far above 1 ms, so the order is guaranteed.
    let almost = session
        .linger
        .checked_sub(Duration::from_millis(1))
        .expect("the linger is longer than 1 ms");
    clock.advance(almost);
    assert!(session.within_linger(), "still inside the linger");
    clock.advance(Duration::from_millis(1));
    assert!(!session.within_linger(), "the linger is over");
}

/// The branches that had no test. Fails if the peer closing mid-batch stops raising the
/// batch's cancel flag (the tracer would trace for nobody) or ends the session with an error.
#[test]
fn the_peer_closing_mid_batch_cancels_the_batch_and_ends_the_session_cleanly() {
    let batch = unfinished(7, 2);
    let flag = Arc::clone(&batch.cancel);
    let (mut session, _fake, _clock) = timed_session(vec![batch], 0);
    let mut wire = Wire::closing(&[]);

    let handed_back = session.serve_loop(&mut wire).unwrap();

    assert_eq!(handed_back, None);
    assert!(flag.load(Ordering::Relaxed), "the batch was cancelled");
    assert_eq!(wire.out.len(), 0, "nothing is written to a closed peer");
}

/// Fails if a pipeline that ended with batches unfinished stops being reported to the viewer
/// (one `TRACE_PANIC` error per lost batch, naming it) or the batches stay "unfinished".
#[test]
fn a_pipeline_lost_with_batches_unfinished_is_reported_per_batch() {
    let (mut session, fake, _clock) = timed_session(vec![unfinished(7, 2), unfinished(8, 1)], 0);
    drop(fake.events);
    let mut wire = Wire::new(&[]);

    let handed_back = session.serve_loop(&mut wire).unwrap();

    assert_eq!(handed_back, None);
    let ids: Vec<(u32, Option<u32>)> = wire
        .written()
        .into_iter()
        .map(|event| match event {
            StreamEvent::Error(error) => (error.code, error.request_id),
            other => panic!("expected only errors, got {other:?}"),
        })
        .collect();
    assert_eq!(
        ids,
        [
            (error_codes::TRACE_PANIC, Some(7)),
            (error_codes::TRACE_PANIC, Some(8))
        ]
    );
    assert!(session.unfinished.is_empty());
}

/// Fails if a panic in the session loop skips the cancel and the shutdown (the tracer threads
/// would run on, and the pipeline would never be told to end).
#[test]
fn a_panic_in_the_session_loop_still_cancels_and_shuts_the_pipeline_down() {
    let batch = unfinished(7, 2);
    let flag = Arc::clone(&batch.cancel);
    let (events, outgoing) = mpsc::channel::<Outgoing>();
    let shutdowns = Arc::new(Mutex::new(Vec::new()));
    let pipeline = FakePipeline {
        outgoing,
        cancels: Arc::new(Mutex::new(Vec::new())),
        shutdowns: Arc::clone(&shutdowns),
        total: 0,
        panics: true,
        watched: Vec::new(),
        wakes: Arc::new(Mutex::new(Vec::new())),
    };
    let mut session = Session::new(Box::new(pipeline), 8);
    session.unfinished = vec![batch];
    let mut wire = Wire::new(&[]);

    let outcome = catch_unwind(AssertUnwindSafe(|| session.serve_loop(&mut wire)));
    drop(session);
    drop(events);

    assert!(outcome.is_err(), "the double panicked inside the loop");
    assert!(flag.load(Ordering::Relaxed), "the batch was cancelled");
    assert_eq!(
        shutdowns.lock().unwrap().as_slice(),
        [false],
        "the pipeline was shut down once, detached"
    );
}

/// A clean end joins the pipeline, once: the guard does not shut it down a second time.
#[test]
fn a_clean_session_end_shuts_the_pipeline_down_once_and_joins_it() {
    let (mut session, fake, _clock) = timed_session(Vec::new(), 0);
    session.end(true);
    drop(session);
    assert_eq!(fake.shutdowns.lock().unwrap().as_slice(), [true]);
}

/// The connection is a listed render exactly while a batch is unfinished, not through
/// the idle linger after the last one. Fails if the listing is held for the whole session.
#[test]
fn a_batch_is_listed_as_a_running_render_only_until_its_batch_done() {
    let start = renders::ActiveRenderStart {
        device: "batch-listing-test".to_owned(),
        fingerprint: String::new(),
        kind: pleochroma_net::admin::status::RenderKind::Batch,
        engine: "path".to_owned(),
        width: 4,
        height: 4,
        target: None,
        route: renders::RenderRoute::new(true, 0),
    };
    // The connection thread of a coordinator is bound to its book when it starts.
    let book = renders::RenderBook::new(crate::serve::warmup::Tracker::new());
    let _bound = book.bind_thread();
    let listed = || {
        book.snapshot()
            .iter()
            .filter(|render| render.device == "batch-listing-test")
            .count()
    };
    let (session, _fake, _clock) = timed_session(Vec::new(), 0);
    let mut session = session.listed_as(Some(start));
    let mut wire = Vec::new();
    assert_eq!(listed(), 0);

    session
        .admit(&mut wire, request(7, &[0]))
        .expect("the batch is admitted");
    assert_eq!(listed(), 1, "listed while the batch is unfinished");

    let done = StreamEvent::BatchDone(BatchDone {
        request_id: 7,
        cancelled: false,
    });
    session.write(&mut wire, (done, None)).unwrap();
    assert!(session.within_linger(), "the session lingers");
    assert_eq!(listed(), 0, "no longer listed through the linger");
}

/// `BATCH_DONE.cancelled` is set only when an item went unanswered. Fails if the
/// flag is read at the end again (a `CANCEL` after the last answer would mark a whole batch).
#[test]
fn a_batch_is_reported_cancelled_only_when_an_item_went_unanswered() {
    let (stage, ends) = mpsc::channel::<StageJob>();
    let tracker = Tracker::new(stage);
    let end_of = |request_id: u32| -> bool {
        loop {
            match ends.try_recv() {
                Ok(StageJob::End {
                    request_id: id,
                    cancelled,
                }) if id == request_id => break cancelled,
                Ok(_) => {}
                Err(error) => panic!("no end for batch {request_id}: {error}"),
            }
        }
    };

    let flag = || Arc::new(AtomicBool::new(false));

    tracker.begin(1, 2, flag());
    tracker.answered(1);
    tracker.answered(1);
    assert!(!end_of(1), "every item answered: delivered whole");

    tracker.begin(2, 2, flag());
    tracker.answered(2);
    tracker.dropped(2);
    assert!(end_of(2), "an item was dropped unanswered");

    // The `CANCEL` comes after the last answer: the flag is up, the batch was still delivered
    // whole. Fails on a rule that reads the flag (flag OR unanswered).
    let late = flag();
    tracker.begin(3, 2, Arc::clone(&late));
    tracker.answered(3);
    late.store(true, Ordering::Relaxed);
    tracker.answered(3);
    assert!(!end_of(3), "a cancel after the last answer marks nothing");

    // Control: flag up and an item unanswered is reported cancelled.
    let early = flag();
    tracker.begin(4, 2, Arc::clone(&early));
    early.store(true, Ordering::Relaxed);
    tracker.answered(4);
    tracker.dropped(4);
    assert!(end_of(4), "a cancelled batch with an unanswered item");
}

mod admission_tests;
mod cancel_tests;
