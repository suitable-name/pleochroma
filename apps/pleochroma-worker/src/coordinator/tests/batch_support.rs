//! Helpers for the batch router's end-to-end tests: a coordinator rig with joined workers, batch
//! builders, a reader that collects one batch's events, and the in-process reference pictures.

use super::support::{Deadline, ViewerStream, read_event, send, spawn_worker, viewer};
use crate::{
    cli::ComputeMode,
    coordinator::LivenessConfig,
    serve::{
        BatchPipeline, Pipeline, PipelineEnv, QueuedBatch, ServeHandle, stream_hub::BatchSetup,
    },
    test_support::{ServerFixture, WAIT, scene, server::wait_for},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::{
    SceneState,
    messages::{
        BatchDone, BatchItem, BatchRenderRequest, BatchReply, Cancel, ClientMessage, PeerRole,
        StreamEvent, ZoningPayload,
    },
};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

/// A running coordinator and the bundles of its viewers and workers.
pub struct Rig {
    /// The coordinator and its folder; dropping it shuts the coordinator down and removes the
    /// folder (the joined workers' connections end with it).
    pub handle: ServerFixture,
    /// A viewer bundle.
    pub viewer: PathBuf,
    /// A worker bundle.
    pub worker: PathBuf,
}

/// Starts a coordinator (with `own_lane`: its own CPU lane) and joins `workers` real CPU workers;
/// returns once each of them is registered with batch credits.
#[must_use]
pub fn rig(label: &str, own_lane: bool, workers: usize) -> Rig {
    let handle = ServerFixture::coordinator_with(label, LivenessConfig::default(), |args| {
        if own_lane {
            args.render = true;
            args.compute_mode = ComputeMode::OnlyCpu;
        }
    });
    let viewer = handle.bundle("laptop", PeerRole::Viewer);
    let worker = handle.bundle("box", PeerRole::Worker);
    for _ in 0..workers {
        spawn_worker(&handle, &worker);
    }
    wait_for_batch_workers(&handle, workers);
    Rig {
        handle,
        viewer,
        worker,
    }
}

/// Waits until `count` joined workers are registered with batch credits.
pub fn wait_for_batch_workers(handle: &ServeHandle, count: usize) {
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    assert!(
        wait_for(WAIT, || registry
            .workers()
            .iter()
            .filter(|(info, _)| info.batch_credits > 0)
            .count()
            >= count),
        "{count} worker(s) with batch credits must register"
    );
}

/// A viewer handshake whose `WELCOME` grants batch credits; returns the stream and the credits.
#[must_use]
pub fn connect(handle: &ServeHandle, viewer_bundle: &Path) -> (ViewerStream, u16) {
    let (welcome, client) = viewer(handle.viewer_addr, viewer_bundle);
    assert!(
        welcome.batch_credits > 0,
        "the coordinator must grant batch credits"
    );
    (client, welcome.batch_credits)
}

/// `count` items of `width x height` with `samples` samples each; item `i` has its own yaw.
#[must_use]
pub fn items(count: u16, (width, height): (u32, u32), samples: u32) -> Vec<BatchItem> {
    (0..count)
        .map(|i| BatchItem {
            item_id: u32::from(i),
            scene: SceneState {
                yaw: 0.3f32.mul_add(f32::from(i), 0.2),
                ..scene(width, height)
            },
            first_sample: 0,
            samples,
            width,
            height,
        })
        .collect()
}

/// A `FinalPng` batch.
#[must_use]
pub const fn batch(request_id: u32, items: Vec<BatchItem>) -> BatchRenderRequest {
    BatchRenderRequest {
        request_id,
        reply: BatchReply::FinalPng,
        items,
    }
}

/// Sends `request`, with its zones ahead of it when an item is zoned.
pub fn send_batch(client: &mut ViewerStream, request: &BatchRenderRequest) {
    if let Some(zones) = ZoningPayload::for_batch(request.request_id, &request.items) {
        send(client, &ClientMessage::ZoningPayload(Box::new(zones)));
    }
    send(
        client,
        &ClientMessage::BatchRenderRequest(Box::new(request.clone())),
    );
}

/// Asks the coordinator to cancel batch `request_id`.
pub fn send_cancel(client: &mut ViewerStream, request_id: u32) {
    send(client, &ClientMessage::Cancel(Cancel { request_id }));
}

/// Everything one batch produced, up to and including its `BATCH_DONE`.
#[derive(Default)]
pub struct BatchTranscript {
    /// Each answered item's PNG.
    pub done: HashMap<u32, Vec<u8>>,
    /// Each failed item's reason.
    pub failed: HashMap<u32, String>,
    /// The `samples_done` of every `PROGRESS` heartbeat, in order.
    pub heartbeats: Vec<u32>,
    /// `BATCH_ITEM_PROGRESS` events seen.
    pub item_progress: u32,
    /// The terminal `BATCH_DONE`.
    pub batch_done: Option<BatchDone>,
}

/// [`collect_batch_until`] with the standard [`Deadline`].
#[must_use]
pub fn collect_batch(
    client: &mut ViewerStream,
    request_id: u32,
    on_event: impl FnMut(&mut ViewerStream, &StreamEvent),
) -> BatchTranscript {
    collect_batch_until(client, request_id, Deadline::standard(), on_event)
}

/// [`collect_batch_until`] with a deadline `limit` from now.
#[must_use]
pub fn collect_batch_within(
    client: &mut ViewerStream,
    request_id: u32,
    limit: Duration,
    on_event: impl FnMut(&mut ViewerStream, &StreamEvent),
) -> BatchTranscript {
    collect_batch_until(client, request_id, Deadline::within(limit), on_event)
}

/// Reads events until the `BATCH_DONE` of batch `request_id`, until `deadline` (the socket read
/// timeout restarts with every heartbeat, so a batch that never ends would otherwise hang the
/// test binary: this panics with what arrived so far). `on_event` sees every event first (for
/// example to cancel mid-batch).
///
/// Fails the test on an `ERROR`, on an event of another batch, on an item answered twice and on
/// a `BATCH_ITEM_DONE` without its PNG.
#[must_use]
pub fn collect_batch_until(
    client: &mut ViewerStream,
    request_id: u32,
    mut deadline: Deadline,
    mut on_event: impl FnMut(&mut ViewerStream, &StreamEvent),
) -> BatchTranscript {
    let mut transcript = BatchTranscript::default();
    loop {
        let (event, payload) = read_event(client, &mut deadline, || {
            format!(
                "batch {request_id}: {} pictures, {} failed, heartbeats {:?}",
                transcript.done.len(),
                transcript.failed.len(),
                transcript.heartbeats
            )
        });
        on_event(client, &event);
        match event {
            StreamEvent::BatchItemDone(header) => {
                assert_eq!(header.request_id, request_id, "an item of another batch");
                let png = payload.expect("a finished item carries its PNG");
                assert_eq!(header.payload_len as usize, png.len());
                assert!(
                    !transcript.failed.contains_key(&header.item_id),
                    "item {} answered twice",
                    header.item_id
                );
                let first = transcript.done.insert(header.item_id, png).is_none();
                assert!(first, "item {} answered twice", header.item_id);
            }
            StreamEvent::BatchItemFailed(failed) => {
                assert_eq!(failed.request_id, request_id, "an item of another batch");
                assert!(
                    !transcript.done.contains_key(&failed.item_id),
                    "item {} answered twice",
                    failed.item_id
                );
                let first = transcript
                    .failed
                    .insert(failed.item_id, failed.reason)
                    .is_none();
                assert!(first, "item {} answered twice", failed.item_id);
            }
            StreamEvent::BatchItemProgress(progress) => {
                assert_eq!(progress.request_id, request_id, "progress of another batch");
                transcript.item_progress += 1;
            }
            StreamEvent::Progress(progress) => transcript.heartbeats.push(progress.samples_done),
            StreamEvent::BatchDone(done) => {
                assert_eq!(done.request_id, request_id, "the end of another batch");
                transcript.batch_done = Some(done);
                return transcript;
            }
            StreamEvent::Error(error) => panic!("the batch failed: {error:?}"),
            _ => {}
        }
    }
}

/// Asserts that all `count` items (ids `0..count`) were answered with a picture, none failed, and
/// the batch ended uncancelled.
pub fn assert_all_pictures(transcript: &BatchTranscript, request_id: u32, count: u16) {
    assert_eq!(transcript.failed, HashMap::new(), "no item may fail");
    let answered: BTreeSet<u32> = transcript.done.keys().copied().collect();
    let expected: BTreeSet<u32> = (0..u32::from(count)).collect();
    assert_eq!(answered, expected, "every item is answered exactly once");
    assert_eq!(
        transcript.batch_done,
        Some(BatchDone {
            request_id,
            cancelled: false
        })
    );
}

/// The pictures a plain worker's pipeline makes of `request` (CPU, in process): each item's PNG.
#[must_use]
pub fn reference_pngs(request: &BatchRenderRequest) -> HashMap<u32, Vec<u8>> {
    let env = PipelineEnv {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 2,
        compute_mode: ComputeMode::OnlyCpu,
    };
    let mut pipeline = Pipeline::start(env, &BatchSetup::default(), 32);
    pipeline.submit(QueuedBatch {
        request: request.clone(),
        cancel: Arc::new(AtomicBool::new(false)),
    });
    let mut pngs = HashMap::new();
    loop {
        match pipeline.recv_timeout(WAIT) {
            Ok((StreamEvent::BatchItemDone(header), Some(png))) => {
                pngs.insert(header.item_id, png);
            }
            Ok((StreamEvent::BatchItemFailed(failed), _)) => {
                panic!(
                    "the reference item {} failed: {}",
                    failed.item_id, failed.reason
                )
            }
            Ok((StreamEvent::BatchDone(_), _)) => break,
            Ok(_) => {}
            Err(error) => panic!("the reference pipeline ended early: {error}"),
        }
    }
    Box::new(pipeline).shutdown(true);
    pngs
}
