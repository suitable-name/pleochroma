//! An administrator whose request frame is over the control limit is told why before its
//! connection ends.

use super::Fixture;
use crate::admin::session::serve_quiet_since;
use pleochroma_net::{
    admin::protocol::AdminPush,
    framing::{FramingError, MAX_CONTROL_FRAME_LEN},
    messages::{NetError, error_codes, read_control_message},
};
use std::{
    io::Write,
    net::{TcpListener, TcpStream},
    time::Instant,
};

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    (server, client)
}

/// A frame one over the limit is answered with an error answer that names the size it claimed and
/// the limit, and then the connection ends with nothing after it. Fails when the session closes
/// on the oversized frame without writing the answer.
#[test]
fn an_admin_request_one_over_the_limit_is_answered_with_the_limit_and_the_connection_ends() {
    let fx = Fixture::start(true, false);
    let (mut server, mut client) = pair();
    let len = MAX_CONTROL_FRAME_LEN + 1;
    client.write_all(&len.to_le_bytes()).unwrap();

    let ended = serve_quiet_since(&mut server, fx.handle.core(), Instant::now());
    assert!(
        matches!(
            ended,
            Err(NetError::Framing(FramingError::FrameTooLarge { .. }))
        ),
        "the session ends with the framing error: {ended:?}"
    );
    drop(server);

    let answer: AdminPush = read_control_message(&mut client).expect("the answer is written");
    let AdminPush::Response {
        req_id,
        result: Err(error),
    } = answer
    else {
        panic!("an error answer, got {answer:?}");
    };
    assert_eq!(req_id, 0, "no request was read");
    assert_eq!(error.code, error_codes::VALIDATION_FAILED);
    assert!(
        error.message.contains(&len.to_string())
            && error.message.contains(&MAX_CONTROL_FRAME_LEN.to_string()),
        "the answer names the claimed size and the limit: {}",
        error.message
    );
    assert!(
        read_control_message::<_, AdminPush>(&mut client).is_err(),
        "the connection ends after the answer"
    );
}
