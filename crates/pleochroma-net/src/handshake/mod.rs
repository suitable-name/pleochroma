//! Build-compatibility verification.
//!
//! The part of the handshake that refuses to pair a viewer and a worker running
//! different `pleochroma` physics.
//!
//! # Why this check exists, and why it can't be skipped
//!
//! Samples are additive: the remote-offload design rests on `sample_sum +=
//! trace_spectral_ray(..)` being valid regardless of which node computed which term,
//! which is only true if every node runs the SAME `trace_spectral_ray`. Two builds that
//! differ by, say, a spectral-MIS weighting fix produce numbers that both look like
//! plausible radiance -- no NaN, no panic, no obviously wrong magnitude distinguishes
//! "two different physics implementations summed together" from "a converged render".
//!
//! # Build identity: enforced `build_hash`, diagnostic `source_hash`
//!
//! [`pleochroma::BUILD_ID`] is a hash of `pleochroma`'s crate VERSION, computed in its
//! `build.rs`, so builds of the same release pair across platforms and checkouts. That
//! guarantee rests on a release-process promise ("bump the version whenever anything
//! under `src/` that affects a traced sample changes"). [`pleochroma::SOURCE_HASH`] is a
//! content hash of the files the `pleochroma` build reads (its compiled sources and the data
//! and shader files they pull in), so the same source built on two machines hashes the same;
//! it is carried in `HELLO` and `WELCOME` and is never a reason to refuse, so builds of the
//! same version from different machines pair normally (a test pins that).
//!
//! When both source hashes are known and differ, the two peers run the same version from
//! different source (two checkouts on different commits). [`verify_compatible`] still
//! accepts the pairing, logs a warning on the side that runs it, and
//! [`source_hashes_differ`] gives the front ends the same answer to show next to the
//! connection ("same version, different source").
//!
//! [`verify_compatible`] refuses on the protocol version and `build_hash`: a
//! `build_hash` that disagrees (or is [`UNKNOWN_BUILD_HASH`] on either side) is always a
//! hard refusal -- see [`Incompatible::BuildHashMismatch`]/[`Incompatible::UnknownBuild`].
//! Nothing else is compared: features, target CPU flags, role and capability, the
//! negotiated encodings and process-wide render defaults are not part of the identity.
//!
//! # This is an accident detector, not a security control
//!
//! `build_hash` is a self-reported value a peer states in its own
//! `HELLO`/`WELCOME` -- nothing here signs or independently verifies it. A hostile
//! peer can trivially claim whatever hash it likes and pass this check while running
//! entirely different physics; [`verify_compatible`] only catches an HONEST peer running
//! a different, unintentionally-mismatched build (the release-process-promise gap the
//! module doc comment above describes). Mutual TLS plus the fingerprint allowlist (see
//! `apps/pleochroma-worker`'s `serve::tls` module) is the actual trust boundary; this
//! check runs strictly AFTER that, over an already-authenticated connection.
//!
//! # Refusal is the only outcome for a KNOWN disagreement
//!
//! [`verify_compatible`] returns `Ok(())` only for a matching protocol version and an exact,
//! known `build_hash` match. Everything else is an [`Incompatible`] error: there is
//! deliberately no "close enough" tier for the values it refuses on. A differing
//! `source_hash` is the one disagreement it accepts, with a warning.
//!
//! # Library-only builds
//!
//! [`local_hello`]/[`local_build_hash`]/[`local_source_hash`] need `pleochroma` and are
//! only compiled under this crate's `render` feature. A library-only `pleochroma-worker`
//! never renders, so a physics mismatch can't corrupt anything it does --
//! [`verify_compatible`] stays available unconditionally (pure comparison logic), but a
//! library-only server simply never calls it.

use crate::messages::Hello;

/// Sentinel `build_hash` for a [`pleochroma::BUILD_ID`] that could not be parsed.
///
/// Covers a string that isn't a 16-hex-character content hash. Two unidentifiable
/// builds are exactly the pairing nobody can vouch for, so this value is never treated
/// as compatible with anything, including itself. See [`verify_compatible`].
pub const UNKNOWN_BUILD_HASH: [u8; 8] = [0xFF; 8];

