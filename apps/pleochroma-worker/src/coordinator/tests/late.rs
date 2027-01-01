//! Workers that register while a job is running join it, and one that registers after the job is
//! over gets nothing from it. Real TLS on loopback, CPU only; the late workers are fakes that die
//! on their first chunk, so that a chunk received is counted, and the worker the job started on
//! is a fake that renders in this process and holds its first chunk until the late workers have
//! been handed theirs, so the job cannot end before they were.

use super::{
    fake_workers::{Serving, cpu_capability, spawn_dying_worker, start_serving_worker},
    fixtures::{bundles, coordinator},
    support::{
        Deadline, ViewerStream, close, collect, read_event, render, send, spawn_worker, viewer,
    },
};
use crate::{
    coordinator::JobConfig,
    render_core::trace_samples,
    test_support::{
        WAIT, scene,
        server::{fan_out_config, wait_for},
    },
};
use pleochroma_dispatch::{ChunkPolicy, PoolConfig};
use pleochroma_net::messages::{
    Progress, RequestIntent, StreamEvent, TransferMode, write_stream_event,
};
use std::{
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::Duration,
};

/// Short fixed chunks, so a running job keeps offering work to a lane that joins it.
fn short_chunks() -> JobConfig {
    JobConfig {
        batch: PoolConfig {
            policy: ChunkPolicy::fixed(40),
            ..JobConfig::default().batch
        },
        ..fan_out_config()
    }
}

