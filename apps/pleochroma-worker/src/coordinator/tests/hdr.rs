//! HDR jobs end to end over real TLS on loopback, CPU only: a coordinator without
//! `--render` holds an HDR scene's map for the job (asking the viewer once) and forwards
//! it to each joined worker that asks; workers without an asset cache are left out of
//! HDR jobs; bad bytes from the viewer fail the job cleanly.
//!
//! The coordinator's asset cache is the folder the fixture passes explicitly
//! (`ServeArgs::asset_cache_dir`) inside its own folder, so `PLEOCHROMA_ASSET_CACHE_DIR` cannot
//! redirect it and a map of an earlier run is never already in it.

use super::{
    fake_workers::{
        HdrServing, cpu_capability, spawn_confused_worker, spawn_dying_worker, spawn_hdr_worker,
        spawn_refusing_hdr_worker, trace_hdr_samples,
    },
    fixtures::{bundles, coordinator as fixture},
    support::{Deadline, ViewerStream, read_event, render, send, spawn_joined, viewer},
};
use crate::{
    coordinator::{JobConfig, Registry},
    join::WorkerSetup,
    render_core::trace_samples,
    test_support::{
        ServerFixture, WAIT, hdr_scene, scene,
        server::{fan_out_config, wait_for},
        unique_hdr,
    },
};
use glam::Vec3;
use pleochroma::renderer::tonemap::tonemap_accumulation;
use pleochroma_dispatch::{ChunkPolicy, PoolConfig};
use pleochroma_net::{
    SceneState, display, framing,
    messages::{
        AssetHeader, ClientMessage, DisplayEncoding, Done, ErrorMsg, FinalImageHeader,
        FinalImageRequest, FinalOutput, RequestIntent, StreamEvent, TransferMode, WireColorSpace,
        content_hash, error_codes,
    },
    radiance::PayloadDecoder,
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

/// The size of the maps of these tests.
const MAP_SIZE: (u32, u32) = (32, 16);

/// A `width x height` diamond scene lit by the 32x16 map `bytes`.
fn lit(bytes: &[u8], width: u32, height: u32) -> SceneState {
    hdr_scene(bytes, MAP_SIZE, (width, height))
}

/// The same scene rendered on this machine. The map is decoded from `bytes` and registered
/// under a key of its own, so the local render does not share the coordinator's cache entry.
fn local_reference(
    scene: &SceneState,
    bytes: &[u8],
    (first_sample, samples): (u32, u32),
) -> Vec<Vec3> {
    trace_hdr_samples(scene, bytes, (first_sample, samples))
}

/// Whether `a` and `b` agree to 1e-6 relative (with a 1e-6 floor near zero).
fn within_1e6(a: &[Vec3], b: &[Vec3]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            let scale = x.abs().max(y.abs()).max(Vec3::splat(1e-6));
            ((*x - *y).abs() / scale).max_element() <= 1e-6
        })
}

/// A coordinator without `--render` whose batch jobs use fixed 2-sample chunks (so the
/// partition, and a 2-sample final image's single chunk, never depend on timing, and every lane
/// of an 8-sample job is offered a chunk at once).
fn coordinator(label: &str) -> (ServerFixture, Arc<Registry>) {
    let handle = fixture(label);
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
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    (handle, registry)
}

/// Runs a real CPU `join` worker with (`cache`) or without an asset cache; returns its setup (to
/// inspect the cache).
fn joined(handle: &ServerFixture, bundle_dir: &Path, cache: bool) -> Arc<WorkerSetup> {
    spawn_joined(handle, bundle_dir, cache).0
}

/// Everything one request produced, up to its `DONE` or `ERROR`.
struct Run {
    sum: Vec<Vec3>,
    frame_samples: u32,
    final_image: Option<(FinalImageHeader, Vec<u8>)>,
    done: Option<Done>,
    error: Option<ErrorMsg>,
    /// `NEED_ASSET`s the coordinator sent this viewer.
    need_assets: u32,
}

