//! Workers and limits that go wrong, end to end over real TLS on loopback: a worker that answers
//! `PING` with the wrong nonce, and a job whose memory does not fit every lane.

use super::{
    fake_workers::{Serving, spawn_serving_worker, spawn_wrong_pong_worker},
    fixtures::bundles,
    support::{close, collect, render, send, viewer},
};
use crate::{
    coordinator::{JobConfig, LivenessConfig, WorkerEvent},
    render_core::trace_samples,
    test_support::{
        ServerFixture, WAIT, scene,
        server::{FAST_LIVENESS, fan_out_config, wait_for},
    },
};
use pleochroma_dispatch::{ChunkPolicy, PoolConfig};
use pleochroma_net::messages::{RequestIntent, TransferMode};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

/// A worker that answers every `PING` with a `PONG` of another nonce is not alive: the liveness
/// check (fast here) drops it, the registry reports it joined and then left, once each, and its
/// connection is closed.
///
/// Fails when a `PONG` that does not carry the nonce counts as an answer (the worker would stay
/// registered for ever).
#[test]
fn a_worker_that_answers_a_ping_with_the_wrong_nonce_is_dropped() {
    let handle = ServerFixture::coordinator_with("faults-wrong-pong", FAST_LIVENESS, |_| {});
    let (_, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    registry.set_observer(move |event| {
        sink.lock().unwrap().push(match event {
            WorkerEvent::Joined(_) => "joined",
            WorkerEvent::Left(_) => "left",
        });
    });
    let ended = spawn_wrong_pong_worker((handle.worker_addr.unwrap(), &worker_bundle));
    assert!(
        wait_for(WAIT, || *seen.lock().unwrap() == ["joined", "left"]),
        "joined, then dropped for its wrong PONGs"
    );
    assert!(wait_for(WAIT, || ended.load(Ordering::SeqCst)));
    assert_eq!(registry.capacity().workers, 0);
}

/// Runs one 80 x 80, 8-sample batch request over two serving workers that each hold their first
/// chunk until the test releases them, on a coordinator with (`capped`) or without a 1 MiB job-memory
/// cap; returns how many requests each worker answered. The picture is checked against the
/// single-machine trace and the budget must be empty afterwards.
fn answers_of_two_workers(label: &str, capped: bool) -> [u32; 2] {
    let handle = ServerFixture::coordinator_with(label, LivenessConfig::default(), |args| {
        if capped {
            args.max_job_memory_mib = 1;
        }
    });
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            batch: PoolConfig {
                policy: ChunkPolicy::fixed(2),
                ..JobConfig::default().batch
            },
            ..fan_out_config()
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let (arrived, release) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let servings: Vec<Serving> = (0..2)
        .map(|_| Serving {
            arrivals: Arc::clone(&arrived),
            hold_until: Some((Arc::clone(&release), 1)),
            ..Serving::plain()
        })
        .collect();
    let answered: Vec<_> = servings.iter().map(|s| Arc::clone(&s.answered)).collect();
    for serving in servings {
        spawn_serving_worker((handle.worker_addr.unwrap(), &worker_bundle), serving);
    }
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(80, 80);
    send(
        &mut client,
        &render(
            1,
            image.clone(),
            (0, 8),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    // Both workers hold their first request until the test releases them. With two lanes both
    // are asked at once; when the budget cuts the job to one lane, the lane that does not fit
    // is given back (idle) while the other one holds the job. Either is awaited on its count.
    if capped {
        assert!(wait_for(WAIT, || arrived.load(Ordering::SeqCst) >= 1));
        assert!(
            wait_for(WAIT, || registry
                .workers()
                .iter()
                .filter(|(_, idle)| *idle)
                .count()
                == 1),
            "the lane that does not fit went back to the registry"
        );
    } else {
        assert!(
            wait_for(WAIT, || arrived.load(Ordering::SeqCst) == 2),
            "both lanes are asked while the first chunks are held"
        );
    }
    release.fetch_add(1, Ordering::SeqCst);
    let transcript = collect(&mut client, (80, 80), |_, _| {});
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 8);
    assert!(close(&transcript.sum, &trace_samples(&image, 0, 8, 2)));
    assert!(
        wait_for(WAIT, || handle
            .coordinator
            .as_ref()
            .unwrap()
            .budget()
            .in_use()
            == 0),
        "the job gave its memory back"
    );
    [
        answered[0].load(Ordering::SeqCst),
        answered[1].load(Ordering::SeqCst),
    ]
}

/// A job whose memory fits one lane but not two runs on one lane: with the default budget both
/// workers answer chunks of the same job (the control); with a 1 MiB cap (one 80 x 80 lane
/// is about 0.73 MiB, two are 1.1 MiB: `producer.rs::reserve_lane_frames` keeps the first lane and
/// gives the rest back) exactly one worker answers all four chunks, the other none, and the
/// picture is the same.
///
/// Fails when the lane reduction is skipped (both answer under the cap, the job over-commits the
/// budget) or when the job is refused instead of run on the lane that fits.
#[test]
fn a_job_that_fits_one_lane_only_runs_on_one_lane() {
    let free = answers_of_two_workers("faults-budget-free", false);
    assert!(
        free.iter().all(|n| *n >= 1),
        "without a cap both workers take part: {free:?}"
    );
    let capped = answers_of_two_workers("faults-budget-capped", true);
    let mut sorted = capped;
    sorted.sort_unstable();
    assert_eq!(sorted, [0, 4], "one lane did all four chunks: {capped:?}");
}
