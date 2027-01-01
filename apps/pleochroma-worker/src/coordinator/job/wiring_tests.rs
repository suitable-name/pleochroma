//! Job rules tested through the run that applies them, not only through their parts: a final
//! worker error, the merger's parked allowance, the books of departed workers, the request id
//! of a planning refusal and a request that waits and then runs.

use super::{
    LaneKey, LoadBook, ViewerSession, WorkerIdentity,
    limits::LaneFrames,
    producer::run_merger,
    serve_render,
    stream_tests::{
        Wire, add_worker, coordinator_over, events, job_on, next_to_worker, request, stream,
        take_any,
    },
};
use crate::{
    coordinator::{Coordinator, LivenessConfig, Registry},
    stream_emit::StreamOutcome,
};
use pleochroma_net::messages::{
    ClientMessage, ErrorMsg, PayloadEncoding, RequestIntent, StreamEvent, error_codes,
    write_stream_event,
};
use std::{
    io::{ErrorKind, Read},
    sync::{Arc, atomic::Ordering, mpsc},
    thread,
    time::Duration,
};

/// How long a test waits for something that must happen.
const LONG: Duration = Duration::from_secs(20);

/// A worker error the job itself decides ends the job after one attempt: the viewer
/// is told the job was refused, without the worker's words, and the worker is sent no second
/// chunk. Fails when `VALIDATION_FAILED` takes the retry path.
#[test]
fn a_final_worker_error_fails_the_job_after_one_attempt() {
    let registry = Registry::new(LivenessConfig::default());
    let mut far = add_worker(&registry);
    far.set_read_timeout(Some(LONG))
        .expect("arm the worker's read deadline");
    let coordinator = coordinator_over(&registry);
    let request = request(RequestIntent::Batch);
    let (wire, _hang_up) = Wire::new(None);
    let outcome = thread::scope(|scope| {
        let call = stream(
            scope,
            wire,
            &request,
            job_on(&coordinator, RequestIntent::Batch),
        );
        let ClientMessage::RenderRequest(chunk) = next_to_worker(&mut far) else {
            panic!("the lane sends its chunk first");
        };
        let error = ErrorMsg {
            code: error_codes::VALIDATION_FAILED,
            message: "MARKER-FROM-THE-WORKER".to_string(),
            request_id: Some(chunk.request_id),
        };
        write_stream_event(&mut far, &StreamEvent::Error(error), None).expect("the refusal");
        call.join().expect("the call ends").0
    });
    let StreamOutcome::Failed(error) = outcome else {
        panic!("the job fails: {outcome:?}");
    };
    assert_eq!(
        (error.code, error.message.as_str()),
        (
            error_codes::UNSUPPORTED_REQUEST,
            "a render worker refused this request"
        )
    );
    far.set_nonblocking(true)
        .expect("the worker's end can be polled");
    let mut byte = [0_u8; 1];
    let more = far.read(&mut byte).expect_err("no second attempt was sent");
    assert_eq!(more.kind(), ErrorKind::WouldBlock);
}

/// The merger a run builds carries the job's own parked allowance. With no lane the
/// allowance is one frame: the first chunk ahead of the frontier parks, the second is refused.
/// Fails when `run_merger`, which `run_pool` builds its merger with, leaves that budget out.
#[test]
fn the_merger_of_a_run_parks_no_more_than_the_jobs_allowance() {
    let registry = Registry::new(LivenessConfig::default());
    let coordinator = coordinator_over(&registry);
    let job = job_on(&coordinator, RequestIntent::Batch);
    let pixels = job.scene.width as usize * job.scene.height as usize;
    let size = (job.scene.width, job.scene.height);
    let frames = LaneFrames::charge(coordinator.budget(), size, 0).expect("one frame fits");
    let (_, merger) = run_merger(pixels, job.range, frames.parked);
    let chunk = || vec![glam::Vec3::ONE; pixels];
    let first = merger.add(1, 1, chunk()).is_ok();
    let second = merger.add(2, 1, chunk()).is_ok();
    assert_eq!((first, second), (true, false));
}

/// A run first drops what the books hold of workers that left: the rate of an
/// unlabeled connection and the idle machine of its load. Fails when `producer::run` no longer
/// prunes the books.
#[test]
fn a_run_drops_the_books_of_departed_workers() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry);
    let coordinator = coordinator_over(&registry);
    let id = registry.workers().remove(0).0.worker_id;
    let key = LaneKey::Worker(WorkerIdentity::Id(id));
    crate::blocks::lock::lock(coordinator.rates()).set(key.clone(), 100, 5.0);
    drop(LoadBook::book(coordinator.load(), key.clone(), 10.0, false));
    registry.remove(id, "test: the worker left");
    let job = job_on(&coordinator, RequestIntent::Batch);
    let request = request(RequestIntent::Batch);
    let (wire, _hang_up) = Wire::new(None);
    thread::scope(|scope| {
        stream(scope, wire, &request, job)
            .join()
            .expect("a job with no worker ends");
    });
    assert_eq!(
        crate::blocks::lock::lock(coordinator.rates()).get(&key, 100),
        None
    );
    assert_eq!(coordinator.load().machines(), 0);
}

/// A request refused while it is planned is answered with its own id. Fails when
/// `stream_request` writes the plan's refusal unstamped.
#[test]
fn a_planning_refusal_carries_the_request_id() {
    let session = ViewerSession {
        coordinator: Arc::new(Coordinator::new(None, None, 0, 1 << 30)),
        viewer: Arc::from("laptop"),
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        advertised: None,
        own_capability: None,
        own_generation: None,
        timeouts: crate::serve::ConnectionTimeouts::default(),
    };
    let mut asked = request(RequestIntent::Batch);
    asked.request_id = 7;
    let (mut wire, _hang_up) = Wire::new(None);
    serve_render(&mut wire, asked, &session, None).expect("the refusal is written");
    let written = events(&wire.written);
    let [StreamEvent::Error(error)] = written.as_slice() else {
        panic!("exactly one ERROR is written: {written:?}");
    };
    assert_eq!(error.request_id, Some(7));
}

/// A request that finds the only connection busy is heartbeated while it waits and,
/// once the connection is free, runs on it. Fails when the busy connection refuses the request
/// or the freed one does not wake it.
#[test]
fn a_busy_request_is_heartbeated_and_runs_once_the_connection_is_free() {
    let registry = Registry::new(LivenessConfig::default());
    let mut far = add_worker(&registry);
    far.set_read_timeout(Some(LONG))
        .expect("arm the worker's read deadline");
    let busy = take_any(&registry).expect("the one connection is idle");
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
        drop(busy);
        let sent = next_to_worker(&mut far);
        assert!(
            matches!(sent, ClientMessage::RenderRequest(_)),
            "the request runs on the freed connection: {sent:?}"
        );
        hang_up.store(true, Ordering::Release);
        drop(far);
        call.join().expect("the call ends");
    });
}
