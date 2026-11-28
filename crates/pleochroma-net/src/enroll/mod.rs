//! The enrollment wire protocol, and the claiming half of token-based enrollment.
//!
//! Lives here rather than in `apps/pleochroma-worker` because both it (`cert claim`) and
//! `apps/pleochroma-cut` need to encode/decode these messages and run the same
//! CA-fingerprint verification (`PinnedCaVerifier`) before ever sending the secret -- a
//! viewer must not depend on the server binary, and a security policy must not exist in
//! two copies that can drift apart. The server-side registry (minting, hashing,
//! constant-time compare, TTL sweep) has no viewer-side counterpart and stays in
//! `apps/pleochroma-worker/src/enroll/registry.rs`, which imports [`EnrollRequest`] and
//! [`EnrollResponse`] from here. [`crate::token`] is shared for the same reason. See
//! `apps/pleochroma-worker/src/enroll/mod.rs` for the full enrollment design: the token's
//! security properties, its lifecycle, and why issuing is loopback-only.
//!
//! # Time limits
//!
//! [`claim`] and [`claim_any`] bound the whole exchange, not each read: the TLS handshake
//! and the claim exchange of one connection together must finish within
//! [`CLAIM_TOTAL_TIMEOUT`], however slowly the peer trickles bytes. [`claim_any`] also
//! returns when its own deadline (connect time plus that) has passed.

use crate::{framing, token};
use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use std::{
    fmt, io,
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

mod deadline;
mod pin;
#[cfg(test)]
mod tests;

use deadline::DeadlineTcp;
use pin::PinnedCaVerifier;

/// Connect timeout of [`claim`], and the longest any single read or write of an enrollment
/// exchange may wait: an exchange is a few small messages, so a listener that stalls longer
/// is treated as dead.
const CLAIM_IO_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the TLS handshake and the claim exchange of one connection may take together.
///
/// The time counts from the moment the TCP connection is up. A peer that answers a byte at a
/// time, each inside [`CLAIM_IO_TIMEOUT`], is still cut off here.
pub const CLAIM_TOTAL_TIMEOUT: Duration = Duration::from_secs(15);

/// Cap on the reply [`claim`] will read. A `Claimed` reply is a few PEM blocks (a few
/// KiB); nothing legitimate approaches this.
const MAX_CLAIM_REPLY_LEN: u32 = 64 * 1024;

/// Room for the encoded claim request: a variant tag and the 32-byte secret.
const CLAIM_REQUEST_BUFFER: usize = 64;

/// Length in bytes of the operator secret that authorises [`EnrollRequest::IssueAuthorized`].
pub const OPERATOR_SECRET_LEN: usize = 32;

/// File name of the operator secret inside the PKI directory.
pub const OPERATOR_SECRET_FILE: &str = "issue.secret";

/// Path of the operator secret file inside `pki_dir`.
#[must_use]
pub fn operator_secret_path(pki_dir: &Path) -> PathBuf {
    pki_dir.join(OPERATOR_SECRET_FILE)
}

/// Reads the operator secret (hex, one line) from `<pki_dir>/issue.secret`.
///
/// `serve` creates the file on first start with owner-only permissions. `cert issue-token`
/// reads it and presents it in [`EnrollRequest::IssueAuthorized`]. The returned secret is
/// zeroized on drop.
///
/// # Errors
///
/// A human-readable message if the file can't be read or isn't 64 hex characters.
pub fn read_operator_secret(
    pki_dir: &Path,
) -> Result<Zeroizing<[u8; OPERATOR_SECRET_LEN]>, String> {
    let path = operator_secret_path(pki_dir);
    let text = Zeroizing::new(
        std::fs::read_to_string(&path)
            .map_err(|e| format!("could not read the operator secret {}: {e}", path.display()))?,
    );
    crate::hex::decode_array(text.trim())
        .map(Zeroizing::new)
        .ok_or_else(|| {
            format!(
                "{} is not a valid operator secret (expected {} hex characters)",
                path.display(),
                OPERATOR_SECRET_LEN * 2
            )
        })
}

/// Writes `secret` as hex to `<pki_dir>/issue.secret`, readable by the current user only
/// (the same protection as `ca.key`, see [`crate::tls::write_private_key_pem`]).
///
/// # Errors
///
/// A human-readable message if the file can't be created or its permissions restricted.
pub fn write_operator_secret(
    pki_dir: &Path,
    secret: &[u8; OPERATOR_SECRET_LEN],
) -> Result<(), String> {
    // Every buffer that holds the secret's text is wiped when it drops; the line is built
    // with room for its newline, so it never reallocates and leaves a copy behind.
    let hex = Zeroizing::new(crate::hex::encode(secret));
    let mut text = Zeroizing::new(String::with_capacity(hex.len() + 1));
    text.push_str(&hex);
    text.push('\n');
    crate::tls::write_private_key_pem(&operator_secret_path(pki_dir), &text)
}

/// One request on the enrollment wire protocol.
///
/// Deliberately a *different* message schema than [`crate::messages::ClientMessage`]
/// (the render protocol), not a variant of it, so bytes can never accidentally decode as
/// the wrong protocol if a wire got crossed.
///
/// `Debug` is written by hand: the claim secret and the operator secret print as
/// `<redacted>`.
#[derive(Serialize, Deserialize)]
pub enum EnrollRequest {
    /// Unauthenticated issue request, kept only to answer older clients. A listener refuses
    /// it with a reply that points at `cert issue-token`: loopback alone does not authorise
    /// issuing (see [`Self::IssueAuthorized`]). The variant stays so an older client gets
    /// that reply instead of a decode error.
    Issue { name: String },
    /// Attempt to claim a pending enrollment with this secret.
    Claim { secret: [u8; token::SECRET_LEN] },
    /// Mint a new token for a viewer (or, on the worker listener, a worker) labeled `name`
    /// once claimed. Honored only from a loopback peer that also presents the operator
    /// secret (`<pki_dir>/issue.secret`, see [`read_operator_secret`]), so a local user or
    /// a port forward without read access to the PKI directory cannot mint certificates.
    ///
    /// Protocol note: appended after `Claim` so the existing variants keep their postcard
    /// indices. The protocol has no version field, so a listener that predates this variant
    /// fails to decode it.
    IssueAuthorized {
        name: String,
        operator_secret: [u8; OPERATOR_SECRET_LEN],
    },
}

impl fmt::Debug for EnrollRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Issue { name } => f.debug_struct("Issue").field("name", name).finish(),
            Self::Claim { .. } => f
                .debug_struct("Claim")
                .field("secret", &format_args!("<redacted>"))
                .finish(),
            Self::IssueAuthorized { name, .. } => f
                .debug_struct("IssueAuthorized")
                .field("name", name)
                .field("operator_secret", &format_args!("<redacted>"))
                .finish(),
        }
    }
}

