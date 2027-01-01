//! Whole requests through `run_stream_with`: a `DisplayOnly` request and a request for a posed
//! scene, each from the producer's first chunk to `DONE`.

use super::fixtures::{decode_events, tiny_scene};
use crate::stream_emit::{
    Output, ProducerOutcome, ProducerSink, StreamOutcome, StreamSpec, TimeoutRead, TimeoutWrite,
    run_stream_with,
};
use glam::Vec3;
use pleochroma_net::messages::{
    PayloadEncoding, RenderRequest, RequestIntent, StreamConfig, StreamEvent, TransferMode,
};
use std::{
    io::{Read, Write},
    time::Duration,
};

/// A connection double with nothing to read; everything written is kept.
struct Wire {
    written: Vec<u8>,
}

impl Read for Wire {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Wire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for Wire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

fn run(request: &RenderRequest) -> Vec<StreamEvent> {
    run_chunks(request, &[1])
}

/// Streams `request` whose producer lands one chunk per entry of `chunks` (its sample count),
/// then completes.
fn run_chunks(request: &RenderRequest, chunks: &[u32]) -> Vec<StreamEvent> {
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let chunks = chunks.to_vec();
    let spec = StreamSpec {
        request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    };
    let mut wire = Wire {
        written: Vec::new(),
    };
    let data = vec![Vec3::new(0.5, 0.25, 0.75); pixels];
    let (outcome, _) = run_stream_with(&mut wire, &spec, move |sink: ProducerSink| {
        for done in chunks {
            sink.add_chunk(done, &data, pleochroma_net::messages::LostLight::NONE);
        }
        sink.finish(ProducerOutcome::Complete {
            final_total: None,
            reclaimed_samples: 0,
        });
    })
    .expect("the stream ends cleanly");
    assert_eq!(outcome, StreamOutcome::Completed);
    decode_events(&wire.written)
}

fn request(mode: TransferMode, pose: [f32; 3]) -> RenderRequest {
    let mut scene = tiny_scene();
    scene.stone_pose = pose;
    RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 31,
        scene,
        first_sample: 0,
        samples: 1,
        stream: StreamConfig {
            transfer_mode: mode,
            cadence_ms: 100,
            preview: None,
        },
    }
}

fn has_display_frame(events: &[StreamEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, StreamEvent::DisplayFrame(_)))
}

/// A `DisplayOnly` request ends with a denoised `DISPLAY_FRAME` and `DONE`, and never sends the
/// radiance `FRAME` the other modes use.
#[test]
fn a_display_only_request_ends_with_a_display_frame_and_done() {
    let events = run(&request(TransferMode::DisplayOnly, [0.0, 0.0, 0.0]));

    assert!(has_display_frame(&events), "{events:?}");
    assert!(
        !events.iter().any(|e| matches!(e, StreamEvent::Frame(_))),
        "{events:?}"
    );
    assert!(
        matches!(events.last(), Some(StreamEvent::Done(_))),
        "{events:?}"
    );
}

/// Every sample of a `LiveProgressive` request reaches the client in some `FRAME`,
/// whichever of the chunks a cadence tick caught and whichever `emit_final` still owed: the
/// `samples` of all `FRAME`s add up to the request's.
#[test]
fn the_frames_of_a_live_request_carry_all_of_its_samples() {
    let mut request = request(TransferMode::LiveProgressive, [0.0, 0.0, 0.0]);
    request.samples = 8;
    let events = run_chunks(&request, &[2, 3, 3]);

    let sent: u32 = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Frame(header) => Some(header.samples),
            _ => None,
        })
        .sum();
    assert_eq!(sent, request.samples, "{events:?}");
    assert!(
        matches!(events.last(), Some(StreamEvent::Done(_))),
        "{events:?}"
    );
}

/// A scene with a stone pose goes through the emitter like an upright one: the pose is the
/// renderer's business, so the stream still carries its `FRAME` and ends with `DONE`.
#[test]
fn a_posed_scene_streams_through_the_emitter() {
    let events = run(&request(TransferMode::FinalOnly, [40.0, 100.0, 25.0]));

    assert!(
        events.iter().any(|e| matches!(e, StreamEvent::Frame(_))),
        "{events:?}"
    );
    assert!(
        matches!(events.last(), Some(StreamEvent::Done(_))),
        "{events:?}"
    );
}

/// The same posed scene through the denoised picture path.
#[test]
fn a_posed_scene_streams_a_display_frame() {
    let events = run(&request(TransferMode::DisplayOnly, [40.0, 100.0, 25.0]));

    assert!(has_display_frame(&events), "{events:?}");
    assert!(
        matches!(events.last(), Some(StreamEvent::Done(_))),
        "{events:?}"
    );
}
