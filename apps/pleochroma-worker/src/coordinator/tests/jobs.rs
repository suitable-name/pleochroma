//! Job execution end to end over real TLS on loopback, CPU only: a coordinator, real
//! `join` workers (or fake ones that die or render in this process), and a test viewer.

use super::{
    fake_workers::{Serving, cpu_capability, spawn_dying_worker, spawn_serving_worker},
    fixtures::{bundles, coordinator},
    support::{
        Deadline, ViewerStream, close, collect, read_event, render, send, spawn_worker, viewer,
    },
};
use crate::{
    coordinator::{JobConfig, LivenessConfig},
    render_core::trace_samples,
    test_support::{
        ServerFixture, WAIT, scene,
        server::{fan_out_config, wait_for},
    },
};
use glam::Vec3;
use pleochroma_dispatch::{ChunkPolicy, PoolConfig};
use pleochroma_net::{
    messages::{
        Backend, Cancel, ClientMessage, FrameHeader, PeerRole, RenderCapability, RequestIntent,
        StreamEvent, TransferMode, error_codes,
    },
    radiance::PayloadDecoder,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

/// A fake worker's capability with `max_pixels`.
fn capped(max_pixels: u32) -> RenderCapability {
    RenderCapability {
        max_pixels,
        ..cpu_capability()
    }
}

/// A coordinator without `--render` and two joined CPU workers render a `Batch` request:
/// exactly the requested samples arrive, one DONE, and the image equals a single-machine
/// render of the same range (to 1e-5 relative -- only the float summation order differs).
///
/// Fails when a sample is lost or counted twice, or the merged picture differs from the
/// single-machine one. That both lanes took part is the next test's business.
#[test]
fn two_joined_workers_render_a_batch_request_like_a_single_worker() {
    let handle = coordinator("jobs-two");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    for (id, mode) in [
        (1, TransferMode::FinalOnly),
        (2, TransferMode::LiveProgressive),
    ] {
        send(
            &mut client,
            &render(id, image.clone(), (3, 40), mode, RequestIntent::Batch),
        );
        let transcript = collect(&mut client, (8, 6), |_, _| {});
        let done = transcript.done.expect("DONE");
        assert!(!done.cancelled && done.request_id == id);
        assert_eq!(done.stats.samples_done, 40);
        assert_eq!(transcript.frame_samples, 40, "{mode:?}: exact sample count");
        let reference = trace_samples(&image, 3, 40, 2);
        assert!(
            close(&transcript.sum, &reference),
            "{mode:?}: merged image differs"
        );
    }
    assert!(wait_for(WAIT, || registry
        .workers()
        .iter()
        .all(|(_, idle)| *idle)));
}

/// Two workers that each hold their first answer until both have received a chunk render one
/// picture together: each answered at least one chunk, every sample arrives once, and the merged
/// picture is the single-machine one. Neither lane can finish the job alone, so this is the
/// proof that a merge of chunks from two machines happened.
///
/// Fails when only one lane is checked out for the job (the other fake never receives a chunk,
/// the first one's gate times out and it answers alone: the second `answered` stays 0), and when
/// a chunk is lost, doubled or merged at the wrong place (the picture differs).
#[test]
fn a_picture_is_merged_from_chunks_of_two_lanes() {
    let handle = coordinator("jobs-fan-out");
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            batch: PoolConfig {
                policy: ChunkPolicy::fixed(8),
                ..JobConfig::default().batch
            },
            ..fan_out_config()
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    let both_received = Arc::new(AtomicU32::new(0));
    let answered = [Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0))];
    for counter in &answered {
        spawn_serving_worker(
            (worker_addr, &worker_bundle),
            Serving {
                arrivals: Arc::clone(&both_received),
                hold_until: Some((Arc::clone(&both_received), 2)),
                answered: Arc::clone(counter),
                ..Serving::plain()
            },
        );
    }
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    send(
        &mut client,
        &render(
            3,
            image.clone(),
            (3, 40),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut client, (8, 6), |_, _| {});
    let done = transcript.done.expect("DONE");
    assert_eq!(done.stats.samples_done, 40);
    assert_eq!(transcript.frame_samples, 40);
    assert!(close(&transcript.sum, &trace_samples(&image, 3, 40, 2)));
    for (index, answered) in answered.iter().enumerate() {
        assert!(
            answered.load(Ordering::SeqCst) >= 1,
            "lane {index} merged no chunk"
        );
    }
}

