//! Tests of the zoning capability marker on `HELLO` and `WELCOME`.

use super::*;

fn hello_with(zoning: bool) -> Hello {
    let mut hello = Hello::viewer(PROTOCOL_VERSION, [1; 8], [2; 8]);
    hello.accept_encodings = vec![PayloadEncoding::Raw];
    hello.zoning = zoning;
    hello
}

fn welcome_with(zoning: bool) -> Welcome {
    Welcome {
        protocol_version: PROTOCOL_VERSION,
        build_hash: [3; 8],
        source_hash: [4; 8],
        render: None,
        library: true,
        tilt_curves: false,
        registration: None,
        payload_encoding: PayloadEncoding::Raw,
        batch_credits: 0,
        zoning,
    }
}

/// The default-build bytes of a handshake message equal the zoning-build bytes when the
/// capability is off, and equal them plus the marker when it is on; the marker is the only
/// difference, and `write_message` (what a default build uses) never writes it.
#[test]
fn capability_encoding_is_the_old_bytes_plus_the_marker() {
    for zoning in [false, true] {
        let hello = hello_with(zoning);
        let old = postcard::to_allocvec(&hello).unwrap();
        let mut plain = Vec::new();
        write_message(&mut plain, &hello).unwrap();
        let mut ext = Vec::new();
        write_hello_message(&mut ext, &hello).unwrap();
        let (_, plain_body) = plain.split_at(4);
        let (_, ext_body) = ext.split_at(4);
        assert_eq!(
            plain_body,
            old.as_slice(),
            "write_message never adds the marker"
        );
        let mut expected = old;
        if zoning {
            expected.extend_from_slice(&ZONING_TAIL);
        }
        assert_eq!(ext_body, expected.as_slice());
    }
}

#[test]
fn the_marker_round_trips_and_a_default_style_decode_ignores_it() {
    let mut ext = Vec::new();
    write_hello_message(&mut ext, &hello_with(true)).unwrap();
    let body = &ext[4..];
    // A zoning reader sees the bit ...
    assert!(hello_from_bytes(body).unwrap().zoning);
    // ... a default build's `from_bytes` decodes the same struct and ignores the tail.
    let default_style: Hello = postcard::from_bytes(body).unwrap();
    assert_eq!(default_style, hello_with(false));
    // No marker, no bit.
    let mut plain = Vec::new();
    write_hello_message(&mut plain, &hello_with(false)).unwrap();
    assert!(!hello_from_bytes(&plain[4..]).unwrap().zoning);
}

#[test]
fn a_welcome_marker_is_split_off_and_nothing_else_is() {
    let mut with = Vec::new();
    write_welcome_message(&mut with, &welcome_with(true)).unwrap();
    let (stripped, tail) = split_welcome_tail(with[4..].to_vec());
    assert!(tail);
    // What is left is exactly the pre-zoning encoding of the same struct.
    assert_eq!(
        stripped,
        postcard::to_allocvec(&welcome_with(false)).unwrap()
    );

    let mut without = Vec::new();
    write_welcome_message(&mut without, &welcome_with(false)).unwrap();
    let (unchanged, tail) = split_welcome_tail(without[4..].to_vec());
    assert!(!tail);
    assert_eq!(unchanged, without[4..].to_vec());

    // Other trailing bytes are left in place, so the client's empty-remainder check still
    // refuses them like the default handshake does.
    let mut garbage = without[4..].to_vec();
    garbage.push(0xEE);
    let (kept, tail) = split_welcome_tail(garbage.clone());
    assert!(!tail);
    assert_eq!(kept, garbage);
    let mut half_marker = without[4..].to_vec();
    half_marker.extend_from_slice(&ZONING_TAIL[..2]);
    assert!(!split_welcome_tail(half_marker).1);
}
