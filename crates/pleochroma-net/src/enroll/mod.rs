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
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use zeroize::{Zeroize, Zeroizing};

mod claim_any;
mod pin;
#[cfg(test)]
mod tests;

pub use claim_any::{CLAIM_ANY_CONNECT_TIMEOUT, ClaimAnyError, ClaimAnyOutcome, claim_any};
use crate::deadline::{Clock, DeadlineIo, TimedIo, real_clock};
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
    let text = operator_secret_line(secret);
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
        /// The client's private key. Wiped when the reply drops; read it out with
        /// [`SecretText::take`].
        client_key_pem: SecretText,
    },
    /// Deliberately the same message for "wrong secret", "expired", "already claimed",
    /// and "internal error" -- distinguishing them would hand a remote prober an
    /// enumeration oracle. The real reason is still logged server-side
    /// (`RUST_LOG=debug`). [`ClaimError::Refused`] preserves this same ambiguity.
    ClaimFailed,
}

/// A secret text inside a wire message: serialized as the plain string (the bytes on the wire
/// are those of a `String`), wiped from memory when the value drops, and printed as nothing.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretText(String);

impl SecretText {
    /// Wraps `text`, which this value now wipes.
    #[must_use]
    pub const fn new(text: String) -> Self {
        Self(text)
    }

    /// Takes the text out (leaving an empty string, so [`Drop`] has nothing left to wipe). The
    /// caller owns the secret from here on and must wipe it itself.
    #[must_use]
    pub fn take(&mut self) -> String {
        std::mem::take(&mut self.0)
    }

    /// The text, without taking it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl From<String> for SecretText {
    fn from(text: String) -> Self {
        Self::new(text)
    }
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

/// Position of [`EnrollResponse::Claimed`] among the variants (the postcard variant index).
const CLAIMED_VARIANT_INDEX: u32 = 2;

/// [`EnrollResponse::Claimed`] over borrowed text, so the private key is encoded straight from
/// the caller's wiping wrapper without a plain copy. Encodes as the owned variant does.
struct ClaimedReplyRef<'a> {
    authority: &'a str,
    certificate: &'a str,
    private_key: &'a str,
}

impl Serialize for ClaimedReplyRef<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStructVariant;
        let mut variant = serializer.serialize_struct_variant(
            "EnrollResponse",
            CLAIMED_VARIANT_INDEX,
            "Claimed",
            3,
        )?;
        variant.serialize_field("ca_pem", self.authority)?;
        variant.serialize_field("client_cert_pem", self.certificate)?;
        variant.serialize_field("client_key_pem", self.private_key)?;
        variant.end()
    }
}

/// Writes the [`EnrollResponse::Claimed`] reply for a listener, from the bundle's own text.
///
/// The private key is never copied into a plain `String`: it is encoded from `client_key_pem`
/// into one buffer of at most [`MAX_CLAIM_REPLY_LEN`] bytes that is wiped as soon as the frame is
/// written ([`crate::messages::write_message_zeroizing`]). The bytes on the wire are those of the
/// owned [`EnrollResponse::Claimed`], so [`claim`] reads them the same way.
///
/// # Errors
///
/// [`crate::messages::NetError`] if the reply does not fit [`MAX_CLAIM_REPLY_LEN`] or writing fails.
pub fn write_claimed_reply<W: io::Write>(
    writer: &mut W,
    ca_pem: &str,
    client_cert_pem: &str,
    client_key_pem: &str,
) -> Result<(), crate::messages::NetError> {
    let reply = ClaimedReplyRef {
        authority: ca_pem,
        certificate: client_cert_pem,
        private_key: client_key_pem,
    };
    crate::messages::write_message_zeroizing(writer, &reply, MAX_CLAIM_REPLY_LEN as usize)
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
    /// The server answered the claim with [`EnrollResponse::IssueRefused`], the one reply that
    /// carries text: it ended the exchange and says why (for example that the request was over
    /// the size limit of one enrollment request).
    Rejected {
        /// The listener's own words.
        reason: String,
    },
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
            Self::Rejected { reason } => {
                f.debug_struct("Rejected").field("reason", reason).finish()
            }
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
            Self::Rejected { reason } => {
                write!(f, "the enrollment listener refused the claim: {reason}")
            }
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
    claim_with(
        token,
        addr,
        CLAIM_TOTAL_TIMEOUT,
        &connect_with_timeout,
        real_clock(),
    )
}

