//! The coordinator batch router end to end: a viewer's `BATCH_RENDER_REQUEST` through a real
//! coordinator on loopback, its own CPU lane and joined CPU workers, compared with the pictures
//! a plain worker's pipeline makes of the same items.

use super::{
    batch_support::{
        assert_all_pictures, batch, collect_batch, collect_batch_until, collect_batch_within,
        connect, items, reference_pngs, rig, send_batch, send_cancel, wait_for_batch_workers,
    },
    fake_workers::{
        ItemsSeen, cpu_capability, spawn_beating_batch_worker, spawn_dying_batch_worker,
        spawn_serving_batch_worker,
    },
    support::{Deadline, collect, render, send},
};
use crate::{
    blocks::thread_start::spawn_named,
    cli::ComputeMode,
    coordinator::{Coordinator, OwnLaneSetup},
    serve::stream_hub::BatchSetup,
    test_support::{
        WAIT, scene,
        server::{tls_client, wait_for},
        zoned_material,
    },
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::{
    SceneState,
    client::handshake_with_hello,
    handshake,
    messages::{BatchItem, ClientMessage, PeerRole, RequestIntent, StreamEvent, TransferMode},
};
use std::{
    collections::BTreeSet,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

/// A batch larger than the window of a joined worker is served by BOTH lanes: the joined worker
/// (a fake with a window of three that renders what it is given in this process and records the
/// ids) is given items first (joined workers rank before the own lane while no rate is known), and
/// the own lane takes what does not fit its window. Every picture is the direct worker's.
///
/// Fails when the placement sends every item to one lane (the other's share is empty) or when an
/// item is lost or answered twice.
#[test]
fn a_batch_is_served_by_the_own_lane_and_the_joined_worker() {
    const WINDOW: u16 = 3;
    let rig = rig("batches-both-lanes", true, 0);
    let seen: ItemsSeen = Arc::default();
    spawn_serving_batch_worker(
        (rig.handle.worker_addr.unwrap(), &rig.worker),
        WINDOW,
        &seen,
    );
    wait_for_batch_workers(&rig.handle, 1);

    let (mut client, credits) = connect(&rig.handle, &rig.viewer);
    let count = credits.min(12);
    assert!(
        count > WINDOW,
        "the grant ({credits}) must fit a batch larger than the worker's window"
    );
    let request = batch(1, items(count, (8, 6), 2));
    let reference = reference_pngs(&request);
    send_batch(&mut client, &request);
    let transcript = collect_batch(&mut client, 1, |_, _| {});

    assert_all_pictures(&transcript, 1, count);
    assert!(
        transcript.done == reference,
        "every picture is the direct worker's, whichever lane made it"
    );
    let fake_items: BTreeSet<u32> = crate::blocks::lock::lock(&seen).iter().copied().collect();
    let own_items = usize::from(count) - fake_items.len();
    assert!(
        !fake_items.is_empty() && own_items >= 1,
        "both lanes serve: the joined worker got {} items, the own lane {own_items}",
        fake_items.len()
    );
}

/// A batch that is not finished when the deadline passes panics at once with the batch and what
/// arrived so far, instead of reading to its `BATCH_DONE`.
///
/// Fails when `collect_batch_until` does not check the deadline before a read: the whole batch is
/// then collected and returned.
#[test]
fn a_batch_that_does_not_end_panics_at_the_event_deadline() {
    let rig = rig("batches-deadline", false, 1);
    let (mut client, _) = connect(&rig.handle, &rig.viewer);
    send_batch(&mut client, &batch(1, items(4, (8, 6), 2)));
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        collect_batch_until(
            &mut client,
            1,
            Deadline::after_checks(Duration::from_secs(5), 1),
            |_, _| {},
        )
    }));
    let Err(payload) = outcome else {
        panic!("the batch must not be read to its end");
    };
    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .expect("a formatted panic message");
    assert!(message.contains("did not end within 5s"), "{message}");
    assert!(message.contains("batch 1"), "{message}");
}

