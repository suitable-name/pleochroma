//! What a connection answers to a message that arrives while it serves a request.
//!
//! A batch session, a live pass and an analysis request (tilt curves, RI range,
//! pattern score) each own the connection while they run and look at the socket meanwhile.
//! The one rule, shared by all of them, is that nothing that arrives is dropped unanswered:
//!
//! - a `PING` gets its `PONG`;
//! - a request is refused in its own reply family (`StreamEvent::Error`, or the `Error` of the
//!   tilt, RI-range, pattern-score or job response) with the code `REQUEST_IN_FLIGHT` and its
//!   own `request_id`; nothing is queued;
//! - a library request is served at once ([`LibraryMode::Serve`]: the connection thread is free
//!   and the handler has its own database connection) or refused like a request
//!   ([`LibraryMode::Refuse`]);
//! - an `ASSET` or `CONTRIBUTION` nobody asked for has its payload frame consumed, and the zones
//!   of a request pipelined behind this one are kept for it.
//!
//! A `CANCEL` is the caller's business: it knows which request it is serving.

use super::handle_non_render_message;
use crate::{
    blocks::clock::Clock,
    serve::{ReplyWrites, library::LibraryHandle},
    stream_emit::{TimeoutRead, TimeoutWrite},
};
use pleochroma_net::{
    library::LibraryResponse,
    messages::{ClientMessage, ErrorMsg, Inbound, NetError, error_codes},
};
use std::io::{Read, Write};

/// What a busy connection does with a library request that arrives meanwhile.
#[derive(Clone, Copy)]
pub enum LibraryMode<'a> {
    /// Answer it at once from this connection's library (`None`: a joined worker's connection,
    /// which serves none and says so).
    Serve(Option<&'a LibraryHandle>),
    /// Refuse it with `REQUEST_IN_FLIGHT`.
    Refuse,
}

