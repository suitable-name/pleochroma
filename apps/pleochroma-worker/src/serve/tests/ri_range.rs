//! `RI_RANGE`: the worker traces a design's refractive-index range with the editor's own
//! `compute`, honors a `CANCEL`, refuses other thresholds and invalid scenes, and keeps serving
//! later requests on the connection.

use super::fixtures::{DuplexHalf, connect_client, test_db, tiny_scene};
use crate::serve::{handle_connection, handle_ri_range_request, ri_range::trace_range};
use pleochroma::{color::metrics::FinishedStone, geometry::StoneGeometry};
use pleochroma_editor::ri_range::{THRESHOLD_VERSION, compute};
use pleochroma_net::{
    handshake,
    messages::{
        Cancel, ClientMessage, ErrorMsg, RiRangeRequest, RiRangeResponse, error_codes,
        read_message, write_message,
    },
};
use std::{io::Cursor, net::TcpListener, sync::atomic::AtomicBool};

fn request(request_id: u32) -> RiRangeRequest {
    RiRangeRequest {
        request_id,
        scene: tiny_scene(),
        threshold_version: THRESHOLD_VERSION,
    }
}

fn response_of(out: &[u8]) -> RiRangeResponse {
    crate::test_support::wire::read_reply(&mut Cursor::new(out.to_vec()))
}

/// A request with another threshold version, the older 2 included, is refused as unsupported,
/// before any tracing.
#[test]
fn another_threshold_version_is_refused_as_unsupported() {
    for version in [2, THRESHOLD_VERSION + 1] {
        let mut stale = request(4);
        stale.threshold_version = version;
        let mut duplex = DuplexHalf::new(Vec::new());

        handle_ri_range_request(
            &mut duplex,
            &stale,
            None,
            &crate::serve::ConnectionTimeouts::default(),
        )
        .unwrap();

        match response_of(&duplex.out) {
            RiRangeResponse::Error(ErrorMsg {
                code, request_id, ..
            }) => {
                assert_eq!(code, error_codes::UNSUPPORTED_REQUEST, "version {version}");
                assert_eq!(request_id, Some(4));
            }
            other => panic!("expected RiRangeResponse::Error, got {other:?}"),
        }
    }
}

/// A scene that fails `validate_scene` gets the shared validation code.
#[test]
fn an_invalid_scene_is_refused_with_the_validation_code() {
    let mut bad = request(5);
    bad.scene.planes.clear();
    let mut duplex = DuplexHalf::new(Vec::new());

    handle_ri_range_request(
        &mut duplex,
        &bad,
        None,
        &crate::serve::ConnectionTimeouts::default(),
    )
    .unwrap();

    match response_of(&duplex.out) {
        RiRangeResponse::Error(ErrorMsg { code, message, .. }) => {
            assert_eq!(code, error_codes::VALIDATION_FAILED);
            assert!(message.contains("planes"), "{message}");
        }
        other => panic!("expected RiRangeResponse::Error, got {other:?}"),
    }
}

/// A `CANCEL` for the request already on the wire stops the trace and is answered
/// `Cancelled`; nothing is traced to the end.
#[test]
fn a_matching_cancel_stops_the_trace() {
    let mut cancel_bytes = Vec::new();
    write_message(
        &mut cancel_bytes,
        &ClientMessage::Cancel(Cancel { request_id: 6 }),
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(cancel_bytes);

    handle_ri_range_request(
        &mut duplex,
        &request(6),
        None,
        &crate::serve::ConnectionTimeouts::default(),
    )
    .unwrap();

    assert_eq!(
        response_of(&duplex.out),
        RiRangeResponse::Cancelled { request_id: 6 }
    );
}

/// The work the handler runs reads the cancel flag: with the flag already raised it traces no
/// range, so a `CANCEL` stops the computation and not only the reply.
///
/// Fails when the trace is given a flag of its own.
#[test]
fn a_raised_flag_traces_no_range() {
    let raised = AtomicBool::new(true);
    assert!(trace_range(&request(9), &raised).is_none());
    assert!(trace_range(&request(9), &AtomicBool::new(false)).is_some());
}

/// The worker answers exactly what the editor's `compute` gives for the stone and index it was
/// sent, and the connection serves a later request afterwards (a library request sent only after
/// the reply gets its own). Runs over a real loopback socket, since the `DuplexHalf` double cannot
/// time out a read. Fails when the handler traces another stone, finish set or index than
/// `compute` is given here, or when the connection stops serving after an analysis reply.
#[test]
fn a_range_request_answers_what_compute_gives_and_the_connection_serves_a_later_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = crate::blocks::thread_start::spawn_named("test-ri-range-server", move || {
        let (stream, _) = listener.accept().unwrap();
        handle_connection(stream, 2, &test_db()).unwrap();
    })
    .expect("the server thread starts");

    let mut client = connect_client(addr);
    // The reply comes only when the whole trace is done, minutes in an unoptimised build.
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(600)))
        .unwrap();
    write_message(&mut client, &handshake::local_hello()).unwrap();
    let welcome: pleochroma_net::messages::Welcome = read_message(&mut client).unwrap();
    assert!(welcome.tilt_curves, "a render-capable worker");

    let ask = request(1);
    write_message(
        &mut client,
        &ClientMessage::RiRangeRequest(Box::new(ask.clone())),
    )
    .unwrap();
    let response: RiRangeResponse = crate::test_support::wire::read_reply(&mut client);
    let RiRangeResponse::Range(result) = response else {
        panic!("expected RiRangeResponse::Range, got {response:?}");
    };
    assert_eq!(result.request_id, 1);
    assert_eq!(result.threshold_version, THRESHOLD_VERSION);

    let scene = &ask.scene;
    let finishes = crate::render_core::resolve_facet_finishes(scene);
    let want = compute(
        FinishedStone::new(
            StoneGeometry {
                planes: &scene.planes,
                tools: &scene.tools,
            },
            &finishes,
        ),
        f64::from(scene.material.dispersion.n_d()),
        &AtomicBool::new(false),
    )
    .expect("an uncancelled trace finishes");
    assert_eq!(result.n_low, want.n_low);
    assert_eq!(result.n_high, want.n_high);
    assert_eq!(result.threshold_version, want.threshold_version);

    write_message(
        &mut client,
        &ClientMessage::Library(Box::new(
            pleochroma_net::library::LibraryRequest::FilterOptions,
        )),
    )
    .unwrap();
    let library_response: pleochroma_net::library::LibraryResponse =
        read_message(&mut client).unwrap();
    assert!(
        matches!(
            library_response,
            pleochroma_net::library::LibraryResponse::FilterOptions { .. }
        ),
        "{library_response:?}"
    );

    drop(client);
    server.join().unwrap();
}