/// The reply to one [`EnrollRequest`] on the enrollment wire protocol.
///
/// `Debug` is written by hand: the token and the private key print as `<redacted>`.
#[derive(Serialize, Deserialize)]
pub enum EnrollResponse {
    Issued {
        /// The full `GW1-...` token string -- see [`crate::token`].
        token: String,
        expires_in_secs: u64,
    },
    /// Carries a reason -- loopback-only / registry-full, not attacker-facing. Contrast
    /// with [`EnrollResponse::ClaimFailed`], whose reason is always the same generic
    /// string.
    IssueRefused { reason: String },
    Claimed {
        ca_pem: String,
        client_cert_pem: String,
        client_key_pem: String,
    },
    /// Deliberately the same message for "wrong secret", "expired", "already claimed",
    /// and "internal error" -- distinguishing them would hand a remote prober an
    /// enumeration oracle. The real reason is still logged server-side
    /// (`RUST_LOG=debug`). [`ClaimError::Refused`] preserves this same ambiguity.
    ClaimFailed,
}

impl fmt::Debug for EnrollResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Issued {
                expires_in_secs, ..
            } => f
                .debug_struct("Issued")
                .field("token", &format_args!("<redacted>"))
                .field("expires_in_secs", expires_in_secs)
                .finish(),
            Self::IssueRefused { reason } => f
                .debug_struct("IssueRefused")
                .field("reason", reason)
                .finish(),
            Self::Claimed { .. } => f
                .debug_struct("Claimed")
                .field("client_key_pem", &format_args!("<redacted>"))
                .finish_non_exhaustive(),
            Self::ClaimFailed => f.write_str("ClaimFailed"),
        }
    }
}

