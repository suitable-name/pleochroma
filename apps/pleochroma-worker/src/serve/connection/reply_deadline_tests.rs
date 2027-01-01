//! The single replies a connection writes between and around requests (a `PONG`, the refusal of
//! an analysis request whose zones do not fit) are bound by one deadline for the whole reply,
//! not by a write timeout that restarts with every write.

use super::{
    LibraryMode, answer_in_flight,
    next_message::{NextRequest, classify_message_on},
    requests::attach_zoning_for_analysis_on,
};
use crate::{
    blocks::clock::Clock,
    serve::{
        ConnectionTimeouts,
        tests::fixtures::tiny_scene,
        zoning::{ConnectionGuard, stash},
    },
    test_support::{clock::ManualClock, trickle::TricklePeer},
};
use pleochroma_net::messages::{ClientMessage, TiltCurvesRequest, ZoningPayload};
use std::time::Duration;

/// A peer that takes one byte per second and a bound of 5 s: no single write of the `PONG` is
/// slow, but the whole reply is. The write ends `TimedOut` at the one deadline of the reply, after
/// the bytes the deadline allows, and the standing bound is put back. Fails when the `Ping` arm of
/// `classify_message_on` writes under a write timeout that restarts with every write.
#[test]
fn a_pong_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let clock = ManualClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(5);
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());

    let Err(error) = classify_message_on(
        &mut peer,
        ClientMessage::Ping { nonce: 5 },
        None,
        &ConnectionTimeouts::all(bound),
        &clock,
    ) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(
        peer.write_timeout,
        Some(bound),
        "the standing bound is back"
    );
}

/// A `PING` that arrives while another request is in flight (a stream, a batch, a live pass,
/// an asset fetch, an analysis) gets its `PONG` under one deadline for the whole
/// reply, and the write bound that request armed (7 s here, not the standing 5 s) is put back.
/// Fails when the `Ping` arm of `answer_in_flight` writes the `PONG` without `ReplyWrites::pong`.
#[test]
fn a_pong_in_flight_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let clock = ManualClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(5);
    let armed = Duration::from_secs(7);
    let replies = ConnectionTimeouts::all(bound)
        .replies(armed)
        .on_clock(&clock);
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());

    let Err(error) = answer_in_flight(
        &mut peer,
        ClientMessage::Ping { nonce: 6 },
        LibraryMode::Refuse,
        &replies,
    ) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(peer.write_timeout, Some(armed), "the armed bound is back");
}

/// The refusal of a library request that arrives while another request is in flight
/// (`LibraryMode::Refuse`), written to a peer that takes one byte per second, ends at the
/// deadline of the whole reply and puts the armed bound back. Fails when the `Library` arm of
/// `answer_in_flight` writes the refusal straight to the stream.
#[test]
fn a_library_refusal_in_flight_written_to_a_trickling_peer_ends_at_the_deadline() {
    let clock = ManualClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(5);
    let armed = Duration::from_secs(7);
    let replies = ConnectionTimeouts::all(bound)
        .replies(armed)
        .on_clock(&clock);
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());
    let request = ClientMessage::Library(Box::new(
        pleochroma_net::library::LibraryRequest::FilterOptions,
    ));

    let Err(error) = answer_in_flight(&mut peer, request, LibraryMode::Refuse, &replies) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(peer.write_timeout, Some(armed), "the armed bound is back");
}

/// The refusal of a request that arrives while another is in flight, written to a peer that
/// takes one byte per second, ends at the deadline of the whole reply and puts the armed bound
/// back. Fails when the `Request` arm of `answer_in_flight` refuses through a plain write.
#[test]
fn a_request_refusal_in_flight_written_to_a_trickling_peer_ends_at_the_deadline() {
    let clock = ManualClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(5);
    let armed = Duration::from_secs(7);
    let replies = ConnectionTimeouts::all(bound)
        .replies(armed)
        .on_clock(&clock);
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());
    let request = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
        request_id: 4,
        scene: tiny_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    }));

    let Err(error) = answer_in_flight(&mut peer, request, LibraryMode::Refuse, &replies) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(peer.write_timeout, Some(armed), "the armed bound is back");
}

/// Every byte arrives before a per-call timeout, but only three fit in the
/// whole discard budget. The fourth prefix byte and the reply must never be reached.
#[test]
fn unsolicited_and_refused_uploads_share_one_deadline_for_the_whole_discard() {
    use pleochroma_net::messages::{AssetHeader, JobRequest, NetError};
    use std::io::{self, Read, Write};
    struct Upload<'a> {
        clock: &'a ManualClock,
        input: io::Cursor<Vec<u8>>,
        read_bounds: Vec<Duration>,
    }
    impl Read for Upload<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.clock.advance(super::discard::DISCARD_BASE / 3);
            self.input.read(&mut buf[..1])
        }
    }
    impl Write for Upload<'_> {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            panic!("a partially consumed upload cannot be answered");
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl crate::stream_emit::TimeoutRead for Upload<'_> {
        fn set_read_timeout(&mut self, bound: Option<Duration>) -> io::Result<()> {
            self.read_bounds
                .push(bound.expect("the discard is bounded"));
            Ok(())
        }
    }
    impl crate::stream_emit::TimeoutWrite for Upload<'_> {
        fn set_write_timeout(&mut self, _: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    for in_flight in [true, false] {
        for refused in [true, false] {
            let clock = ManualClock::new();
            let header = AssetHeader {
                content_hash: [0; 32],
                len: 3,
            };
            let message = if refused {
                ClientMessage::Job(Box::new(JobRequest::PutAsset(header)))
            } else {
                ClientMessage::Asset(header)
            };
            let mut input = Vec::new();
            pleochroma_net::framing::write_frame(&mut input, &[1, 2, 3]).unwrap();
            let mut peer = Upload {
                clock: &clock,
                input: io::Cursor::new(input),
                read_bounds: Vec::new(),
            };
            let replies = ConnectionTimeouts::default()
                .standing_replies()
                .on_clock(&clock);
            let result = if in_flight {
                answer_in_flight(&mut peer, message, LibraryMode::Refuse, &replies)
            } else {
                super::handle_non_render_message(&mut peer, &message, None, &replies)
            };
            let Err(NetError::Framing(pleochroma_net::framing::FramingError::Io(error))) = result
            else {
                panic!("discard must end on a timeout: {result:?}");
            };
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            assert_eq!(peer.input.position(), 3);
            let step = super::discard::DISCARD_BASE / 3;
            assert_eq!(peer.read_bounds, [step * 3, step * 2, step]);
        }
    }
}

/// The refusal of an analysis request whose zones do not fit its scene, written to a peer that
/// takes one byte per second, ends at the deadline of the whole reply. Fails when
/// `attach_zoning_for_analysis_on` writes it under a write timeout that restarts with every write.
#[test]
fn an_analysis_refusal_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let _guard = ConnectionGuard::new();
    // No materials at all: the payload does not fit any scene.
    stash(ZoningPayload {
        request_id: 12,
        materials: Vec::new(),
    });
    let mut next = NextRequest::TiltCurves(TiltCurvesRequest {
        request_id: 12,
        scene: tiny_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    });
    let clock = ManualClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(5);
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());

    let Err(error) = attach_zoning_for_analysis_on(
        &mut peer,
        &mut next,
        &ConnectionTimeouts::all(bound),
        &clock,
    ) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(
        peer.write_timeout,
        Some(bound),
        "the standing bound is back"
    );
}
