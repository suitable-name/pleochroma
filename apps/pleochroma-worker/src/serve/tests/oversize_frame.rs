//! A viewer's control frame over `MAX_CONTROL_FRAME_LEN` is answered the same way wherever the
//! connection reads it: an `ERROR` (`VALIDATION_FAILED`) that names the size and the limit,
//! then the connection ends. The answer lives in the one reader every viewer-facing read goes
//! through (`crate::poll::poll_control_frame`), so a read that forgets it cannot exist.

use super::fixtures::{DuplexHalf, heavier_scene, live_progressive, test_db};
use crate::{
    serve::{connection::LibraryMode, handle_connection, poll_for_cancel},
    stream_emit::{TimeoutCache, poll_raw_client_message},
};
use pleochroma_net::{
    framing::{FramingError, MAX_CONTROL_FRAME_LEN},
    handshake,
    messages::{
        ClientMessage, NetError, RenderRequest, RequestIntent, StreamEvent, Welcome,
        error_codes::VALIDATION_FAILED, read_message, read_stream_event, write_message,
    },
};
use std::{io::Cursor, time::Duration};

/// A length prefix one over the bound, and nothing behind it.
fn oversized_prefix() -> Vec<u8> {
    (MAX_CONTROL_FRAME_LEN + 1).to_le_bytes().to_vec()
}

/// Asserts that `out`, from its current position, holds one `ERROR` naming the claimed length and
/// the bound, and nothing after it.
fn assert_the_size_refusal_and_nothing_after(out: &mut Cursor<Vec<u8>>) {
    let (event, payload) = read_stream_event(out).expect("the refusal is written");
    assert!(payload.is_none());
    let StreamEvent::Error(error) = event else {
        panic!("an ERROR event, got {event:?}");
    };
    assert_eq!(error.code, VALIDATION_FAILED);
    assert_eq!(error.request_id, None);
    assert!(
        error
            .message
            .contains(&(MAX_CONTROL_FRAME_LEN + 1).to_string())
            && error.message.contains(&MAX_CONTROL_FRAME_LEN.to_string()),
        "the refusal names the claimed size and the limit: {}",
        error.message
    );
    assert_eq!(
        usize::try_from(out.position()).unwrap(),
        out.get_ref().len(),
        "the connection ends after the refusal"
    );
}

const fn is_too_large(error: &NetError) -> bool {
    matches!(
        error,
        NetError::Framing(FramingError::FrameTooLarge { max, .. }) if *max == MAX_CONTROL_FRAME_LEN
    )
}

/// The `CANCEL` poll of an analysis request, a live pass and the coordinator's relay.
#[test]
fn the_cancel_poll_answers_an_oversized_frame() {
    let mut stream = DuplexHalf::new(oversized_prefix());
    let timeouts = crate::serve::ConnectionTimeouts::default();
    let result = poll_for_cancel(
        &mut stream,
        1,
        LibraryMode::Refuse,
        &timeouts.replies(timeouts.request_write),
    );
    assert!(
        result.as_ref().is_err_and(is_too_large),
        "{:?}",
        result.is_ok()
    );
    assert_the_size_refusal_and_nothing_after(&mut Cursor::new(stream.out));
}

/// The raw poll of a streaming request, a batch session, the watch of an analysis and the wait
/// for an asset.
#[test]
fn the_raw_client_poll_answers_an_oversized_frame() {
    let mut stream = DuplexHalf::new(oversized_prefix());
    let mut timeouts = TimeoutCache::new();
    let result = poll_raw_client_message(
        &mut stream,
        &crate::serve::ConnectionTimeouts::default().standing_replies(),
        Duration::from_millis(1),
        &mut timeouts,
    );
    assert!(
        result.as_ref().is_err_and(is_too_large),
        "{:?}",
        result.is_ok()
    );
    assert_the_size_refusal_and_nothing_after(&mut Cursor::new(stream.out));
}

/// A frame exactly at the bound is not refused by the size check (it is then read, and the
/// scripted peer has nothing behind the prefix): no `ERROR` is written for it.
#[test]
fn a_frame_at_the_bound_is_not_answered_as_oversized() {
    let mut stream = DuplexHalf::new(MAX_CONTROL_FRAME_LEN.to_le_bytes().to_vec());
    stream.closed = true;
    let mut timeouts = TimeoutCache::new();
    let result = poll_raw_client_message(
        &mut stream,
        &crate::serve::ConnectionTimeouts::default().standing_replies(),
        Duration::from_millis(1),
        &mut timeouts,
    );
    assert!(result.is_err(), "the frame is cut short");
    assert!(
        stream.out.is_empty(),
        "nothing is written: {:?}",
        stream.out
    );
}

/// While a stream is running: the viewer sends a frame over the bound after its render request;
/// it gets the `ERROR` naming the limit, then the connection ends.
#[test]
fn a_viewer_that_sends_an_oversized_frame_during_a_stream_is_answered_and_dropped() {
    let mut input = Vec::new();
    write_message(&mut input, &handshake::local_hello()).unwrap();
    let request = RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 17,
        scene: heavier_scene(),
        first_sample: 0,
        samples: 64,
        stream: live_progressive(0),
    };
    write_message(&mut input, &ClientMessage::RenderRequest(Box::new(request))).unwrap();
    input.extend_from_slice(&oversized_prefix());

    let mut duplex = DuplexHalf::new(input);
    let result = handle_connection(&mut duplex, 2, &test_db());
    assert!(result.is_err(), "the connection ends with an error");

    let mut out = Cursor::new(duplex.out);
    let _welcome: Welcome = read_message(&mut out).unwrap();
    // The request's own events come first (the stream was running); the refusal is the last
    // thing written.
    let mut last_error = None;
    while usize::try_from(out.position()).unwrap() < out.get_ref().len() {
        let (event, _) = read_stream_event(&mut out).expect("whole events only");
        if let StreamEvent::Error(error) = event {
            assert!(last_error.is_none(), "one refusal only");
            last_error = Some(error);
        } else {
            assert!(last_error.is_none(), "nothing follows the refusal");
        }
    }
    let error = last_error.expect("the viewer is told why");
    assert_eq!(error.code, VALIDATION_FAILED);
    assert!(
        error
            .message
            .contains(&(MAX_CONTROL_FRAME_LEN + 1).to_string())
            && error.message.contains(&MAX_CONTROL_FRAME_LEN.to_string()),
        "{}",
        error.message
    );
}