/// [`run_until`] with the standard [`Deadline`].
fn run(
    client: &mut ViewerStream,
    message: &ClientMessage,
    size: (u32, u32),
    assets: (&[u8], &[u8]),
) -> Run {
    run_until(client, message, size, assets, Deadline::standard())
}

/// Sends `message` and reads its events until `deadline`, answering every `NEED_ASSET` with an
/// `ASSET` that claims to be `claimed` and carries `sent` (the same bytes for an honest viewer).
fn run_until(
    client: &mut ViewerStream,
    message: &ClientMessage,
    (width, height): (u32, u32),
    (claimed, sent): (&[u8], &[u8]),
    mut deadline: Deadline,
) -> Run {
    send(client, message);
    let mut out = Run {
        sum: vec![Vec3::ZERO; width as usize * height as usize],
        frame_samples: 0,
        final_image: None,
        done: None,
        error: None,
        need_assets: 0,
    };
    let mut decoder = PayloadDecoder::new();
    loop {
        let (event, payload) = read_event(client, &mut deadline, || {
            format!(
                "{} frame samples, {} asks",
                out.frame_samples, out.need_assets
            )
        });
        match event {
            StreamEvent::NeedAsset { content_hash: hash } => {
                assert_eq!(hash, content_hash(claimed), "asked for the scene's map");
                out.need_assets += 1;
                let header = AssetHeader {
                    content_hash: hash,
                    len: u32::try_from(sent.len()).unwrap(),
                };
                send(client, &ClientMessage::Asset(header));
                framing::write_frame(client, sent).unwrap();
            }
            StreamEvent::Frame(h) => {
                let bytes = payload.unwrap();
                decoder
                    .decode_and_add(h.encoding, h.raw_len, &bytes, width, height, &mut out.sum)
                    .unwrap();
                out.frame_samples += h.samples;
            }
            StreamEvent::FinalImage(h) => out.final_image = Some((h, payload.unwrap())),
            StreamEvent::Done(done) => {
                out.done = Some(done);
                return out;
            }
            StreamEvent::Error(error) => {
                out.error = Some(error);
                return out;
            }
            _ => {}
        }
    }
}

/// A `Batch` + `FinalOnly` render request.
fn batch(request_id: u32, scene: &SceneState, range: (u32, u32)) -> ClientMessage {
    render(
        request_id,
        scene.clone(),
        range,
        TransferMode::FinalOnly,
        RequestIntent::Batch,
    )
}

/// An HDR request that is not finished when its deadline passes panics at once with the number of
/// frame samples and asks so far, instead of reading to its `DONE`.
///
/// Fails when `run_until` does not check the deadline before a read: the request is then read to
/// its end and `run_until` returns.
#[test]
fn an_hdr_request_that_does_not_end_panics_at_the_event_deadline() {
    let (handle, registry) = coordinator("hdr-deadline");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let _worker = joined(&handle, &worker_bundle, true);
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 1));
    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let image = lit(&bytes, 8, 6);

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_until(
            &mut client,
            &batch(1, &image, (3, 8)),
            (8, 6),
            (&bytes, &bytes),
            Deadline::after_checks(std::time::Duration::from_secs(5), 1),
        )
    }));

    let Err(payload) = outcome else {
        panic!("the request must not be read to its end");
    };
    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .expect("a formatted panic message");
    assert!(message.contains("did not end within 5s"), "{message}");
    assert!(message.contains("asks"), "{message}");
}