/// Every picture of a batch through a coordinator (own lane plus one joined worker) is the PNG a
/// plain worker's pipeline makes of the same item.
#[test]
fn a_batch_through_a_coordinator_returns_the_pictures_a_direct_worker_returns() {
    let rig = rig("batches-direct", true, 1);
    let request = batch(1, items(6, (8, 6), 3));
    let reference = reference_pngs(&request);
    // The comparison needs a deterministic CPU trace: two reference runs agree byte for byte.
    assert_eq!(
        reference,
        reference_pngs(&request),
        "two in-process runs of the same items differ"
    );

    let (mut client, credits) = connect(&rig.handle, &rig.viewer);
    assert!(credits >= 6, "the grant ({credits}) must fit the batch");
    send_batch(&mut client, &request);
    let transcript = collect_batch(&mut client, 1, |_, _| {});

    assert_all_pictures(&transcript, 1, 6);
    for id in 0..6 {
        assert!(
            transcript.done[&id] == reference[&id],
            "item {id}: the PNG differs from the direct worker's"
        );
    }
}

/// A coordinator without `--render` grants credits once a worker joined and serves a batch
/// through that worker alone.
#[test]
fn a_coordinator_without_an_own_lane_serves_batches_through_its_joined_worker() {
    let rig = rig("batches-no-own", false, 1);
    let (mut client, credits) = connect(&rig.handle, &rig.viewer);
    assert!(credits >= 4, "the grant ({credits}) must fit the batch");

    send_batch(&mut client, &batch(3, items(4, (8, 6), 2)));
    let transcript = collect_batch(&mut client, 3, |_, _| {});

    assert_all_pictures(&transcript, 3, 4);
}

/// The zones a zoning viewer sends ahead of its batch reach the joined worker: the zoned item's
/// PNG equals a direct render of the zoned scene and differs from the unzoned item's.
#[test]
fn zones_reach_the_joined_worker() {
    let rig = rig("batches-zones", false, 1);
    let zoned = SceneState {
        material: zoned_material(),
        ..scene(9, 7)
    };
    let item = |item_id: u32, scene: SceneState| BatchItem {
        item_id,
        scene,
        first_sample: 5,
        samples: 2,
        width: 9,
        height: 7,
    };
    let request = batch(1, vec![item(0, zoned), item(1, scene(9, 7))]);
    let reference = reference_pngs(&request);
    assert!(
        reference[&0] != reference[&1],
        "the zones change the reference picture"
    );

    let mut client = tls_client(rig.handle.viewer_addr, &rig.viewer);
    let welcome = handshake_with_hello(&mut client, &handshake::local_hello_zoning()).unwrap();
    assert!(welcome.zoning, "a coordinator advertises zoning");
    assert!(welcome.batch_credits >= 2, "credits fit the batch");
    send_batch(&mut client, &request);
    let transcript = collect_batch(&mut client, 1, |_, _| {});

    assert_all_pictures(&transcript, 1, 2);
    assert!(
        transcript.done[&0] == reference[&0],
        "the joined worker traced the zoned stone"
    );
    assert!(
        transcript.done[&1] == reference[&1],
        "the unzoned item stays unzoned"
    );
    assert!(transcript.done[&0] != transcript.done[&1]);
}

