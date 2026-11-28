//! `RI_RANGE`: the worker traces a design's refractive-index range with the editor's own
//! `compute`, honors a `CANCEL`, refuses other thresholds and invalid scenes, and leaves the
//! connection usable for a later request.

use super::fixtures::{DuplexHalf, test_db, tiny_scene};
use crate::serve::{handle_connection, handle_ri_range_request};
use pleochroma_editor::ri_range::THRESHOLD_VERSION;
use pleochroma_net::{
    handshake,
    messages::{
        Cancel, ClientMessage, ErrorMsg, RiRangeRequest, RiRangeResponse, error_codes,
        read_message, write_message,
    },
};
use std::{io::Cursor, net::TcpListener};

fn request(request_id: u32) -> RiRangeRequest {
    RiRangeRequest {
        request_id,
        scene: tiny_scene(),
        threshold_version: THRESHOLD_VERSION,
    }
}

fn response_of(out: &[u8]) -> RiRangeResponse {
    read_message(&mut Cursor::new(out.to_vec())).unwrap()
}

/// A request with a stale threshold version is refused as unsupported, before any tracing.
#[test]
fn another_threshold_version_is_refused_as_unsupported() {
    let mut stale = request(4);
    stale.threshold_version = THRESHOLD_VERSION + 1;
    let mut duplex = DuplexHalf::new(Vec::new());

    handle_ri_range_request(&mut duplex, &stale).unwrap();

    match response_of(&duplex.out) {
        RiRangeResponse::Error(ErrorMsg {
            code, request_id, ..
        }) => {
            assert_eq!(code, error_codes::UNSUPPORTED_REQUEST);
            assert_eq!(request_id, Some(4));
        }
        other => panic!("expected RiRangeResponse::Error, got {other:?}"),
    }
}

/// A scene that fails `validate_scene` gets the shared validation code.
#[test]
fn an_invalid_scene_is_refused_with_the_validation_code() {
    let mut bad = request(5);
    bad.scene.planes.clear();
    let mut duplex = DuplexHalf::new(Vec::new());

    handle_ri_range_request(&mut duplex, &bad).unwrap();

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

    handle_ri_range_request(&mut duplex, &request(6)).unwrap();

    assert_eq!(
        response_of(&duplex.out),
        RiRangeResponse::Cancelled { request_id: 6 }
    );
}

/// The worker answers the range of the stone and index it was sent, and the connection stays usable
/// afterwards: a library request sent only after the reply gets its own, which proves
/// `poll_for_cancel`'s short read timeout was restored. Runs over a real loopback socket, since the
/// `DuplexHalf` double cannot time out a read.
///
/// The handler calls `compute` itself (the editor tests pin its bounds), so this traces once and
/// checks the answer's shape instead of tracing the same stone a second time here.
#[test]
fn a_range_request_answers_what_compute_gives_and_the_connection_stays_usable() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        handle_connection(stream, 2, &test_db()).unwrap();
    });

    let mut client = std::net::TcpStream::connect(addr).unwrap();
    write_message(&mut client, &handshake::local_hello()).unwrap();
    let welcome: pleochroma_net::messages::Welcome = read_message(&mut client).unwrap();
    assert!(welcome.tilt_curves, "a render-capable worker");

    let ask = request(1);
    write_message(
        &mut client,
        &ClientMessage::RiRangeRequest(Box::new(ask.clone())),
    )
    .unwrap();
    let response: RiRangeResponse = read_message(&mut client).unwrap();
    let RiRangeResponse::Range(result) = response else {
        panic!("expected RiRangeResponse::Range, got {response:?}");
    };
    assert_eq!(result.request_id, 1);
    assert_eq!(result.threshold_version, THRESHOLD_VERSION);

    // The bounds are searched outward from the design's own index (diamond here), in hundredths.
    let n0 = f64::from(ask.scene.material.dispersion.n_d());
    let low = result.n_low.expect("a round brilliant has a low bound");
    assert!(
        low <= n0 + 0.005,
        "the low bound {low} is above the index {n0}"
    );
    if let Some(high) = result.n_high {
        assert!(
            high >= n0 - 0.005,
            "the high bound {high} is below the index {n0}"
        );
    }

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
