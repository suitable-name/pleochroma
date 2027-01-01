//! What viewers do to a running job, end to end over real TLS on loopback: hanging up and
//! cancelling in each phase (running, waiting for a worker), an HDR map that never comes, and
//! bad, late or differently encoded `CONTRIBUTION`s. Every wait is on a count or a gate, never on
//! a pause.

use super::{
    batch_support::{
        assert_all_pictures, batch, collect_batch, connect, items, rig, send_batch,
        wait_for_batch_workers,
    },
    fake_workers::{HdrServing, Serving, spawn_hdr_worker, spawn_serving_worker},
    fixtures::{bundles, coordinator},
    support::{
        Deadline, ViewerStream, close, collect, read_event, render, send, spawn_worker, viewer,
    },
};
use crate::{
    coordinator::JobConfig,
    render_core::trace_samples,
    stream_emit::{FinalEncoder, Tonemap},
    test_support::{
        ServerFixture, WAIT, hdr_scene, scene,
        server::{fan_out_config, wait_for},
        unique_hdr,
    },
};
use glam::Vec3;
use pleochroma::{color::ColorSpace, renderer::tonemap::tonemap_accumulation};
use pleochroma_net::{
    SceneState, display,
    messages::{
        Cancel, ClientMessage, DisplayEncoding, FinalImageRequest, FinalOutput, PayloadEncoding,
        PeerRole, RequestIntent, StreamEvent, TransferMode, WireColorSpace, error_codes,
    },
    radiance::PayloadEncoder,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};

/// The picture of the contribution tests: its size, first sample, samples and the tail the
/// viewer traces itself.
const SIZE: (u32, u32) = (9, 7);
const FIRST: u32 = 5;
const TOTAL: u32 = 4;
const VIEWER_TAIL: u32 = 2;

/// A `FinalImageRequest` message for `image` over `samples` samples from `first`, of which the
/// viewer keeps `viewer_samples`.
fn final_request(
    request_id: u32,
    image: &SceneState,
    (first_sample, samples, viewer_samples): (u32, u32, u32),
) -> ClientMessage {
    ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
        request_id,
        scene: image.clone(),
        first_sample,
        samples,
        width: image.width,
        height: image.height,
        color_space: WireColorSpace::Srgb,
        output: FinalOutput::PngRgba8,
        viewer_samples,
    }))
}

/// Whether every worker of `registry` is registered and idle, `count` of them, and no job holds
/// memory of the coordinator's budget.
fn all_returned(handle: &ServerFixture, count: u32) -> bool {
    let registry = handle.registry.as_ref().unwrap();
    registry.capacity().workers == count
        && registry.workers().iter().all(|(_, idle)| *idle)
        && handle.coordinator.as_ref().unwrap().budget().in_use() == 0
}

/// Waits for the image job's first completed samples.
fn read_until_progress(client: &mut ViewerStream) {
    let mut deadline = Deadline::standard();
    loop {
        let (event, _) = read_event(client, &mut deadline, || {
            "no progress with samples".to_owned()
        });
        match event {
            StreamEvent::Progress(p) if p.samples_done > 0 => return,
            StreamEvent::Done(_) | StreamEvent::BatchDone(_) | StreamEvent::Error(_) => {
                panic!("the request ended before it made progress: {event:?}")
            }
            _ => {}
        }
    }
}

/// Sends `PING { nonce }` and reads until its `PONG`; nothing but a capability change may come
/// before it (proof that the connection is in sync after what went before).
fn expect_pong(client: &mut ViewerStream, nonce: u64) {
    send(client, &ClientMessage::Ping { nonce });
    loop {
        match pleochroma_net::messages::read_stream_event(client)
            .unwrap()
            .0
        {
            StreamEvent::Pong { nonce: answered } => {
                assert_eq!(answered, nonce);
                return;
            }
            StreamEvent::CapabilityChanged { .. } => {}
            other => panic!("nothing but the PONG may follow, got {other:?}"),
        }
    }
}

