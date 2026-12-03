//! `PATTERN_SCORE`: the worker measures a solved candidate with the same `pleochroma` functions as
//! the desktop's `measure_stone`, honors a `CANCEL`, refuses another pattern model and invalid
//! requests, and leaves the connection usable for a later request.
//!
//! The equality with `pleochroma_cut_core::explore::sense::measure_stone` is not tested here (this
//! crate cannot see cut-core): the handler's own measuring function is the "local" value, and the
//! desktop app's tests (`gui::batch::pattern_score::remote_lane`) check that the request carries the
//! stone `measure_stone` would measure.

use super::fixtures::{DuplexHalf, test_db, tiny_scene};
use crate::serve::{
    handle_connection, handle_pattern_score_request,
    pattern_score::{SCORE_THREADS, measure_request},
};
use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternRequest};
use pleochroma_net::{
    handshake,
    messages::{
        Cancel, ClientMessage, ErrorMsg, PatternScoreRequest, PatternScoreResponse,
        PatternScoreResult, error_codes, read_message, write_message,
    },
};
use std::{io::Cursor, net::TcpListener, sync::atomic::AtomicBool};

/// A request for the tiny scene: the production grids shrunk to 16 cells and a 3 degree window, so
/// the tests stay quick. The worker takes the grids from the request, as the desktop does.
fn request(request_id: u32) -> PatternScoreRequest {
    PatternScoreRequest {
        request_id,
        scene: tiny_scene(),
        model_version: PATTERN_MODEL_VERSION,
        tilt_rating_range_deg: 3,
        rock: PatternRequest {
            grid: 16,
            ..PatternRequest::rock()
        },
        second: PatternRequest {
            grid: 16,
            ..PatternRequest::second_grid()
        },
        dark_pocket_min_poses: 10,
    }
}

fn response_of(out: &[u8]) -> PatternScoreResponse {
    read_message(&mut Cursor::new(out.to_vec())).unwrap()
}

/// What the handler's own measuring function gives for `ask`, never cancelled.
fn measured_locally(ask: &PatternScoreRequest, threads: usize) -> PatternScoreResult {
    measure_request(ask, threads, &AtomicBool::new(false)).expect("nothing cancelled the work")
}

/// A request of another pattern model is refused as unsupported, before any tracing.
#[test]
fn another_pattern_model_is_refused_as_unsupported() {
    let mut stale = request(4);
    stale.model_version = PATTERN_MODEL_VERSION + 1;
    let mut duplex = DuplexHalf::new(Vec::new());

    handle_pattern_score_request(&mut duplex, &stale).unwrap();

    match response_of(&duplex.out) {
        PatternScoreResponse::Error(ErrorMsg {
            code, request_id, ..
        }) => {
            assert_eq!(code, error_codes::UNSUPPORTED_REQUEST);
            assert_eq!(request_id, Some(4));
        }
        other => panic!("expected PatternScoreResponse::Error, got {other:?}"),
    }
}

/// A scene that fails `validate_scene` gets the shared validation code.
#[test]
fn an_invalid_scene_is_refused_with_the_validation_code() {
    let mut bad = request(5);
    bad.scene.planes.clear();
    let mut duplex = DuplexHalf::new(Vec::new());

    handle_pattern_score_request(&mut duplex, &bad).unwrap();

    match response_of(&duplex.out) {
        PatternScoreResponse::Error(ErrorMsg { code, message, .. }) => {
            assert_eq!(code, error_codes::VALIDATION_FAILED);
            assert!(message.contains("planes"), "{message}");
        }
        other => panic!("expected PatternScoreResponse::Error, got {other:?}"),
    }
}

/// Fields that fail `validate_fields` (a grid below the minimum, a range above 90 degrees) get the
/// validation code too, and name what is wrong.
#[test]
fn invalid_fields_are_refused_with_the_validation_code() {
    let mut tiny_grid = request(6);
    tiny_grid.rock.grid = 2;
    let mut wide = request(7);
    wide.tilt_rating_range_deg = 91;
    for (bad, word) in [(tiny_grid, "rock"), (wide, "range")] {
        let mut duplex = DuplexHalf::new(Vec::new());

        handle_pattern_score_request(&mut duplex, &bad).unwrap();

        match response_of(&duplex.out) {
            PatternScoreResponse::Error(ErrorMsg {
                code,
                message,
                request_id,
            }) => {
                assert_eq!(code, error_codes::VALIDATION_FAILED);
                assert_eq!(request_id, Some(bad.request_id));
                assert!(message.contains(word), "{message}");
            }
            other => panic!("expected PatternScoreResponse::Error, got {other:?}"),
        }
    }
}

/// A `CANCEL` for the request already on the wire stops the measurement and is answered
/// `Cancelled`; nothing is measured to the end.
#[test]
fn a_matching_cancel_stops_the_scoring() {
    let mut cancel_bytes = Vec::new();
    write_message(
        &mut cancel_bytes,
        &ClientMessage::Cancel(Cancel { request_id: 8 }),
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(cancel_bytes);

    handle_pattern_score_request(&mut duplex, &request(8)).unwrap();

    assert_eq!(
        response_of(&duplex.out),
        PatternScoreResponse::Cancelled { request_id: 8 }
    );
}

/// A measurement whose cancel flag is already raised measures nothing.
#[test]
fn a_raised_flag_measures_nothing() {
    let raised = AtomicBool::new(true);
    assert!(measure_request(&request(9), SCORE_THREADS, &raised).is_none());
}

/// The worker answers what its measuring function gives for the stone it was sent, checked against
/// the request, and the connection stays usable afterwards: a library request sent only after the
/// reply gets its own, which proves `poll_for_cancel`'s short read timeout was restored. Runs over a
/// real loopback socket, since the `DuplexHalf` double cannot time out a read.
///
/// This is the worker half of "a local and a loopback-worker scoring of the same candidate agree"
/// (blueprint 7.4): the "local" value is the handler's own function, called directly.
#[test]
fn a_loopback_scoring_equals_the_local_one_and_the_connection_stays_usable() {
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
        &ClientMessage::PatternScore(Box::new(ask.clone())),
    )
    .unwrap();
    let response: PatternScoreResponse = read_message(&mut client).unwrap();
    let PatternScoreResponse::Scored(result) = response else {
        panic!("expected PatternScoreResponse::Scored, got {response:?}");
    };
    assert_eq!(result.validate_for(&ask), Ok(()));
    assert_eq!(result.model_version, PATTERN_MODEL_VERSION);
    assert_eq!(result.tilt.max_tilt_deg, 3);
    assert!(
        result.region_lightness.is_none(),
        "diamond does not absorb, so no lightness is traced"
    );
    assert!(result.table_up.measured, "the table-up pass was traced");

    let local = measured_locally(&ask, SCORE_THREADS);
    assert_eq!(*result, local, "the wire carried exactly the local figures");
    // To the printed decimal, the form the figures reach a card in.
    assert_eq!(
        format!("{:.2}", result.table_up.brilliance_pct),
        format!("{:.2}", local.table_up.brilliance_pct)
    );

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

/// The figures do not depend on how many threads traced them: the desktop and a render server have
/// different core counts, and the final scores of one run must not depend on which of them measured.
#[test]
fn the_thread_count_does_not_change_the_figures() {
    let ask = request(2);
    assert_eq!(measured_locally(&ask, 1), measured_locally(&ask, 3));
}