/// After a batch the joined worker's connection is handed back from its batch linger: a single
/// request on the same (only) connection is served, not refused as `UNSUPPORTED_REQUEST`.
#[test]
fn a_single_request_after_a_batch_on_the_same_joined_connection_is_served() {
    // `join_once` is one connection, so the worker has exactly one slot.
    let rig = rig("batches-then-single", false, 1);
    let (mut client, _) = connect(&rig.handle, &rig.viewer);
    send_batch(&mut client, &batch(1, items(2, (8, 6), 2)));
    let transcript = collect_batch(&mut client, 1, |_, _| {});
    assert_all_pictures(&transcript, 1, 2);

    send(
        &mut client,
        &render(
            2,
            scene(8, 6),
            (0, 2),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let single = collect(&mut client, (8, 6), |_, _| {});

    assert!(
        single.error.is_none(),
        "the single request must not fail: {:?}",
        single.error
    );
    let done = single.done.expect("the single request ends with DONE");
    assert!(!done.cancelled && done.request_id == 2);
}

/// A cancelled batch ends `cancelled`, nothing of it follows its `BATCH_DONE`, and the connection
/// still serves the next batch.
#[test]
fn a_cancelled_batch_ends_cancelled_and_no_picture_follows_it() {
    let rig = rig("batches-cancel", true, 1);
    let (mut client, credits) = connect(&rig.handle, &rig.viewer);
    assert!(credits >= 8, "the grant ({credits}) must fit the batch");

    // Big enough to still be running when the first event arrives.
    send_batch(&mut client, &batch(1, items(8, (64, 48), 600)));
    let mut cancelled = false;
    let transcript = collect_batch(&mut client, 1, |client, event| {
        let alive = matches!(
            event,
            StreamEvent::BatchItemDone(_)
                | StreamEvent::BatchItemProgress(_)
                | StreamEvent::Progress(_)
        );
        if alive && !cancelled {
            cancelled = true;
            send_cancel(client, 1);
        }
    });
    let done = transcript.batch_done.expect("the batch ends");
    assert!(done.cancelled, "the batch must end cancelled");
    assert!(transcript.done.len() < 8, "not every picture was made");

    // Any picture of batch 1 after its BATCH_DONE would fail this collection (other batch id),
    // and the second batch must come out whole and equal to a direct render.
    let second_request = batch(2, items(4, (8, 6), 2));
    let reference = reference_pngs(&second_request);
    send_batch(&mut client, &second_request);
    let second = collect_batch(&mut client, 2, |_, _| {});
    assert_all_pictures(&second, 2, 4);
    assert!(
        second.done == reference,
        "the second batch is rendered whole"
    );
}

/// A joined worker that takes a batch request and dies hands its pictures to the own lane: every
/// item is answered, none fails.
#[test]
fn a_dying_worker_hands_its_pictures_to_the_own_lane() {
    let rig = rig("batches-dying", true, 0);
    let renders = Arc::new(AtomicU32::new(0));
    spawn_dying_batch_worker(
        (rig.handle.worker_addr.unwrap(), &rig.worker),
        cpu_capability(),
        8,
        &renders,
    );
    wait_for_batch_workers(&rig.handle, 1);

    let (mut client, credits) = connect(&rig.handle, &rig.viewer);
    let count = credits.min(24);
    assert!(count >= 4, "the grant ({credits}) must fit a real batch");
    let request = batch(1, items(count, (8, 6), 2));
    let reference = reference_pngs(&request);
    send_batch(&mut client, &request);
    // The dying lane must take a request, or the test proves nothing about the hand-over.
    assert!(
        wait_for(WAIT, || renders.load(Ordering::SeqCst) >= 1),
        "the dying worker never got a batch request (the own lane took every item)"
    );
    let transcript = collect_batch(&mut client, 1, |_, _| {});

    assert_all_pictures(&transcript, 1, count);
    assert!(
        transcript.done == reference,
        "every picture the dying worker's items became is the direct worker's"
    );
}

/// Two viewers with two certificates share the lanes: each gets exactly its own batch's pictures
/// (different sizes and sample counts, so a picture sent to the wrong viewer cannot match), each
/// equal to what a direct worker makes.
#[test]
fn two_viewers_with_two_certificates_each_get_their_own_pictures() {
    let rig = rig("batches-two-viewers", true, 1);
    let second_viewer = rig.handle.bundle("laptop2", PeerRole::Viewer);
    let requests = [
        batch(1, items(4, (16, 12), 6)),
        batch(2, items(3, (12, 9), 4)),
    ];
    let references = [reference_pngs(&requests[0]), reference_pngs(&requests[1])];
    // Every viewer's reader runs before any is joined, so the batches overlap.
    let mut readers = Vec::new();
    for (request, bundle) in requests.iter().zip([&rig.viewer, &second_viewer]) {
        let (mut client, credits) = connect(&rig.handle, bundle);
        let count = u16::try_from(request.items.len()).unwrap();
        assert!(credits >= count, "the grant ({credits}) must fit the batch");
        send_batch(&mut client, request);
        let request_id = request.request_id;
        readers.push(
            spawn_named("test-batch-viewer", move || {
                collect_batch(&mut client, request_id, |_, _| {})
            })
            .expect("the viewer thread starts"),
        );
    }

    for ((reader, request), reference) in readers.into_iter().zip(&requests).zip(&references) {
        let transcript = reader.join().unwrap();
        let count = u16::try_from(request.items.len()).unwrap();
        assert_all_pictures(&transcript, request.request_id, count);
        assert!(
            &transcript.done == reference,
            "viewer {}: the pictures differ from the direct worker's",
            request.request_id
        );
    }
}

/// A long batch's viewer sees a heartbeat total that grows. The batch is far longer than the
/// 2 s silence the heartbeat needs; the test cancels it as soon as the total has grown (so it
/// never waits for the batch to finish) and fails if the batch ends before that.
#[test]
fn a_long_batch_keeps_the_viewer_informed_with_a_growing_heartbeat_total() {
    let rig = rig("batches-heartbeat", true, 1);
    let (mut client, credits) = connect(&rig.handle, &rig.viewer);
    assert!(credits >= 8, "the grant ({credits}) must fit the batch");
    send_batch(&mut client, &batch(1, items(8, (96, 72), 3000)));

    let mut beats: Vec<u32> = Vec::new();
    let mut cancelled = false;
    let transcript =
        collect_batch_within(&mut client, 1, Duration::from_secs(120), |client, event| {
            if let StreamEvent::Progress(progress) = event {
                beats.push(progress.samples_done);
            }
            let grew = beats.len() >= 2 && beats.last() > beats.first();
            if grew && !cancelled {
                cancelled = true;
                send_cancel(client, 1);
            }
        });

    assert!(
        cancelled,
        "the batch ended before its heartbeat total grew: {:?}",
        transcript.heartbeats
    );
    assert!(
        transcript.heartbeats.windows(2).all(|w| w[0] <= w[1]),
        "the heartbeat total fell: {:?}",
        transcript.heartbeats
    );
    assert!(transcript.batch_done.expect("the batch ends").cancelled);
}

/// Two viewers with two certificates wait for items a fake lane holds while it reports a growing
/// total: each viewer sees its heartbeat total grow from the first beat to the last, and then gets
/// its own pictures. The lane answers only once both viewers saw the growth.
///
/// Fails when a lane's `PROGRESS` does not reach the heartbeat total (it stays the same), or when
/// only one of the two viewers is told about it.
#[test]
fn each_viewer_sees_its_heartbeat_total_grow_while_a_gated_lane_holds_the_items() {
    let rig = rig("batches-gated-heartbeat", false, 0);
    let released = Arc::new(AtomicU32::new(0));
    spawn_beating_batch_worker(
        (rig.handle.worker_addr.unwrap(), &rig.worker),
        8,
        &released,
        2,
    );
    wait_for_batch_workers(&rig.handle, 1);
    let second_viewer = rig.handle.bundle("laptop2", PeerRole::Viewer);

    let mut readers = Vec::new();
    for (request_id, bundle) in [(1, &rig.viewer), (2, &second_viewer)] {
        let (mut client, credits) = connect(&rig.handle, bundle);
        assert!(credits >= 2, "the grant ({credits}) must fit the batch");
        send_batch(&mut client, &batch(request_id, items(2, (8, 6), 2)));
        let released = Arc::clone(&released);
        readers.push(
            spawn_named("test-beat-viewer", move || {
                let mut beats: Vec<u32> = Vec::new();
                let mut told = false;
                let limit = Duration::from_secs(120);
                collect_batch_within(&mut client, request_id, limit, |_, event| {
                    if let StreamEvent::Progress(progress) = event {
                        beats.push(progress.samples_done);
                    }
                    if !told && beats.len() >= 2 && beats.last() > beats.first() {
                        told = true;
                        released.fetch_add(1, Ordering::SeqCst);
                    }
                })
            })
            .expect("the viewer thread starts"),
        );
    }

    for (request_id, reader) in (1..).zip(readers) {
        let transcript = reader.join().unwrap();
        assert!(
            transcript.heartbeats.len() >= 2
                && transcript.heartbeats.last() > transcript.heartbeats.first(),
            "viewer {request_id}: the heartbeat total did not grow: {:?}",
            transcript.heartbeats
        );
        assert_all_pictures(&transcript, request_id, 2);
    }
}

/// A routed batch session is a listed render from the admission of its batch until its
/// `BATCH_DONE`, and is not listed through the idle linger that follows. The `PONG` is the
/// ordering: the session answers it from its linger, after it handled the `BATCH_DONE`, so the
/// listing must already be gone when it arrives, with the connection still up. Fails if the
/// routed session lists nothing, or holds the listing for the whole session.
#[test]
fn a_routed_batch_is_listed_until_its_batch_done_and_not_during_the_linger() {
    use pleochroma_net::admin::status::RenderKind;
    let rig = rig("batches-listing", true, 0);
    let listed = || {
        rig.handle
            .live
            .renders()
            .snapshot()
            .iter()
            .map(|render| render.kind)
            .collect::<Vec<_>>()
    };
    assert!(listed().is_empty(), "nothing is listed before the batch");

    let (mut client, credits) = connect(&rig.handle, &rig.viewer);
    assert!(credits >= 2, "the grant ({credits}) must fit the batch");
    send_batch(&mut client, &batch(1, items(2, (8, 6), 2)));
    let mut seen_while_running = None;
    let transcript = collect_batch(&mut client, 1, |_, _| {
        seen_while_running.get_or_insert_with(&listed);
    });
    assert_all_pictures(&transcript, 1, 2);
    assert_eq!(
        seen_while_running,
        Some(vec![RenderKind::Batch]),
        "the batch is one listed render while it runs"
    );

    send(&mut client, &ClientMessage::Ping { nonce: 309 });
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    assert_eq!(event, StreamEvent::Pong { nonce: 309 });
    assert!(
        listed().is_empty(),
        "the idle linger is not a running render"
    );
}

/// A coordinator routes batches only when it has a machine: with neither an own lane nor a
/// worker port it has no router, and an own lane gives it one.
#[test]
fn a_router_needs_a_machine() {
    let setup = Arc::new(BatchSetup::default());
    let bare = Coordinator::new(None, None, 0, 1 << 30)
        .with_batches(&setup)
        .expect("a coordinator without a machine has nothing to start");
    assert!(bare.batches().is_none(), "no machine: no router");

    let own = OwnLaneSetup {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 2,
        compute_mode: ComputeMode::OnlyCpu,
    };
    let with_own = Coordinator::new(None, Some(own), 0, 1 << 30)
        .with_batches(&setup)
        .expect("the router's manager thread starts");
    let router = with_own.batches().expect("an own lane makes a router");
    router.stop();
}

/// The routed batch session lingers as long as the own lane's batch setup says, not a
/// constant. Fails if the router returns the default regardless of the setup.
#[test]
fn the_router_passes_the_setups_linger_to_its_batch_sessions() {
    let setup = Arc::new(BatchSetup::default().with_linger(std::time::Duration::from_millis(7)));
    let own = OwnLaneSetup {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 2,
        compute_mode: ComputeMode::OnlyCpu,
    };
    let coordinator = Coordinator::new(None, Some(own), 0, 1 << 30)
        .with_batches(&setup)
        .expect("the router's manager thread starts");
    let router = coordinator.batches().expect("an own lane makes a router");
    assert_eq!(router.linger(), std::time::Duration::from_millis(7));
    router.stop();
}