/// A viewer that hangs up during a final-image job: the workers and the memory it held go back
/// (idle, budget at 0) and the next viewer's picture is served by them.
///
/// Fails when a final-image job whose viewer is gone keeps its lanes or its reservation.
#[test]
fn a_viewer_that_hangs_up_during_a_final_image_job_returns_the_workers() {
    let handle = coordinator("viewers-hangup-final");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &final_request(30, &scene(32, 32), (0, 60_000, 0)),
    );
    read_until_progress(&mut client);
    drop(client);
    assert!(
        wait_for(WAIT, || all_returned(&handle, 2)),
        "both workers are idle again and the budget is empty"
    );

    let (_, mut next) = viewer(handle.viewer_addr, &viewer_bundle);
    send(&mut next, &final_request(31, &scene(4, 4), (0, 2, 0)));
    let transcript = collect(&mut next, (4, 4), |_, _| {});
    transcript.assert_final_image_sequence();
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 2);
}

/// The same for a batch: the viewer that hangs up mid-batch gives its worker back, and the next
/// viewer's batch is answered with every picture.
///
/// Fails when a batch whose viewer is gone keeps its worker busy.
#[test]
fn a_viewer_that_hangs_up_during_a_batch_returns_the_worker() {
    use crate::test_support::trace::observed::Event;

    let rig = rig("viewers-hangup-batch", false, 0);
    let (tx, rx) = mpsc::channel();
    let (_, ended) = super::support::spawn_observed(&rig.handle, &rig.worker, true, Some(tx));
    wait_for_batch_workers(&rig.handle, 1);
    let (mut client, _) = connect(&rig.handle, &rig.viewer);
    send_batch(&mut client, &batch(40, items(1, (4, 4), 6)));
    // BATCH_ITEM_PROGRESS is sent only after tracing. Stop the actual worker
    // inside its CPU pipeline and observe cancellation before it can finish.
    let Event::Batch { cancel, resume } = rx.recv_timeout(WAIT).expect("worker received the batch")
    else {
        panic!("expected a batch item");
    };
    drop(rx);
    assert!(!cancel.load(Ordering::Acquire));
    let registry = rig.handle.registry.as_ref().unwrap();
    assert!(matches!(registry.workers().as_slice(), [(_, false)]));
    drop(client);
    assert!(
        wait_for(WAIT, || cancel.load(Ordering::Acquire)),
        "hangup reached the worker"
    );
    resume.send(()).unwrap();
    assert!(
        wait_for(WAIT, || all_returned(&rig.handle, 1)),
        "the worker is idle again and the budget is empty"
    );

    let (mut next, _) = connect(&rig.handle, &rig.viewer);
    send_batch(&mut next, &batch(41, items(1, (4, 4), 6)));
    let transcript = collect_batch(&mut next, 41, |_, _| {});
    assert_all_pictures(&transcript, 41, 1);
    assert!(
        !ended.load(Ordering::SeqCst),
        "the joined worker stayed connected"
    );
}

/// A `CANCEL` of a `LiveProgressive` job: `DONE { cancelled }` for that request and the workers
/// go back idle with the budget empty.
///
/// Fails when the live-progressive phase ignores the cancel or leaves a lane behind.
#[test]
fn a_cancel_of_a_live_progressive_job_ends_it_cancelled() {
    let handle = coordinator("viewers-cancel-live");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &render(
            50,
            scene(32, 32),
            (0, 60_000),
            TransferMode::LiveProgressive,
            RequestIntent::Batch,
        ),
    );
    let mut cancel_sent = false;
    let transcript = collect(&mut client, (32, 32), |client, samples_done| {
        if !cancel_sent && samples_done > 0 {
            send(client, &ClientMessage::Cancel(Cancel { request_id: 50 }));
            cancel_sent = true;
        }
    });
    assert!(cancel_sent, "the job made progress before the cancel");
    let done = transcript.done.expect("DONE after CANCEL");
    assert!(done.cancelled && done.request_id == 50);
    assert!(wait_for(WAIT, || all_returned(&handle, 2)));
}

