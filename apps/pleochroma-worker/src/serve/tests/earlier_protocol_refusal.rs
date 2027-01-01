//! A peer that speaks the protocol version before this build's is refused at the `HELLO` by
//! that version, through the real connection handler: the refusal is the build-mismatch error
//! naming both versions, nothing is rendered and the connection ends without a `WELCOME`.

use super::fixtures::{DuplexHalf, test_db};
use crate::serve::connection::BUILD_MISMATCH_CODE;
use pleochroma_net::{
    handshake,
    messages::{ErrorMsg, PROTOCOL_VERSION, read_message, write_message},
};
use std::io::Cursor;

/// A viewer of the previous protocol version is refused by version, never served and never
/// left hanging. Fails when the handler accepts a `HELLO` of the previous version (it would
/// answer with a `WELCOME` instead of the refusal) or drops the connection without telling why.
#[test]
fn a_peer_of_the_previous_protocol_version_is_refused_by_version() {
    let previous = PROTOCOL_VERSION - 1;
    let mut input = Vec::new();
    let mut hello = handshake::local_hello();
    hello.protocol_version = previous;
    write_message(&mut input, &hello).unwrap();
    let mut duplex = DuplexHalf::new(input);

    crate::serve::handle_connection(&mut duplex, 1, &test_db()).unwrap();

    let mut out = Cursor::new(duplex.out);
    let error: ErrorMsg = read_message(&mut out).expect("a refusal comes first");
    assert_eq!(error.code, BUILD_MISMATCH_CODE);
    assert!(
        error.message.contains(&format!("v{previous}"))
            && error.message.contains(&format!("v{PROTOCOL_VERSION}")),
        "the refusal names both versions: {}",
        error.message
    );
    assert_eq!(
        usize::try_from(out.position()).unwrap(),
        out.get_ref().len(),
        "nothing is written after the refusal"
    );
}
