//! A worker that answers a chunk wrongly never puts a wrong sample into a picture: the bad
//! answer is dropped (and, for a frame outside the chunk, the connection with it), the chunk's
//! samples are rendered by another lane, and the merged picture is the single-machine one.
//!
//! A worker that dies inside a frame, and one whose frames are compressed, are covered the same
//! way.
//!
//! The wrong worker is a fake that renders the chunk itself and then misstates it. The honest
//! worker is a fake too and holds its first answer until the wrong one has received a chunk, so
//! the wrong one is certain to take part.

use super::{
    fake_workers::{Fault, Serving, spawn_serving_worker},
    fixtures::{bundles, coordinator},
    support::{close, collect, render, send, viewer},
};
use crate::{
    coordinator::{JobConfig, LaneTimeouts},
    render_core::trace_samples,
    test_support::{
        WAIT, scene,
        server::{fan_out_config, wait_for},
    },
};
use pleochroma_dispatch::{ChunkPolicy, PoolConfig};
use pleochroma_net::{
    SceneState,
    messages::{PayloadEncoding, RequestIntent, TransferMode},
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

/// The picture size of the fault tests, and the larger one of the encoding test (big enough
/// that the codecs win over raw).
const FAULT_SIZE: (u32, u32) = (8, 6);
const ENCODED_SIZE: (u32, u32) = (24, 24);

/// The scene of the fault tests.
fn fault_scene() -> SceneState {
    scene(FAULT_SIZE.0, FAULT_SIZE.1)
}

/// Runs a 40-sample picture on a wrong worker (`fault`) and an honest one that waits for it,
/// checks the picture, and returns how many requests the wrong worker received.
fn picture_with_a_wrong_worker(label: &str, wrong: Serving, image: &SceneState) -> u32 {
    let fault = wrong.fault;
    let handle = coordinator(label);
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            batch: PoolConfig {
                policy: ChunkPolicy::fixed(8),
                ..JobConfig::default().batch
            },
            // A worker that goes silent is given up on within the test's patience, not 8 s.
            lane: LaneTimeouts {
                liveness: Duration::from_millis(500),
                ..LaneTimeouts::default()
            },
            ..fan_out_config()
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    let wrong_arrivals = Arc::clone(&wrong.arrivals);
    let wrong_answered = Arc::clone(&wrong.answered);
    spawn_serving_worker((worker_addr, &worker_bundle), wrong);
    spawn_serving_worker(
        (worker_addr, &worker_bundle),
        Serving {
            hold_until: Some((Arc::clone(&wrong_arrivals), 1)),
            ..Serving::plain()
        },
    );
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &render(
            30,
            image.clone(),
            (3, 40),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut client, (image.width, image.height), |_, _| {});
    let done = transcript
        .done
        .expect("the honest worker completes the job");
    assert_eq!(done.stats.samples_done, 40);
    assert_eq!(transcript.frame_samples, 40, "every sample once");
    assert!(
        close(&transcript.sum, &trace_samples(image, 3, 40, 2)),
        "nothing of the wrong answer is in the picture"
    );
    if matches!(fault, Fault::None | Fault::StrayRequestFirst) {
        // A worker that answers correctly must stay in the job: a refused frame discards its
        // connection (`lanes/chunk.rs::fold_frame` returns the refusal, the lane discards the
        // worker) and the honest lane would render the chunk, leaving the picture right.
        assert!(
            wrong_answered.load(Ordering::SeqCst) >= 1,
            "the correct worker answered a request"
        );
        assert_eq!(
            registry.capacity().workers,
            2,
            "nothing it sent was refused, so it is still registered"
        );
        assert_eq!(done.stats.reclaimed_samples, 0);
    }
    if matches!(
        fault,
        Fault::OutsideChunk | Fault::DieMidFrame | Fault::UndecodableFrame | Fault::SilentMidChunk
    ) {
        assert!(
            wait_for(WAIT, || registry.capacity().workers == 1),
            "the connection that broke its answer was discarded"
        );
    }
    wrong_arrivals.load(Ordering::SeqCst)
}

/// A `FRAME` that names samples outside its chunk: the connection is discarded and the picture is
/// exact.
///
/// Fails when such a frame is merged (the picture or the sample count differs) or when the
/// connection that sent it stays registered.
#[test]
fn a_frame_outside_its_chunk_is_not_merged() {
    let wrong = Serving {
        fault: Fault::OutsideChunk,
        ..Serving::plain()
    };
    let arrivals = picture_with_a_wrong_worker("corrupt-outside", wrong, &fault_scene());
    assert!(arrivals >= 1, "the wrong worker took part");
}

/// A worker that dies inside a `FRAME` (the header and half the payload written, then the
/// connection closed): nothing of the half frame is merged, the connection is discarded, the
/// other lane renders the chunk, and the picture is the single-machine one with every sample
/// counted once.
///
/// Fails when the half frame is merged or the chunk is lost.
#[test]
fn a_worker_that_dies_inside_a_frame_has_its_chunk_rendered_by_another_lane() {
    let wrong = Serving {
        fault: Fault::DieMidFrame,
        ..Serving::plain()
    };
    let arrivals = picture_with_a_wrong_worker("corrupt-mid-frame", wrong, &fault_scene());
    assert!(arrivals >= 1, "the dying worker took part");
}

/// A worker whose `FRAME`s are encoded by the production encoder in each compressed encoding
/// this build supports gives the same picture as the single-machine trace: the coordinator
/// decodes by the frame's own header. The encoding worker must also have answered requests and
/// still be registered afterwards, with nothing reclaimed: a frame the coordinator cannot decode
/// is refused by `lanes/chunk.rs::fold_frame`, which discards the worker's connection, and the
/// honest lane would then render the chunk and hide the failure in the picture.
///
/// Fails when a codec's frame is refused, mis-decoded or merged with other samples. The test
/// first checks that the encoder really compresses the chunk it will send (else the frame would
/// fall back to raw and prove nothing).
#[test]
fn frames_in_every_supported_compressed_encoding_make_the_same_picture() {
    let image = scene(ENCODED_SIZE.0, ENCODED_SIZE.1);
    let chunk = crate::render_core::trace_samples(&image, 3, 8, 2);
    let raw = pleochroma_net::radiance::encode(&chunk);
    for (index, encoding) in [PayloadEncoding::DEFAULT_ZSTD, PayloadEncoding::ShuffleLz4]
        .into_iter()
        .filter(|e| e.is_supported())
        .enumerate()
    {
        let mut encoder = pleochroma_net::radiance::PayloadEncoder::new(encoding);
        assert_eq!(
            encoder.encode(&raw).encoding,
            encoding,
            "the chunk compresses, so the frame is not raw"
        );
        let wrong = Serving {
            encoding,
            ..Serving::plain()
        };
        let label = format!("corrupt-encoded-{index}");
        let arrivals = picture_with_a_wrong_worker(&label, wrong, &image);
        assert!(arrivals >= 1, "the encoding worker took part");
    }
}

/// A `FRAME` whose payload is too short for its picture cannot be decoded: nothing of it is
/// merged, the connection is discarded and the other lane renders the chunk, so the picture is
/// the single-machine one.
///
/// Fails when `lanes/chunk.rs::fold_frame` merges what it cannot decode (the picture or the
/// sample count differs) or keeps the connection that sent it.
#[test]
fn a_frame_that_cannot_be_decoded_is_not_merged_and_its_connection_is_dropped() {
    let wrong = Serving {
        fault: Fault::UndecodableFrame,
        ..Serving::plain()
    };
    let arrivals = picture_with_a_wrong_worker("corrupt-undecodable", wrong, &fault_scene());
    assert!(arrivals >= 1, "the wrong worker took part");
}

/// A frame and a `DONE` of another request ahead of the real answer (a late answer of an earlier
/// chunk) are skipped: the worker stays registered, nothing is reclaimed and the picture is exact.
///
/// Fails when `lanes/chunk.rs::collect_reply` stops skipping events of other requests: the stray
/// frame is merged, the real frame then falls outside the chunk and the worker is dropped.
#[test]
fn events_of_another_request_ahead_of_the_answer_are_skipped() {
    let wrong = Serving {
        fault: Fault::StrayRequestFirst,
        ..Serving::plain()
    };
    let arrivals = picture_with_a_wrong_worker("corrupt-stray", wrong, &fault_scene());
    assert!(arrivals >= 1, "the worker took part");
}

/// A worker that answers half of its chunk and then an `ERROR`: the half counts, another lane
/// renders the rest, and every sample is in the picture once.
///
/// Fails when the half frame is lost or merged twice, or when the `ERROR` ends the job.
#[test]
fn a_worker_error_in_the_middle_of_a_chunk_costs_only_the_rest_of_the_chunk() {
    let wrong = Serving {
        fault: Fault::ErrorMidChunk,
        ..Serving::plain()
    };
    let arrivals = picture_with_a_wrong_worker("corrupt-error", wrong, &fault_scene());
    assert!(arrivals >= 1, "the worker took part");
}

/// A worker that sends half its chunk and then goes silent (the connection stays open) is
/// given up on at the lane's liveness window: its connection is discarded, the other lane renders
/// the rest, and the picture is exact with every sample once.
///
/// Fails when `lanes/reader.rs::PatientReader::on_idle` stops failing a silent worker (the job
/// never ends and the test's wait runs out) or when the half frame is lost or merged twice.
#[test]
fn a_worker_that_goes_silent_in_the_middle_of_a_chunk_is_cut_off_and_its_share_redone() {
    let wrong = Serving {
        fault: Fault::SilentMidChunk,
        ..Serving::plain()
    };
    let arrivals = picture_with_a_wrong_worker("corrupt-silent", wrong, &fault_scene());
    assert!(arrivals >= 1, "the silent worker took part");
}

/// A `DONE` after half the chunk: the half counts, the rest is rendered by the other lane, and
/// the picture is exact.
///
/// Fails when a short chunk loses the samples after its half, or merges them twice.
#[test]
fn a_chunk_that_ends_after_half_its_samples_is_completed_by_another_lane() {
    let wrong = Serving {
        fault: Fault::ShortDone,
        ..Serving::plain()
    };
    let arrivals = picture_with_a_wrong_worker("corrupt-short", wrong, &fault_scene());
    assert!(arrivals >= 1, "the wrong worker took part");
}