/// Parses a `pleochroma::BUILD_ID`-shaped string into its `[u8; 8]` wire representation.
///
/// Expects exactly 16 hex characters (`pleochroma` writes lower case; either case is read).
/// Any string that isn't that shape -- including `pleochroma`'s own `"unknown"` fallback,
/// a sign, or non-ASCII text -- becomes [`UNKNOWN_BUILD_HASH`] rather than panicking, since
/// a malformed build id is itself a sign this build's identity can't be trusted.
#[must_use]
pub fn parse_build_id(id: &str) -> [u8; 8] {
    crate::hex::decode_array(id).unwrap_or(UNKNOWN_BUILD_HASH)
}

/// This process's own `pleochroma` build hash, parsed from [`pleochroma::BUILD_ID`].
///
/// Only compiled under this crate's `render` feature -- `pleochroma::BUILD_ID` doesn't
/// exist on a library-only build. Such a build has no pleochroma build to report and
/// skips this check entirely rather than calling it with a placeholder.
#[cfg(feature = "render")]
#[must_use]
pub fn local_build_hash() -> [u8; 8] {
    parse_build_id(pleochroma::BUILD_ID)
}

/// This process's own `pleochroma` source hash, parsed from [`pleochroma::SOURCE_HASH`].
///
/// Parsed exactly the way [`local_build_hash`] parses [`pleochroma::BUILD_ID`] -- see
/// [`parse_build_id`]. Unlike [`local_build_hash`] (a hash of the crate VERSION, a
/// release-process promise), this fingerprints the actual source tree, so two builds of
/// one version from different source differ here. That never refuses a pairing; it is
/// reported by [`source_hashes_differ`] and logged by [`verify_compatible`] -- see the
/// module doc comment.
#[cfg(feature = "render")]
#[must_use]
pub fn local_source_hash() -> [u8; 8] {
    parse_build_id(pleochroma::SOURCE_HASH)
}

/// Builds this process's viewer `HELLO` message.
///
/// The current protocol version paired with its own [`local_build_hash`] and
/// [`local_source_hash`], role [`crate::messages::PeerRole::Viewer`], accepting every
/// payload encoding this build supports. Only compiled under this crate's `render`
/// feature.
#[cfg(feature = "render")]
#[must_use]
pub fn local_hello() -> Hello {
    Hello::viewer(
        crate::messages::PROTOCOL_VERSION,
        local_build_hash(),
        local_source_hash(),
    )
}

/// [`local_hello`] with the zoning capability marker set.
///
/// The marker is `Hello::zoning`, written by `crate::messages::write_hello_message`.
#[cfg(feature = "render")]
#[must_use]
pub fn local_hello_zoning() -> Hello {
    Hello {
        zoning: true,
        ..local_hello()
    }
}

/// Builds this process's `HELLO` as a render worker joining a coordinator.
///
/// Like [`local_hello`] but with role [`crate::messages::PeerRole::Worker`] and the
/// worker's own `capability`, and `batch_credits` set to the batch credits the worker's
/// session admits (0 when it takes no batches). Only compiled under this crate's `render`
/// feature.
#[cfg(feature = "render")]
#[must_use]
pub fn local_worker_hello(
    capability: crate::messages::RenderCapability,
    batch_credits: u16,
) -> Hello {
    Hello {
        role: crate::messages::PeerRole::Worker,
        capability: Some(capability),
        batch_credits,
        ..local_hello()
    }
}

/// Why [`read_hello`]/[`decode_hello`] could not produce a [`Hello`].
#[derive(Debug)]
#[non_exhaustive]
pub enum HelloReadError {
    /// Reading the frame failed, or a same-version `HELLO` did not decode.
    Net(crate::messages::NetError),
    /// The peer speaks another protocol version -- see the variant's `Display`, which
    /// names both versions. Answer with an `ErrorMsg` (code
    /// `error_codes::BUILD_MISMATCH`) built from it.
    Incompatible(Incompatible),
}