/// A freshly claimed client-certificate bundle, still in memory.
///
/// The same three PEM blocks `pleochroma-worker cert issue-client`/`cert claim` write to
/// `ca.pem`/`client.pem`/`client.key`. Writing to disk (with the private key's
/// permissions restricted -- see [`crate::tls::write_private_key_pem`]) is the caller's
/// job, since where the bundle belongs is caller-specific.
///
/// `ca_pem` is checked before the bundle is returned: its first certificate is the CA
/// whose fingerprint the token committed to, so a caller that stores it as its trust root
/// stores the CA it was paired with.
pub struct ClaimedBundle {
    /// PEM-encoded certificate authority that signs the server.
    pub ca_pem: String,
    /// PEM-encoded client certificate issued to the enrolling peer.
    pub client_cert_pem: String,
    /// Wrapped in [`Zeroizing`] since this is the client's private key, plaintext,
    /// having just crossed the wire. Overwritten as soon as the caller is done with it
    /// rather than lingering in a freed heap allocation. The frame it arrived in is wiped
    /// as well.
    pub client_key_pem: Zeroizing<String>,
}

impl fmt::Debug for ClaimedBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaimedBundle")
            .field("ca_pem_len", &self.ca_pem.len())
            .field("client_cert_pem_len", &self.client_cert_pem.len())
            .field("client_key_pem", &format_args!("<redacted>"))
            .finish_non_exhaustive()
    }
}

/// Everything that can go wrong redeeming an enrollment token.
///
/// One type so a caller (a CLI's error formatting, or a GUI's toast) has a single match
/// to render instead of parsing a generic string. Every variant maps to genuinely
/// different advice for the user -- see [`fmt::Display`]'s impl below.
///
/// `Debug` is written by hand: a malformed token's error is not printed.
#[non_exhaustive]
pub enum ClaimError {
    /// `token` isn't a well-formed `GW1-...` string -- see [`token::TokenError`].
    InvalidToken(token::TokenError),
    /// `addr` isn't `host:port`, or its host half isn't valid for TLS server-name
    /// verification.
    InvalidAddr(String),
    /// The TCP connection itself could not be established -- most likely a wrong or
    /// unreachable address, not a security concern. Kept distinct from
    /// [`Self::CaFingerprintMismatch`] so a wrong address never gets alarming security
    /// wording, and a genuine impersonation never reads like "check your network".
    Connect {
        /// The address that was dialed.
        addr: String,
        /// Why the connection failed.
        source: std::io::Error,
    },
    /// The TLS handshake failed for a reason OTHER than the pinned CA fingerprint not
    /// matching (e.g. the pinned certificate itself failed ordinary `webpki`
    /// validation, or the handshake did not finish within [`CLAIM_TOTAL_TIMEOUT`]). Not
    /// conflated with [`Self::CaFingerprintMismatch`]: this is not evidence of
    /// impersonation.
    Handshake {
        /// The address that was dialed.
        addr: String,
        /// Why the handshake failed.
        source: std::io::Error,
    },
    /// The security-relevant handshake failure: the server's certificate chain does not
    /// contain one matching the CA fingerprint this token commits to -- either the wrong
    /// worker or an attacker in the middle. Its own variant so callers must word this
    /// differently from an ordinary connection problem.
    CaFingerprintMismatch {
        /// The address that was dialed.
        addr: String,
    },
    /// A transport-level failure sending the claim request or reading the response,
    /// after a successful, correctly-pinned handshake.
    Protocol(String),
    /// The server reported [`EnrollResponse::ClaimFailed`]: wrong, already-claimed, or
    /// expired (tokens live 180s) -- deliberately not distinguished (see that variant's
    /// doc comment), so this crate cannot honestly report more than the server revealed.
    Refused,
    /// The server responded with something other than `Claimed`/`ClaimFailed` to a
    /// `Claim` request -- a protocol/version mismatch -- or with a `Claimed` bundle whose
    /// CA is not the one the token commits to.
    UnexpectedResponse,
}

impl fmt::Debug for ClaimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidToken(_) => f.write_str("InvalidToken(<redacted>)"),
            Self::InvalidAddr(msg) => f.debug_tuple("InvalidAddr").field(msg).finish(),
            Self::Connect { addr, source } => f
                .debug_struct("Connect")
                .field("addr", addr)
                .field("source", source)
                .finish(),
            Self::Handshake { addr, source } => f
                .debug_struct("Handshake")
                .field("addr", addr)
                .field("source", source)
                .finish(),
            Self::CaFingerprintMismatch { addr } => f
                .debug_struct("CaFingerprintMismatch")
                .field("addr", addr)
                .finish(),
            Self::Protocol(msg) => f.debug_tuple("Protocol").field(msg).finish(),
            Self::Refused => f.write_str("Refused"),
            Self::UnexpectedResponse => f.write_str("UnexpectedResponse"),
        }
    }
}