/// A worker that dies on its chunk is dropped and its samples go to the other lane:
/// the job still completes with every sample. The other lane is a fake that renders in this
/// process and holds its first answer until the dying worker has received its chunk, so the
/// dying worker is certain to be handed one.
///
/// Fails when the lost chunk's samples are dropped (the count or the picture differs) or
/// when a dead lane stops the job (no DONE).
#[test]
fn a_worker_dying_mid_job_does_not_stop_the_job() {
    let handle = coordinator("jobs-dying");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    let renders = Arc::new(AtomicU32::new(0));
    spawn_dying_worker((worker_addr, &worker_bundle), capped(1 << 20), &renders);
    let survivor = Serving {
        hold_until: Some((Arc::clone(&renders), 1)),
        ..Serving::plain()
    };
    let answered = Arc::clone(&survivor.answered);
    spawn_serving_worker((worker_addr, &worker_bundle), survivor);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    send(
        &mut client,
        &render(
            4,
            image.clone(),
            (0, 40),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut client, (8, 6), |_, _| {});
    let done = transcript
        .done
        .expect("the job must complete on the surviving worker");
    assert_eq!(done.stats.samples_done, 40);
    assert_eq!(transcript.frame_samples, 40);
    assert!(close(&transcript.sum, &trace_samples(&image, 0, 40, 2)));
    assert_eq!(
        renders.load(Ordering::SeqCst),
        1,
        "the dying worker got (and lost) a chunk"
    );
    assert!(answered.load(Ordering::SeqCst) >= 1);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
}

/// Every worker lost: the stream ends with `ERROR(ALL_WORKERS_LOST)` and no `DONE` (the
/// next event on the connection is the answer to a fresh `PING`).
#[test]
fn losing_every_worker_ends_the_stream_with_all_workers_lost() {
    let handle = coordinator("jobs-lost");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let fast_failures = PoolConfig {
        backoff_initial: Duration::from_millis(10),
        backoff_max: Duration::from_millis(40),
        ..JobConfig::default().batch
    };
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            batch: fast_failures,
            ..fan_out_config()
        });
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    let renders = Arc::new(AtomicU32::new(0));
    for _ in 0..2 {
        spawn_dying_worker((worker_addr, &worker_bundle), capped(1 << 20), &renders);
    }
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &render(
            5,
            scene(8, 6),
            (0, 40),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut client, (8, 6), |_, _| {});
    let error = transcript.error.expect("an ERROR, not a DONE");
    assert_eq!(
        error.code,
        error_codes::ALL_WORKERS_LOST,
        "{}",
        error.message
    );
    assert_eq!(renders.load(Ordering::SeqCst), 2);
    send(&mut client, &ClientMessage::Ping { nonce: 77 });
    loop {
        match pleochroma_net::messages::read_stream_event(&mut client)
            .unwrap()
            .0
        {
            StreamEvent::Pong { nonce: 77 } => break,
            // Losing both workers also changes what the coordinator can offer.
            StreamEvent::CapabilityChanged { render } => assert_eq!(render, None),
            other => panic!("nothing but the PONG may follow the ERROR, got {other:?}"),
        }
    }
}

