//! A `CAPABILITY_CHANGED` that gives a peer render capacity is held to the same build check
//! as a `WELCOME` that advertises it.
//!
//! A peer that connected without render capacity was never build-compared. Without
//! `apply_capability_change` the capacity it gains later would be copied unchecked, and render
//! work would go to a build whose physics differs.
#![cfg(feature = "render")]

use pleochroma_net::{
    client::{ClientError, apply_capability_change, apply_capability_change_with},
    handshake::{self, Incompatible},
    messages::{Backend, PROTOCOL_VERSION, PayloadEncoding, RenderCapability, Welcome},
};

const fn capability() -> RenderCapability {
    RenderCapability {
        backend: Backend::Cpu { threads: 8 },
        max_pixels: 8_294_400,
        min_cadence_ms: 100,
        hdr: false,
    }
}

/// A render-less `WELCOME` of this very build.
fn render_less_welcome() -> Welcome {
    let local = handshake::local_hello_zoning();
    Welcome {
        protocol_version: PROTOCOL_VERSION,
        build_hash: local.build_hash,
        source_hash: local.source_hash,
        render: None,
        library: true,
        tilt_curves: false,
        registration: None,
        payload_encoding: PayloadEncoding::Raw,
        batch_credits: 0,
        zoning: false,
    }
}

/// gaining capacity with a different build hash is refused, and the kept `WELCOME` still
/// says "no render capacity".
#[test]
fn a_capability_change_from_a_different_build_is_refused() {
    let mut welcome = render_less_welcome();
    welcome.build_hash = [0xAB; 8];
    assert_ne!(welcome.build_hash, handshake::local_build_hash());

    let error = apply_capability_change(&mut welcome, Some(&capability())).unwrap_err();
    assert!(
        matches!(
            error,
            ClientError::Incompatible(
                Incompatible::BuildHashMismatch { .. } | Incompatible::UnknownBuild
            )
        ),
        "{error:?}"
    );
    assert_eq!(welcome.render, None, "a refused change is not taken");
}

/// the same check with the peer's `HELLO` fixed by the caller, for a protocol mismatch.
#[test]
fn a_capability_change_from_another_protocol_version_is_refused() {
    let local = handshake::local_hello_zoning();
    let mut welcome = render_less_welcome();
    welcome.protocol_version = PROTOCOL_VERSION + 1;
    let error =
        apply_capability_change_with(&local, &mut welcome, Some(&capability())).unwrap_err();
    assert!(matches!(error, ClientError::Incompatible(_)), "{error:?}");
    assert_eq!(welcome.render, None);
}

/// a peer of this very build gains capacity, and losing it is always taken.
#[test]
fn a_capability_change_from_the_same_build_is_taken_and_can_be_withdrawn() {
    let mut welcome = render_less_welcome();
    apply_capability_change(&mut welcome, Some(&capability())).expect("same build");
    assert_eq!(welcome.render, Some(capability()));

    welcome.build_hash = [0xAB; 8];
    apply_capability_change(&mut welcome, None).expect("withdrawal needs no check");
    assert_eq!(welcome.render, None);
}