impl fmt::Display for ClaimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // The error is not printed for a bad character: that would echo part of the token.
            Self::InvalidToken(token::TokenError::InvalidCharacter) => write!(
                f,
                "not a valid enrollment token: it contains a character that is not allowed"
            ),
            Self::InvalidToken(e) => write!(f, "not a valid enrollment token: {e}"),
            // Already complete, self-describing messages -- pass through verbatim.
            Self::InvalidAddr(msg) | Self::Protocol(msg) => write!(f, "{msg}"),
            Self::Connect { addr, source } => write!(f, "could not connect to {addr}: {source}"),
            Self::Handshake { addr, source } => {
                write!(f, "TLS handshake with {addr} failed: {source}")
            }
            Self::CaFingerprintMismatch { addr } => write!(
                f,
                "TLS handshake with {addr} failed: the server did not present a certificate chain \
                 containing the CA this enrollment token commits to -- refusing to trust it (this is \
                 either the wrong worker, or an attacker in the middle)"
            ),
            Self::Refused => write!(
                f,
                "claim failed: the enrollment token was invalid, expired, or already used"
            ),
            Self::UnexpectedResponse => {
                write!(f, "unexpected response from the enrollment listener")
            }
        }
    }
}

impl std::error::Error for ClaimError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidToken(e) => Some(e),
            Self::Connect { source, .. } | Self::Handshake { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Redeems `token` against the enrollment listener at `addr` (`host:port`).
///
/// Decodes `token` (see [`crate::token`]), connects to `addr`, and verifies the listener
/// against the CA fingerprint the token carries -- via `PinnedCaVerifier` -- *before*
/// ever sending the secret. Zeroizes its own copy of the secret immediately after
/// sending it, and again when the decoded token is dropped; the encoded request and the
/// reply frame that holds the private key are wiped as well. On success, returns the
/// bundle in memory; writing it to disk is the caller's job.
///
/// The handshake and the exchange together are bounded by [`CLAIM_TOTAL_TIMEOUT`].
///
/// Never logs `token`, the decoded secret, or the claimed private key, on success or
/// failure -- no `tracing`/`println!` call anywhere in this function or in
/// `PinnedCaVerifier`.
///
/// # Errors
///
/// See [`ClaimError`]'s variants -- one per distinguishable failure, so a caller can say
/// something different for "you typo'd the address" than for "something is
/// impersonating the worker".
pub fn claim(token: &str, addr: &str) -> Result<ClaimedBundle, ClaimError> {
    let decoded = token::decode(token).map_err(ClaimError::InvalidToken)?;

    let host = crate::tls::host_for_server_name(addr)
        .ok_or_else(|| ClaimError::InvalidAddr(format!("{addr:?} must be host:port")))?;
    let server_name = ServerName::try_from(host.to_string()).map_err(|e| {
        ClaimError::InvalidAddr(format!("{addr:?}: invalid host for TLS verification: {e}"))
    })?;

    let tcp = connect_with_timeout(addr).map_err(|e| ClaimError::Connect {
        addr: addr.to_string(),
        source: e,
    })?;
    let deadline = Instant::now() + CLAIM_TOTAL_TIMEOUT;
    claim_on_socket(tcp, server_name, &decoded, addr, None, deadline).map_err(|attempt| {
        match attempt {
            Attempt::Failed(e) => e,
            // Only reachable with a gate, and `claim` passes none.
            Attempt::Superseded => ClaimError::UnexpectedResponse,
        }
    })
}

/// Why one [`claim_on_socket`] attempt did not produce a bundle.
enum Attempt {
    /// A real failure, see [`ClaimError`].
    Failed(ClaimError),
    /// Another address passed the CA pin first ([`claim_any`]); this connection was dropped
    /// before the secret was sent.
    Superseded,
}

/// The pinned-CA handshake and the claim exchange over an already connected `tcp`, all
/// finished by `deadline`.
///
/// `label` is the address text used in errors. With a `gate` (used by [`claim_any`]), the
/// first attempt to finish the pinned handshake flips it and goes on to send the secret;
/// every later one returns [`Attempt::Superseded`] without sending anything, so a token is
/// never spent on a connection that lost the race.
fn claim_on_socket(
    tcp: TcpStream,
    server_name: ServerName<'static>,
    decoded: &token::EnrollToken,
    label: &str,
    gate: Option<&AtomicBool>,
    deadline: Instant,
) -> Result<ClaimedBundle, Attempt> {
    let protocol_failure =
        |e: &dyn fmt::Display| Attempt::Failed(ClaimError::Protocol(e.to_string()));

    let ca_mismatch = Arc::new(AtomicBool::new(false));
    let verifier = Arc::new(PinnedCaVerifier::new(
        decoded.ca_fingerprint,
        Arc::clone(&ca_mismatch),
    ));
    let client_config =
        rustls::ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();

    let conn =
        rustls::ClientConnection::new(Arc::new(client_config), server_name).map_err(|e| {
            Attempt::Failed(ClaimError::Handshake {
                addr: label.to_string(),
                source: std::io::Error::other(e),
            })
        })?;
    let mut stream = rustls::StreamOwned::new(conn, DeadlineTcp::new(tcp, deadline));
    if let Err(e) = stream.conn.complete_io(&mut stream.sock) {
        return Err(Attempt::Failed(if ca_mismatch.load(Ordering::SeqCst) {
            ClaimError::CaFingerprintMismatch {
                addr: label.to_string(),
            }
        } else {
            ClaimError::Handshake {
                addr: label.to_string(),
                source: e,
            }
        }));
    }
    if gate.is_some_and(|g| g.swap(true, Ordering::SeqCst)) {
        return Err(Attempt::Superseded);
    }

    // Send the secret, then immediately zeroize every copy this function made: the request
    // and the encoded bytes (the framing layer wipes its own copy). The caller's `decoded`
    // wipes itself on drop.
    let mut request = EnrollRequest::Claim {
        secret: *decoded.secret,
    };
    let mut encoded = Zeroizing::new([0u8; CLAIM_REQUEST_BUFFER]);
    let write_result = match postcard::to_slice(&request, &mut encoded[..]) {
        Ok(used) => framing::write_frame(&mut stream, used).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    if let EnrollRequest::Claim { secret } = &mut request {
        secret.zeroize();
    }
    drop(encoded);
    write_result.map_err(|e| protocol_failure(&e))?;

    // The reply carries the private key. Its frame is wiped when it drops, and a frame of
    // at most `MAX_CLAIM_REPLY_LEN` is read into one allocation, so no stale copy is left
    // behind by growth.
    let frame = framing::read_frame_bounded_zeroizing(&mut stream, MAX_CLAIM_REPLY_LEN)
        .map_err(|e| protocol_failure(&e))?;
    let response: EnrollResponse =
        crate::messages::decode_control_frame(&frame).map_err(|e| protocol_failure(&e))?;
    drop(frame);

    match response {
        EnrollResponse::Claimed {
            ca_pem,
            client_cert_pem,
            client_key_pem,
        } => {
            let client_key_pem = Zeroizing::new(client_key_pem);
            if !ca_pem_matches_pin(&ca_pem, &decoded.ca_fingerprint) {
                return Err(Attempt::Failed(ClaimError::UnexpectedResponse));
            }
            Ok(ClaimedBundle {
                ca_pem,
                client_cert_pem,
                client_key_pem,
            })
        }
        EnrollResponse::ClaimFailed => Err(Attempt::Failed(ClaimError::Refused)),
        EnrollResponse::Issued { .. } | EnrollResponse::IssueRefused { .. } => {
            Err(Attempt::Failed(ClaimError::UnexpectedResponse))
        }
    }
}

/// Whether the first certificate of `ca_pem` has the fingerprint `pin` -- the CA the token
/// committed to. A caller stores this PEM as its trust root, so it must be that CA.
fn ca_pem_matches_pin(ca_pem: &str, pin: &crate::tls::Fingerprint) -> bool {
    let mut reader = ca_pem.as_bytes();
    rustls_pemfile::certs(&mut reader)
        .next()
        .and_then(Result::ok)
        .is_some_and(|cert| crate::tls::fingerprint(&cert) == *pin)
}

/// Connect timeout of each address [`claim_any`] tries.
pub const CLAIM_ANY_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// A successful [`claim_any`]: the bundle, and which address answered.
pub struct ClaimAnyOutcome {
    /// The claimed bundle.
    pub bundle: ClaimedBundle,
    /// The address whose handshake passed the CA pin first.
    pub addr: SocketAddr,
}

impl fmt::Debug for ClaimAnyOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaimAnyOutcome")
            .field("bundle", &self.bundle)
            .field("addr", &self.addr)
            .finish()
    }
}

