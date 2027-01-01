//! What a viewer connection does with bytes it cannot use: a `HELLO` of another protocol version,
//! a length prefix over the control-frame bound, a frame that does not decode, and a frame cut
//! short. Each ends the connection with the error its fault is, after the `WELCOME`; only the
//! oversized prefix is answered, with an `ERROR` that names the limit. The peer of a real socket
//! sees the connection closed.

use super::fixtures::{DuplexHalf, connect_client, test_db};
use crate::{
    blocks::thread_start::spawn_named,
    serve::{connection::BUILD_MISMATCH_CODE, handle_connection},
};
use pleochroma_net::{
    framing::{FramingError, MAX_CONTROL_FRAME_LEN},
    handshake,
    messages::{
        ClientMessage, ErrorMsg, NetError, PROTOCOL_VERSION, StreamEvent, Welcome,
        error_codes::VALIDATION_FAILED, read_message, read_stream_event, write_message,
    },
};
use std::{
    io::{Cursor, Read},
    net::{Shutdown, TcpListener},
};

/// The bytes of a viewer that says `HELLO` as this build, then `rest`.
fn hello_then(rest: &[u8]) -> Vec<u8> {
    let mut input = Vec::new();
    write_message(&mut input, &handshake::local_hello()).unwrap();
    input.extend_from_slice(rest);
    input
}

/// A length prefix over the control-frame bound, and nothing behind it.
fn oversized_prefix() -> Vec<u8> {
    (MAX_CONTROL_FRAME_LEN + 1).to_le_bytes().to_vec()
}

/// A frame of the right length whose bytes are not a message.
fn garbage_frame() -> Vec<u8> {
    let garbage = [0xFF_u8; 16];
    let mut frame = Vec::new();
    frame.extend_from_slice(&u32::try_from(garbage.len()).unwrap().to_le_bytes());
    frame.extend_from_slice(&garbage);
    frame
}

/// A prefix that declares 64 bytes, and three bytes of them.
fn cut_short_frame() -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend_from_slice(&64_u32.to_le_bytes());
    frame.extend_from_slice(&[1, 2, 3]);
    frame
}

/// Serves `hello_then(rest)` from memory and returns what `handle_connection` returned and
/// everything it wrote. The peer has hung up after its bytes (`closed`), so a frame cut short
/// reads as the end of the stream and not as a peer that is merely slow.
fn serve_in_memory(rest: &[u8]) -> (Result<(), NetError>, Vec<u8>) {
    let mut duplex = DuplexHalf::new(hello_then(rest));
    duplex.closed = true;
    let result = handle_connection(&mut duplex, 1, &test_db());
    (result, duplex.out)
}

/// Asserts that `out` holds the `WELCOME` and nothing after it.
fn assert_only_the_welcome(out: Vec<u8>) {
    let mut out = Cursor::new(out);
    let _welcome: Welcome = read_message(&mut out).expect("the WELCOME went out first");
    assert_eq!(
        usize::try_from(out.position()).unwrap(),
        out.get_ref().len(),
        "nothing is written after the WELCOME"
    );
}

/// Runs a real loopback connection: the peer sends `hello_then(rest)` (and, with `half_close`,
/// closes its sending side), reads the `WELCOME`, then reads to the end of the connection.
/// Returns what the server's `handle_connection` returned and the bytes the peer received after
/// the `WELCOME`. The read ends only because the server closed its side; it is bounded by the
/// client's own timeouts.
fn serve_over_a_socket(rest: &[u8], half_close: bool) -> (Result<(), NetError>, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let addr = listener.local_addr().expect("its address");
    let server = spawn_named("faults-server", move || {
        let (socket, _) = listener.accept().expect("the peer connects");
        handle_connection(socket, 1, &test_db())
    })
    .expect("the server thread starts");
    let mut client = connect_client(addr);
    std::io::Write::write_all(&mut client, &hello_then(rest)).expect("the peer sends");
    if half_close {
        client
            .shutdown(Shutdown::Write)
            .expect("the peer half-closes");
    }
    let _welcome: Welcome = read_message(&mut client).expect("the WELCOME arrives");
    let mut after = Vec::new();
    client
        .read_to_end(&mut after)
        .expect("the server closes the connection (an end, not a reset or a timeout)");
    (server.join().expect("the server thread ends"), after)
}

/// A `HELLO` of another protocol version is refused with the build-mismatch code, in place of a
/// `WELCOME`. Fails when the version check moves behind the `WELCOME` or is dropped.
#[test]
fn a_hello_of_another_protocol_version_is_refused_before_any_welcome() {
    let mut input = Vec::new();
    let mut hello = handshake::local_hello();
    hello.protocol_version = PROTOCOL_VERSION + 1;
    write_message(&mut input, &hello).unwrap();
    let mut duplex = DuplexHalf::new(input);

    handle_connection(&mut duplex, 1, &test_db()).unwrap();

    let mut out = Cursor::new(duplex.out);
    let error: ErrorMsg = read_message(&mut out).expect("a refusal comes first");
    assert_eq!(error.code, BUILD_MISMATCH_CODE);
    assert!(
        error.message.contains("refusing to pair"),
        "{}",
        error.message
    );
}

