//! Client-side `HELLO`/`WELCOME`, and the "test connection" operation built on it.
//!
//! # Why the reply is decoded two ways
//!
//! A worker replies to `HELLO` with EITHER `WELCOME` (compatible) or `ERROR`
//! (incompatible), written with the same untagged [`crate::messages::write_message`]
//! either way -- and `postcard` is not self-describing, so a real client can't tell
//! which is coming from a tag on the wire. [`handshake()`] reads the one reply frame,
//! tries to decode it as [`Welcome`], and falls back to [`ErrorMsg`] if that fails.
//! Decoding uses `postcard::take_from_bytes` and explicitly requires the returned
//! remainder to be empty -- `postcard::from_bytes` alone does NOT enforce that (it ignores
//! trailing bytes after a structurally valid decode), so without
//! this check an accidental cross-decode would only need byte length to be *at least*
//! enough. Requiring the whole frame consumed narrows that back down to needing every
//! field to also land on a valid discriminant/length -- vanishingly unlikely for two
//! structurally different types.
//!
//! # Why the client re-verifies compatibility itself
//!
//! The worker already refuses an incompatible `HELLO`. [`handshake()`] does not simply
//! trust that: it always compares the `WELCOME`'s protocol version with its own, and when
//! BOTH sides have render capacity it also runs [`crate::handshake::verify_compatible`]
//! (version and build hash, [`verify_render_peer`]) against the returned `WELCOME`, refusing
//! with [`ClientError::Incompatible`] even if the worker's own check somehow passed
//! something it shouldn't have. A peer that gains render capacity after the handshake is
//! checked by [`apply_capability_change`]. Two independent checks, neither trusting the other --
//! there is no runtime signal distinguishing "two different physics builds summed
//! together" from "a converged render", so refusal has to be the default on either
//! side noticing a mismatch.
//!
//! # Why the pleochroma build-hash check is skipped for a library-only peer
//!
//! [`crate::handshake::local_hello`] needs `pleochroma` (only compiled under this
//! crate's `render` feature) -- a library-only client has no pleochroma build to report,
//! and a physics mismatch can never corrupt a connection that never renders. So this
//! module sends [`crate::handshake::UNKNOWN_BUILD_HASH`] on a non-`render` build, and
//! only runs [`crate::handshake::verify_compatible`] when this build has render
//! capacity AND the worker's `WELCOME` says it does too -- otherwise a fine
//! library-only pairing would always be refused by `verify_compatible`'s "an unknown
//! build is never compatible with anything" rule, correct for two render-capable peers
//! but wrong for two that neither render.

use super::ClientError;
use crate::{
    handshake,
    messages::{self, ErrorMsg, Hello, RenderCapability, Welcome},
};
use std::io::{Read, Write};

/// This client's own `HELLO`.
///
/// Uses [`handshake::local_hello_zoning`] when this build has render capacity (this crate's
/// `render` feature), which always advertises the zoning capability (see
/// `crate::messages::zoning`), and [`handshake::UNKNOWN_BUILD_HASH`] otherwise -- see the
/// module doc comment.
#[cfg(feature = "render")]
fn local_hello_for_this_build() -> Hello {
    handshake::local_hello_zoning()
}

#[cfg(not(feature = "render"))]
fn local_hello_for_this_build() -> Hello {
    Hello::viewer(
        messages::PROTOCOL_VERSION,
        handshake::UNKNOWN_BUILD_HASH,
        handshake::UNKNOWN_BUILD_HASH,
    )
}

/// Performs `HELLO`/`WELCOME` over `stream` and, when both sides have render capacity,
/// verifies pleochroma build/protocol compatibility.
///
/// Sends this process's own [`local_hello_for_this_build`], reads the one reply frame,
/// and tries to decode it as [`Welcome`] first, falling back to [`ErrorMsg`] (see the
/// module doc comment). On a successful `WELCOME` whose [`Welcome::render`] is `Some`
/// -- and only when this build itself has render capacity too -- additionally runs
/// [`handshake::verify_compatible`] against it before returning.
///
/// # Errors
///
/// [`ClientError::Net`] for a transport-level failure writing `HELLO` or reading the
/// reply frame. [`ClientError::Refused`] if the worker replied `ERROR`.
/// [`ClientError::Incompatible`] if the worker replied `WELCOME` with render capacity
/// but this client's own compatibility check still refuses it.
/// [`ClientError::MalformedHandshakeReply`] if the reply decoded as neither.
///
/// A reply that is neither but starts with a DIFFERENT protocol version (an older or
/// newer server's `WELCOME`, whose layout differs -- see `messages::hello`'s "version-probe
/// prefix") is reported as [`ClientError::Incompatible`] with
/// [`handshake::Incompatible::ProtocolVersionMismatch`], naming both versions.
pub fn handshake<S: Read + Write>(stream: &mut S) -> Result<Welcome, ClientError> {
    handshake_with_hello(stream, &local_hello_for_this_build())
}