impl std::fmt::Display for HelloReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Net(e) => write!(f, "{e}"),
            Self::Incompatible(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for HelloReadError {}

impl From<crate::messages::NetError> for HelloReadError {
    fn from(e: crate::messages::NetError) -> Self {
        Self::Net(e)
    }
}

/// Decodes a `HELLO` frame's bytes, version first.
///
/// Every `HELLO` starts with `protocol_version` (see `messages::hello`'s module doc
/// comment), so this reads that prefix alone first and refuses a different version
/// with [`Incompatible::ProtocolVersionMismatch`] -- a clear, two-version message -- instead
/// of the postcard error an older or newer `HELLO` layout would otherwise produce.
///
/// # Errors
///
/// [`HelloReadError::Incompatible`] for another protocol version,
/// [`HelloReadError::Net`] if the bytes do not decode at all.
pub fn decode_hello(bytes: &[u8]) -> Result<Hello, HelloReadError> {
    let (remote_version, _) =
        postcard::take_from_bytes::<u16>(bytes).map_err(crate::messages::NetError::from)?;
    if remote_version != crate::messages::PROTOCOL_VERSION {
        return Err(HelloReadError::Incompatible(
            Incompatible::ProtocolVersionMismatch {
                local: crate::messages::PROTOCOL_VERSION,
                remote: remote_version,
            },
        ));
    }
    decode_hello_body(bytes)
}

/// The struct half of [`decode_hello`]: `postcard::from_bytes`, which ignores trailing bytes.
#[cfg(not(feature = "render"))]
fn decode_hello_body(bytes: &[u8]) -> Result<Hello, HelloReadError> {
    Ok(postcard::from_bytes::<Hello>(bytes).map_err(crate::messages::NetError::from)?)
}

/// The struct half of [`decode_hello`] on a render build.
///
/// The same decode, plus the zoning capability marker some peers append (`Hello::zoning`) --
/// see `crate::messages::zoning`.
#[cfg(feature = "render")]
fn decode_hello_body(bytes: &[u8]) -> Result<Hello, HelloReadError> {
    Ok(crate::messages::hello_from_bytes(bytes).map_err(crate::messages::NetError::from)?)
}

/// The cap [`read_hello`] enforces on the `HELLO` frame's length prefix.
///
/// Comfortably larger than any real `Hello` (a `RenderCapability` and a handful of
/// encoding flags, nowhere near 64 KiB) but far short of
/// [`crate::framing::MAX_FRAME_LEN`] (512 MiB).
///
/// `HELLO` is the first thing read off a render or library connection, which may not have
/// been authorized yet (even the render listener's `check_auth` lets a certificate of the
/// wrong role through to this read -- see `apps/pleochroma-worker`'s `serve::tls` module
/// doc comment). The enrollment listener reads an `EnrollRequest` instead, under its own
/// 4096-byte cap. A hostile or merely buggy peer's 4-byte length prefix must never be able
/// to commit this process to a 512 MiB buffer before a single content byte has arrived.
pub const MAX_HELLO_LEN: u32 = 64 * 1024;

/// Reads one frame and decodes it with [`decode_hello`] -- what a server calls instead of
/// a plain `read_message::<Hello>`.
///
/// Uses [`crate::framing::read_frame_bounded`] with [`MAX_HELLO_LEN`], not the 512 MiB
/// [`crate::framing::read_frame`] default: the caller may not have authenticated
/// the peer at all yet.
///
/// # Errors
///
/// See [`decode_hello`]; framing errors (including an oversized length prefix) surface as
/// [`HelloReadError::Net`].
pub fn read_hello<R: std::io::Read>(reader: &mut R) -> Result<Hello, HelloReadError> {
    let bytes = crate::framing::read_frame_bounded(reader, MAX_HELLO_LEN)
        .map_err(crate::messages::NetError::from)?;
    decode_hello(&bytes)
}

/// Why [`verify_compatible`] refused to pair two builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Incompatible {
    /// The two sides speak different protocol versions.
    ProtocolVersionMismatch {
        /// This side's protocol version.
        local: u16,
        /// The peer's protocol version.
        remote: u16,
    },
    /// At least one side's build hash is [`UNKNOWN_BUILD_HASH`] -- an unidentifiable
    /// build can never be vouched for, even against another unidentifiable build.
    UnknownBuild,
    /// Both build hashes are known and differ.
    BuildHashMismatch {
        /// This side's build hash.
        local: [u8; 8],
        /// The peer's build hash.
        remote: [u8; 8],
    },
}