/// A viewer `CANCEL` that reaches the worker before the map is forwarded stops the forward: the
/// worker, which asks for its map just after it sees the `CANCEL`, never receives the `ASSET`,
/// its connection is discarded (no lane keeps it) and the viewer gets no frame, only the end of
/// the cancelled request: always `DONE { cancelled: true }`, never an `ERROR`.
///
/// Fails when `lanes/reader.rs::PacedWriter::write` stops checking the cancel flag before each
/// piece (the map is then written whole and `received` holds it), and when the cut forward
/// reaches the viewer as an `ERROR` or as a `DONE` that is not cancelled (the job's
/// `producer.rs::run` then does not end a stopped pool as `ProducerOutcome::Cancelled`).
#[test]
fn a_cancel_during_asset_forwarding_stops_the_forward_and_drops_the_worker_connection() {
    let (handle, registry) = coordinator("hdr-cancel-forward");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let server = HdrServing {
        ask_after_cancel: true,
        ..HdrServing::plain()
    };
    let (received, arrivals) = (Arc::clone(&server.received), Arc::clone(&server.arrivals));
    spawn_hdr_worker((handle.worker_addr.unwrap(), &worker_bundle), server);
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let image = lit(&bytes, 8, 6);
    send(&mut client, &batch(1, &image, (3, 8)));
    let mut deadline = Deadline::standard();
    let mut frames = 0;
    let end = loop {
        let (event, _) = read_event(&mut client, &mut deadline, || {
            format!("{frames} frames, no end")
        });
        match event {
            StreamEvent::NeedAsset { content_hash: hash } => {
                let header = AssetHeader {
                    content_hash: hash,
                    len: u32::try_from(bytes.len()).unwrap(),
                };
                send(&mut client, &ClientMessage::Asset(header));
                framing::write_frame(&mut client, &bytes).unwrap();
                // The job is dispatched once the worker has the request: cancel then.
                assert!(wait_for(WAIT, || arrivals.load(Ordering::SeqCst) >= 1));
                send(
                    &mut client,
                    &ClientMessage::Cancel(pleochroma_net::messages::Cancel { request_id: 1 }),
                );
            }
            StreamEvent::Frame(_) => frames += 1,
            StreamEvent::Done(done) => break done,
            StreamEvent::Error(error) => {
                panic!("a cancel ends the request with DONE, not an error: {error:?}")
            }
            _ => {}
        }
    };
    assert!(
        end.cancelled && end.request_id == 1,
        "the request ended cancelled: {end:?}"
    );
    assert_eq!(frames, 0, "no frame of a cancelled request");
    assert!(
        received.lock().unwrap().is_none(),
        "the map was forwarded although the job was cancelled"
    );
    assert!(
        wait_for(WAIT, || registry.capacity().hdr_workers == 0),
        "the worker whose forward was cut is not kept by a lane"
    );
}

/// A real joined worker with an asset cache: the coordinator asks the viewer ONCE, the worker
/// asks the coordinator once and its own cache holds the map afterwards, and the image matches a
/// local render of the same bytes. One worker, so it takes every chunk by construction.
#[test]
fn a_real_joined_worker_gets_the_map_into_its_own_cache() {
    let (handle, registry) = coordinator("hdr-real-worker");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let worker = joined(&handle, &worker_bundle, true);
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let image = lit(&bytes, 8, 6);
    let first = run(
        &mut client,
        &batch(1, &image, (3, 8)),
        (8, 6),
        (&bytes, &bytes),
    );
    let done = first
        .done
        .unwrap_or_else(|| panic!("DONE, got {:?}", first.error));
    assert_eq!(done.stats.samples_done, 8);
    assert_eq!(first.need_assets, 1, "the coordinator asks the viewer once");
    assert_eq!(registry.assets_forwarded(), 1, "the worker asked once");
    assert!(
        worker
            .assets
            .as_ref()
            .unwrap()
            .contains(&content_hash(&bytes)),
        "the worker's own cache holds the map the coordinator forwarded"
    );
    assert!(within_1e6(
        &first.sum,
        &local_reference(&image, &bytes, (3, 8))
    ));
}

