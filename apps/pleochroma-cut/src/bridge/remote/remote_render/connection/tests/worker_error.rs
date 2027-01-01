//! What the connection makes of a server `ERROR`.

use super::super::{
    super::types::{Down, FailureCause, RemoteUpdate},
    stream_io::worker_error_update,
};
use pleochroma_net::messages::{ErrorMsg, error_codes};

/// A server `ERROR` says whether the server can render at all.
#[test]
fn a_server_error_says_whether_it_can_render_at_all() {
    let update = |code| {
        worker_error_update(
            5,
            &ErrorMsg {
                code,
                message: "boom".to_string(),
                request_id: Some(5),
            },
        )
    };
    assert!(matches!(
        update(error_codes::ALL_WORKERS_LOST),
        RemoteUpdate::Failed {
            cause: FailureCause::Down(Down::NoCapacity),
            message,
            ..
        } if message == "All remote workers were lost (boom)"
    ));
    assert!(matches!(
        update(error_codes::UNSUPPORTED_REQUEST),
        RemoteUpdate::Unsupported { .. }
    ));
    assert!(matches!(
        update(99),
        RemoteUpdate::Failed {
            cause: FailureCause::Down(Down::Request),
            message,
            ..
        } if message == "boom"
    ));
}
