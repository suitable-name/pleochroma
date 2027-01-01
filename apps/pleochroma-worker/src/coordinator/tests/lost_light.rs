//! What joined workers lose to failed crystal boundary solves reaches the viewer through
//! the coordinator, in the frames of a render and in the header of a finished picture.
//!
//! The coordinator has no lane of its own, so every sample comes from the joined workers: real
//! ones spawned with the injected failing channel, or scripted ones that name a fixed loss.

use super::{
    batch_support::{batch, collect_batch, connect, items, send_batch, wait_for_batch_workers},
    fake_workers::{Fault, Serving, spawn_lossy_batch_worker, spawn_serving_worker},
    fixtures::{bundles, coordinator},
    support::{Deadline, read_event, render, send, spawn_worker, viewer},
};
use crate::{
    coordinator::JobConfig,
    test_support::{
        WAIT, scene,
        server::{fan_out_config, wait_for},
        zircon_scene,
    },
};
use pleochroma::optics::raytracer::InjectedFieldSolveFailure;
use pleochroma_dispatch::{ChunkPolicy, PoolConfig};
use pleochroma_net::messages::{
    ClientMessage, FinalImageRequest, FinalOutput, LostLight, RequestIntent, StreamEvent,
    TransferMode, WireColorSpace,
};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

/// What the two scripted lanes say their chunk lost.
const FIRST: LostLight = LostLight {
    solves: 5,
    pixels: 3,
};
const SECOND: LostLight = LostLight {
    solves: 11,
    pixels: 7,
};

/// What the viewer is told of a 40-sample render split into two 20-sample chunks over two
/// scripted lanes, each held until both have a chunk: the sum of the frames and the last
/// display frame's loss. The second lane answers as `second` says.
fn told_by_two_lanes(
    label: &str,
    mode: TransferMode,
    losses: [LostLight; 2],
    fault: Fault,
) -> (LostLight, Option<LostLight>, [u32; 2]) {
    let handle = coordinator(label);
    // A progressive request is chunked by the interactive pool, whose sizes follow the
    // measured speed; a fixed size makes the split two chunks of 20 on any machine.
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            interactive: PoolConfig {
                policy: ChunkPolicy::fixed(20),
                ..JobConfig::default().interactive
            },
            ..fan_out_config()
        });
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();
    let arrivals = [Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0))];
    let both = Arc::new(AtomicU32::new(0));
    let answered = [Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0))];
    let faults = [Fault::None, fault];
    for (index, lost) in losses.into_iter().enumerate() {
        // Both count into `both`; a lane that answers correctly waits for two arrivals.
        let counter = if fault == Fault::None {
            Arc::clone(&both)
        } else {
            Arc::clone(&arrivals[index])
        };
        let hold_until = match (fault, index) {
            (Fault::None, _) => Some((Arc::clone(&both), 2)),
            // The sound lane holds its chunk until the faulty one has the other.
            (_, 0) => Some((Arc::clone(&arrivals[1]), 1)),
            _ => None,
        };
        spawn_serving_worker(
            (worker_addr, &worker_bundle),
            Serving {
                arrivals: counter,
                hold_until,
                answered: Arc::clone(&answered[index]),
                fault: faults[index],
                lost,
                ..Serving::plain()
            },
        );
    }
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));
    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    send(
        &mut client,
        &render(3, scene(8, 6), (0, 40), mode, RequestIntent::Batch),
    );
    let mut frames = LostLight::NONE;
    let mut display = None;
    let mut deadline = Deadline::standard();
    loop {
        let (event, _) = read_event(&mut client, &mut deadline, || label.to_owned());
        match event {
            StreamEvent::Frame(header) => frames = frames.add(header.lost, 48),
            StreamEvent::DisplayFrame(header) => display = Some(header.lost),
            StreamEvent::Done(_) => break,
            StreamEvent::Error(error) => panic!("{error:?}"),
            _ => {}
        }
    }
    let answered = [
        answered[0].load(Ordering::SeqCst),
        answered[1].load(Ordering::SeqCst),
    ];
    (frames, display, answered)
}

/// Fails when one of two lanes' losses is missing from the viewer's total, or one is
/// counted twice.
#[test]
fn two_lanes_that_both_report_add_up() {
    let (frames, _, answered) = told_by_two_lanes(
        "lost-two",
        TransferMode::LiveProgressive,
        [FIRST, SECOND],
        Fault::None,
    );
    assert_eq!(answered, [1, 1], "one chunk each");
    assert_eq!(
        frames,
        LostLight {
            solves: 16,
            pixels: 10
        }
    );
}

/// Fails when the losses of a refused frame are counted, or a requeued chunk's are not
/// counted exactly once by the lane that traced it in the end.
#[test]
fn a_requeued_chunk_counts_once() {
    let (frames, _, answered) = told_by_two_lanes(
        "lost-requeue",
        TransferMode::LiveProgressive,
        [FIRST, SECOND],
        Fault::OutsideChunk,
    );
    assert_eq!(answered[0], 2, "the sound lane traced both chunks");
    assert_eq!(
        frames,
        LostLight {
            solves: 10,
            pixels: 6
        }
    );
}

/// Fails when a display-only stream's last picture does not carry the losses of all its
/// samples, or a clean one carries any.
#[test]
fn a_display_only_stream_carries_the_cumulative_loss() {
    let clean = told_by_two_lanes(
        "lost-display-clean",
        TransferMode::DisplayOnly,
        [LostLight::NONE, LostLight::NONE],
        Fault::None,
    );
    assert_eq!(clean.1, Some(LostLight::NONE));
    let (_, display, _) = told_by_two_lanes(
        "lost-display",
        TransferMode::DisplayOnly,
        [FIRST, SECOND],
        Fault::None,
    );
    assert_eq!(
        display,
        Some(LostLight {
            solves: 16,
            pixels: 10
        })
    );
}