/// The acceptance run, with two fake HDR workers that both hold their first chunk until both have
/// one (so each demonstrably takes part, whatever the scheduler does): the coordinator asks the
/// viewer ONCE, both workers get the very bytes of the map from the coordinator (each asks once),
/// and the merged image matches a local render of the same bytes over the same range to 1e-6; a
/// second request with the same hash asks nobody; a `FinalImageRequest` of the HDR scene works
/// through the workers too.
///
/// Fails when the coordinator forwards the map to one worker only, forwards other bytes, or asks
/// the viewer again for a map it holds.
#[test]
fn an_hdr_job_asks_the_viewer_once_and_forwards_the_map_to_each_worker() {
    let (handle, registry) = coordinator("hdr-forward");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let gate = Arc::new(AtomicU32::new(0));
    let workers: Vec<HdrServing> = (0..2)
        .map(|_| HdrServing {
            arrivals: Arc::clone(&gate),
            hold_until: Some((Arc::clone(&gate), 2)),
            ..HdrServing::plain()
        })
        .collect();
    let received: Vec<_> = workers.iter().map(|w| Arc::clone(&w.received)).collect();
    let answered: Vec<_> = workers.iter().map(|w| Arc::clone(&w.answered)).collect();
    let worker_addr = handle.worker_addr.unwrap();
    for serving in workers {
        spawn_hdr_worker((worker_addr, &worker_bundle), serving);
    }
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 2));

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    assert!(
        welcome.render.unwrap().hdr,
        "joined HDR workers: HDR advertised"
    );
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let image = lit(&bytes, 8, 6);

    let first = run(
        &mut client,
        &batch(1, &image, (3, 8)),
        (8, 6),
        (&bytes, &bytes),
    );
    let done = first
        .done
        .unwrap_or_else(|| panic!("DONE, got {:?}", first.error));
    assert_eq!((done.request_id, done.stats.samples_done), (1, 8));
    assert_eq!(first.frame_samples, 8);
    assert_eq!(first.need_assets, 1, "the coordinator asks the viewer once");
    assert!(
        handle.asset_dir().is_dir(),
        "the coordinator's cache is the fixture's own folder, whatever the environment says"
    );
    assert_eq!(registry.assets_forwarded(), 2, "one ASSET per worker");
    for held in &received {
        assert_eq!(
            held.lock().unwrap().as_deref(),
            Some(bytes.as_slice()),
            "every worker got the map's very bytes from the coordinator"
        );
    }
    assert!(
        answered.iter().all(|n| n.load(Ordering::SeqCst) >= 1),
        "both workers took part in the job"
    );
    assert!(within_1e6(
        &first.sum,
        &local_reference(&image, &bytes, (3, 8))
    ));

    let second = run(
        &mut client,
        &batch(2, &image, (11, 8)),
        (8, 6),
        (&bytes, &bytes),
    );
    assert_eq!(second.done.expect("DONE").stats.samples_done, 8);
    assert_eq!(second.need_assets, 0, "the coordinator's cache has the map");
    assert_eq!(registry.assets_forwarded(), 2, "no worker asked again");
    assert!(within_1e6(
        &second.sum,
        &local_reference(&image, &bytes, (11, 8))
    ));

    let final_request = ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
        request_id: 3,
        scene: image.clone(),
        first_sample: 5,
        samples: 2,
        width: 8,
        height: 6,
        color_space: WireColorSpace::Srgb,
        output: FinalOutput::PngRgba8,
        viewer_samples: 0,
    }));
    let picture = run(&mut client, &final_request, (8, 6), (&bytes, &bytes));
    assert_eq!(picture.done.expect("DONE").stats.samples_done, 2);
    assert_eq!(picture.need_assets, 0);
    let (header, png) = picture.final_image.expect("one FINAL_IMAGE");
    assert_eq!((header.request_id, header.samples_done), (3, 2));
    let pixels = display::decode_rgba8_cow(DisplayEncoding::Png, 8, 6, &png).unwrap();
    let sum = local_reference(&image, &bytes, (5, 2));
    let expected = tonemap_accumulation(8, 6, 2, &sum, WireColorSpace::Srgb.into());
    assert_eq!(pixels, expected, "the GUI tone-map of the same HDR-lit sum");
    assert_eq!(registry.capacity().workers, 2, "no connection was dropped");
}

