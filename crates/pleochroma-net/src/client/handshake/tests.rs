use super::*;
use crate::messages::{PROTOCOL_VERSION, write_message};
use std::io::Cursor;

/// A `Read + Write` over two independent in-memory buffers, standing in for one
/// end of a duplex connection.
struct DuplexHalf {
    in_: Cursor<Vec<u8>>,
    out: Vec<u8>,
}

impl DuplexHalf {
    fn new(input: Vec<u8>) -> Self {
        Self {
            in_: Cursor::new(input),
            out: Vec::new(),
        }
    }
}

impl Read for DuplexHalf {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.in_.read(buf)
    }
}

impl Write for DuplexHalf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A `WELCOME` this client's own `local_hello_for_this_build()` will always find
/// compatible with itself, regardless of whether this crate's `render` feature is
/// on.
fn scripted_welcome() -> Welcome {
    Welcome {
        protocol_version: PROTOCOL_VERSION,
        build_hash: local_hello_for_this_build().build_hash,
        source_hash: local_hello_for_this_build().source_hash,
        render: Some(RenderCapability {
            backend: crate::messages::Backend::Cpu { threads: 8 },
            max_pixels: 8_294_400,
            min_cadence_ms: 100,
            hdr: false,
        }),
        library: true,
        tilt_curves: true,
        registration: None,
        payload_encoding: crate::messages::PayloadEncoding::Raw,
        batch_credits: 0,
        #[cfg(feature = "render")]
        zoning: false,
    }
}