/// [`handshake()`] with a caller-built `HELLO` -- e.g. a narrower `accept_encodings` list,
/// or a worker's own `handshake::local_worker_hello` when joining a coordinator.
///
/// # Errors
///
/// See [`handshake()`].
pub fn handshake_with_hello<S: Read + Write>(
    stream: &mut S,
    local: &Hello,
) -> Result<Welcome, ClientError> {
    #[cfg(not(feature = "render"))]
    messages::write_message(stream, local)?;
    // A render build appends the capability marker when `local.zoning` is set; otherwise the
    // frame is byte-identical to `write_message`'s.
    #[cfg(feature = "render")]
    messages::write_hello_message(stream, local)?;

    let raw = crate::framing::read_frame_bounded(stream, crate::framing::MAX_CONTROL_FRAME_LEN)
        .map_err(crate::messages::NetError::Framing)?;

    // A render build also accepts the capability marker after `WELCOME` (stripped here, so the
    // checks below run unchanged); every other trailing byte is still refused.
    #[cfg(feature = "render")]
    let (raw, zoning_tail) = messages::split_welcome_tail(raw);

    if let Ok((welcome, remainder)) = postcard::take_from_bytes::<Welcome>(&raw)
        && remainder.is_empty()
    {
        #[cfg(feature = "render")]
        let welcome = Welcome {
            zoning: zoning_tail,
            ..welcome
        };
        // The protocol version is compared for every peer: a layout this client cannot read
        // is never a pairing, whatever the peer renders.
        if welcome.protocol_version != local.protocol_version {
            return Err(ClientError::Incompatible(
                handshake::Incompatible::ProtocolVersionMismatch {
                    local: local.protocol_version,
                    remote: welcome.protocol_version,
                },
            ));
        }
        // The build hash only when both sides can render (see the module doc comment).
        #[cfg(feature = "render")]
        if welcome.render.is_some() {
            verify_render_peer(local, &welcome)?;
        }
        return Ok(welcome);
    }

    if let Ok((err, remainder)) = postcard::take_from_bytes::<ErrorMsg>(&raw)
        && remainder.is_empty()
    {
        return Err(ClientError::Refused(err));
    }

    if let Ok((remote, _)) = postcard::take_from_bytes::<u16>(&raw)
        && remote != messages::PROTOCOL_VERSION
    {
        return Err(ClientError::Incompatible(
            handshake::Incompatible::ProtocolVersionMismatch {
                local: messages::PROTOCOL_VERSION,
                remote,
            },
        ));
    }

    Err(ClientError::MalformedHandshakeReply)
}

/// Runs the client's own compatibility check ([`handshake::verify_compatible`]) against a
/// `WELCOME`: the protocol version and the build hash, which must be known and equal.
///
/// [`handshake_with_hello`] calls it for every `WELCOME` that advertises render capacity. A
/// caller whose peer gains render capacity later, announced by a `CAPABILITY_CHANGED` with
/// `render: Some(..)`, runs it on the `WELCOME` it kept, so a peer that connected without
/// capacity is build-checked before it is given render work.
///
/// # Errors
///
/// [`ClientError::Incompatible`] with the reason [`handshake::verify_compatible`] gives.
pub fn verify_render_peer(local: &Hello, welcome: &Welcome) -> Result<(), ClientError> {
    let remote = Hello::viewer(
        welcome.protocol_version,
        welcome.build_hash,
        welcome.source_hash,
    );
    handshake::verify_compatible(local, &remote).map_err(ClientError::Incompatible)
}

/// Takes a `CAPABILITY_CHANGED` into the kept `welcome`: when the peer now advertises render
/// capacity, it is build-checked with [`verify_render_peer`] against `local` first.
///
/// A peer that connected without render capacity was never build-compared, so the capacity it
/// gains later must pass the same check. On a refusal `welcome` stays unchanged and the caller
/// drops the connection. A change to `None` is always taken.
///
/// # Errors
///
/// [`ClientError::Incompatible`] as [`verify_render_peer`] gives it.
pub fn apply_capability_change_with(
    local: &Hello,
    welcome: &mut Welcome,
    render: Option<&RenderCapability>,
) -> Result<(), ClientError> {
    if render.is_some() {
        verify_render_peer(local, welcome)?;
    }
    welcome.render = render.cloned();
    Ok(())
}