/// Asserts that `out` holds the `WELCOME`, then one `ERROR` (`VALIDATION_FAILED`) that names the
/// claimed frame length and the control-frame bound, and nothing after it.
fn assert_welcome_then_the_size_refusal(out: Vec<u8>) {
    let mut out = Cursor::new(out);
    let _welcome: Welcome = read_message(&mut out).expect("the WELCOME went out first");
    let (event, payload) = read_stream_event(&mut out).expect("the refusal follows");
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
        "nothing is written after the refusal"
    );
}

/// A length prefix over the control-frame bound is `FramingError::FrameTooLarge` naming the
/// declared length and the bound, returned before any payload is read; the peer is told why
/// with an `ERROR` that names the limit, after the `WELCOME`.
#[test]
fn an_oversized_length_prefix_is_answered_with_an_error_naming_the_limit() {
    let (result, out) = serve_in_memory(&oversized_prefix());

    match result {
        Err(NetError::Framing(FramingError::FrameTooLarge { len, max })) => {
            assert_eq!(len, u64::from(MAX_CONTROL_FRAME_LEN) + 1);
            assert_eq!(max, MAX_CONTROL_FRAME_LEN);
        }
        other => panic!("an oversized prefix is FrameTooLarge, got {other:?}"),
    }
    assert_welcome_then_the_size_refusal(out);
}

/// The same over a socket: the peer gets the `WELCOME`, the `ERROR` naming the limit, then the end
/// of the connection.
#[test]
fn an_oversized_length_prefix_is_answered_over_a_socket_and_then_closed() {
    let (result, after) = serve_over_a_socket(&oversized_prefix(), false);

    assert!(
        matches!(
            result,
            Err(NetError::Framing(FramingError::FrameTooLarge { .. }))
        ),
        "{result:?}"
    );
    // `after` starts behind the WELCOME the helper already read.
    let mut tail = Cursor::new(after);
    let (event, _) = read_stream_event(&mut tail).expect("the refusal follows the WELCOME");
    assert!(
        matches!(&event, StreamEvent::Error(e) if e.code == VALIDATION_FAILED
            && e.message.contains(&MAX_CONTROL_FRAME_LEN.to_string())),
        "{event:?}"
    );
    assert_eq!(
        usize::try_from(tail.position()).unwrap(),
        tail.get_ref().len(),
        "the connection ends after the refusal"
    );
}

/// A frame of the right length whose bytes are not a message is `NetError::Postcard`, and the
/// request that would follow it is never served: the ping behind it gets no `PONG`.
#[test]
fn an_undecodable_frame_ends_the_connection_with_a_decode_error() {
    let mut rest = garbage_frame();
    // A ping behind the garbage: answering it would show the connection kept going.
    write_message(&mut rest, &ClientMessage::Ping { nonce: 5 }).unwrap();

    let (result, out) = serve_in_memory(&rest);

    assert!(
        matches!(result, Err(NetError::Postcard(_))),
        "an undecodable frame is a postcard error, got {result:?}"
    );
    assert_only_the_welcome(out);
}

/// The same over a socket: the `WELCOME`, then the end of the connection, and no reply.
#[test]
fn an_undecodable_frame_closes_the_socket_without_a_reply() {
    let (result, after) = serve_over_a_socket(&garbage_frame(), false);

    assert!(matches!(result, Err(NetError::Postcard(_))), "{result:?}");
    assert!(after.is_empty(), "no reply after the WELCOME: {after:?}");
}

/// A peer that hangs up inside a frame is `FramingError::TruncatedFrame` (never the clean close
/// `Ok(())` of a hang-up between two messages), and nothing but the `WELCOME` was written.
#[test]
fn a_frame_cut_short_ends_the_connection_with_a_truncated_frame() {
    let (result, out) = serve_in_memory(&cut_short_frame());

    assert!(
        matches!(result, Err(NetError::Framing(FramingError::TruncatedFrame))),
        "a frame cut short is TruncatedFrame, got {result:?}"
    );
    assert_only_the_welcome(out);
}

/// The same over a socket: the peer sends the cut frame and closes its sending side; it gets
/// the `WELCOME`, then the end of the connection, and no reply.
#[test]
fn a_frame_cut_short_closes_the_socket_without_a_reply() {
    let (result, after) = serve_over_a_socket(&cut_short_frame(), true);

    assert!(
        matches!(result, Err(NetError::Framing(FramingError::TruncatedFrame))),
        "{result:?}"
    );
    assert!(after.is_empty(), "no reply after the WELCOME: {after:?}");
}