/// Fails when the coordinator drops or changes the loss of a relayed batch picture.
#[test]
fn a_relayed_batch_picture_keeps_its_loss() {
    let handle = coordinator("lost-batch");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let worker_addr = handle.worker_addr.unwrap();
    spawn_lossy_batch_worker((worker_addr, &worker_bundle), 4, FIRST);
    wait_for_batch_workers(&handle, 1);
    let (mut client, _) = connect(&handle, &viewer_bundle);
    send_batch(&mut client, &batch(5, items(2, (8, 6), 1)));
    let mut told = Vec::new();
    let transcript = collect_batch(&mut client, 5, |_, event| {
        if let StreamEvent::BatchItemDone(header) = event {
            told.push(header.lost);
        }
    });
    assert_eq!(transcript.done.len(), 2);
    assert_eq!(told, [FIRST, FIRST]);
}

/// Fails when the coordinator drops or changes the loss of a relayed live pass.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn a_relayed_live_pass_keeps_its_loss() {
    use super::fake_workers::{Step, cpu_capability, spawn_fake};
    use pleochroma::renderer::adaptive::LiveTiles;
    use pleochroma_net::messages::{LivePassHeader, LivePassRequest, LiveTileSet};

    let handle = coordinator("lost-live");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_fake(
        (handle.worker_addr.unwrap(), &worker_bundle),
        "fake-lossy-live-worker",
        (cpu_capability(), 0),
        |tls, message| {
            let ClientMessage::LivePassRequest(request) = message else {
                return Step::Stay;
            };
            let pixels = request.live_tiles().unwrap().pixel_count();
            let payload = vec![0_u8; usize::try_from(pixels).unwrap() * 24];
            let header = LivePassHeader {
                request_id: request.request_id,
                first_sample: request.first_sample,
                samples: request.samples,
                live_pixels: u32::try_from(pixels).unwrap(),
                payload_len: u32::try_from(payload.len()).unwrap(),
                lost: FIRST,
            };
            let event = StreamEvent::LivePass(header);
            match pleochroma_net::messages::write_stream_event(tls, &event, Some(&payload)) {
                Ok(()) => Step::Stay,
                Err(_) => Step::HangUp,
            }
        },
    );
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(8, 8);
    let live = LiveTiles::all(8, 8, 8);
    send(
        &mut client,
        &ClientMessage::LivePassRequest(Box::new(LivePassRequest {
            request_id: 11,
            scene: image,
            first_sample: 0,
            samples: 2,
            live: LiveTileSet::from_live(&live),
        })),
    );
    let mut deadline = Deadline::standard();
    let header = loop {
        let (event, _) = read_event(&mut client, &mut deadline, || "live pass".to_owned());
        match event {
            StreamEvent::LivePass(header) => break header,
            StreamEvent::Error(error) => panic!("{error:?}"),
            _ => {}
        }
    };
    assert_eq!((header.request_id, header.lost), (11, FIRST));
}

/// The picture both requests render.
const SIZE: (u32, u32) = (9, 7);

/// What the frames of a render and the header of a finished picture say was lost, on a
/// coordinator of two joined workers that fail channel `failing`.
fn told(label: &str, failing: Option<usize>) -> [LostLight; 2] {
    let handle = coordinator(label);
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    {
        let _injected = InjectedFieldSolveFailure::inherit(failing);
        spawn_worker(&handle, &worker_bundle);
        spawn_worker(&handle, &worker_bundle);
    }
    assert!(wait_for(WAIT, || registry.capacity().workers == 2));
    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let (width, height) = SIZE;
    let pixels = u64::from(width) * u64::from(height);
    let picture = ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
        request_id: 2,
        scene: zircon_scene(width, height),
        first_sample: 0,
        samples: 8,
        width,
        height,
        color_space: WireColorSpace::Srgb,
        output: FinalOutput::PngRgba8,
        viewer_samples: 0,
    }));
    let stream = render(
        1,
        zircon_scene(width, height),
        (0, 8),
        TransferMode::LiveProgressive,
        RequestIntent::Batch,
    );
    let mut frames = LostLight::NONE;
    let mut finished = LostLight::NONE;
    for request in [stream, picture] {
        send(&mut client, &request);
        let mut deadline = Deadline::standard();
        loop {
            let (event, _) = read_event(&mut client, &mut deadline, || label.to_owned());
            match event {
                StreamEvent::Frame(header) => frames = frames.add(header.lost, pixels),
                StreamEvent::FinalImage(header) => finished = header.lost,
                StreamEvent::Done(_) => break,
                StreamEvent::Error(error) => panic!("{error:?}"),
                _ => {}
            }
        }
    }
    [frames, finished]
}

/// Fails when the coordinator drops what its workers report, in either reply.
#[test]
fn what_joined_workers_lose_reaches_the_viewer() {
    assert_eq!(told("lost-clean", None), [LostLight::NONE, LostLight::NONE]);
    let replies = told("lost-injected", Some(3));
    let pixels = SIZE.0 * SIZE.1;
    for lost in replies {
        assert!(lost.pixels > 0 && lost.pixels <= pixels, "{lost:?}");
        assert!(lost.solves >= u64::from(lost.pixels), "{lost:?}");
    }
}