impl std::fmt::Display for Incompatible {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProtocolVersionMismatch { local, remote } => {
                write!(
                    f,
                    "protocol version mismatch: this side speaks protocol v{local}, the peer speaks \
                     v{remote} -- the viewer, coordinator and every worker must run the same pleochroma release"
                )
            }
            Self::UnknownBuild => write!(
                f,
                "at least one side's pleochroma build identity could not be established"
            ),
            Self::BuildHashMismatch { local, remote } => {
                write!(
                    f,
                    "pleochroma version mismatch (build id local={local:02x?}, remote={remote:02x?}): viewer and worker must run the same pleochroma release"
                )
            }
        }
    }
}

impl std::error::Error for Incompatible {}

/// Verifies that `local` and `remote` describe compatible `pleochroma` builds.
///
/// Typically one side's own [`local_hello`] and the `HELLO`/`WELCOME` just received
/// from the other side. Runs the check the module doc comment describes: the protocol
/// version must match, and `build_hash` must match exactly (and be known on both sides) or
/// this refuses outright, with no "close enough" tier. `source_hash` never refuses, so
/// builds of the same version from different machines pair normally; when both source
/// hashes are known and differ (see [`source_hashes_differ`]) this logs a warning, so both
/// sides that run it say so.
///
/// # Errors
///
/// Returns [`Incompatible::ProtocolVersionMismatch`], [`Incompatible::UnknownBuild`]
/// or [`Incompatible::BuildHashMismatch`] for the respective disagreement -- see each
/// variant's doc comment.
pub fn verify_compatible(local: &Hello, remote: &Hello) -> Result<(), Incompatible> {
    if local.protocol_version != remote.protocol_version {
        return Err(Incompatible::ProtocolVersionMismatch {
            local: local.protocol_version,
            remote: remote.protocol_version,
        });
    }
    if local.build_hash == UNKNOWN_BUILD_HASH || remote.build_hash == UNKNOWN_BUILD_HASH {
        return Err(Incompatible::UnknownBuild);
    }
    if local.build_hash != remote.build_hash {
        return Err(Incompatible::BuildHashMismatch {
            local: local.build_hash,
            remote: remote.build_hash,
        });
    }
    if source_hashes_differ(local, remote) {
        tracing::warn!(
            local_source = %crate::hex::encode(&local.source_hash),
            remote_source = %crate::hex::encode(&remote.source_hash),
            "the peer runs the same pleochroma version from different source; \
             rendered samples may not match exactly"
        );
    }

    Ok(())
}

