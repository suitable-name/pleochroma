//! The single replies of a connection that serves no request (a library reply, a `PONG`, the
//! refusal of a request) are bound by one deadline for the whole reply in every build, the
//! library-only one included: a peer that takes one byte per interval cannot keep one alive.

use super::handle_non_render_message;
use crate::{
    blocks::clock::Clock,
    serve::ConnectionTimeouts,
    test_support::{clock::ManualClock, trickle::TricklePeer},
};
use pleochroma_net::messages::ClientMessage;
use std::time::Duration;

/// A peer that takes one byte per second under a bound of 5 s, and the replies that bound it.
fn trickling(
    clock: &ManualClock,
) -> (
    TricklePeer<'_>,
    crate::serve::ReplyWrites<&ManualClock>,
    Duration,
) {
    let bound = Duration::from_secs(5);
    (
        TricklePeer::new(clock, Duration::from_secs(1), Vec::new()),
        ConnectionTimeouts::all(bound)
            .replies(bound)
            .on_clock(clock),
        bound,
    )
}

#[test]
fn capacity_and_certificate_refusals_each_stop_at_the_whole_reply_deadline() {
    for certificate in [false, true] {
        let clock = ManualClock::new();
        let start = clock.now();
        let (mut peer, replies, bound) = trickling(&clock);
        if certificate {
            crate::serve::handshake::refuse_for_certificate_cap(&mut peer, &replies, None, 2, 2);
        } else {
            super::refuse_for_capacity(&mut peer, &replies, None, 2, 2);
        }
        assert_eq!(clock.now() - start, bound);
        assert_eq!(peer.taken, 5);
        assert_eq!(peer.write_timeout, Some(bound));
    }
}

#[test]
fn an_oversized_library_frame_keeps_its_error_and_bounds_the_refusal() {
    use pleochroma_net::{
        framing::{FramingError, MAX_CONTROL_FRAME_LEN},
        messages::NetError,
    };
    let clock = ManualClock::new();
    let start = clock.now();
    let bound = Duration::from_secs(5);
    let replies = ConnectionTimeouts::all(bound)
        .standing_replies()
        .on_clock(&clock);
    let prefix = (MAX_CONTROL_FRAME_LEN + 1).to_le_bytes().to_vec();
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), prefix);
    let result = super::read_library_message(&mut peer, &replies, "test", bound);
    assert!(matches!(
        result,
        Err(NetError::Framing(FramingError::FrameTooLarge { .. }))
    ));
    assert_eq!(clock.now() - start, bound);
    assert_eq!(peer.taken, 5);
    assert_eq!(peer.write_timeout, Some(bound));
}

/// The reply to a library request, written to a peer that takes one byte per second, ends at
/// the deadline of the whole reply, after the bytes the deadline allows, and the bound is put
/// back. Fails when the library reply of `handle_non_render_message` is written straight to the
/// stream instead of through `ReplyWrites::library`.
#[test]
fn a_library_reply_written_to_a_trickling_peer_ends_at_the_deadline_of_the_whole_reply() {
    let clock = ManualClock::new();
    let started = clock.now();
    let (mut peer, replies, bound) = trickling(&clock);
    let request = ClientMessage::Library(Box::new(
        pleochroma_net::library::LibraryRequest::FilterOptions,
    ));

    // A connection without a library answers with its plain error reply.
    let Err(error) = handle_non_render_message(&mut peer, &request, None, &replies) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(peer.write_timeout, Some(bound), "the bound is back");
}

/// The `PONG`, written to a peer that takes one byte per second, ends at the deadline of the
/// whole reply. The library-only build cannot receive a `PING` (it is a `render` message), but
/// shares the reply writer; this runs it there. Fails when `ReplyWrites::pong` writes the event
/// without the deadline.
#[test]
fn a_pong_written_to_a_trickling_peer_ends_at_the_deadline_of_the_whole_reply() {
    let clock = ManualClock::new();
    let started = clock.now();
    let (mut peer, replies, bound) = trickling(&clock);

    let Err(error) = replies.pong(&mut peer, 5) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(peer.write_timeout, Some(bound), "the bound is back");
}

/// A library reply that fits the deadline is written whole and leaves the bound put back: the
/// deadline does not cut a reply that a peer takes fast enough. Fails when the budget of a small
/// reply is shorter than the reply.
#[test]
fn a_library_reply_to_a_peer_that_keeps_up_is_written_whole() {
    let clock = ManualClock::new();
    let bound = Duration::from_secs(5);
    let replies = ConnectionTimeouts::all(bound)
        .replies(bound)
        .on_clock(&clock);
    let mut wire = Vec::<u8>::new();
    let mut sink = Sink(&mut wire, None);
    let request = ClientMessage::Library(Box::new(
        pleochroma_net::library::LibraryRequest::FilterOptions,
    ));

    handle_non_render_message(&mut sink, &request, None, &replies).expect("the reply is written");

    assert_eq!(sink.1, Some(bound), "the bound is back");
    let response: pleochroma_net::library::LibraryResponse =
        pleochroma_net::messages::read_message(&mut std::io::Cursor::new(wire)).unwrap();
    assert!(matches!(
        response,
        pleochroma_net::library::LibraryResponse::Error(_)
    ));
}

/// A stream that takes everything and records the write bound armed last.
struct Sink<'a>(&'a mut Vec<u8>, Option<Duration>);

impl std::io::Read for Sink<'_> {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(0)
    }
}

impl std::io::Write for Sink<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::blocks::deadline_stream::TimeoutRead for Sink<'_> {
    fn set_read_timeout(&mut self, _: Option<std::time::Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::blocks::deadline_stream::TimeoutWrite for Sink<'_> {
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.1 = timeout;
        Ok(())
    }
}

/// The refusal of a request, written to a peer that takes one byte per second, ends at the
/// deadline of the whole reply (a `worker` build receives requests). Fails when
/// `handle_non_render_message` refuses through a plain write.
#[cfg(feature = "worker")]
#[test]
fn a_refusal_written_to_a_trickling_peer_ends_at_the_deadline_of_the_whole_reply() {
    use pleochroma_net::messages::TiltCurvesRequest;

    let clock = ManualClock::new();
    let started = clock.now();
    let (mut peer, replies, bound) = trickling(&clock);
    let request = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
        request_id: 3,
        scene: crate::serve::tests::fixtures::tiny_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    }));

    let Err(error) = handle_non_render_message(&mut peer, &request, None, &replies) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(peer.write_timeout, Some(bound), "the bound is back");
}
