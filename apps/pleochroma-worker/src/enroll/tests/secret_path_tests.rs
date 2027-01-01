// The server path of the enrollment exchange keeps secrets in wiping buffers: the
// request frame that carries the claim or operator secret is read zeroizing, and the claimed
// reply is encoded from the key's wrapper, with the bytes of the owned reply.

use super::{DuplexHalf, authorised_registry, issue_via_handler, loopback_peer};
use crate::{
    enroll::{
        connection::{handle_enroll_connection, seam},
        registry::EnrollRegistry,
    },
    pki,
    test_support::TempDir,
};
use pleochroma_net::{
    enroll::{EnrollRequest, EnrollResponse},
    messages::PeerRole,
    token,
};
use std::io::Cursor;

/// The raw reply bytes of one `Claim` of `token_text` through the handler.
fn claim_reply_bytes(
    registry: &EnrollRegistry,
    dir: &std::path::Path,
    token_text: &str,
) -> Vec<u8> {
    let decoded = token::decode(token_text).unwrap();
    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::Claim {
            secret: *decoded.secret,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    handle_enroll_connection(
        &mut duplex,
        registry,
        dir,
        Some(&allowlist),
        Some(loopback_peer()),
    )
    .unwrap();
    duplex.out
}

// Would fail if the server read a claim frame into a plain Vec, wrote the key through a plain
// String copy, or changed the bytes of the reply.
#[test]
fn the_server_reads_a_claim_zeroizing_and_writes_the_key_from_its_wrapper_with_the_owned_bytes() {
    let temp = TempDir::new("secret-path-claim");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    let issued = registry
        .issue_for_role(&dir, "phone", PeerRole::Viewer)
        .unwrap();
    seam::take();

    let raw = claim_reply_bytes(&registry, &dir, &issued.token);
    assert_eq!(
        seam::take(),
        (1, 1),
        "one request frame read zeroizing, one reply written from the wrapper"
    );

    let mut reply: EnrollResponse =
        pleochroma_net::messages::read_message(&mut Cursor::new(raw.clone())).unwrap();
    let EnrollResponse::Claimed {
        ca_pem,
        client_cert_pem,
        client_key_pem,
    } = &mut reply
    else {
        panic!("expected Claimed, got {reply:?}");
    };
    assert!(client_key_pem.as_str().contains("PRIVATE KEY"));
    let mut owned = Vec::new();
    pleochroma_net::messages::write_message(
        &mut owned,
        &EnrollResponse::Claimed {
            ca_pem: ca_pem.clone(),
            client_cert_pem: client_cert_pem.clone(),
            client_key_pem: client_key_pem.take().into(),
        },
    )
    .unwrap();
    assert_eq!(raw, owned, "the wire bytes are those of the owned reply");
}

// Would fail if the operator-secret frame (or a claim that matches nothing) were read into a
// plain Vec.
#[test]
fn the_server_reads_an_issue_frame_and_a_failed_claim_zeroizing() {
    let temp = TempDir::new("secret-path-issue");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = authorised_registry();
    seam::take();

    let reply = issue_via_handler(&registry, &dir, "laptop");
    assert!(matches!(reply, EnrollResponse::Issued { .. }), "{reply:?}");
    assert_eq!(seam::take(), (1, 0), "an issue writes no claimed reply");

    let unknown = token::encode(&[9u8; token::SECRET_LEN], &[0u8; 32]);
    let raw = claim_reply_bytes(&registry, &dir, &unknown);
    let reply: EnrollResponse =
        pleochroma_net::messages::read_message(&mut Cursor::new(raw)).unwrap();
    assert!(matches!(reply, EnrollResponse::ClaimFailed), "{reply:?}");
    assert_eq!(seam::take(), (1, 0), "a failed claim writes no key");
}