/// A viewer `CANCEL` mid-job: `DONE { cancelled: true }`, both workers are checked back
/// in (idle), and they serve the next request.
#[test]
fn a_viewer_cancel_mid_job_answers_done_cancelled_and_returns_the_workers() {
    let handle = coordinator("jobs-cancel");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let big = scene(32, 32);
    send(
        &mut client,
        &render(
            6,
            big,
            (0, 60_000),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let mut cancel_sent = false;
    let transcript = collect(&mut client, (32, 32), |client, samples_done| {
        if !cancel_sent && samples_done > 0 {
            send(client, &ClientMessage::Cancel(Cancel { request_id: 6 }));
            cancel_sent = true;
        }
    });
    assert!(cancel_sent, "the job made progress before the cancel");
    let done = transcript.done.expect("DONE after CANCEL");
    assert!(done.cancelled && done.request_id == 6);
    assert_eq!(transcript.frame_samples, 0, "no FRAME after a cancel");
    assert!(wait_for(WAIT, || registry.capacity().workers == 2
        && registry.workers().iter().all(|(_, idle)| *idle)));

    let small = scene(4, 4);
    send(
        &mut client,
        &render(
            7,
            small.clone(),
            (0, 6),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut client, (4, 4), |_, _| {});
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 6);
    assert!(close(&transcript.sum, &trace_samples(&small, 0, 6, 2)));
}

/// Pipelining replaces a job in progress without an explicit `CANCEL`. Require both terminal
/// replies in order, exactly one six-sample replacement picture and both lanes back idle.
#[test]
fn a_pipelined_request_cancels_the_running_job_and_only_its_own_answer_arrives() {
    let handle = coordinator("jobs-pipelined");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let small = scene(4, 4);
    let replacement = render(
        31,
        small.clone(),
        (0, 6),
        TransferMode::FinalOnly,
        RequestIntent::Batch,
    );
    send(
        &mut client,
        &render(
            30,
            scene(32, 32),
            (0, 60_000),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let replies = supersede_after_progress(&mut client, &replacement);
    let reference = trace_samples(&small, 0, 6, 2);
    assert_eq!(
        check_replacement(&replies, &reference),
        Ok(()),
        "{replies:?}"
    );
    assert!(
        wait_for(WAIT, || {
            let workers = registry.workers();
            workers.len() == 2 && workers.iter().all(|(_, idle)| *idle)
        }),
        "both workers are checked back in"
    );

    // Replay the same successful exchange with one fault at a time.
    let mut duplicate = replies.clone();
    duplicate.insert(0, replies[0].clone());
    assert_eq!(
        check_replacement(&duplicate, &reference),
        Err("expected DONE, FRAME, DONE")
    );
    assert_eq!(
        check_replacement(&replies[1..], &reference),
        Err("expected DONE, FRAME, DONE")
    );
    let mut extra = replies.clone();
    extra.push(replies[2].clone());
    assert_eq!(
        check_replacement(&extra, &reference),
        Err("expected DONE, FRAME, DONE")
    );

    // A valid payload of the correct size and sample count with a single wrong channel.
    let mut wrong = reference.clone();
    wrong[0].x = f32::INFINITY;
    assert_eq!(
        check_replacement(&replies, &wrong),
        Err("replacement pixels differ")
    );
    let mut corrupted = replies;
    for value in [reference[0].x + 1.0, f32::INFINITY] {
        wrong[0].x = value;
        let bytes = pleochroma_net::radiance::encode(&wrong);
        let frame = FrameHeader::for_payload_sized(31, 0, 6, (4, 4), &bytes);
        corrupted[1] = (StreamEvent::Frame(frame), Some(bytes));
        assert_eq!(
            check_replacement(&corrupted, &reference),
            Err("replacement pixels differ")
        );
    }
}

type Reply = (StreamEvent, Option<Vec<u8>>);

/// Keep every frame and terminal reply from the first read through the barrier. A second
/// terminal reply queued behind the replacement's DONE must be read before the PONG.
fn supersede_after_progress(client: &mut ViewerStream, replacement: &ClientMessage) -> Vec<Reply> {
    let mut deadline = Deadline::standard();
    let mut replies = Vec::<Reply>::new();
    let mut sent = false;
    let mut pinged = false;
    loop {
        let reply = read_event(client, &mut deadline, || {
            format!("waiting for the pipelined replies, received {replies:?}")
        });
        let active = match replies.as_slice() {
            [] => Some(30),
            [(StreamEvent::Done(old), None)] if old.request_id == 30 && old.cancelled => Some(31),
            _ => None,
        };
        match &reply.0 {
            StreamEvent::Progress(p) => {
                assert_eq!(Some(p.request_id), active);
                if !sent && p.samples_done > 0 {
                    assert!(p.samples_done < 60_000, "request 30 already finished");
                    send(client, replacement);
                    sent = true;
                }
            }
            StreamEvent::Preparing(p) => assert_eq!(Some(p.request_id), active),
            StreamEvent::CapabilityChanged { .. } => {}
            StreamEvent::Done(done) if sent => {
                if done.request_id == 31 && !pinged {
                    send(client, &ClientMessage::Ping { nonce: 3031 });
                    pinged = true;
                }
                replies.push(reply);
            }
            StreamEvent::Frame(_) if sent => replies.push(reply),
            StreamEvent::Pong { nonce: 3031 } if pinged => return replies,
            other => panic!("unexpected pipelined event {other:?}"),
        }
    }
}

/// Both jobs use `FinalOnly`. There is exactly one payload, between the two terminal events.
fn check_replacement(replies: &[Reply], reference: &[Vec3]) -> Result<(), &'static str> {
    let [
        (StreamEvent::Done(old), None),
        (StreamEvent::Frame(frame), Some(bytes)),
        (StreamEvent::Done(new), None),
    ] = replies
    else {
        return Err("expected DONE, FRAME, DONE");
    };
    if (old.request_id, old.cancelled) != (30, true) {
        return Err("expected cancelled DONE(30)");
    }
    if (new.request_id, new.cancelled, new.stats.samples_done) != (31, false, 6) {
        return Err("expected successful DONE(31) with six samples");
    }
    if (frame.request_id, frame.first_sample, frame.samples) != (31, 0, 6)
        || (frame.width, frame.height) != (4, 4)
    {
        return Err("expected 4x4 FRAME(31) covering [0, 6)");
    }
    let mut pixels = [Vec3::ZERO; 16];
    let skipped = PayloadDecoder::new()
        .decode_and_add(frame.encoding, frame.raw_len, bytes, 4, 4, &mut pixels)
        .expect("valid radiance payload");
    if skipped != 0
        || pixels
            .iter()
            .chain(reference)
            .any(|pixel| !pixel.is_finite())
        || !close(&pixels, reference)
    {
        return Err("replacement pixels differ");
    }
    Ok(())
}

/// A viewer that hangs up mid-job: the workers it held are checked back in (idle) and the next
/// viewer's request is served by them.
///
/// Fails when a job whose viewer is gone keeps its lanes: the workers stay busy and the next
/// request waits for them.
#[test]
fn a_viewer_that_hangs_up_mid_job_returns_the_workers() {
    let handle = coordinator("jobs-hangup");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &render(
            20,
            scene(32, 32),
            (0, 60_000),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    assert!(
        read_until_progress(&mut client),
        "the job made progress before the hang-up"
    );
    drop(client);
    assert!(
        wait_for(WAIT, || registry.capacity().workers == 2
            && registry.workers().iter().all(|(_, idle)| *idle)),
        "both workers are checked back in"
    );

    let (_, mut next) = viewer(handle.viewer_addr, &viewer_bundle);
    let small = scene(4, 4);
    send(
        &mut next,
        &render(
            21,
            small.clone(),
            (0, 6),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut next, (4, 4), |_, _| {});
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 6);
    assert!(close(&transcript.sum, &trace_samples(&small, 0, 6, 2)));
}

/// Reads until the job has made progress (a `PROGRESS` with samples), then stops reading.
/// Returns whether it did (`false`: the request ended first).
fn read_until_progress(client: &mut ViewerStream) -> bool {
    let mut deadline = Deadline::standard();
    loop {
        let (event, _) = read_event(client, &mut deadline, || {
            "no progress with samples".to_owned()
        });
        match event {
            StreamEvent::Progress(p) if p.samples_done > 0 => return true,
            StreamEvent::Done(_) | StreamEvent::Error(_) => return false,
            _ => {}
        }
    }
}

/// `Interactive` on a `--render` coordinator started with `--interactive-workers 0` runs
/// on its own lane only: a joined worker never sees the request.
#[test]
fn an_interactive_request_with_render_uses_only_the_own_lane() {
    let handle =
        ServerFixture::coordinator_with("jobs-interactive", LivenessConfig::default(), |args| {
            args.render = true;
            args.compute_mode = crate::cli::ComputeMode::OnlyCpu;
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let renders = Arc::new(AtomicU32::new(0));
    spawn_dying_worker(
        (handle.worker_addr.unwrap(), &worker_bundle),
        capped(1 << 20),
        &renders,
    );
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    assert!(matches!(
        welcome.render.unwrap().backend,
        Backend::Coordinator { workers: 1, .. }
    ));
    let image = scene(8, 6);
    let mode = TransferMode::LiveProgressive;
    send(
        &mut client,
        &render(8, image.clone(), (0, 12), mode, RequestIntent::Interactive),
    );
    let transcript = collect(&mut client, (8, 6), |_, _| {});
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 12);
    assert_eq!(transcript.frame_samples, 12);
    assert!(close(&transcript.sum, &trace_samples(&image, 0, 12, 2)));
    assert_eq!(renders.load(Ordering::SeqCst), 0, "no worker took part");
    assert_eq!(registry.capacity().workers, 1);
}

/// A `--render` coordinator and a real joined worker cut a 44-sample request into eleven fixed
/// chunks of four, far more than three: every sample arrives once and the picture is the
/// single-machine one.
///
/// Fails when a chunk of the own lane or of the joined worker is dropped or merged twice (the
/// sample count or the sum differs).
#[test]
fn many_small_chunks_over_the_own_lane_and_a_joined_worker_sum_exactly() {
    let handle =
        ServerFixture::coordinator_with("jobs-small-chunks", LivenessConfig::default(), |args| {
            args.render = true;
            args.compute_mode = crate::cli::ComputeMode::OnlyCpu;
        });
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            batch: PoolConfig {
                policy: ChunkPolicy::fixed(4),
                ..JobConfig::default().batch
            },
            ..fan_out_config()
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    send(
        &mut client,
        &render(
            12,
            image.clone(),
            (2, 44),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let transcript = collect(&mut client, (8, 6), |_, _| {});

    let done = transcript.done.expect("DONE");
    assert_eq!(done.stats.samples_done, 44);
    assert_eq!(transcript.frame_samples, 44, "every sample once");
    assert!(close(&transcript.sum, &trace_samples(&image, 2, 44, 2)));
    assert!(
        registry.checkouts() >= 1,
        "the joined worker was taken as a lane"
    );
}

/// A request larger than every joined worker's `max_pixels` (and no own lane) is refused
/// with a clear `UNSUPPORTED_REQUEST`; a job past the memory cap with
/// `CONNECTION_LIMIT_REACHED`.
#[test]
fn requests_no_lane_can_take_are_refused_clearly() {
    let handle =
        ServerFixture::coordinator_with("jobs-refused", LivenessConfig::default(), |args| {
            args.max_job_memory_mib = 1;
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let renders = Arc::new(AtomicU32::new(0));
    let cap = 150 * 150;
    spawn_dying_worker(
        (handle.worker_addr.unwrap(), &worker_bundle),
        capped(cap),
        &renders,
    );
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &render(
            9,
            scene(160, 160),
            (0, 4),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let error = collect(&mut client, (160, 160), |_, _| {})
        .error
        .expect("a refusal");
    assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
    assert!(error.message.contains("max_pixels"), "{}", error.message);

    // 150 x 150 fits the worker, but a job is charged 150 * 150 * 48 bytes (~1.03 MiB),
    // more than the whole 1 MiB budget.
    assert!(crate::coordinator::job_bytes(150, 150) > 1024 * 1024);
    send(
        &mut client,
        &render(
            10,
            scene(150, 150),
            (0, 4),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let error = collect(&mut client, (150, 150), |_, _| {})
        .error
        .expect("a refusal");
    assert_eq!(
        error.code,
        error_codes::CONNECTION_LIMIT_REACHED,
        "{}",
        error.message
    );
    assert!(
        error.message.contains("--max-job-memory-mib"),
        "{}",
        error.message
    );
    assert_eq!(renders.load(Ordering::SeqCst), 0);
}

/// Interactive-worker pin end to end: a render-less coordinator started with
/// `--pin-interactive-worker slowbox` hands a live-view request to the pinned worker (the fake
/// counts the request, then dies on it). It is the only worker connected, so the job ends with
/// `ALL_WORKERS_LOST` -- the one outcome of that setup. Pinned-before-faster ranking is pinned
/// by the plan unit tests (`an_available_pinned_worker_is_used_first`). With the pinned worker
/// gone and `box` joined, the next live-view request completes on `box` with the picture a
/// single machine makes of it.
#[test]
fn a_pinned_worker_takes_the_live_view_first_and_falls_back_when_gone() {
    let handle = ServerFixture::coordinator_with("jobs-pin", LivenessConfig::default(), |args| {
        args.pin_interactive_worker = Some("slowbox".to_string());
    });
    let (viewer_bundle, fast_bundle) = bundles(&handle);
    let pinned_bundle = handle.bundle("slowbox", PeerRole::Worker);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    let renders = Arc::new(AtomicU32::new(0));
    let one_thread = RenderCapability {
        backend: Backend::Cpu { threads: 1 },
        ..capped(1 << 20)
    };
    spawn_dying_worker((worker_addr, &pinned_bundle), one_thread, &renders);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 6);
    let live = |id| {
        render(
            id,
            image.clone(),
            (0, 4),
            TransferMode::LiveProgressive,
            RequestIntent::Interactive,
        )
    };
    send(&mut client, &live(5));
    let first = collect(&mut client, (8, 6), |_, _| {});
    assert_eq!(
        renders.load(Ordering::SeqCst),
        1,
        "the pinned worker got the live-view request first"
    );
    // The pinned worker is the only joined worker and it died on the request: a render-less
    // live-view job (`Fastest(1)`, no own lane) has no lane left, so it ends with
    // ALL_WORKERS_LOST and no DONE (job/mod.rs: "Every lane lost"). No other worker is
    // connected yet, so this is the only possible outcome; a second worker joining mid-job
    // would race the pool's end against the late feed and is not what this test decides.
    assert!(first.done.is_none(), "no DONE after the last lane died");
    let error = first.error.expect("ALL_WORKERS_LOST ends the request");
    assert_eq!(error.code, error_codes::ALL_WORKERS_LOST);

    assert!(wait_for(WAIT, || registry.capacity().workers == 0));
    spawn_worker(&handle, &fast_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    send(&mut client, &live(6));
    let transcript = collect(&mut client, (8, 6), |_, _| {});
    let done = transcript.done.expect("the fallback worker completes it");
    assert_eq!((done.request_id, done.stats.samples_done), (6, 4));
    assert_eq!(transcript.frame_samples, 4);
    assert!(close(&transcript.sum, &trace_samples(&image, 0, 4, 2)));
    assert_eq!(renders.load(Ordering::SeqCst), 1);
}