/// A worker whose asset cache is disabled advertises `hdr: false`: a coordinator with
/// only that worker refuses HDR scenes (without asking the viewer for the map) but
/// serves studio scenes on it; once an HDR worker joins, HDR jobs run on it alone (the
/// non-HDR fake worker never sees an HDR chunk), and studio jobs still use every worker.
#[test]
fn workers_without_an_asset_cache_are_left_out_of_hdr_jobs_only() {
    let (handle, registry) = coordinator("hdr-exclude");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let worker_addr = handle.worker_addr.unwrap();
    joined(&handle, &worker_bundle, false);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    assert!(!welcome.render.unwrap().hdr, "no lane renders HDR");
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let hdr_image = lit(&bytes, 8, 6);
    let refused = run(
        &mut client,
        &batch(1, &hdr_image, (0, 4)),
        (8, 6),
        (&bytes, &bytes),
    );
    let error = refused.error.expect("a refusal");
    assert_eq!(
        error.code,
        error_codes::UNSUPPORTED_REQUEST,
        "{}",
        error.message
    );
    assert_eq!(
        refused.need_assets, 0,
        "a refused scene's map is not fetched"
    );
    let studio = scene(8, 6);
    let served = run(
        &mut client,
        &batch(2, &studio, (0, 4)),
        (8, 6),
        (&bytes, &bytes),
    );
    assert_eq!(served.done.expect("DONE").stats.samples_done, 4);
    assert!(within_1e6(&served.sum, &trace_samples(&studio, 0, 4, 2)));

    let renders = Arc::new(AtomicU32::new(0));
    spawn_dying_worker((worker_addr, &worker_bundle), cpu_capability(), &renders);
    joined(&handle, &worker_bundle, true);
    assert!(wait_for(WAIT, || registry.capacity().workers == 3
        && registry.capacity().hdr_workers == 1));

    let lit_run = run(
        &mut client,
        &batch(3, &hdr_image, (0, 8)),
        (8, 6),
        (&bytes, &bytes),
    );
    let done = lit_run
        .done
        .unwrap_or_else(|| panic!("DONE, got {:?}", lit_run.error));
    assert_eq!(done.stats.samples_done, 8);
    assert_eq!(lit_run.need_assets, 1);
    assert_eq!(
        renders.load(Ordering::SeqCst),
        0,
        "the non-HDR worker got no HDR chunk"
    );
    assert!(within_1e6(
        &lit_run.sum,
        &local_reference(&hdr_image, &bytes, (0, 8))
    ));

    let studio_run = run(
        &mut client,
        &batch(4, &studio, (0, 16)),
        (8, 6),
        (&bytes, &bytes),
    );
    assert_eq!(studio_run.done.expect("DONE").stats.samples_done, 16);
    assert_eq!(
        renders.load(Ordering::SeqCst),
        1,
        "studio jobs use non-HDR workers"
    );
}

/// A worker that refuses the job's map (`ASSET_FAILED` on its chunk) takes no further chunk of
/// that job: the other worker, held until the refuser has been offered its chunk, finishes the
/// whole job, the picture is the reference one, and the refuser is still registered afterwards.
///
/// Fails when the refused chunk is lost, when the refuser is offered another chunk of the same
/// job, or when the refusal drops its connection.
#[test]
fn a_worker_that_refuses_the_map_takes_no_further_chunk_of_the_job() {
    let (handle, registry) = coordinator("hdr-refusal");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let worker_addr = handle.worker_addr.unwrap();
    let refused = Arc::new(AtomicU32::new(0));
    let server = HdrServing {
        hold_until: Some((Arc::clone(&refused), 1)),
        ..HdrServing::plain()
    };
    let answered = Arc::clone(&server.answered);
    spawn_refusing_hdr_worker((worker_addr, &worker_bundle), &refused);
    spawn_hdr_worker((worker_addr, &worker_bundle), server);
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let image = lit(&bytes, 8, 6);
    let result = run(
        &mut client,
        &batch(1, &image, (3, 8)),
        (8, 6),
        (&bytes, &bytes),
    );
    let done = result
        .done
        .unwrap_or_else(|| panic!("DONE, got {:?}", result.error));
    assert_eq!((done.request_id, done.stats.samples_done), (1, 8));
    assert_eq!(
        refused.load(Ordering::SeqCst),
        1,
        "offered exactly one chunk"
    );
    assert_eq!(
        answered.load(Ordering::SeqCst),
        4,
        "the other worker answered all four chunks, the refused one included"
    );
    assert!(within_1e6(
        &result.sum,
        &local_reference(&image, &bytes, (3, 8))
    ));
    assert_eq!(registry.capacity().workers, 2, "a refusal is not a drop");
}

