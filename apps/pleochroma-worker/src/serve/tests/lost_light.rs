//! A reply whose pictures lost light to a failed crystal boundary solve says so.
//!
//! Each path is driven through the real connection handler twice, without and with the
//! injected failing channel, which the test thread hands to the threads that trace.

use super::fixtures::{DuplexHalf, final_only, test_db};
use crate::{serve::handle_connection, test_support::zircon_scene};
use pleochroma::optics::raytracer::InjectedFieldSolveFailure;
#[cfg(feature = "adaptive-sampling")]
use pleochroma::renderer::adaptive::LiveTiles;
#[cfg(feature = "adaptive-sampling")]
use pleochroma_net::messages::{LivePassRequest, LiveTileSet};
use pleochroma_net::{
    handshake,
    messages::{
        BatchItem, BatchRenderRequest, BatchReply, ClientMessage, LostLight, RenderRequest,
        RequestIntent, StreamEvent, write_hello_message, write_message,
    },
};
use std::io::Cursor;

/// The channel made to fail.
const FAILED: usize = 3;

/// The events a scripted connection answers `message` with, read until `last` accepts one.
/// Heartbeats are among them.
fn replies(message: &ClientMessage, last: fn(&StreamEvent) -> bool) -> Vec<StreamEvent> {
    let mut input = Vec::new();
    write_hello_message(&mut input, &handshake::local_hello_zoning()).unwrap();
    write_message(&mut input, message).unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_connection(&mut duplex, 2, &test_db()).unwrap();
    let mut out = Cursor::new(duplex.out);
    // The WELCOME frame (and the zoning marker after it) is in its own frame.
    pleochroma_net::framing::read_frame(&mut out).unwrap();
    let mut events = Vec::new();
    loop {
        let (event, _) = pleochroma_net::messages::read_stream_event(&mut out).unwrap();
        let done = last(&event);
        events.push(event);
        if done {
            return events;
        }
    }
}

/// `loss` of a clean run of `run` is empty, and of a run with a failing channel names pixels
/// of the `pixels`-pixel picture.
fn assert_told(pixels: u32, run: impl Fn() -> LostLight) {
    assert_eq!(run(), LostLight::NONE, "a clean reply");
    let _injected = InjectedFieldSolveFailure::channel(FAILED);
    let lost = run();
    assert!(lost.pixels > 0 && lost.pixels <= pixels, "{lost:?}");
    assert!(lost.solves >= u64::from(lost.pixels), "{lost:?}");
}

/// Fails when the frames of a stream do not carry what their samples lost.
#[test]
fn a_render_stream_tells_what_its_frames_lost() {
    let scene = zircon_scene(4, 4);
    let pixels = scene.width * scene.height;
    let request = ClientMessage::RenderRequest(Box::new(RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 5,
        scene,
        first_sample: 0,
        samples: 4,
        stream: final_only(0),
    }));
    assert_told(pixels, || {
        let events = replies(&request, |event| {
            matches!(event, StreamEvent::Done(_) | StreamEvent::Error(_))
        });
        let mut lost = LostLight::NONE;
        for event in events {
            if let StreamEvent::Frame(header) = event {
                lost = lost.add(header.lost, u64::from(pixels));
            }
        }
        lost
    });
}

/// Fails when a live pass reply does not carry what the pass lost.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn a_live_pass_tells_what_it_lost() {
    let scene = zircon_scene(4, 4);
    let pixels = scene.width * scene.height;
    let live = LiveTiles::all(scene.width, scene.height, 8);
    let request = ClientMessage::LivePassRequest(Box::new(LivePassRequest {
        request_id: 7,
        scene,
        first_sample: 0,
        samples: 4,
        live: LiveTileSet::from_live(&live),
    }));
    assert_told(pixels, || {
        let events = replies(&request, |event| {
            matches!(event, StreamEvent::LivePass(_) | StreamEvent::Error(_))
        });
        match events.last() {
            Some(StreamEvent::LivePass(header)) => header.lost,
            other => panic!("expected LIVE_PASS, got {other:?}"),
        }
    });
}

/// Fails when a batch item's answer does not carry what its picture lost.
#[test]
fn a_batch_item_tells_what_its_picture_lost() {
    let scene = zircon_scene(4, 4);
    let (width, height) = (scene.width, scene.height);
    let request = ClientMessage::BatchRenderRequest(Box::new(BatchRenderRequest {
        request_id: 9,
        reply: BatchReply::FinalPng,
        items: vec![BatchItem {
            item_id: 0,
            scene,
            first_sample: 0,
            samples: 4,
            width,
            height,
        }],
    }));
    assert_told(width * height, || {
        let events = replies(&request, |event| {
            matches!(event, StreamEvent::BatchDone(_) | StreamEvent::Error(_))
        });
        events
            .iter()
            .find_map(|event| match event {
                StreamEvent::BatchItemDone(header) => Some(header.lost),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no picture in {events:?}"))
    });
}