/// Keeps the connection alive while the first chunk is held. A heartbeat carries no
/// completed work, so it leaves the coordinator's work-progress watchdog in force.
fn wait_while_beating(
    wire: &mut impl Write,
    request_id: u32,
    mut wait: impl FnMut() -> Result<(), RecvTimeoutError>,
) -> bool {
    let beat = StreamEvent::Progress(Progress {
        request_id,
        samples_done: 0,
        rows_done: 0,
    });
    loop {
        if write_stream_event(wire, &beat, None).is_err() {
            return false;
        }
        match wait() {
            Ok(()) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[test]
fn the_held_workers_heartbeats_report_no_completed_work() {
    let mut bytes = Vec::new();
    let mut waits = [Err(RecvTimeoutError::Timeout), Ok(())].into_iter();
    assert!(wait_while_beating(&mut bytes, 42, || {
        waits.next().expect("two waits before release")
    }));
    assert_eq!(waits.next(), None);
    let mut wire = bytes.as_slice();
    for _ in 0..2 {
        let (event, payload) = pleochroma_net::messages::read_stream_event(&mut wire)
            .expect("one wire heartbeat per wait");
        let StreamEvent::Progress(progress) = event else {
            panic!("a held chunk sent a non-heartbeat event: {event:?}");
        };
        assert_eq!(
            (
                progress.request_id,
                progress.samples_done,
                progress.rows_done,
            ),
            (42, 0, 0)
        );
        assert!(payload.is_none());
    }
    assert_eq!(wire, [] as [u8; 0]);
}

fn assert_no_completed_work_while_held(client: &mut ViewerStream) {
    let (event, payload) = read_event(client, &mut Deadline::standard(), || {
        "the original worker is held before releasing its first chunk".to_owned()
    });
    let StreamEvent::Progress(progress) = event else {
        panic!("no frame or terminal event is due while the first worker is held: {event:?}");
    };
    assert_eq!(
        (
            progress.request_id,
            progress.samples_done,
            progress.rows_done,
        ),
        (11, 0, 0)
    );
    assert!(payload.is_none());
}

/// A worker registering mid-job is offered a chunk within a few ticks. Its connection dying on
/// that chunk costs the job nothing: the range is re-queued for the other worker, and the job
/// ends with every sample and the picture a single machine makes of the range. A second fresh
/// connection of the same certificate is offered a chunk of the same job too.
///
/// The first worker is released only after both later connections receive a render request.
/// A missing late dispatch fails the corresponding wait. A lost range that is dropped or
/// merged twice changes the picture or sample count.
#[test]
fn workers_registering_mid_job_receive_chunks_of_the_running_job() {
    let handle = coordinator("late-join");
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(short_chunks());
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    let (first, second) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let started = Serving::plain();
    let received = Arc::clone(&started.arrivals);
    let answered = Arc::clone(&started.answered);
    let (release, gate) = mpsc::channel();
    start_serving_worker((worker_addr, &worker_bundle), started, move |tls, id| {
        wait_while_beating(tls, id, || gate.recv_timeout(Duration::from_millis(200)))
    });
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    send(
        &mut client,
        &render(
            11,
            image.clone(),
            (0, 400),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    assert!(
        wait_for(WAIT, || received.load(Ordering::SeqCst) >= 1),
        "the job runs: its first chunk is with the first worker"
    );
    assert_eq!(
        registry.late_feeds(),
        1,
        "a running job holds one late-lane feed (the positive control of the test below)"
    );
    spawn_dying_worker((worker_addr, &worker_bundle), cpu_capability(), &first);
    assert!(
        wait_for(WAIT, || first.load(Ordering::SeqCst) >= 1),
        "the first late worker was offered a chunk of the running job"
    );
    assert!(
        wait_for(WAIT, || registry.capacity().workers == 1),
        "the first late connection was removed before its certificate rejoins"
    );
    spawn_dying_worker((worker_addr, &worker_bundle), cpu_capability(), &second);
    assert!(
        wait_for(WAIT, || second.load(Ordering::SeqCst) >= 1),
        "the second late worker was offered a chunk of the running job"
    );
    assert_eq!(
        answered.load(Ordering::SeqCst),
        0,
        "both late requests arrived before the original worker answered"
    );
    assert_no_completed_work_while_held(&mut client);
    release
        .send(())
        .expect("the original worker is holding its first chunk");

    let transcript = collect(&mut client, (8, 6), |_, _| {});
    let Some(done) = transcript.done else {
        panic!(
            "request 11 ended without DONE: error {:?}, order {:?}, frame samples {}, original worker replies {}",
            transcript.error,
            transcript.order,
            transcript.frame_samples,
            answered.load(Ordering::SeqCst),
        );
    };
    assert!(!done.cancelled && done.request_id == 11);
    assert_eq!(done.stats.samples_done, 400);
    assert_eq!(transcript.frame_samples, 400);
    assert!(
        close(&transcript.sum, &trace_samples(&image, 0, 400, 2)),
        "a lost chunk's range is rendered once, by the other worker"
    );
    assert_eq!(first.load(Ordering::SeqCst), 1, "the first late worker");
    assert_eq!(second.load(Ordering::SeqCst), 1, "the second connection");
    assert!(
        registry.checkouts() >= 3,
        "the first worker and both late ones were taken by lanes of the job, got {}",
        registry.checkouts()
    );
    assert!(
        wait_for(WAIT, || registry.capacity().workers == 1),
        "both dead connections were dropped from the registry"
    );
}

/// Once a job has finished it takes no more workers: one registering afterwards is never taken
/// by a lane of it (and stays idle in the registry).
///
/// Deterministic, no window: the registry counts the late-lane feeds of running jobs
/// (`Registry::late_feeds`). After DONE the count is 0, so a worker registering then cannot be
/// taken, and the check-out count read right after its registration is unchanged.
///
/// Fails when a late-lane feed outlives its job: that is, if `run_pool` stops dropping the feed
/// when the pool ends (the count stays 1) or the `LateFeedGuard` is not held by the feed (the
/// count is 0 mid-job, which the first test asserts as the positive control).
#[test]
fn a_worker_registering_after_the_job_finished_gets_nothing_from_it() {
    let handle = coordinator("late-after");
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(short_chunks());
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &render(
            12,
            scene(4, 4),
            (0, 80),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut client, (4, 4), |_, _| {});
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 80);
    let taken = registry.checkouts();
    assert!(taken >= 1, "the job took the worker it ran on");

    assert_eq!(
        registry.late_feeds(),
        0,
        "the finished job's late-lane feed is gone (it ends with the pool, before DONE)"
    );

    let renders = Arc::new(AtomicU32::new(0));
    spawn_dying_worker((worker_addr, &worker_bundle), cpu_capability(), &renders);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));
    // No feed exists, so nothing can have checked the newcomer out: the count is read once, with
    // no window to wait out.
    assert_eq!(
        registry.checkouts(),
        taken,
        "the finished job's feed took the newcomer"
    );
    assert_eq!(renders.load(Ordering::SeqCst), 0, "no chunk reached it");
    assert!(
        wait_for(WAIT, || registry.workers().iter().all(|(_, idle)| *idle)),
        "every connection is idle: nothing holds the newcomer"
    );
}