/// Whether `local` and `remote` run the same version from different source: both
/// `source_hash` values are known (not [`UNKNOWN_BUILD_HASH`]) and they differ.
///
/// Pairing is still allowed; front ends show this next to the connection ("same version,
/// different source"). It says nothing about the protocol version or `build_hash`, which
/// [`verify_compatible`] checks.
#[must_use]
pub fn source_hashes_differ(local: &Hello, remote: &Hello) -> bool {
    local.source_hash != UNKNOWN_BUILD_HASH
        && remote.source_hash != UNKNOWN_BUILD_HASH
        && local.source_hash != remote.source_hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "render")]
    #[test]
    fn identical_hellos_are_compatible() {
        let hello = local_hello();
        assert!(verify_compatible(&hello, &hello).is_ok());
    }

    #[cfg(feature = "render")]
    #[test]
    fn local_worker_hello_reports_the_given_credits() {
        let capability = crate::messages::RenderCapability {
            backend: crate::messages::Backend::Cpu { threads: 4 },
            max_pixels: 1_000_000,
            min_cadence_ms: 100,
            hdr: false,
        };
        for credits in [0_u16, 1, 12, u16::MAX] {
            let hello = local_worker_hello(capability.clone(), credits);
            assert_eq!(hello.batch_credits, credits);
            assert_eq!(hello.role, crate::messages::PeerRole::Worker);
            assert_eq!(hello.capability, Some(capability.clone()));
        }
        assert_eq!(local_hello().batch_credits, 0);
        assert_eq!(local_hello_zoning().batch_credits, 0);
    }

    /// A [`Hello`] with an unknown `source_hash`, so the `build_hash` alone drives the
    /// outcome (the `source_hash` is never compared).
    fn hello(protocol_version: u16, build_hash: [u8; 8]) -> Hello {
        Hello::viewer(protocol_version, build_hash, UNKNOWN_BUILD_HASH)
    }

    #[test]
    fn mismatched_build_hash_is_refused() {
        let local = hello(1, [1; 8]);
        let remote = hello(1, [2; 8]);
        assert_eq!(
            verify_compatible(&local, &remote),
            Err(Incompatible::BuildHashMismatch {
                local: [1; 8],
                remote: [2; 8]
            })
        );
    }

    #[test]
    fn mismatched_protocol_version_is_refused() {
        let local = hello(1, [1; 8]);
        let remote = hello(2, [1; 8]);
        assert_eq!(
            verify_compatible(&local, &remote),
            Err(Incompatible::ProtocolVersionMismatch {
                local: 1,
                remote: 2
            })
        );
    }

    /// The real current/previous pairing, not the generic `1` vs `2` the test above uses: a
    /// peer still advertising the previous [`crate::messages::PROTOCOL_VERSION`] is refused
    /// by [`verify_compatible`], the function [`crate::client::handshake::handshake_with_hello`]
    /// calls, with the exact values a real mismatched deploy would produce.
    #[test]
    fn a_peer_advertising_the_previous_protocol_version_is_refused() {
        let current = crate::messages::PROTOCOL_VERSION;
        let local = hello(current, [1; 8]);
        let remote = hello(current - 1, [1; 8]);
        assert_eq!(
            verify_compatible(&local, &remote),
            Err(Incompatible::ProtocolVersionMismatch {
                local: current,
                remote: current - 1,
            })
        );
    }

    /// A peer on protocol v36 is refused with the version-mismatch message, naming both
    /// versions, whichever side is older.
    #[test]
    fn a_v36_peer_is_refused_with_the_version_mismatch_message() {
        let current = hello(crate::messages::PROTOCOL_VERSION, [1; 8]);
        let old = hello(36, [1; 8]);
        for (local, remote) in [(&current, &old), (&old, &current)] {
            let refusal = verify_compatible(local, remote).unwrap_err();
            let message = refusal.to_string();
            assert!(
                message.starts_with("protocol version mismatch: this side speaks protocol v"),
                "{message}"
            );
            assert!(
                message.contains("v36")
                    && message.contains(&format!("v{}", crate::messages::PROTOCOL_VERSION)),
                "{message}"
            );
        }
    }

    /// Each of protocol versions 37 to 48 changes a layout or a meaning that the current build
    /// relies on, so each is refused with the
    /// version-mismatch message, naming both versions, whichever side is older.
    #[test]
    fn a_v37_to_v48_peer_is_refused_with_the_version_mismatch_message() {
        let current = hello(crate::messages::PROTOCOL_VERSION, [1; 8]);
        for version in 37..crate::messages::PROTOCOL_VERSION {
            let old = hello(version, [1; 8]);
            for (local, remote) in [(&current, &old), (&old, &current)] {
                let refusal = verify_compatible(local, remote).unwrap_err();
                let message = refusal.to_string();
                assert!(
                    message.starts_with("protocol version mismatch: this side speaks protocol v"),
                    "{message}"
                );
                assert!(
                    message.contains(&format!("v{version}"))
                        && message.contains(&format!("v{}", crate::messages::PROTOCOL_VERSION)),
                    "{message}"
                );
            }
        }
    }

    #[test]
    fn a_single_byte_difference_is_still_refused_no_close_enough_path() {
        let mut hash = [0xAB; 8];
        let local = hello(1, hash);
        hash[7] ^= 1; // flip one bit deep in the last byte
        let remote = hello(1, hash);
        assert!(verify_compatible(&local, &remote).is_err());
    }

    #[test]
    fn two_unknown_builds_are_never_compatible_with_each_other() {
        let a = hello(1, UNKNOWN_BUILD_HASH);
        let b = hello(1, UNKNOWN_BUILD_HASH);
        assert_eq!(verify_compatible(&a, &b), Err(Incompatible::UnknownBuild));
    }

    #[test]
    fn one_unknown_build_is_refused_even_if_the_other_is_known() {
        let known = hello(1, [3; 8]);
        let unknown = hello(1, UNKNOWN_BUILD_HASH);
        assert_eq!(
            verify_compatible(&known, &unknown),
            Err(Incompatible::UnknownBuild)
        );
        assert_eq!(
            verify_compatible(&unknown, &known),
            Err(Incompatible::UnknownBuild)
        );
    }

    #[test]
    fn matching_build_hash_and_source_hash_is_compatible() {
        let local = Hello::viewer(1, [4; 8], [5; 8]);
        assert!(verify_compatible(&local, &local).is_ok());
    }

    /// A differing source hash pairs and is reported by the flag `ConnectionInfo` carries.
    #[test]
    fn mismatched_source_hash_is_ignored_when_build_hash_matches() {
        let local = Hello::viewer(1, [4; 8], [5; 8]);
        let remote = Hello::viewer(1, [4; 8], [6; 8]);
        assert!(verify_compatible(&local, &remote).is_ok());
        assert!(source_hashes_differ(&local, &remote));
    }

    /// The flag front ends show: both source hashes known and different.
    #[test]
    fn source_hashes_differ_only_when_both_are_known_and_unequal() {
        let local = Hello::viewer(1, [4; 8], [5; 8]);
        let other_source = Hello::viewer(1, [4; 8], [6; 8]);
        let unknown_source = Hello::viewer(1, [4; 8], UNKNOWN_BUILD_HASH);
        assert!(source_hashes_differ(&local, &other_source));
        assert!(source_hashes_differ(&other_source, &local));
        assert!(!source_hashes_differ(&local, &local));
        assert!(!source_hashes_differ(&local, &unknown_source));
        assert!(!source_hashes_differ(&unknown_source, &local));
        assert!(!source_hashes_differ(&unknown_source, &unknown_source));
    }

    #[test]
    fn an_unknown_source_hash_on_either_side_is_not_a_refusal() {
        // build_hash matches on both; source_hash unknown on one side (or both) must
        // not refuse the pairing -- the source hash is never compared.
        let known_source = Hello::viewer(1, [7; 8], [8; 8]);
        let unknown_source = hello(1, [7; 8]); // source_hash: UNKNOWN_BUILD_HASH
        assert!(verify_compatible(&known_source, &unknown_source).is_ok());
        assert!(verify_compatible(&unknown_source, &known_source).is_ok());
        assert!(verify_compatible(&unknown_source, &unknown_source).is_ok());
    }

    /// The exact v13 `HELLO` layout (three fields), for the version-probe tests.
    #[derive(serde::Serialize)]
    struct HelloV13 {
        protocol_version: u16,
        build_hash: [u8; 8],
        source_hash: [u8; 8],
    }

    /// A v13 peer's `HELLO` does not decode as the current `Hello` at all; `decode_hello` still
    /// reports a version mismatch naming both versions, not a postcard error.
    #[test]
    fn decode_hello_reports_a_v13_hello_as_a_clear_version_mismatch() {
        let v13 = postcard::to_allocvec(&HelloV13 {
            protocol_version: 13,
            build_hash: [1; 8],
            source_hash: [2; 8],
        })
        .unwrap();
        assert!(postcard::from_bytes::<Hello>(&v13).is_err());
        let err = decode_hello(&v13).unwrap_err();
        let HelloReadError::Incompatible(incompatible) = err else {
            panic!("expected a version mismatch, got {err:?}");
        };
        assert_eq!(
            incompatible,
            Incompatible::ProtocolVersionMismatch {
                local: crate::messages::PROTOCOL_VERSION,
                remote: 13
            }
        );
        let message = incompatible.to_string();
        let local = format!("v{}", crate::messages::PROTOCOL_VERSION);
        assert!(
            message.contains(&local) && message.contains("v13"),
            "{message}"
        );
    }

    /// The exact v47 `HELLO` layout: the fields of the current `Hello` in order, without the
    /// trailing `batch_credits` that protocol 48 appended.
    #[derive(serde::Serialize)]
    struct HelloV47 {
        protocol_version: u16,
        build_hash: [u8; 8],
        source_hash: [u8; 8],
        role: crate::messages::PeerRole,
        capability: Option<crate::messages::RenderCapability>,
        accept_encodings: Vec<crate::messages::PayloadEncoding>,
    }

    /// The `HELLO` a 0.12.4 worker or viewer (protocol 47, the last release) really sends does
    /// not decode as the current `Hello`; `decode_hello` reports a version mismatch naming both
    /// versions.
    #[test]
    fn decode_hello_reports_a_protocol_47_hello_as_a_version_mismatch() {
        let v47 = postcard::to_allocvec(&HelloV47 {
            protocol_version: 47,
            build_hash: [1; 8],
            source_hash: [2; 8],
            role: crate::messages::PeerRole::Viewer,
            capability: None,
            accept_encodings: vec![crate::messages::PayloadEncoding::Raw],
        })
        .unwrap();
        assert!(postcard::from_bytes::<Hello>(&v47).is_err());
        let err = decode_hello(&v47).unwrap_err();
        let HelloReadError::Incompatible(incompatible) = err else {
            panic!("expected a version mismatch, got {err:?}");
        };
        assert_eq!(
            incompatible,
            Incompatible::ProtocolVersionMismatch {
                local: crate::messages::PROTOCOL_VERSION,
                remote: 47
            }
        );
        let message = incompatible.to_string();
        let local = format!("v{}", crate::messages::PROTOCOL_VERSION);
        assert!(
            message.contains(&local) && message.contains("v47"),
            "{message}"
        );
    }

    /// A viewer or worker on the previous protocol, and one on protocol 49 (before the
    /// single-reply tags), are refused by every server that reads its `HELLO` here, with the
    /// version error naming both versions.
    #[test]
    fn decode_hello_refuses_an_older_protocol_hello_with_the_version_error() {
        let local = crate::messages::PROTOCOL_VERSION;
        for remote in [local - 1, 49] {
            let bytes = postcard::to_allocvec(&hello(remote, [3; 8])).unwrap();
            assert!(
                matches!(
                    decode_hello(&bytes),
                    Err(HelloReadError::Incompatible(
                        Incompatible::ProtocolVersionMismatch { local: l, remote: r }
                    )) if l == local && r == remote
                ),
                "protocol {remote}"
            );
        }
    }

    #[test]
    fn decode_hello_accepts_a_current_hello_and_rejects_garbage() {
        let current = hello(crate::messages::PROTOCOL_VERSION, [3; 8]);
        let bytes = postcard::to_allocvec(&current).unwrap();
        assert_eq!(decode_hello(&bytes).unwrap(), current);

        let mut framed = Vec::new();
        crate::framing::write_frame(&mut framed, &bytes).unwrap();
        assert_eq!(
            read_hello(&mut std::io::Cursor::new(framed)).unwrap(),
            current
        );

        // The right version prefix but a truncated body: a decode error, not a mismatch.
        let truncated = &bytes[..bytes.len() - 1];
        assert!(matches!(
            decode_hello(truncated),
            Err(HelloReadError::Net(_))
        ));
        assert!(matches!(decode_hello(&[]), Err(HelloReadError::Net(_))));
    }

    /// The zoning capability marker (`messages::zoning::ZONING_TAIL`) trails a `HELLO`; every
    /// build's `decode_hello` must decode the struct and ignore it, so a worker never
    /// refuses a zoning viewer. The bytes are written out here on purpose: this test exists in
    /// builds without the `render` feature, where the constant is not compiled.
    #[test]
    fn a_hello_with_trailing_marker_bytes_decodes_in_every_build() {
        let current = hello(crate::messages::PROTOCOL_VERSION, [3; 8]);
        let mut bytes = postcard::to_allocvec(&current).unwrap();
        bytes.extend_from_slice(&[0x5A, 0x4E, 0x01]);
        let decoded = decode_hello(&bytes).unwrap();
        assert_eq!(decoded.protocol_version, current.protocol_version);
        assert_eq!(decoded.build_hash, current.build_hash);
        assert_eq!(decoded.source_hash, current.source_hash);
        // Through the framed reader too, as a server reads it.
        let mut framed = Vec::new();
        crate::framing::write_frame(&mut framed, &bytes).unwrap();
        let read = read_hello(&mut std::io::Cursor::new(framed)).unwrap();
        assert_eq!(read.build_hash, current.build_hash);
    }

    /// A hostile length prefix declaring 512 MiB must be refused from the 4-byte
    /// prefix alone, before `read_hello` ever attempts to allocate that much -- proven
    /// here by a reader with no actual payload bytes behind the prefix at all (a
    /// pre-allocation would try to read them and this test would hang/error on the
    /// reader instead of `read_hello` reporting the frame as too large immediately).
    #[test]
    fn read_hello_rejects_a_512_mib_prefix_without_allocating() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&(512u32 * 1024 * 1024).to_le_bytes());
        let mut cursor = std::io::Cursor::new(buf);
        let err = read_hello(&mut cursor).unwrap_err();
        let HelloReadError::Net(crate::messages::NetError::Framing(
            crate::framing::FramingError::FrameTooLarge { len, max },
        )) = err
        else {
            panic!("expected a bounded FrameTooLarge refusal, got {err:?}");
        };
        assert_eq!(len, 512 * 1024 * 1024);
        assert_eq!(max, MAX_HELLO_LEN);
    }

    #[test]
    fn parse_build_id_rejects_malformed_strings() {
        assert_eq!(parse_build_id("unknown"), UNKNOWN_BUILD_HASH);
        assert_eq!(parse_build_id(""), UNKNOWN_BUILD_HASH);
        assert_eq!(parse_build_id("zzzzzzzzzzzzzzzz"), UNKNOWN_BUILD_HASH); // 16 chars, not hex
        assert_eq!(parse_build_id("00112233445566778899"), UNKNOWN_BUILD_HASH); // too long
    }

    /// A sign is not a hex digit, and 16 bytes of non-ASCII text must not panic at a slice.
    #[test]
    fn parse_build_id_rejects_a_sign_and_non_ascii_text_without_panicking() {
        assert_eq!(parse_build_id("+1+1+1+1+1+1+1+1"), UNKNOWN_BUILD_HASH);
        assert_eq!(parse_build_id("-1-1-1-1-1-1-1-1"), UNKNOWN_BUILD_HASH);
        assert_eq!(
            parse_build_id("\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}a"),
            UNKNOWN_BUILD_HASH
        );
        assert_eq!(
            parse_build_id("0011223344556677"),
            [0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77]
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn parse_build_id_round_trips_a_real_build_id() {
        let hash = local_build_hash();
        assert_ne!(
            hash, UNKNOWN_BUILD_HASH,
            "pleochroma::BUILD_ID should be a real 16-hex-char content hash in this workspace"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn local_source_hash_round_trips_a_real_source_hash() {
        let hash = local_source_hash();
        assert_ne!(
            hash, UNKNOWN_BUILD_HASH,
            "pleochroma::SOURCE_HASH should be a real 16-hex-char content hash in this workspace"
        );
    }
}
