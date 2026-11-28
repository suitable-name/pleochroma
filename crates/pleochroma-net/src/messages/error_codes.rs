//! The machine-readable `ErrorMsg::code` values every server in this workspace sends.
//!
//! One vocabulary for the `ErrorMsg` sent in place of `WELCOME`, as a
//! `StreamEvent::Error`, inside `TiltCurvesResponse::Error`, or inside
//! `LibraryResponse::Error` -- a single namespace: the library path already reuses
//! [`NO_RENDER_CAPACITY`] (a library request on a joined worker's connection), so its
//! own codes ([`LIBRARY_FAILED`], [`LIBRARY_REQUEST_INVALID`]) live here too, with
//! values no other code uses. `ErrorMsg` carries an optional `request_id`: a
//! `StreamEvent::Error` naming one is epoch-gated to that request, and one without
//! describes the connection's handshake or its CURRENT request. A coordinator never
//! forwards a worker's `ErrorMsg` verbatim to a viewer; it translates it (see the
//! coordinator guide).
//!
//! Values are wire-load-bearing: never renumber, only add. Every value is unique (pinned by
//! this module's test, which reads every constant of this file).

/// The `HELLO` was refused: protocol-version or `build_hash` mismatch.
///
/// Sent in place of `WELCOME`; the message names both sides' values.
pub const BUILD_MISMATCH: u32 = 1;

/// A request failed validation (scene, sample range, stream config). Permanent: the same
/// request fails again.
pub const VALIDATION_FAILED: u32 = 2;

/// The tracer panicked on a validation-passing but pathological scene.
pub const TRACE_PANIC: u32 = 3;

/// The server is already at its `--max-connections` cap. Sent in place of `WELCOME`.
pub const CONNECTION_LIMIT_REACHED: u32 = 4;

/// The request is well-formed but this server does not take it, or does not take it in the
/// form it came.
///
/// A `FinalImageRequest`, or a `RenderRequest` with `TransferMode::DisplayOnly`, on a plain
/// worker; a live pass or beam tiles on a build without the feature; an RI range for another
/// threshold version; a job on a server without an asset cache; and the refusal of a
/// Ray-Traced request that fails validation on a coordinator. The connection stays usable.
pub const UNSUPPORTED_REQUEST: u32 = 5;

/// A coordinator lost every lane that could finish the request.
///
/// All joined workers failed and it has no own render lane. Sent as
/// `StreamEvent::Error`; the stream ends there with no `DONE`, exactly like any other
/// stream error. A viewer falls back to local rendering for the unfinished part.
pub const ALL_WORKERS_LOST: u32 = 6;

/// The `HELLO`'s role is not accepted on this port.
///
/// A `PeerRole::Worker` Hello on a server that does not accept joining workers (or on
/// its viewer port), a `PeerRole::Viewer` Hello on a worker port, a `PeerRole::Monitor` or
/// `PeerRole::Admin` Hello on a server without remote administration, or a Hello whose role
/// and capability disagree. Sent in place of `WELCOME`.
pub const ROLE_REFUSED: u32 = 7;

/// A request's asset (an HDR environment map) could not be obtained.
///
/// The client did not send it in time, sent bytes whose SHA-256 differs, or the bytes do
/// not decode (malformed, or over the decode limits); or the server cannot store it.
/// Sent as `StreamEvent::Error` for the request that needed the asset; the connection
/// stays usable.
pub const ASSET_FAILED: u32 = 8;

/// A `LibraryRequest` failed on the server's side (a database error).
///
/// Sent inside `LibraryResponse::Error` with a generic message; the real reason is only
/// logged server-side.
pub const LIBRARY_FAILED: u32 = 9;

/// A `LibraryRequest` was refused before touching the database (currently only an
/// out-of-range tilt-performance filter).
///
/// Sent inside `LibraryResponse::Error`, so a client can tell "malformed request" apart
/// from [`LIBRARY_FAILED`].
pub const LIBRARY_REQUEST_INVALID: u32 = 10;

/// The server's render lane reported no progress for the configured stall window.
///
/// Sent as `StreamEvent::Error` for the stalled request, with no `DONE`; the connection
/// stays usable. A wedged tracer keeps the emitter's `PROGRESS` heartbeat going, so a
/// client's silence-based liveness deadline never fires -- this is the server saying so
/// itself. A client that does not know the code treats it like any other request failure
/// and falls back (it is a plain `u32`, never decoded into an enum).
pub const PRODUCER_STALLED: u32 = 11;

/// A durable job request named a job that does not exist for the requesting owner
/// (never made, expired, deleted, or someone else's -- deliberately indistinguishable).
pub const JOB_UNKNOWN: u32 = 12;

/// A durable job could not be accepted because the server is full: too many unfinished
/// jobs for this owner, or too many stored in total.
pub const JOB_LIMIT: u32 = 13;

/// A durable job request does not fit the job's state, for example fetching the result
/// of a job that is not `Done`, or cancelling one that already ended.
pub const JOB_STATE: u32 = 14;

/// A remote administration request is not allowed for the sender's role.
///
/// For example a `Monitor` asking to change a setting. The connection stays usable; the
/// message names the role and the action.
pub const PERMISSION_DENIED: u32 = 15;

/// A request reached a server that has no render capacity at this moment, and the refusal is
/// over as soon as capacity returns.
///
/// A coordinator with no idle joined worker (a worker may join or finish any moment), and a
/// library-only build or a connection paired as library-only for a render or tilt request.
/// A viewer treats it as "try again later" and falls back to its own lane meanwhile; it is
/// not [`VALIDATION_FAILED`], which repeats for the same request.
pub const NO_RENDER_CAPACITY: u32 = 16;

#[cfg(test)]
mod tests {
    use super::*;

    /// The `u32` constants this file declares, as `(name, value)`, read from its own source
    /// so that a constant added later is checked without anyone editing a list.
    fn declared_codes() -> Vec<(String, u32)> {
        include_str!("error_codes.rs")
            .lines()
            .filter_map(|line| {
                let rest = line.strip_prefix("pub const ")?;
                let (name, value) = rest.split_once(": u32 = ")?;
                let value = value.strip_suffix(';')?.parse().ok()?;
                Some((name.to_owned(), value))
            })
            .collect()
    }

    /// Every code in the module has its own value.
    #[test]
    fn every_code_is_unique() {
        let codes = declared_codes();
        assert!(codes.len() >= 16, "found only {} constants", codes.len());
        for (i, (name_a, a)) in codes.iter().enumerate() {
            for (name_b, b) in &codes[i + 1..] {
                assert_ne!(a, b, "{name_a} and {name_b} share the value {a}");
            }
        }
    }

    /// The two refusals a viewer must tell apart keep different values, and the old value
    /// keeps meaning validation failure.
    #[test]
    fn no_render_capacity_is_not_a_validation_failure() {
        assert_eq!(VALIDATION_FAILED, 2);
        assert_ne!(NO_RENDER_CAPACITY, VALIDATION_FAILED);
        assert!(
            declared_codes()
                .iter()
                .any(|(name, value)| name == "NO_RENDER_CAPACITY" && *value == NO_RENDER_CAPACITY)
        );
    }
}