/// Bytes that do not hash to the scene's map: the job fails with `ASSET_FAILED`, nothing
/// reaches a worker (no `ASSET` is forwarded and no worker's cache holds the map), and both the
/// viewer connection and the worker keep working (a studio request, then the HDR request with the
/// right bytes).
#[test]
fn wrong_bytes_from_the_viewer_fail_the_job_and_leave_connections_usable() {
    let (handle, registry) = coordinator("hdr-mismatch");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let worker = joined(&handle, &worker_bundle, true);
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let wrong = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let hdr_image = lit(&bytes, 8, 6);
    let failed = run(
        &mut client,
        &batch(1, &hdr_image, (0, 4)),
        (8, 6),
        (&bytes, &wrong),
    );
    let error = failed.error.expect("ASSET_FAILED");
    assert_eq!(error.code, error_codes::ASSET_FAILED, "{}", error.message);
    assert_eq!(registry.assets_forwarded(), 0);
    assert_eq!(registry.checkouts(), 0, "no worker was taken for a chunk");
    assert!(
        !worker
            .assets
            .as_ref()
            .unwrap()
            .contains(&content_hash(&bytes)),
        "no worker was handed any map"
    );

    let studio = scene(8, 6);
    let served = run(
        &mut client,
        &batch(2, &studio, (0, 4)),
        (8, 6),
        (&bytes, &bytes),
    );
    assert_eq!(served.done.expect("DONE").stats.samples_done, 4);
    let retried = run(
        &mut client,
        &batch(3, &hdr_image, (0, 4)),
        (8, 6),
        (&bytes, &bytes),
    );
    assert_eq!(retried.done.expect("DONE").stats.samples_done, 4);
    assert_eq!(retried.need_assets, 1, "the bad bytes were never cached");
    assert_eq!(registry.assets_forwarded(), 1);
    assert_eq!(registry.capacity().workers, 1);
}

/// A worker asking for an asset that is not the job's map is a protocol violation: its
/// connection is discarded and the job completes on the other worker.
#[test]
fn a_worker_asking_for_a_foreign_asset_is_discarded() {
    let (handle, registry) = coordinator("hdr-foreign");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let worker_addr = handle.worker_addr.unwrap();
    let closed = spawn_confused_worker((worker_addr, &worker_bundle));
    joined(&handle, &worker_bundle, true);
    assert!(wait_for(WAIT, || registry.capacity().hdr_workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let bytes = unique_hdr(MAP_SIZE.0, MAP_SIZE.1);
    let hdr_image = lit(&bytes, 8, 6);
    let result = run(
        &mut client,
        &batch(1, &hdr_image, (0, 8)),
        (8, 6),
        (&bytes, &bytes),
    );
    let done = result
        .done
        .unwrap_or_else(|| panic!("DONE, got {:?}", result.error));
    assert_eq!(done.stats.samples_done, 8);
    assert!(within_1e6(
        &result.sum,
        &local_reference(&hdr_image, &bytes, (0, 8))
    ));
    assert!(wait_for(WAIT, || closed.load(Ordering::SeqCst)));
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    assert_eq!(
        registry.assets_forwarded(),
        1,
        "only the honest worker got the map"
    );
}