/// Why [`claim_any`] failed, in plain words for a phone or desktop screen.
///
/// When several addresses fail differently the most informative reason wins: a refused
/// code, then a wrong coordinator, then refused, unreachable and timed-out connections.
/// No variant carries the token or any part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClaimAnyError {
    /// The address list was empty.
    NoAddresses,
    /// The code is not a well-formed enrollment code.
    InvalidCode,
    /// Every address timed out.
    AllTimedOut,
    /// Every address actively refused the connection (nothing listens there).
    Refused,
    /// No address could be reached for another reason (no route, network down).
    Unreachable,
    /// A coordinator answered, but not the one this code was issued by (the CA pin
    /// failed).
    WrongCoordinator,
    /// The coordinator refused the code. The server deliberately does not say whether it
    /// expired or was already used, so this says both.
    CodeExpiredOrUsed,
    /// A secure connection could not be set up or the exchange broke; the text is a
    /// plain description without secrets.
    Failed(String),
}

impl fmt::Display for ClaimAnyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAddresses => write!(f, "There is no address to connect to."),
            Self::InvalidCode => write!(f, "That is not a valid pairing code."),
            Self::AllTimedOut => write!(
                f,
                "The computer did not answer in time. Check that both are on the same Wi-Fi."
            ),
            Self::Refused => write!(
                f,
                "The computer refused the connection. Is Pleochroma running there with pairing open?"
            ),
            Self::Unreachable => write!(
                f,
                "The computer cannot be reached. Check that both are on the same network."
            ),
            Self::WrongCoordinator => write!(
                f,
                "A different computer answered than the one this code belongs to. Pairing was stopped."
            ),
            Self::CodeExpiredOrUsed => write!(
                f,
                "This code has expired or was already used. If you have not paired yet, someone \
                 else may have used it: ask on the computer."
            ),
            Self::Failed(msg) => write!(f, "Pairing failed: {msg}"),
        }
    }
}