/// Cancel while the request waits for its viewer's FIFO turn (the same certificate holds the
/// only worker with a gated job): see [`cancelled_while_waiting`].
#[test]
fn a_request_waiting_for_its_fifo_turn_ends_cancelled_on_cancel() {
    cancelled_while_waiting("viewers-cancel-fifo", false);
}

/// Cancel while the request waits for a worker (another certificate holds the only worker with
/// a gated job): see [`cancelled_while_waiting`].
#[test]
fn a_request_waiting_for_a_worker_ends_cancelled_on_cancel() {
    cancelled_while_waiting("viewers-cancel-worker", true);
}

/// A request that waits (for its viewer's FIFO turn, or with `own_certificate` for a worker
/// held by another viewer's gated job) is cancelled only after the test has seen it wait: in
/// the FIFO case the viewer queues hold two jobs (`Coordinator::queued_jobs`, the holder and
/// request 61); in the worker case one request is parked in the first-come-first-served wait
/// (`Coordinator::jobs_waiting_for_workers`). It then ends `DONE { cancelled }` on `CANCEL` without ever
/// reaching the worker; the holder's job then finishes normally. The cancel is the emitter's
/// flag, which wakes the wait (`producer.rs::run`: `admit` / `acquire_lanes` return empty and
/// `failed_or_stopped` answers cancelled; `ProducerSink::finish` keeps a raised flag as a plain
/// cancel).
///
/// Fails when a waiting request ignores its cancel (it would sit in the queue until the holder
/// ended) or when the cancelled request is served by the worker after all.
fn cancelled_while_waiting(label: &str, own_certificate: bool) {
    let handle = coordinator(label);
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let waiter_bundle = if own_certificate {
        handle.bundle("waiting-viewer", PeerRole::Viewer)
    } else {
        viewer_bundle.clone()
    };
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let (arrived, release) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let serving = Serving {
        arrivals: Arc::clone(&arrived),
        hold_until: Some((Arc::clone(&release), 1)),
        ..Serving::plain()
    };
    let answered = Arc::clone(&serving.answered);
    spawn_serving_worker((handle.worker_addr.unwrap(), &worker_bundle), serving);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let image = scene(8, 6);
    let batch_request = |id| {
        render(
            id,
            image.clone(),
            (0, 4),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        )
    };
    let (_, mut holder) = viewer(handle.viewer_addr, &viewer_bundle);
    send(&mut holder, &batch_request(60));
    assert!(
        wait_for(WAIT, || arrived.load(Ordering::SeqCst) == 1),
        "the first job holds the worker"
    );

    let (_, mut waiting) = viewer(handle.viewer_addr, &waiter_bundle);
    send(&mut waiting, &batch_request(61));
    // The cancel goes out only once the request is parked in the wait under test, so a cancel
    // handled before admission cannot pass for it.
    let coordinator = Arc::clone(handle.coordinator.as_ref().unwrap());
    if own_certificate {
        assert!(
            wait_for(WAIT, || coordinator.jobs_waiting_for_workers() == 1),
            "request 61 is parked in the wait for an idle worker"
        );
    } else {
        assert!(
            wait_for(WAIT, || coordinator.queued_jobs() == 2),
            "request 61 is queued behind the holder in its viewer's FIFO"
        );
    }
    send(
        &mut waiting,
        &ClientMessage::Cancel(Cancel { request_id: 61 }),
    );
    let transcript = collect(&mut waiting, (8, 6), |_, _| {});
    let done = transcript.done.expect("DONE after CANCEL");
    assert!(done.cancelled && done.request_id == 61);
    assert_eq!(
        arrived.load(Ordering::SeqCst),
        1,
        "it never reached the worker"
    );

    release.fetch_add(1, Ordering::SeqCst);
    let transcript = collect(&mut holder, (8, 6), |_, _| {});
    let done = transcript.done.expect("the holder's job finishes");
    assert_eq!(
        (done.request_id, done.stats.samples_done, done.cancelled),
        (60, 4, false)
    );
    assert!(close(&transcript.sum, &trace_samples(&image, 0, 4, 2)));
    assert_eq!(answered.load(Ordering::SeqCst), 1);
}