/// A v13 server's `WELCOME` (no `registration`/`payload_encoding`) is reported as a
/// protocol-version mismatch naming both versions, not as a malformed reply.
#[test]
fn a_v13_welcome_is_reported_as_a_version_mismatch() {
    #[derive(serde::Serialize)]
    struct WelcomeV13 {
        protocol_version: u16,
        build_hash: [u8; 8],
        source_hash: [u8; 8],
        render: Option<RenderCapability>,
        library: bool,
        tilt_curves: bool,
    }
    let mut input = Vec::new();
    write_message(
        &mut input,
        &WelcomeV13 {
            protocol_version: 13,
            build_hash: [1; 8],
            source_hash: [2; 8],
            render: None,
            library: true,
            tilt_curves: false,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);

    let err = handshake(&mut duplex).unwrap_err();
    let ClientError::Incompatible(incompatible) = &err else {
        panic!("expected ClientError::Incompatible, got {err:?}");
    };
    assert_eq!(
        *incompatible,
        handshake::Incompatible::ProtocolVersionMismatch {
            local: PROTOCOL_VERSION,
            remote: 13
        }
    );
    let message = err.to_string();
    let local = format!("v{PROTOCOL_VERSION}");
    assert!(
        message.contains("v13") && message.contains(&local),
        "{message}"
    );
}

/// A `WELCOME` of the previous protocol, in the layout this build writes: the client refuses it with the version error naming both versions, as
/// every peer that connects through this function does (the desktop app, the Android app,
/// the command line and the render jobs).
#[test]
fn a_server_of_the_previous_protocol_is_refused_with_the_version_error() {
    let previous = PROTOCOL_VERSION - 1;
    let mut input = Vec::new();
    write_message(
        &mut input,
        &Welcome {
            protocol_version: previous,
            ..scripted_welcome()
        },
    )
    .unwrap();
    let err = handshake(&mut DuplexHalf::new(input)).unwrap_err();
    let ClientError::Incompatible(incompatible) = &err else {
        panic!("expected ClientError::Incompatible, got {err:?}");
    };
    assert_eq!(
        *incompatible,
        handshake::Incompatible::ProtocolVersionMismatch {
            local: PROTOCOL_VERSION,
            remote: previous
        }
    );
    let message = err.to_string();
    assert!(
        message.contains(&format!("v{previous}"))
            && message.contains(&format!("v{PROTOCOL_VERSION}")),
        "{message}"
    );
}

/// The `WELCOME` of the last release (protocol 47), in the layout this build writes: the
/// client refuses it with the version error naming both versions.
#[test]
fn a_protocol_47_server_is_refused_with_the_version_error() {
    let mut input = Vec::new();
    write_message(
        &mut input,
        &Welcome {
            protocol_version: 47,
            ..scripted_welcome()
        },
    )
    .unwrap();
    let err = handshake(&mut DuplexHalf::new(input)).unwrap_err();
    let ClientError::Incompatible(incompatible) = &err else {
        panic!("expected ClientError::Incompatible, got {err:?}");
    };
    assert_eq!(
        *incompatible,
        handshake::Incompatible::ProtocolVersionMismatch {
            local: PROTOCOL_VERSION,
            remote: 47
        }
    );
    let message = err.to_string();
    assert!(
        message.contains("v47") && message.contains(&format!("v{PROTOCOL_VERSION}")),
        "{message}"
    );
}

#[test]
fn handshake_succeeds_on_a_matching_welcome_and_sends_hello_first() {
    let mut input = Vec::new();
    write_message(&mut input, &scripted_welcome()).unwrap();
    let mut duplex = DuplexHalf::new(input);

    let welcome = handshake(&mut duplex).unwrap();
    assert_eq!(welcome, scripted_welcome());

    // The HELLO this client sent is exactly `local_hello_for_this_build()`.
    // Decoded as a server decodes it: on a render build the capability marker follows the
    // struct, which the generic message readers refuse.
    let mut out_cursor = Cursor::new(duplex.out);
    let frame = crate::framing::read_frame(&mut out_cursor).unwrap();
    let sent_hello: Hello = postcard::from_bytes(&frame).unwrap();
    // The capability marker (render build) is not part of the decoded struct.
    #[cfg(feature = "render")]
    let expected_hello = Hello {
        zoning: false,
        ..local_hello_for_this_build()
    };
    #[cfg(not(feature = "render"))]
    let expected_hello = local_hello_for_this_build();
    assert_eq!(sent_hello, expected_hello);
}

/// A zoning client appends the capability marker to its `HELLO`; a worker's reply carrying
/// the marker sets `Welcome::zoning`, a plain reply leaves it clear.
#[cfg(feature = "render")]
#[test]
fn a_zoning_handshake_sends_the_marker_and_reads_the_workers_marker() {
    for worker_zoning in [false, true] {
        let mut input = Vec::new();
        messages::write_welcome_message(
            &mut input,
            &Welcome {
                zoning: worker_zoning,
                ..scripted_welcome()
            },
        )
        .unwrap();
        let mut duplex = DuplexHalf::new(input);
        let welcome = handshake(&mut duplex).unwrap();
        assert_eq!(welcome.zoning, worker_zoning);
        assert!(
            duplex.out.ends_with(&messages::ZONING_TAIL),
            "the HELLO ends with the marker"
        );
    }
}

/// A reply with a marker-shaped tail is the only extra thing accepted; the plain default
/// worker reply (no tail) decodes too.
#[cfg(feature = "render")]
#[test]
fn a_zoning_handshake_still_refuses_other_trailing_bytes() {
    let mut payload = postcard::to_allocvec(&scripted_welcome()).unwrap();
    payload.extend_from_slice(&[0x5A, 0x4E, 0x02]); // wrong marker version
    let mut input = Vec::new();
    crate::framing::write_frame(&mut input, &payload).unwrap();
    let err = handshake(&mut DuplexHalf::new(input)).unwrap_err();
    assert!(matches!(err, ClientError::MalformedHandshakeReply));
}

#[test]
fn handshake_reports_refusal_when_the_worker_sends_an_error_reply() {
    let mut input = Vec::new();
    write_message(
        &mut input,
        &ErrorMsg {
            code: 1,
            message: "refusing to pair: build hash mismatch".to_string(),
            request_id: None,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);

    let err = handshake(&mut duplex).unwrap_err();
    match err {
        ClientError::Refused(e) => {
            assert_eq!(e.code, 1);
            assert!(e.message.contains("mismatch"));
        }
        other => panic!("expected ClientError::Refused, got {other:?}"),
    }
}

/// Even when the worker replies with a well-formed `WELCOME`, this client's own
/// [`handshake::verify_compatible`] check must still refuse a build-hash mismatch --
/// the defense-in-depth check, distinct from the worker refusing on its own side.
/// Only meaningful when this build itself has render capacity.
#[cfg(feature = "render")]
#[test]
fn handshake_refuses_locally_even_when_the_worker_claims_compatibility() {
    let mut mismatched = scripted_welcome();
    mismatched.build_hash = [0xAB; 8];
    assert_ne!(mismatched.build_hash, handshake::local_build_hash());

    let mut input = Vec::new();
    write_message(&mut input, &mismatched).unwrap();
    let mut duplex = DuplexHalf::new(input);

    let err = handshake(&mut duplex).unwrap_err();
    assert!(
        matches!(err, ClientError::Incompatible(_)),
        "expected ClientError::Incompatible, got {err:?}"
    );
}

/// a `WELCOME` without render capacity is still held to this client's protocol version, but
/// not to its build hash (a library-only pairing has no physics to mismatch).
#[test]
fn a_render_less_welcome_is_checked_for_its_protocol_version_only() {
    let mut other_version = scripted_welcome();
    other_version.render = None;
    other_version.protocol_version = PROTOCOL_VERSION + 1;
    let mut input = Vec::new();
    write_message(&mut input, &other_version).unwrap();
    let err = handshake(&mut DuplexHalf::new(input)).unwrap_err();
    assert!(
        matches!(
            err,
            ClientError::Incompatible(handshake::Incompatible::ProtocolVersionMismatch {
                local: PROTOCOL_VERSION,
                remote
            }) if remote == PROTOCOL_VERSION + 1
        ),
        "{err:?}"
    );

    let mut other_build = scripted_welcome();
    other_build.render = None;
    other_build.build_hash = [0xAB; 8];
    let mut input = Vec::new();
    write_message(&mut input, &other_build).unwrap();
    assert_eq!(handshake(&mut DuplexHalf::new(input)).unwrap(), other_build);
}

/// the helper a caller runs when a peer gains render capacity after the handshake refuses a
/// different build and accepts the same one.
/// this is the one check the worker's `join_once` runs on a coordinator's WELCOME
/// (`verify_render_peer`), which replaced the by-hand `verify_compatible` call there.
#[cfg(feature = "render")]
#[test]
fn verify_render_peer_compares_version_and_build() {
    let local = local_hello_for_this_build();
    let same = scripted_welcome();
    assert!(verify_render_peer(&local, &same).is_ok());

    let mut other_build = scripted_welcome();
    other_build.build_hash = [0xAB; 8];
    assert!(matches!(
        verify_render_peer(&local, &other_build),
        Err(ClientError::Incompatible(
            handshake::Incompatible::BuildHashMismatch { .. }
                | handshake::Incompatible::UnknownBuild
        ))
    ));
}

/// "Same version, different source" is reported on the connection info, and a peer with
/// the same source or an unknown one is not flagged.
#[test]
fn connection_info_flags_a_differing_source_hash() {
    let local = local_hello_for_this_build();
    let same = ConnectionInfo::from_welcome(scripted_welcome(), &local);
    assert!(!same.source_hashes_differ);

    let mut other_source = scripted_welcome();
    other_source.source_hash = [0xCD; 8];
    let known_local = Hello::viewer(local.protocol_version, local.build_hash, [0x11; 8]);
    let info = ConnectionInfo::from_welcome(other_source.clone(), &known_local);
    assert!(info.source_hashes_differ);

    other_source.source_hash = handshake::UNKNOWN_BUILD_HASH;
    let info = ConnectionInfo::from_welcome(other_source, &known_local);
    assert!(!info.source_hashes_differ);
}

/// Each service of a `WELCOME` maps to its own field of the peer services, and none of
/// them touches the source comparison.
#[test]
fn from_welcome_maps_each_service_on_its_own() {
    let local = local_hello_for_this_build();
    let none = Welcome {
        library: false,
        tilt_curves: false,
        ..scripted_welcome()
    };
    let base = ConnectionInfo::from_welcome(none.clone(), &local);
    assert!(!base.services.library && !base.services.tilt_curves);

    let library = ConnectionInfo::from_welcome(
        Welcome {
            library: true,
            ..none.clone()
        },
        &local,
    );
    assert!(library.services.library && !library.services.tilt_curves);
    assert_eq!(library.source_hashes_differ, base.source_hashes_differ);

    let tilt = ConnectionInfo::from_welcome(
        Welcome {
            tilt_curves: true,
            ..none.clone()
        },
        &local,
    );
    assert!(tilt.services.tilt_curves && !tilt.services.library);
    assert_eq!(tilt.source_hashes_differ, base.source_hashes_differ);

    let mut other_source = none;
    other_source.source_hash = [0xCD; 8];
    let known_local = Hello::viewer(local.protocol_version, local.build_hash, [0x11; 8]);
    let differing = ConnectionInfo::from_welcome(other_source, &known_local);
    assert!(differing.source_hashes_differ);
    assert!(!differing.services.library && !differing.services.tilt_curves);
}

/// A `render` build maps the zoning flag of a `WELCOME` too, independent of the others.
#[cfg(feature = "render")]
#[test]
fn from_welcome_maps_the_zoning_service() {
    let local = local_hello_for_this_build();
    for zoning in [false, true] {
        let info = ConnectionInfo::from_welcome(
            Welcome {
                zoning,
                library: false,
                tilt_curves: false,
                ..scripted_welcome()
            },
            &local,
        );
        assert_eq!(info.services.zoning, zoning);
        assert!(!info.services.library && !info.services.tilt_curves);
        assert!(!info.source_hashes_differ);
    }
}

#[test]
fn handshake_reports_a_malformed_reply_as_neither_welcome_nor_error() {
    let mut input = Vec::new();
    // Neither a valid Welcome nor a valid ErrorMsg encoding.
    crate::framing::write_frame(&mut input, &[0xFF, 0xFF, 0xFF]).unwrap();
    let mut duplex = DuplexHalf::new(input);

    let err = handshake(&mut duplex).unwrap_err();
    assert!(matches!(err, ClientError::MalformedHandshakeReply));
}

/// A reply frame that decodes as a valid `Welcome` PLUS trailing garbage
/// must not be accepted -- `postcard::from_bytes` alone would silently ignore the
/// extra bytes; `take_from_bytes` with an empty-remainder check must not.
#[test]
fn handshake_rejects_a_welcome_with_trailing_bytes_after_it() {
    let mut input = Vec::new();
    let mut payload = postcard::to_allocvec(&scripted_welcome()).unwrap();
    payload.push(0xEE); // trailing garbage past the structurally valid Welcome
    crate::framing::write_frame(&mut input, &payload).unwrap();
    let mut duplex = DuplexHalf::new(input);

    let err = handshake(&mut duplex).unwrap_err();
    assert!(
        matches!(err, ClientError::MalformedHandshakeReply),
        "expected ClientError::MalformedHandshakeReply, got {err:?}"
    );
}

#[test]
fn test_connection_reports_worker_identity_without_sending_a_render_request() {
    let mut input = Vec::new();
    write_message(&mut input, &scripted_welcome()).unwrap();
    let mut duplex = DuplexHalf::new(input);

    let info = test_connection(&mut duplex).unwrap();
    let render = info
        .render
        .expect("scripted_welcome always advertises render capacity");
    assert_eq!(render.backend, crate::messages::Backend::Cpu { threads: 8 });
    assert_eq!(render.max_pixels, 8_294_400);
    assert_eq!(render.min_cadence_ms, 100);
    assert!(info.services.library);

    // Only the HELLO frame went out -- nothing that could decode as a
    // ClientMessage/RenderRequest.
    let mut out_cursor = Cursor::new(duplex.out.clone());
    let frame = crate::framing::read_frame(&mut out_cursor).unwrap();
    let _hello: Hello = postcard::from_bytes(&frame).unwrap();
    assert_eq!(
        out_cursor.position(),
        out_cursor.get_ref().len() as u64,
        "test_connection must send nothing beyond HELLO"
    );
}
