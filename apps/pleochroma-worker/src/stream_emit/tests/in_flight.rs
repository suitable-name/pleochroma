//! What a streaming connection does with the messages that arrive while it renders, and which
//! write bound it leaves behind, end to end through [`run_stream_with`].
//!
//! The wire is scripted: it hands out its bytes, then reports "nothing pending" and tells the
//! producer (through a channel, not a clock) that every scripted message has been read. The
//! producer finishes only then, so each message is read by the loop before the request ends.

use super::fixtures::{decode_events, tiny_scene};
use crate::stream_emit::{
    Output, ProducerOutcome, ProducerSink, StreamOutcome, StreamSpec, TimeoutRead, TimeoutWrite,
    run_stream_with,
};
use glam::Vec3;
use pleochroma_net::messages::{
    ClientMessage, PayloadEncoding, RenderRequest, RequestIntent, StreamConfig, StreamEvent,
    TiltCurvesRequest, TiltCurvesResponse, TransferMode, error_codes, write_message,
};
use std::{
    io::{Cursor, ErrorKind, Read, Write},
    sync::mpsc,
    time::Duration,
};

/// A connection double: the scripted client bytes, then silence. Everything written and every
/// write timeout set on it is kept.
struct ScriptedWire {
    input: Cursor<Vec<u8>>,
    drained: Option<mpsc::Sender<()>>,
    written: Vec<u8>,
    write_timeouts: Vec<Option<Duration>>,
}

impl Read for ScriptedWire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.input.read(buf)?;
        if read > 0 {
            return Ok(read);
        }
        // Everything scripted has been read: let the producer finish.
        if let Some(drained) = self.drained.take() {
            let _ = drained.send(());
        }
        Err(std::io::Error::new(
            ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for ScriptedWire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for ScriptedWire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for ScriptedWire {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.write_timeouts.push(duration);
        Ok(())
    }
}

fn request() -> RenderRequest {
    RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 5,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 1,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 250,
            preview: None,
        },
    }
}

/// Streams [`request`] over a wire that first delivers `script`, and returns the wire after the
/// request has completed.
fn stream_with_script(script: &[ClientMessage]) -> ScriptedWire {
    let mut input = Vec::new();
    for message in script {
        write_message(&mut input, message).expect("the message encodes");
    }
    let (drained_tx, drained_rx) = mpsc::channel();
    let mut wire = ScriptedWire {
        input: Cursor::new(input),
        drained: Some(drained_tx),
        written: Vec::new(),
        write_timeouts: Vec::new(),
    };
    let request = request();
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let spec = StreamSpec {
        request: &request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    };
    let (outcome, next) = run_stream_with(&mut wire, &spec, move |sink: ProducerSink| {
        let _ = drained_rx.recv();
        sink.add_chunk(
            1,
            &vec![Vec3::ZERO; pixels],
            pleochroma_net::messages::LostLight::NONE,
        );
        sink.finish(ProducerOutcome::Complete {
            final_total: None,
            reclaimed_samples: 0,
        });
    })
    .expect("the stream ends cleanly");
    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(next.is_none());
    wire
}

/// A request that is not a render, pipelined behind a streaming render, is refused in its own
/// reply family with `REQUEST_IN_FLIGHT` and its own id, and a `PING` gets its `PONG`; the
/// render still completes. Nothing is queued.
#[test]
fn a_request_pipelined_during_a_stream_is_refused_and_a_ping_is_answered() {
    let tilt = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
        request_id: 77,
        scene: tiny_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    }));
    let wire = stream_with_script(&[tilt, ClientMessage::Ping { nonce: 41 }]);

    // The loop polls before it emits, so the refusal is the first thing on the wire.
    let mut cursor = &wire.written[..];
    let response: TiltCurvesResponse = crate::test_support::wire::read_reply(&mut cursor);
    let TiltCurvesResponse::Error(error) = response else {
        panic!("expected the tilt envelope's error, got {response:?}");
    };
    assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
    assert_eq!(error.request_id, Some(77));

    let events = decode_events(cursor);
    assert!(
        events.contains(&StreamEvent::Pong { nonce: 41 }),
        "the ping is answered: {events:?}"
    );
    assert!(
        events.iter().any(|e| matches!(e, StreamEvent::Done(_))),
        "the render itself still completes: {events:?}"
    );
}

/// The zones of the request pipelined behind a streaming render (a `ZoningPayload` read
/// by the emitter's poll) are kept for that request, not dropped and not answered: nothing is
/// written for them, the render completes, and the request that follows claims them by id. The
/// stash is the connection thread's, which is this thread.
#[test]
fn zones_pipelined_behind_a_stream_are_kept_for_the_next_request() {
    use pleochroma_net::messages::ZoningPayload;

    crate::serve::zoning::clear();
    let zones = || ZoningPayload {
        request_id: 93,
        materials: Vec::new(),
    };
    let wire = stream_with_script(&[ClientMessage::ZoningPayload(Box::new(zones()))]);

    let events = decode_events(&wire.written);
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, StreamEvent::Error(_) | StreamEvent::Pong { .. })),
        "the zones are not answered: {events:?}"
    );
    assert!(
        events.iter().any(|e| matches!(e, StreamEvent::Done(_))),
        "the render itself still completes: {events:?}"
    );
    assert_eq!(crate::serve::zoning::take(93), Some(zones()));
    assert!(crate::serve::zoning::take(93).is_none(), "claimed once");
}

/// Every end of a request leaves the connection's standing write bound behind, never
/// "blocking" (`None`).
#[test]
fn a_finished_stream_puts_the_standing_write_timeout_back() {
    let wire = stream_with_script(&[]);

    let mut reference = ScriptedWire {
        input: Cursor::new(Vec::new()),
        drained: None,
        written: Vec::new(),
        write_timeouts: Vec::new(),
    };
    crate::serve::ConnectionTimeouts::default().arm_standing_write(&mut reference);
    let standing = reference.write_timeouts[0];
    assert!(standing.is_some(), "the standing bound is a real bound");

    assert_eq!(wire.write_timeouts.last(), Some(&standing));
    assert!(
        wire.write_timeouts.len() >= 2,
        "the stream set its own bound first: {:?}",
        wire.write_timeouts
    );
}