/// A viewer that never sends the HDR map it was asked for: the coordinator's wait for it (set to
/// one second on the asset cache) ends the job with `ASSET_FAILED` naming the missing map, and
/// the connection stays usable.
///
/// Fails when the wait is not bounded by the cache's setting, when the job ends with another
/// code, or when the connection is dropped with it.
#[test]
fn a_viewer_that_never_sends_the_map_gets_asset_failed() {
    let handle = coordinator("viewers-asset-timeout");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_hdr_worker(
        (handle.worker_addr.unwrap(), &worker_bundle),
        HdrServing::plain(),
    );
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 1));
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .assets()
        .expect("an HDR-capable coordinator has an asset cache")
        .set_asset_wait(Duration::from_secs(1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let bytes = unique_hdr(32, 16);
    let image = hdr_scene(&bytes, (32, 16), (8, 6));
    send(
        &mut client,
        &render(
            1,
            image,
            (0, 4),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let mut asks = 0;
    let mut deadline = Deadline::standard();
    let error = loop {
        let (event, _) = read_event(&mut client, &mut deadline, || {
            format!("{asks} asks, no error")
        });
        match event {
            StreamEvent::NeedAsset { .. } => asks += 1,
            StreamEvent::Error(error) => break error,
            StreamEvent::Done(done) => panic!("the job cannot finish without its map: {done:?}"),
            _ => {}
        }
    };
    assert_eq!(asks, 1, "asked once, never answered");
    assert_eq!(error.code, error_codes::ASSET_FAILED, "{}", error.message);
    assert!(error.message.contains("did not send"), "{}", error.message);
    expect_pong(&mut client, 5);
}

/// A coordinator that reclaims a missing contribution after `wait`, one real worker joined and a
/// viewer connected.
fn contribution_rig(label: &str, wait: Duration) -> (ServerFixture, ViewerStream) {
    let handle = coordinator(label);
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            contribution_wait: wait,
            ..fan_out_config()
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    let (_, client) = viewer(handle.viewer_addr, &viewer_bundle);
    (handle, client)
}

/// The picture the server's share and the viewer's tail make together, as the job sums them.
fn expected_picture(image: &SceneState) -> Vec<u8> {
    let server = TOTAL - VIEWER_TAIL;
    let mut sum = trace_samples(image, FIRST, server, 2);
    for (s, v) in sum
        .iter_mut()
        .zip(&trace_samples(image, FIRST + server, VIEWER_TAIL, 2))
    {
        *s += *v;
    }
    tonemap_accumulation(
        SIZE.0,
        SIZE.1,
        TOTAL,
        &sum,
        pleochroma::color::ColorSpace::Srgb,
    )
}

/// Reads the picture request's events and returns its `DONE` and decoded picture.
fn finish_picture(client: &mut ViewerStream) -> (pleochroma_net::messages::Done, Vec<u8>) {
    let transcript = collect(client, SIZE, |_, _| {});
    transcript.assert_final_image_sequence();
    let done = transcript.done.expect("DONE after FINAL_IMAGE");
    let (_, png) = transcript.final_image.expect("one FINAL_IMAGE");
    let pixels = display::decode_rgba8_cow(DisplayEncoding::Png, SIZE.0, SIZE.1, &png)
        .unwrap()
        .to_vec();
    (done, pixels)
}

/// A contribution that names the wrong range is invalid: the job does not wait for another
/// (its wait is an hour), reclaims the tail and reports it, and the picture is the one a
/// correct contribution would have made from the same samples.
///
/// Fails when an invalid contribution is merged, waited out or ends the job with an error.
#[test]
fn an_invalid_contribution_is_reclaimed_at_once() {
    let (_handle, mut client) =
        contribution_rig("viewers-bad-contribution", Duration::from_secs(3600));
    let image = scene(SIZE.0, SIZE.1);
    send(
        &mut client,
        &final_request(70, &image, (FIRST, TOTAL, VIEWER_TAIL)),
    );
    let tail = trace_samples(&image, FIRST + TOTAL - VIEWER_TAIL, VIEWER_TAIL, 2);
    let mut encoder = PayloadEncoder::new(PayloadEncoding::Raw);
    pleochroma_net::client::send_contribution(
        &mut client,
        70,
        (FIRST + TOTAL - VIEWER_TAIL + 1, VIEWER_TAIL),
        SIZE.0,
        SIZE.1,
        &tail,
        &mut encoder,
    )
    .unwrap();
    let (done, pixels) = finish_picture(&mut client);
    assert!(!done.cancelled && done.request_id == 70);
    assert_eq!(
        done.stats.reclaimed_samples, VIEWER_TAIL,
        "the tail was traced server-side"
    );
    assert_eq!(pixels, expected_picture(&image));
    expect_pong(&mut client, 6);
}

/// A `CANCEL` while the finished server lanes wait for the viewer's share (the merge is not
/// complete yet): the job ends `DONE { cancelled: true }` at once instead of waiting out the
/// contribution (an hour here), no `FINAL_IMAGE` is written, the memory budget and the worker
/// are freed, and the connection answers the next `PING`.
///
/// Fails when `coordinator/job/finish.rs::finish_complete` stops handing `sink.is_cancelled()` to
/// `await_until` (or drops its `Awaited::Cancelled` arm): the job then waits for the contribution
/// and the test's deadline passes.
#[test]
fn a_cancel_while_the_merge_waits_for_the_viewers_share_ends_cancelled_and_frees_everything() {
    let handle = coordinator("viewers-cancel-merge");
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            contribution_wait: Duration::from_secs(3600),
            ..fan_out_config()
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let serving = Serving::plain();
    let answered = Arc::clone(&serving.answered);
    spawn_serving_worker((handle.worker_addr.unwrap(), &worker_bundle), serving);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(SIZE.0, SIZE.1);
    send(
        &mut client,
        &final_request(73, &image, (FIRST, TOTAL, VIEWER_TAIL)),
    );
    // The server's share is answered and its lane released: the job now waits for the viewer.
    assert!(
        wait_for(WAIT, || answered.load(Ordering::SeqCst) >= 1
            && registry.workers().iter().all(|(_, idle)| *idle)),
        "the server's share was rendered"
    );
    send(
        &mut client,
        &ClientMessage::Cancel(Cancel { request_id: 73 }),
    );

    let mut deadline = Deadline::standard();
    let done = loop {
        let (event, _) = read_event(&mut client, &mut deadline, || {
            "waiting for the end of the cancelled job".to_owned()
        });
        match event {
            StreamEvent::Done(done) => break done,
            StreamEvent::FinalImage(_) => panic!("a picture was written for a cancelled job"),
            StreamEvent::Error(error) => panic!("unexpected error: {}", error.message),
            _ => {}
        }
    };
    assert!(done.cancelled && done.request_id == 73, "{done:?}");
    assert!(
        wait_for(WAIT, || all_returned(&handle, 1)),
        "the worker and the budget are freed"
    );
    expect_pong(&mut client, 8);
}

#[derive(Debug, Clone, Copy)]
enum HoldAt {
    Conversion,
    Png,
}

#[derive(Debug)]
struct HeldConversion {
    stage: HoldAt,
    entered: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl HeldConversion {
    fn hold(&self) {
        self.entered.lock().unwrap().send(()).unwrap();
        self.release
            .lock()
            .unwrap()
            .recv_timeout(WAIT)
            .expect("encoder released");
    }
}

impl FinalEncoder for HeldConversion {
    fn rgba8(
        &self,
        size: (u32, u32),
        samples: u32,
        sum: &[Vec3],
        color_space: ColorSpace,
    ) -> Vec<u8> {
        if matches!(self.stage, HoldAt::Conversion) {
            self.hold();
        }
        Tonemap.rgba8(size, samples, sum, color_space)
    }

    fn png(&self, size: (u32, u32), rgba: &[u8]) -> Result<Vec<u8>, display::DisplayError> {
        let png = Tonemap.png(size, rgba)?;
        if matches!(self.stage, HoldAt::Png) {
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            self.hold();
        }
        Ok(png)
    }
}

#[test]
fn a_cancel_during_the_final_conversion_ends_cancelled_and_writes_no_picture() {
    cancel_during_encoding("viewers-cancel-convert", HoldAt::Conversion);
}

/// A gate checked before PNG compression misses this CANCEL and sends the picture.
#[test]
fn a_cancel_during_png_encoding_ends_cancelled_and_writes_no_picture() {
    cancel_during_encoding("viewers-cancel-png", HoldAt::Png);
}

fn cancel_during_encoding(label: &str, stage: HoldAt) {
    let handle = coordinator(label);
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(fan_out_config());
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_final_encoder(Arc::new(HeldConversion {
            stage,
            entered: Mutex::new(entered_tx),
            release: Mutex::new(release_rx),
        }));
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &final_request(74, &scene(SIZE.0, SIZE.1), (FIRST, TOTAL, 0)),
    );
    assert!(
        entered_rx.recv_timeout(WAIT).is_ok(),
        "the job reached {stage:?}"
    );
    send(
        &mut client,
        &ClientMessage::Cancel(Cancel { request_id: 74 }),
    );
    release_tx.send(()).unwrap();

    let mut deadline = Deadline::standard();
    let done = loop {
        let (event, _) = read_event(&mut client, &mut deadline, || {
            "waiting for the end of the cancelled job".to_owned()
        });
        match event {
            StreamEvent::Done(done) => break done,
            StreamEvent::FinalImage(_) => panic!("a picture was written for a cancelled job"),
            StreamEvent::Error(error) => panic!("unexpected error: {}", error.message),
            _ => {}
        }
    };
    assert!(done.cancelled && done.request_id == 74, "{done:?}");
    assert!(
        wait_for(WAIT, || all_returned(&handle, 1)),
        "the worker and the budget are freed"
    );
    expect_pong(&mut client, 9);
}

/// A contribution that arrives after its range was reclaimed (and the job ended) is read and
/// dropped: the connection stays in sync and the next request is served.
///
/// Fails when the stray payload desynchronizes the connection or is answered with an error.
#[test]
fn a_contribution_after_the_done_is_discarded_and_the_connection_stays_in_sync() {
    let (_handle, mut client) =
        contribution_rig("viewers-late-contribution", Duration::from_millis(200));
    let image = scene(SIZE.0, SIZE.1);
    send(
        &mut client,
        &final_request(71, &image, (FIRST, TOTAL, VIEWER_TAIL)),
    );
    let (done, pixels) = finish_picture(&mut client);
    assert_eq!(
        done.stats.reclaimed_samples, VIEWER_TAIL,
        "nothing arrived in time"
    );
    assert_eq!(pixels, expected_picture(&image));

    let tail = trace_samples(&image, FIRST + TOTAL - VIEWER_TAIL, VIEWER_TAIL, 2);
    let mut encoder = PayloadEncoder::new(PayloadEncoding::Raw);
    pleochroma_net::client::send_contribution(
        &mut client,
        71,
        (FIRST + TOTAL - VIEWER_TAIL, VIEWER_TAIL),
        SIZE.0,
        SIZE.1,
        &tail,
        &mut encoder,
    )
    .unwrap();
    expect_pong(&mut client, 7);
    send(&mut client, &final_request(72, &image, (FIRST, 2, 0)));
    let transcript = collect(&mut client, SIZE, |_, _| {});
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 2);
}

/// The viewer's contribution in every encoding this build supports (raw and the compressed
/// ones) merges into the very same picture.
///
/// Fails when a decoder of one encoding changes a sample or a codec is not accepted.
#[test]
fn every_supported_contribution_encoding_makes_the_same_picture() {
    let (_handle, mut client) = contribution_rig("viewers-encodings", Duration::from_secs(3600));
    let image = scene(SIZE.0, SIZE.1);
    let tail = trace_samples(&image, FIRST + TOTAL - VIEWER_TAIL, VIEWER_TAIL, 2);
    let expected = expected_picture(&image);
    let encodings = [
        PayloadEncoding::Raw,
        PayloadEncoding::DEFAULT_ZSTD,
        PayloadEncoding::ShuffleLz4,
    ];
    let mut used = 0;
    for (id, encoding) in (80..).zip(encodings.into_iter().filter(|e| e.is_supported())) {
        send(
            &mut client,
            &final_request(id, &image, (FIRST, TOTAL, VIEWER_TAIL)),
        );
        let mut encoder = PayloadEncoder::new(encoding);
        pleochroma_net::client::send_contribution(
            &mut client,
            id,
            (FIRST + TOTAL - VIEWER_TAIL, VIEWER_TAIL),
            SIZE.0,
            SIZE.1,
            &tail,
            &mut encoder,
        )
        .unwrap();
        let (done, pixels) = finish_picture(&mut client);
        assert_eq!(
            done.stats.reclaimed_samples, 0,
            "{encoding:?} arrived in time"
        );
        assert_eq!(pixels, expected, "{encoding:?} changed the picture");
        used += 1;
    }
    assert!(used >= 1, "raw is always supported");
}

/// Two viewers with two certificates run fan-out jobs on the same two workers at once, with
/// different scenes: each gets exactly its own picture and its own ids.
///
/// Fails when events or samples of one viewer's job reach the other, or one waits for ever.
#[test]
fn two_certificates_with_fan_out_jobs_each_get_their_own_picture() {
    let handle = coordinator("viewers-two-certificates");
    let (first_bundle, worker_bundle) = bundles(&handle);
    let second_bundle = handle.bundle("second-viewer", PeerRole::Viewer);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    for _ in 0..2 {
        spawn_serving_worker((worker_addr, &worker_bundle), Serving::plain());
    }
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut first) = viewer(handle.viewer_addr, &first_bundle);
    let (_, mut second) = viewer(handle.viewer_addr, &second_bundle);
    let (one, other) = (
        scene(8, 6),
        SceneState {
            yaw: 0.9,
            ..scene(8, 6)
        },
    );
    let request = |id, image: &SceneState| {
        render(
            id,
            image.clone(),
            (0, 6),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        )
    };
    send(&mut first, &request(91, &one));
    send(&mut second, &request(92, &other));
    let (a, b) = (
        collect(&mut first, (8, 6), |_, _| {}),
        collect(&mut second, (8, 6), |_, _| {}),
    );
    let (done_a, done_b) = (a.done.expect("DONE"), b.done.expect("DONE"));
    assert_eq!((done_a.request_id, done_a.stats.samples_done), (91, 6));
    assert_eq!((done_b.request_id, done_b.stats.samples_done), (92, 6));
    assert!(close(&a.sum, &trace_samples(&one, 0, 6, 2)));
    assert!(close(&b.sum, &trace_samples(&other, 0, 6, 2)));
    assert!(!close(&a.sum, &b.sum), "the two scenes differ");
}