/// [`apply_capability_change_with`] against this client's own `HELLO`.
///
/// # Errors
///
/// [`ClientError::Incompatible`] as [`verify_render_peer`] gives it.
#[cfg(feature = "render")]
pub fn apply_capability_change(
    welcome: &mut Welcome,
    render: Option<&RenderCapability>,
) -> Result<(), ClientError> {
    apply_capability_change_with(&local_hello_for_this_build(), welcome, render)
}

/// Without the `render` feature: takes the change unchecked, as [`handshake()`] does.
///
/// # Errors
///
/// Never.
#[cfg(not(feature = "render"))]
pub fn apply_capability_change(
    welcome: &mut Welcome,
    render: Option<&RenderCapability>,
) -> Result<(), ClientError> {
    welcome.render = render.cloned();
    Ok(())
}

/// What a "test connection" operation reports back to the settings UI -- everything a
/// user picking/configuring a worker would want to see, without committing to a render.
///
/// Mirrors [`Welcome`] directly: [`Self::render`] is `None` for a library-only worker
/// (check this before ever attempting to send a `RenderRequest`), and
/// [`Self::services`] reports which optional services the peer serves (the design library,
/// `TILT_CURVES`, zoning) -- see [`Welcome`]'s own doc comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionInfo {
    /// Wire protocol version the peer speaks.
    pub protocol_version: u16,
    /// Short hash identifying the peer build.
    pub build_hash: [u8; 8],
    /// Render capability the peer offers, if any.
    pub render: Option<RenderCapability>,
    /// The optional services the peer serves, as its `WELCOME` reports them.
    pub services: PeerServices,
    /// The payload encoding the server negotiated -- see
    /// [`Welcome::payload_encoding`].
    pub payload_encoding: crate::messages::PayloadEncoding,
    /// Whether the peer runs the same version from different source: both source hashes are
    /// known and differ ([`handshake::source_hashes_differ`]). Pairing is allowed and both
    /// sides log a warning; a front end shows "same version, different source" next to the
    /// connection. Always `false` for a build without render capacity, which has no source
    /// hash of its own.
    pub source_hashes_differ: bool,
}

/// The optional services a peer serves, one fact per service, mirroring the flags of its
/// [`Welcome`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerServices {
    /// Whether the peer serves the read-only design library ([`Welcome::library`]).
    pub library: bool,
    /// Whether the peer computes tilt curves ([`Welcome::tilt_curves`]); check before ever
    /// sending a `TiltCurvesRequest`.
    pub tilt_curves: bool,
    /// `render` builds only: whether the peer accepts `ZoningPayload` messages
    /// ([`Welcome::zoning`]).
    #[cfg(feature = "render")]
    pub zoning: bool,
}

impl PeerServices {
    /// The services `w` reports.
    #[must_use]
    pub const fn from_welcome(w: &Welcome) -> Self {
        Self {
            library: w.library,
            tilt_curves: w.tilt_curves,
            #[cfg(feature = "render")]
            zoning: w.zoning,
        }
    }
}

impl ConnectionInfo {
    /// What `welcome` says about the peer, with the source comparison made against `local`,
    /// the `HELLO` this side sent.
    #[must_use]
    pub fn from_welcome(w: Welcome, local: &Hello) -> Self {
        let remote = Hello::viewer(w.protocol_version, w.build_hash, w.source_hash);
        let services = PeerServices::from_welcome(&w);
        Self {
            protocol_version: w.protocol_version,
            build_hash: w.build_hash,
            render: w.render,
            services,
            payload_encoding: w.payload_encoding,
            source_hashes_differ: handshake::source_hashes_differ(local, &remote),
        }
    }
}

impl From<Welcome> for ConnectionInfo {
    /// Compares the peer's source hash with this build's own ([`local_hello_for_this_build`]).
    fn from(w: Welcome) -> Self {
        Self::from_welcome(w, &local_hello_for_this_build())
    }
}

/// The settings UI's "Test connection" button.
///
/// Connect (the caller has already established `stream`, e.g. a fresh mutual-TLS
/// `TcpStream`), handshake, report worker identity/backend/build compatibility -- then
/// the caller disconnects (simply by dropping `stream`) once this returns. No
/// `RenderRequest` is ever sent.
///
/// # Errors
///
/// Whatever [`handshake()`] returns.
pub fn test_connection<S: Read + Write>(stream: &mut S) -> Result<ConnectionInfo, ClientError> {
    let local = local_hello_for_this_build();
    handshake_with_hello(stream, &local)
        .map(|welcome| ConnectionInfo::from_welcome(welcome, &local))
}

#[cfg(test)]
mod tests;