impl std::error::Error for ClaimAnyError {}

impl ClaimAnyError {
    /// Higher wins when several addresses fail differently.
    const fn rank(&self) -> u8 {
        match self {
            Self::CodeExpiredOrUsed => 7,
            Self::WrongCoordinator => 6,
            Self::Failed(_) => 5,
            Self::Refused => 4,
            Self::Unreachable => 3,
            Self::AllTimedOut => 2,
            Self::InvalidCode | Self::NoAddresses => 1,
        }
    }

    /// The plain reason one failed attempt stands for.
    fn from_claim_error(err: &ClaimError) -> Self {
        use std::io::ErrorKind;
        let timed_out =
            |kind: ErrorKind| matches!(kind, ErrorKind::TimedOut | ErrorKind::WouldBlock);
        match err {
            ClaimError::InvalidToken(_) => Self::InvalidCode,
            ClaimError::InvalidAddr(_) => Self::NoAddresses,
            ClaimError::Connect { source, .. } => match source.kind() {
                kind if timed_out(kind) => Self::AllTimedOut,
                ErrorKind::ConnectionRefused => Self::Refused,
                _ => Self::Unreachable,
            },
            // A handshake that ran into the deadline is a timeout, not a TLS failure.
            ClaimError::Handshake { source, .. } if timed_out(source.kind()) => Self::AllTimedOut,
            ClaimError::CaFingerprintMismatch { .. } => Self::WrongCoordinator,
            ClaimError::Refused => Self::CodeExpiredOrUsed,
            ClaimError::Handshake { .. }
            | ClaimError::Protocol(_)
            | ClaimError::UnexpectedResponse => Self::Failed(err.to_string()),
        }
    }
}

/// Keeps the more informative of the failures seen so far.
fn keep_worse(worst: &mut Option<ClaimAnyError>, e: ClaimAnyError) {
    if worst.as_ref().is_none_or(|w| e.rank() > w.rank()) {
        *worst = Some(e);
    }
}