/// [`claim`] with the time limit of the handshake and the exchange, the way a connection is
/// opened and the clock given, so the limit can be exercised without waiting for it.
fn claim_with<S: TimedIo>(
    token: &str,
    addr: &str,
    total: Duration,
    connect: &dyn Fn(&str) -> io::Result<S>,
    clock: Clock,
) -> Result<ClaimedBundle, ClaimError> {
    let decoded = token::decode(token).map_err(ClaimError::InvalidToken)?;

    let host = crate::tls::host_for_server_name(addr)
        .ok_or_else(|| ClaimError::InvalidAddr(format!("{addr:?} must be host:port")))?;
    let server_name = ServerName::try_from(host.to_string()).map_err(|e| {
        ClaimError::InvalidAddr(format!("{addr:?}: invalid host for TLS verification: {e}"))
    })?;

    let io = connect(addr).map_err(|e| ClaimError::Connect {
        addr: addr.to_string(),
        source: e,
    })?;
    let deadline = clock() + total;
    claim_on_socket(io, server_name, &decoded, addr, None, clock, deadline).map_err(|attempt| {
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

/// The pinned-CA handshake and the claim exchange over an already connected `io`, all
/// finished by `deadline` (a time on `clock`).
///
/// `label` is the address text used in errors. With a `gate` (used by [`claim_any`]), the
/// first attempt to finish the pinned handshake flips it and goes on to send the secret;
/// every later one returns [`Attempt::Superseded`] without sending anything, so a token is
/// never spent on a connection that lost the race.
fn claim_on_socket<S: TimedIo>(
    io: S,
    server_name: ServerName<'static>,
    decoded: &token::EnrollToken,
    label: &str,
    gate: Option<&AtomicBool>,
    clock: Clock,
    deadline: Duration,
) -> Result<ClaimedBundle, Attempt> {
    let protocol_failure =
        |e: &dyn fmt::Display| Attempt::Failed(ClaimError::Protocol(e.to_string()));

    let ca_mismatch = Arc::new(AtomicBool::new(false));
    let verifier = Arc::new(PinnedCaVerifier::new(
        decoded.ca_fingerprint,
        Arc::clone(&ca_mismatch),
    ));
    let client_config = rustls::ClientConfig::builder_with_provider(crate::tls::crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| protocol_failure(&e))?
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
    let transport = DeadlineIo::new(io, clock, deadline, "the enrollment exchange")
        .capped(CLAIM_IO_TIMEOUT);
    let mut stream = rustls::StreamOwned::new(conn, transport);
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
    let encoded = encode_claim_request(&request);
    let write_result = match &encoded {
        Ok((buffer, used)) => {
            framing::write_frame(&mut stream, &buffer[..*used]).map_err(|e| e.to_string())
        }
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
            mut client_key_pem,
        } => {
            let client_key_pem = Zeroizing::new(client_key_pem.take());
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
        EnrollResponse::IssueRefused { reason } => {
            Err(Attempt::Failed(ClaimError::Rejected { reason }))
        }
        EnrollResponse::Issued { .. } => Err(Attempt::Failed(ClaimError::UnexpectedResponse)),
    }
}

/// Encodes a claim request into a fixed buffer that is wiped when it drops, and the number of
/// bytes used. The buffer never grows, so no earlier copy of the secret is left in a freed
/// allocation.
fn encode_claim_request(
    request: &EnrollRequest,
) -> Result<(Zeroizing<[u8; CLAIM_REQUEST_BUFFER]>, usize), postcard::Error> {
    let mut buffer = Zeroizing::new([0u8; CLAIM_REQUEST_BUFFER]);
    let used = postcard::to_slice(request, &mut buffer[..])?.len();
    Ok((buffer, used))
}

/// The operator secret as its file text (hex and a newline), built in one allocation that
/// wipes when it drops: the line has room for its newline, so it never reallocates and leaves
/// a copy of the secret behind.
fn operator_secret_line(secret: &[u8; OPERATOR_SECRET_LEN]) -> Zeroizing<String> {
    let hex = Zeroizing::new(crate::hex::encode(secret));
    let mut text = Zeroizing::new(String::with_capacity(hex.len() + 1));
    text.push_str(&hex);
    text.push('\n');
    text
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
