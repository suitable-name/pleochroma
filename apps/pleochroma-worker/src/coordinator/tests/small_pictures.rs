//! Small pictures end to end over real TLS on loopback: a small `Batch` request is one
//! picture on one joined worker, several of one viewer certificate's run at once, and the
//! live view takes the joined workers by default.

use super::{
    fake_workers::{Seen, cpu_capability, spawn_dying_worker, spawn_gated_worker},
    fixtures::{bundles, coordinator},
    support::{close, collect, render, send, spawn_worker, viewer},
};
use crate::{
    blocks::thread_start::spawn_named,
    cli::{ALL_INTERACTIVE_WORKERS, ComputeMode},
    coordinator::{JobConfig, LivenessConfig},
    render_core::trace_samples,
    test_support::{ServerFixture, WAIT, scene, server::wait_for},
};
use pleochroma_dispatch::PoolConfig;
use pleochroma_net::messages::{RequestIntent, TransferMode, error_codes};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

/// Two requests of ONE viewer certificate, on two connections, are each a whole picture on
/// their own joined worker, and they run at the same time: both workers hold their
/// request until the other one has received its, which a FIFO of one active job per
/// viewer (or a split of one picture over both workers) could never satisfy. Each worker
/// sees the FIRST sample of a different request: 0 and 1000.
#[test]
fn two_small_requests_of_one_viewer_run_at_once_each_whole_on_its_own_worker() {
    let handle = coordinator("small-concurrent");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    // Default whole-image routing; only the failure backoff is short, so the jobs end
    // quickly once the fake workers hang up.
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            batch: PoolConfig {
                backoff_initial: Duration::from_millis(10),
                backoff_max: Duration::from_millis(40),
                ..JobConfig::default().batch
            },
            ..JobConfig::default()
        });
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let seen = Seen::default();
    let arrivals = Arc::new(AtomicU32::new(0));
    for _ in 0..2 {
        spawn_gated_worker(
            (handle.worker_addr.unwrap(), &worker_bundle),
            &seen,
            &arrivals,
            2,
        );
    }
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let image = scene(8, 6);
    let viewers: Vec<_> = [(1, 0), (2, 1000)]
        .into_iter()
        .map(|(id, first_sample)| {
            let (addr, bundle_dir, image) =
                (handle.viewer_addr, viewer_bundle.clone(), image.clone());
            spawn_named("test-small-viewer", move || {
                let (_, mut client) = viewer(addr, &bundle_dir);
                let request = render(
                    id,
                    image,
                    (first_sample, 64),
                    TransferMode::FinalOnly,
                    RequestIntent::Batch,
                );
                send(&mut client, &request);
                collect(&mut client, (8, 6), |_, _| {})
            })
            .expect("a viewer thread starts")
        })
        .collect();
    for viewer in viewers {
        // Both ended: the fake workers hung up on their first chunk, so the jobs fail --
        // what matters here is what the workers saw.
        let transcript = viewer.join().unwrap();
        assert!(transcript.done.is_none());
        let error = transcript.error.expect("the job ends with an error");
        assert_eq!(
            error.code,
            error_codes::ALL_WORKERS_LOST,
            "{}",
            error.message
        );
    }
    let mut firsts = crate::blocks::lock::lock(&seen).clone();
    firsts.sort_unstable();
    assert_eq!(
        firsts,
        [0, 1000],
        "each worker got the start of a different request"
    );
}

/// A small `Batch` picture on a coordinator with two real workers comes out right:
/// exactly the requested samples, one `DONE`, and the image of a single-machine render of
/// the same range.
#[test]
fn a_small_batch_picture_matches_a_local_render() {
    let handle = coordinator("small-whole");
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig::default());
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    for id in 1..=3 {
        let request = render(
            id,
            image.clone(),
            (5, 40),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        );
        send(&mut client, &request);
        let transcript = collect(&mut client, (8, 6), |_, _| {});
        let done = transcript.done.expect("DONE");
        assert!(!done.cancelled && done.request_id == id);
        assert_eq!(done.stats.samples_done, 40);
        assert_eq!(transcript.frame_samples, 40);
        assert!(close(&transcript.sum, &trace_samples(&image, 5, 40, 2)));
    }
    assert!(wait_for(WAIT, || registry
        .workers()
        .iter()
        .all(|(_, idle)| *idle)));
}

/// By default a live-view request takes every idle joined worker besides the own lane
/// (`--interactive-workers all`): a worker that dies on its chunk proves it was handed
/// one, and the own lane still completes the request with the picture of a single-machine
/// render of the whole range.
#[test]
fn an_interactive_request_uses_the_joined_workers_by_default() {
    let handle =
        ServerFixture::coordinator_with("small-interactive", LivenessConfig::default(), |args| {
            args.render = true;
            args.compute_mode = ComputeMode::OnlyCpu;
            args.interactive_workers = ALL_INTERACTIVE_WORKERS;
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let renders = Arc::new(AtomicU32::new(0));
    spawn_dying_worker(
        (handle.worker_addr.unwrap(), &worker_bundle),
        cpu_capability(),
        &renders,
    );
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    send(
        &mut client,
        &render(
            8,
            image.clone(),
            (0, 600),
            TransferMode::LiveProgressive,
            RequestIntent::Interactive,
        ),
    );
    let transcript = collect(&mut client, (8, 6), |_, _| {});
    let done = transcript.done.expect("the own lane completes the request");
    assert_eq!(done.stats.samples_done, 600);
    assert_eq!(transcript.frame_samples, 600);
    assert!(
        close(&transcript.sum, &trace_samples(&image, 0, 600, 2)),
        "the picture is the single-machine one, whichever lane lost a chunk"
    );
    assert!(
        wait_for(WAIT, || renders.load(Ordering::SeqCst) == 1),
        "the joined worker was handed a chunk of the live view"
    );
}