/// How [`claim_any`] opens the TCP connection to one address.
type Connect = dyn Fn(SocketAddr) -> io::Result<TcpStream> + Send + Sync;

/// Redeems `token` against every address in `addrs` at once and keeps the first answer
/// whose TLS handshake passes the CA pin the token carries.
///
/// Each address gets [`CLAIM_ANY_CONNECT_TIMEOUT`] to connect and then
/// [`CLAIM_TOTAL_TIMEOUT`] for the handshake and the exchange together. The first pinned
/// handshake wins and is the only connection that sends the secret; the others are dropped
/// without sending anything (a later address that finishes its handshake is dropped as
/// well), so the one-time code is never spent on a losing connection. Once the winner has
/// the secret out its outcome is final: a refusal from it is reported even if another
/// address might have answered differently.
///
/// The call returns by the time both limits have passed, whatever the addresses do: an
/// address that trickles bytes is reported as a timeout, and its thread ends at its own
/// deadline.
///
/// Never logs or returns the token, the secret or the claimed key.
///
/// # Errors
///
/// See [`ClaimAnyError`]: one plain reason, the most informative among the addresses.
pub fn claim_any(token: &str, addrs: &[SocketAddr]) -> Result<ClaimAnyOutcome, ClaimAnyError> {
    let connect: Arc<Connect> =
        Arc::new(|addr: SocketAddr| TcpStream::connect_timeout(&addr, CLAIM_ANY_CONNECT_TIMEOUT));
    claim_any_with(token, addrs, CLAIM_TOTAL_TIMEOUT, &connect)
}

/// [`claim_any`] with the per-connection time limit and the way a connection is opened
/// given, so the limits can be exercised without waiting for them.
fn claim_any_with(
    token: &str,
    addrs: &[SocketAddr],
    total: Duration,
    connect: &Arc<Connect>,
) -> Result<ClaimAnyOutcome, ClaimAnyError> {
    if addrs.is_empty() {
        return Err(ClaimAnyError::NoAddresses);
    }
    let decoded = Arc::new(token::decode(token).map_err(|_| ClaimAnyError::InvalidCode)?);
    let gate = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Result<ClaimAnyOutcome, ClaimAnyError>>();
    let give_up = Instant::now() + CLAIM_ANY_CONNECT_TIMEOUT + total;

    for &addr in addrs {
        let decoded = Arc::clone(&decoded);
        let gate = Arc::clone(&gate);
        let connect = Arc::clone(connect);
        let tx = tx.clone();
        thread::spawn(move || {
            let label = addr.to_string();
            let result = connect(addr)
                .map_err(|source| {
                    Attempt::Failed(ClaimError::Connect {
                        addr: label.clone(),
                        source,
                    })
                })
                .and_then(|tcp| {
                    let server_name = ServerName::IpAddress(addr.ip().into());
                    let deadline = Instant::now() + total;
                    claim_on_socket(tcp, server_name, &decoded, &label, Some(&gate), deadline)
                });
            let message = match result {
                Ok(bundle) => Ok(ClaimAnyOutcome { bundle, addr }),
                // Dropped before the secret was sent: not a result.
                Err(Attempt::Superseded) => return,
                Err(Attempt::Failed(e)) => Err(ClaimAnyError::from_claim_error(&e)),
            };
            // The receiver is gone once a winner was returned.
            tx.send(message).ok();
        });
    }
    drop(tx);

    let mut worst: Option<ClaimAnyError> = None;
    loop {
        let left = give_up.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Ok(outcome)) => return Ok(outcome),
            Ok(Err(e)) => keep_worse(&mut worst, e),
            // Every attempt thread has finished.
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            // Some attempt is still running past every limit it was given.
            Err(mpsc::RecvTimeoutError::Timeout) => {
                keep_worse(&mut worst, ClaimAnyError::AllTimedOut);
                break;
            }
        }
    }
    Err(worst.unwrap_or(ClaimAnyError::Unreachable))
}

/// Connects to `addr`, trying each resolved address with [`CLAIM_IO_TIMEOUT`].
fn connect_with_timeout(addr: &str) -> std::io::Result<TcpStream> {
    let mut last_error = None;
    for candidate in addr.to_socket_addrs()? {
        match TcpStream::connect_timeout(&candidate, CLAIM_IO_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = Some(e),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "the address resolved to nothing",
        )
    }))
}