/// Answers `message`, which arrived while another request is in flight on `stream`; see the
/// module docs. A `CANCEL` is ignored here (logged): the caller handles the one for its own
/// request before it comes this far.
///
/// # Errors
///
/// [`NetError`] when a payload frame cannot be read in sync or an answer cannot be written. The
/// `PONG`, a library reply and a refusal are written through `replies`, each under one deadline
/// for the whole reply, `TimedOut` when it passes.
pub fn answer_in_flight<S, C>(
    stream: &mut S,
    message: ClientMessage,
    library: LibraryMode<'_>,
    replies: &ReplyWrites<C>,
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    let message = match message {
        // The zones of a request pipelined behind this one; kept for it.
        ClientMessage::ZoningPayload(payload) => {
            crate::serve::zoning::stash(*payload);
            return Ok(());
        }
        other => other,
    };
    match message.inbound() {
        Inbound::Ping(nonce) => replies.pong(stream, nonce),
        Inbound::Cancel(request_id) => {
            tracing::debug!(request_id, "ignoring a CANCEL for another request");
            Ok(())
        }
        Inbound::Library(_) => match library {
            LibraryMode::Serve(db) => handle_non_render_message(stream, &message, db, replies),
            LibraryMode::Refuse => replies.library(
                stream,
                &LibraryResponse::Error(ErrorMsg {
                    code: error_codes::REQUEST_IN_FLIGHT,
                    message: "a library request cannot be served while another request is in \
                              flight on this connection"
                        .to_owned(),
                    // The library protocol has no request_id to name.
                    request_id: None,
                }),
            ),
        },
        Inbound::Unsolicited => replies.discard(stream, &message),
        Inbound::Request(kind) => {
            // A refused request claims the zones sent ahead of it, so they never meet a later
            // request that reuses its id.
            if let Some(request_id) = kind.request_id {
                crate::serve::zoning::discard(request_id);
            }
            tracing::info!(
                request_id = ?kind.request_id,
                kind = kind.name,
                "refusing a request that arrived while another is in flight"
            );
            replies.refuse(
                stream,
                &message,
                (
                    error_codes::REQUEST_IN_FLIGHT,
                    &format!(
                        "a {} cannot be served while another request is in flight on this \
                         connection",
                        kind.name
                    ),
                ),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::{
        tests::fixtures::{final_only, tiny_scene},
        zoning::{ConnectionGuard, take},
    };
    use pleochroma_net::messages::{
        AssetHeader, JobRequest, JobResponse, RenderRequest, RequestIntent, StreamEvent,
        TiltCurvesRequest, TiltCurvesResponse, ZoningPayload, read_message, read_stream_event,
    };
    use std::io::Cursor;

    fn render(request_id: u32) -> ClientMessage {
        ClientMessage::RenderRequest(Box::new(RenderRequest {
            request_id,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 1,
            stream: final_only(0),
            intent: RequestIntent::Batch,
        }))
    }

    fn written(stream: Cursor<Vec<u8>>) -> Cursor<Vec<u8>> {
        Cursor::new(stream.into_inner())
    }

    /// The production bounds, restoring the standing write bound.
    fn replies() -> ReplyWrites {
        let timeouts = crate::serve::ConnectionTimeouts::default();
        timeouts.replies(timeouts.standing_write)
    }

    /// Records the write timeouts set on it.
    struct Recorder(Vec<Option<std::time::Duration>>);

    impl crate::stream_emit::TimeoutWrite for Recorder {
        fn set_write_timeout(&mut self, d: Option<std::time::Duration>) -> std::io::Result<()> {
            self.0.push(d);
            Ok(())
        }
    }

    /// Every connection keeps a standing write bound: after a request that set another one, the
    /// bound put back is the standing value, never "blocking".
    #[test]
    fn a_connection_always_keeps_a_standing_write_timeout() {
        let mut recorder = Recorder(Vec::new());
        let timeouts = crate::serve::ConnectionTimeouts::default();
        timeouts.arm_standing_write(&mut recorder);
        assert_eq!(recorder.0, vec![Some(timeouts.standing_write)]);
    }

    /// A library-only connection refuses a request in its own envelope with its id, and
    /// answers a ping.
    #[test]
    fn a_library_only_connection_refuses_each_request_in_its_own_envelope() {
        let tilt = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id: 52,
            scene: tiny_scene(),
            model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        }));
        let mut stream = Cursor::new(Vec::new());
        handle_non_render_message(&mut stream, &tilt, None, &replies()).unwrap();
        let response: TiltCurvesResponse =
            crate::test_support::wire::read_reply(&mut written(stream));
        match response {
            TiltCurvesResponse::Error(error) => {
                assert_eq!(error.code, error_codes::NO_RENDER_CAPACITY);
                assert_eq!(error.request_id, Some(52));
            }
            other => panic!("expected an error, got {other:?}"),
        }
        let mut stream = Cursor::new(Vec::new());
        handle_non_render_message(
            &mut stream,
            &ClientMessage::Ping { nonce: 7 },
            None,
            &replies(),
        )
        .unwrap();
        let (event, _) = read_stream_event(&mut written(stream)).unwrap();
        assert_eq!(event, StreamEvent::Pong { nonce: 7 });
    }

    /// The library-only pairing refuses every family of request in its own reply family with
    /// the request's id, and consumes the payload of an upload nobody asked for, so the next
    /// read starts at a message again. Fails when a kind is answered in another family, or the
    /// payload stays on the wire.
    #[test]
    fn a_library_only_connection_consumes_payloads_and_refuses_streams_and_jobs() {
        let mut stream = Cursor::new(Vec::new());
        handle_non_render_message(&mut stream, &render(61), None, &replies()).unwrap();
        let (event, _) = read_stream_event(&mut written(stream)).unwrap();
        let StreamEvent::Error(error) = event else {
            panic!("expected an error, got {event:?}");
        };
        assert_eq!(error.code, error_codes::NO_RENDER_CAPACITY);
        assert_eq!(error.request_id, Some(61));

        let mut stream = Cursor::new(Vec::new());
        let job = ClientMessage::Job(Box::new(JobRequest::List));
        handle_non_render_message(&mut stream, &job, None, &replies()).unwrap();
        let response: JobResponse = crate::test_support::wire::read_reply(&mut written(stream));
        assert!(
            matches!(response, JobResponse::Error(error) if error.code == error_codes::NO_RENDER_CAPACITY),
            "a job request is answered in the job envelope"
        );

        let mut framed = Vec::new();
        pleochroma_net::framing::write_frame(&mut framed, &[1, 2, 3]).unwrap();
        let mut stream = Cursor::new(framed);
        let header = AssetHeader {
            content_hash: [0; 32],
            len: 3,
        };
        handle_non_render_message(&mut stream, &ClientMessage::Asset(header), None, &replies())
            .unwrap();
        assert_eq!(
            usize::try_from(stream.position()).unwrap(),
            stream.get_ref().len(),
            "the payload frame was consumed and nothing was written after it"
        );
    }

    /// The refusal of a request that arrives in flight is logged by the message's kind and the
    /// request id and nothing else of it: no field of the scene it carries reaches the log.
    #[test]
    fn the_in_flight_refusal_log_names_the_kind_and_the_request_id_only() {
        let mut stream = Cursor::new(Vec::new());

        let ((), text) = crate::test_support::log_capture::captured(|| {
            answer_in_flight(&mut stream, render(23), LibraryMode::Refuse, &replies()).unwrap();
        });

        assert!(text.contains("kind=\"RenderRequest\""), "{text}");
        assert!(text.contains("request_id=Some(23)"), "{text}");
        for field in ["scene", "planes", "material", "Diamond"] {
            assert!(!text.contains(field), "the log carries `{field}`: {text}");
        }
    }

    /// A `PING` that arrives mid-request gets its `PONG` with the same nonce.
    #[test]
    fn a_ping_in_flight_is_answered_with_its_pong() {
        let mut stream = Cursor::new(Vec::new());
        answer_in_flight(
            &mut stream,
            ClientMessage::Ping { nonce: 41 },
            LibraryMode::Refuse,
            &replies(),
        )
        .unwrap();
        let (event, _) = read_stream_event(&mut written(stream)).unwrap();
        assert_eq!(event, StreamEvent::Pong { nonce: 41 });
    }

    /// A stream request that arrives mid-request is refused with `REQUEST_IN_FLIGHT`, naming its
    /// own id, as a `StreamEvent::Error`.
    #[test]
    fn a_stream_request_in_flight_is_refused_with_request_in_flight_and_its_id() {
        let mut stream = Cursor::new(Vec::new());
        answer_in_flight(&mut stream, render(23), LibraryMode::Refuse, &replies()).unwrap();
        let (event, _) = read_stream_event(&mut written(stream)).unwrap();
        let StreamEvent::Error(error) = event else {
            panic!("expected an error, got {event:?}");
        };
        assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
        assert_eq!(error.request_id, Some(23));
        assert!(error.message.contains("RenderRequest"), "{}", error.message);
    }

    /// A request refused while another is in flight drops the zones sent ahead of it,
    /// and only those. Fails when the refusal leaves the payload for a later request with the
    /// same id.
    #[test]
    fn a_request_refused_in_flight_drops_the_zones_sent_ahead_of_it() {
        let _guard = ConnectionGuard::new();
        let mut stream = Cursor::new(Vec::new());
        for request_id in [23, 24] {
            let zones = ZoningPayload {
                request_id,
                materials: Vec::new(),
            };
            let message = ClientMessage::ZoningPayload(Box::new(zones));
            answer_in_flight(&mut stream, message, LibraryMode::Refuse, &replies()).unwrap();
        }

        answer_in_flight(&mut stream, render(23), LibraryMode::Refuse, &replies()).unwrap();

        assert!(take(23).is_none(), "the refused request's zones are gone");
        assert!(take(24).is_some(), "another request's zones stay");
    }

    /// A one-shot request is refused in the envelope its client reads: the tilt response's
    /// `Error`, not a `StreamEvent`; a job request in the job envelope. NC-reply-families: the
    /// refusal frame of a tilt request starts with the tilt-curves family tag byte.
    #[test]
    fn a_one_shot_request_in_flight_is_refused_in_its_own_envelope() {
        let mut stream = Cursor::new(Vec::new());
        let tilt = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id: 31,
            scene: tiny_scene(),
            model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        }));
        answer_in_flight(&mut stream, tilt, LibraryMode::Refuse, &replies()).unwrap();
        assert_eq!(
            stream.get_ref()[4],
            pleochroma_net::messages::ReplyTag::TiltCurves.byte(),
            "the frame body starts with the family tag"
        );
        let response: TiltCurvesResponse =
            crate::test_support::wire::read_reply(&mut written(stream));
        let error = match response {
            TiltCurvesResponse::Error(error) => error,
            other => panic!("expected the tilt envelope's error, got {other:?}"),
        };
        assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
        assert_eq!(error.request_id, Some(31));

        let mut stream = Cursor::new(Vec::new());
        let job = ClientMessage::Job(Box::new(JobRequest::List));
        answer_in_flight(&mut stream, job, LibraryMode::Refuse, &replies()).unwrap();
        let response: JobResponse = crate::test_support::wire::read_reply(&mut written(stream));
        assert!(
            matches!(response, JobResponse::Error(error) if error.code == error_codes::REQUEST_IN_FLIGHT),
            "a job request is answered in the job envelope"
        );
    }

    /// A library request is refused when this connection does not serve it meanwhile, and goes
    /// to the library handler when it does (a connection without a library says so).
    #[test]
    fn a_library_request_in_flight_is_refused_or_served_as_the_mode_says() {
        let request = || {
            ClientMessage::Library(Box::new(
                pleochroma_net::library::LibraryRequest::FilterOptions,
            ))
        };
        let mut stream = Cursor::new(Vec::new());
        answer_in_flight(&mut stream, request(), LibraryMode::Refuse, &replies()).unwrap();
        let response: LibraryResponse = read_message(&mut written(stream)).unwrap();
        assert!(
            matches!(response, LibraryResponse::Error(error) if error.code == error_codes::REQUEST_IN_FLIGHT)
        );

        let mut stream = Cursor::new(Vec::new());
        answer_in_flight(&mut stream, request(), LibraryMode::Serve(None), &replies()).unwrap();
        let response: LibraryResponse = read_message(&mut written(stream)).unwrap();
        assert!(
            matches!(response, LibraryResponse::Error(error) if error.code == error_codes::NO_RENDER_CAPACITY),
            "served: this connection has no library to answer from"
        );
    }

    /// An asset nobody asked for has its payload frame consumed and no reply is written; zones
    /// of a request pipelined behind this one are kept for it.
    #[test]
    fn unsolicited_messages_in_flight_are_consumed_and_zones_are_kept() {
        let _guard = ConnectionGuard::new();
        let mut framed = Vec::new();
        pleochroma_net::framing::write_frame(&mut framed, &[1, 2, 3]).unwrap();
        let mut stream = Cursor::new(framed);
        let header = AssetHeader {
            content_hash: [0; 32],
            len: 3,
        };
        answer_in_flight(
            &mut stream,
            ClientMessage::Asset(header),
            LibraryMode::Refuse,
            &replies(),
        )
        .unwrap();
        assert_eq!(
            usize::try_from(stream.position()).unwrap(),
            stream.get_ref().len(),
            "the payload frame was consumed and nothing was written after it"
        );

        let zones = ZoningPayload {
            request_id: 9,
            materials: Vec::new(),
        };
        let mut stream = Cursor::new(Vec::new());
        answer_in_flight(
            &mut stream,
            ClientMessage::ZoningPayload(Box::new(zones)),
            LibraryMode::Refuse,
            &replies(),
        )
        .unwrap();
        assert_eq!(stream.get_ref(), &Vec::<u8>::new());
        assert!(take(9).is_some(), "the zones wait for the next request");
    }
}
