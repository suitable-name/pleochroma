//! The enrollment listener's per-connection handling.
//!
//! It is a TLS accept without a client-certificate requirement, then exactly one
//! [`pleochroma_net::enroll::EnrollRequest`]/
//! [`pleochroma_net::enroll::EnrollResponse`] exchange. See the `crate::enroll` module doc for
//! why this listener cannot reach `RenderRequest` handling.

use super::registry::{ClaimEvent, ClaimedEnrollment, EnrollRegistry, ZeroizeLocal};
use crate::blocks::{
    clock::{Clock, SystemClock},
    deadline_stream::{TimeoutWrite, write_within},
};
use pleochroma_net::{
    enroll::{EnrollRequest, EnrollResponse},
    framing::FramingError,
    messages::{NetError, PeerRole},
    tls::Fingerprint,
};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Counts, per thread, which secret-carrying paths of this module ran, so a test can show that
/// the server uses the wiping frame read and the borrowed-key reply write.
#[cfg(test)]
pub(super) mod seam {
    use std::cell::Cell;

    thread_local! {
        static REQUESTS: Cell<usize> = const { Cell::new(0) };
        static REPLIES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn note_request_read_zeroizing() {
        REQUESTS.with(|n| n.set(n.get() + 1));
    }

    pub(super) fn note_claimed_reply_written_from_the_wrapper() {
        REPLIES.with(|n| n.set(n.get() + 1));
    }

    /// Takes the two counts: request frames read zeroizing, claimed replies written from the
    /// key's wrapper.
    pub(in crate::enroll) fn take() -> (usize, usize) {
        (REQUESTS.with(Cell::take), REPLIES.with(Cell::take))
    }
}

pub(super) type EnrollTlsStream =
    rustls::StreamOwned<rustls::ServerConnection, crate::serve::PreHelloSocket>;

/// Hard cap on the encoded size of an [`EnrollRequest`], enforced by
/// [`handle_enroll_connection`]'s [`pleochroma_net::messages::read_message_bounded`]
/// call. An `EnrollRequest` is at most a `Claim`'s
/// [`pleochroma_net::token::SECRET_LEN`]-byte secret plus a handful of bytes of postcard
/// overhead -- comfortably under 4 KiB even with slack for a generously long `--name`.
pub(in crate::enroll) const MAX_ENROLL_REQUEST_LEN: u32 = 4096;

/// Completes the TLS handshake for one just-accepted enrollment connection. No client
/// certificate is checked, unlike the render listener's `crate::serve::accept_tls`.
///
/// Sets `crate::serve::HANDSHAKE_TIMEOUT` on the raw socket before `complete_io`. Without it,
/// a peer that never finishes the handshake would pin this thread, since no client
/// certificate is required. After the handshake the read timeout is shortened to
/// [`ENROLL_REQUEST_TIMEOUT`] ([`arm_request_timeout`]): [`handle_enroll_connection`] handles one
/// request and returns, and an honest client sends it at once.
pub(super) fn accept_enroll_tls(
    stream: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    peer: Option<SocketAddr>,
) -> Option<EnrollTlsStream> {
    if let Err(e) = stream.set_read_timeout(Some(crate::serve::HANDSHAKE_TIMEOUT)) {
        tracing::debug!(
            "enrollment connection {peer:?}: failed to set handshake read timeout: {e}"
        );
    }
    if let Err(e) = stream.set_write_timeout(Some(crate::serve::HANDSHAKE_TIMEOUT)) {
        tracing::debug!(
            "enrollment connection {peer:?}: failed to set handshake write timeout: {e}"
        );
    }

    accept_enroll_tls_on(
        crate::serve::PreHelloSocket::within(stream, crate::serve::HANDSHAKE_TIMEOUT),
        config,
        peer,
    )
}

/// [`accept_enroll_tls`] over a socket that already carries its handshake deadline (and the clock
/// it is measured on).
pub(in crate::enroll) fn accept_enroll_tls_on(
    socket: crate::serve::PreHelloSocket,
    config: &Arc<rustls::ServerConfig>,
    peer: Option<SocketAddr>,
) -> Option<EnrollTlsStream> {
    let mut tls_stream = match complete_enroll_handshake(socket, config) {
        Ok(tls_stream) => tls_stream,
        Err(e) => {
            crate::serve::pre_auth_refusals().note(
                peer,
                "enrollment TLS handshake failed",
                &e.to_string(),
            );
            return None;
        }
    };
    // The request phase has a budget of its own, enforced under TLS like the handshake's, and
    // measured on the socket's clock.
    let deadline = request_deadline(tls_stream.sock.now());
    tls_stream.sock.set_deadline(deadline);
    if let Err(e) = arm_request_timeout(&tls_stream.sock) {
        tracing::debug!(
            "enrollment connection {peer:?}: failed to set the request read timeout: {e}"
        );
        return None;
    }
    Some(tls_stream)
}

/// Runs the TLS handshake over `socket`.
///
/// The deadline lives in the socket under the TLS stream (see `crate::serve::PreHelloSocket`):
/// one total deadline for the handshake, re-armed before every socket read, so a peer that
/// trickles bytes inside one TLS record is cut off too. This listener needs it at least as much
/// as the render listener does: it checks no client certificate, so the TLS handshake is its
/// whole authentication.
///
/// # Errors
///
/// The failure of the handshake (a `TimedOut` kind when the deadline passed) or of starting TLS.
pub(in crate::enroll) fn complete_enroll_handshake(
    socket: crate::serve::PreHelloSocket,
    config: &Arc<rustls::ServerConfig>,
) -> std::io::Result<EnrollTlsStream> {
    let conn = rustls::ServerConnection::new(Arc::clone(config))
        .map_err(|e| std::io::Error::other(format!("could not start TLS: {e}")))?;
    let mut tls_stream = rustls::StreamOwned::new(conn, socket);
    tls_stream.conn.complete_io(&mut tls_stream.sock)?;
    Ok(tls_stream)
}

/// How long a peer has, after the TLS handshake, to send its request. Short on purpose: the
/// listener asks for no client certificate, so an idle peer holds a slot for nothing.
pub(super) const ENROLL_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// How long one reply of the listener may take to write, whole. Short on purpose, like the
/// request phase: a peer that stops reading holds a connection slot for nothing.
pub(super) const ENROLL_REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Writes one reply of the listener (`write`) under one absolute deadline for the whole reply,
/// [`ENROLL_REPLY_TIMEOUT`] from now on `clock`. A peer that takes one byte per write bound does
/// not keep the connection alive: the write ends `TimedOut` at the deadline.
fn write_reply<S, T>(
    stream: &mut S,
    clock: &dyn Clock,
    write: impl FnOnce(&mut dyn Write) -> T,
) -> T
where
    S: Write + TimeoutWrite,
{
    let now = clock.now();
    let deadline = now.checked_add(ENROLL_REPLY_TIMEOUT).unwrap_or(now);
    write_within(
        stream,
        deadline,
        clock,
        "enrollment reply",
        ENROLL_REPLY_TIMEOUT,
        write,
    )
}

/// The end of the request phase of a connection whose handshake finished at `now`.
pub(super) fn request_deadline(now: Instant) -> Instant {
    now + ENROLL_REQUEST_TIMEOUT
}

/// Lets a read on `sock` wait at most [`ENROLL_REQUEST_TIMEOUT`] (the handshake left it at the
/// longer handshake timeout), so a silent peer is let go at the request deadline.
pub(super) fn arm_request_timeout(sock: &TcpStream) -> std::io::Result<()> {
    sock.set_read_timeout(Some(ENROLL_REQUEST_TIMEOUT))
}

/// The refusal for a monitor or admin `Issue` while remote administration is off.
const REMOTE_ADMIN_OFF: &str = "monitor and admin codes need remote administration to be switched on: \
     start the coordinator with `serve --allow-remote-admin` (in the window: Settings, \
     Remote administration)";

/// The role and certificate label an `Issue { name }` asks for, checked against the
/// listener's role (see `super`'s module doc comment): a worker listener needs the
/// `worker:<label>` form `cert issue-token --role worker` sends and returns the bare
/// label; a viewer listener refuses that form. A viewer listener also honors
/// `monitor:<label>` and `admin:<label>`, but only when remote administration registered the
/// role's allowlist with the registry ([`EnrollRegistry::register_allowlist`]).
///
/// # Errors
///
/// The refusal reason for an `Issue` of the other role.
fn issue_target<'a>(
    name: &'a str,
    registry: &EnrollRegistry,
) -> Result<(PeerRole, &'a str), String> {
    let remote_admin = [
        (crate::pki::MONITOR_CN_PREFIX, PeerRole::Monitor),
        (crate::pki::ADMIN_CN_PREFIX, PeerRole::Admin),
    ]
    .into_iter()
    .find_map(|(prefix, role)| name.strip_prefix(prefix).map(|label| (role, label)));
    match (registry.role(), remote_admin) {
        (PeerRole::Viewer, Some((role, label))) => {
            if registry.allowlist_for(role).is_some() {
                Ok((role, label))
            } else {
                Err(REMOTE_ADMIN_OFF.to_string())
            }
        }
        (PeerRole::Worker, Some(_)) => Err(
            "this is the WORKER enrollment listener -- monitor and admin codes are issued on the \
             coordinator's VIEWER enrollment listener (default port 7879)"
                .to_string(),
        ),
        (PeerRole::Monitor | PeerRole::Admin, _) => Err(REMOTE_ADMIN_OFF.to_string()),
        (role, None) => match (role, name.strip_prefix(crate::pki::WORKER_CN_PREFIX)) {
            (PeerRole::Viewer, None) => Ok((PeerRole::Viewer, name)),
            (PeerRole::Worker, Some(label)) => Ok((PeerRole::Worker, label)),
            (PeerRole::Viewer, Some(_)) => Err(
                "this is the VIEWER enrollment listener -- a worker token must be issued on the coordinator's \
                 WORKER enrollment listener (default port 7881)"
                    .to_string(),
            ),
            (PeerRole::Worker, None) => Err(
                "this is the WORKER enrollment listener -- pass `cert issue-token --role worker` for a worker \
                 token, or use the viewer enrollment listener (default port 7879) for a viewer"
                    .to_string(),
            ),
            (PeerRole::Monitor | PeerRole::Admin, _) => Err(REMOTE_ADMIN_OFF.to_string()),
        },
    }
}

/// The reply to an `Issue { name }`: refused unless the peer is on loopback AND presented
/// the operator secret (`authorised`); otherwise a freshly minted token.
///
/// Loopback alone is not authority: any local user, or anything forwarding a port to the
/// loopback listener, appears as a loopback peer. The operator secret is readable only by
/// whoever can read the PKI directory, which is the same party that can read `ca.key`.
fn issue_response(
    name: &str,
    authorised: bool,
    registry: &EnrollRegistry,
    pki_dir: &Path,
    peer: Option<SocketAddr>,
) -> EnrollResponse {
    // A dual-stack listener shows an IPv4 client as an IPv4-mapped IPv6 address.
    if !peer.is_some_and(|p| p.ip().to_canonical().is_loopback()) {
        crate::serve::pre_auth_refusals().note(
            peer,
            "enrollment refused Issue",
            "from a non-loopback peer",
        );
        return EnrollResponse::IssueRefused {
            reason: "issuing enrollment tokens is only permitted from loopback".to_string(),
        };
    }
    if !authorised {
        crate::serve::pre_auth_refusals().note(
            peer,
            "enrollment refused Issue",
            "without the operator secret",
        );
        return EnrollResponse::IssueRefused {
            reason: format!(
                "issuing enrollment tokens needs the operator secret ({} in the PKI directory)",
                pleochroma_net::enroll::OPERATOR_SECRET_FILE
            ),
        };
    }
    match issue_target(name, registry) {
        Ok((role, label)) => match registry.issue_for_role(pki_dir, label, role) {
            Ok(issued) => EnrollResponse::Issued {
                token: issued.token,
                expires_in_secs: issued.expires_in_secs,
            },
            // EnrollIssueError -> String at the wire boundary: `reason` travels to the
            // peer as plain text, never matched on.
            Err(reason) => EnrollResponse::IssueRefused {
                reason: reason.to_string(),
            },
        },
        Err(reason) => EnrollResponse::IssueRefused { reason },
    }
}

/// Handles exactly one [`EnrollRequest`]/[`EnrollResponse`] exchange on `stream`, then
/// returns -- not a loop, since both `Issue` and `Claim` are one-shot.
///
/// Generic over `Read + Write` so this crate's tests can drive it over an in-memory
/// duplex, like `crate::serve::handle_connection` does.
///
/// Reads the request via [`pleochroma_net::messages::read_message_bounded`] with
/// [`MAX_ENROLL_REQUEST_LEN`] rather than plain [`pleochroma_net::messages::read_message`]:
/// this listener accepts a connection from anyone (no client-certificate
/// requirement -- see the module doc comment), so a peer that never authenticates at all
/// must not be able to make this process attempt a
/// [`pleochroma_net::framing::MAX_FRAME_LEN`]-sized (512 MiB) allocation with a single
/// 4-byte length prefix.
///
/// # Errors
///
/// A human-readable message for a transport-level failure decoding the request or
/// encoding the response. An `Issue` refused for being non-loopback or lacking the
/// operator secret, or a `Claim` that doesn't match a pending enrollment, are NOT error
/// returns -- all are reported to the peer as a normal [`EnrollResponse`], since none
/// means the connection is broken.
pub(super) fn handle_enroll_connection<S: Read + Write + TimeoutWrite>(
    stream: S,
    registry: &EnrollRegistry,
    pki_dir: &Path,
    allowlist_path: Option<&Path>,
    peer: Option<SocketAddr>,
) -> Result<(), String> {
    handle_enroll_connection_with(
        stream,
        registry,
        pki_dir,
        allowlist_path,
        peer,
        &append_line,
    )
}

/// How a claimed certificate's fingerprint is added to an allowlist: the file, the fingerprint,
/// the label and the end of the certificate (seconds since the Unix epoch). Injected so a test can
/// make the append fail.
pub(super) type AppendFn = dyn Fn(&Path, &Fingerprint, &str, i64) -> Result<(), String>;

/// The real append: one line in the allowlist file, with the end of the certificate.
fn append_line(
    path: &Path,
    fingerprint: &Fingerprint,
    label: &str,
    not_after: i64,
) -> Result<(), String> {
    pleochroma_net::tls::append_to_allowlist_until(path, fingerprint, label, Some(not_after))
        .map_err(|e| e.to_string())
}

/// [`handle_enroll_connection`] with the allowlist append `append` chosen.
///
/// # Errors
///
/// As [`handle_enroll_connection`].
pub(super) fn handle_enroll_connection_with<S: Read + Write + TimeoutWrite>(
    stream: S,
    registry: &EnrollRegistry,
    pki_dir: &Path,
    allowlist_path: Option<&Path>,
    peer: Option<SocketAddr>,
    append: &AppendFn,
) -> Result<(), String> {
    handle_enroll_connection_on(
        stream,
        registry,
        pki_dir,
        allowlist_path,
        peer,
        append,
        &SystemClock,
    )
}

/// [`handle_enroll_connection_with`] with the clock the request deadline is measured on (a test
/// moves it by hand).
///
/// # Errors
///
/// As [`handle_enroll_connection`]; a request that is not complete when the deadline passes ends
/// as a timeout.
pub(super) fn handle_enroll_connection_on<S: Read + Write + TimeoutWrite>(
    mut stream: S,
    registry: &EnrollRegistry,
    pki_dir: &Path,
    allowlist_path: Option<&Path>,
    peer: Option<SocketAddr>,
    append: &AppendFn,
    clock: &dyn Clock,
) -> Result<(), String> {
    // A short budget of its own for this phase: an honest client sends its roughly 40-byte
    // request right after the handshake. `DeadlineIo` only needs `S: Read`, so this works for
    // the real TLS stream and for the in-memory duplexes of this module's tests alike.
    let deadline = request_deadline(clock.now());
    // The frame may carry the claim secret or the operator secret, so it is read into a buffer
    // that is wiped when decoding is done (the decoded secrets are wiped below).
    let read: Result<EnrollRequest, NetError> = {
        let mut guarded = crate::serve::DeadlineIo::with_clock(&mut stream, deadline, clock);
        #[cfg(test)]
        seam::note_request_read_zeroizing();
        pleochroma_net::messages::read_message_bounded_zeroizing(
            &mut guarded,
            MAX_ENROLL_REQUEST_LEN,
        )
    };
    let request = match read {
        Ok(request) => request,
        Err(error) => {
            refuse_oversized_request(&mut stream, &error, clock);
            return Err(error.to_string());
        }
    };

    match request {
        EnrollRequest::Issue { .. } => {
            crate::serve::pre_auth_refusals().note(
                peer,
                "enrollment refused Issue",
                "without the operator secret",
            );
            let response = EnrollResponse::IssueRefused {
                reason: "this listener requires the operator secret to issue a token -- update \
                         `pleochroma-worker cert issue-token`"
                    .to_string(),
            };
            write_reply(&mut stream, clock, |mut out| {
                pleochroma_net::messages::write_message(&mut out, &response)
            })
            .map_err(|e| e.to_string())
        }
        EnrollRequest::IssueAuthorized {
            name,
            mut operator_secret,
        } => {
            let authorised = registry.operator_secret_matches(&operator_secret);
            operator_secret.zeroize_local();
            let response = issue_response(&name, authorised, registry, pki_dir, peer);
            write_reply(&mut stream, clock, |mut out| {
                pleochroma_net::messages::write_message(&mut out, &response)
            })
            .map_err(|e| e.to_string())
        }
        EnrollRequest::Claim { mut secret } => {
            let claimed = registry.claim(&secret);
            secret.zeroize_local();
            answer_claim(
                &mut stream,
                claimed,
                registry,
                allowlist_path,
                peer,
                append,
                clock,
            )
        }
    }
}

/// Tells a peer why its connection ends when `error` is a request frame over
/// [`MAX_ENROLL_REQUEST_LEN`]: an `IssueRefused` (the protocol's one reply that carries text)
/// naming the size it claimed and the limit, written before the caller closes the connection.
/// Any other error writes nothing. The frame's bytes were never read, so the connection cannot go
/// on after this. A failed write is only logged: the connection is closing either way.
fn refuse_oversized_request<W: Write + TimeoutWrite>(
    stream: &mut W,
    error: &NetError,
    clock: &dyn Clock,
) {
    let NetError::Framing(FramingError::FrameTooLarge { len, max }) = error else {
        return;
    };
    let reply = EnrollResponse::IssueRefused {
        reason: format!(
            "the request is {len} bytes, over the {max}-byte limit of one enrollment request"
        ),
    };
    if let Err(write_error) = write_reply(stream, clock, |mut out| {
        pleochroma_net::messages::write_message(&mut out, &reply)
    }) {
        tracing::debug!("could not tell the peer its request was too large: {write_error}");
    }
}

/// Where a claimed certificate is listed: the listener's allowlist for the registry's own role,
/// the path registered for any other role (none registered: the claim is refused). `Ok(None)`
/// when the listener keeps no allowlist (`--trust-any-client-cert`).
fn allowlist_target(
    claimed: &ClaimedEnrollment,
    registry: &EnrollRegistry,
    allowlist_path: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if claimed.role == registry.role() {
        Ok(allowlist_path.map(Path::to_path_buf))
    } else {
        registry
            .allowlist_for(claimed.role)
            .map(Some)
            .ok_or_else(|| "no allowlist is registered for this token's role".to_string())
    }
}

/// Answers a `Claim` (`claimed` is what [`EnrollRegistry::claim`] returned for its secret).
///
/// The allowlist line is written before the reply (the device may connect at once). The pairing
/// counts as done only when the reply was written: then the subscribers are told. When it could
/// not be written the allowlist line is removed again and the code is put back, so the device
/// can try again for the rest of the code's lifetime.
fn answer_claim<S: Write + TimeoutWrite>(
    stream: &mut S,
    claimed: Option<ClaimedEnrollment>,
    registry: &EnrollRegistry,
    allowlist_path: Option<&Path>,
    peer: Option<SocketAddr>,
    append: &AppendFn,
    clock: &dyn Clock,
) -> Result<(), String> {
    let Some(claimed) = claimed else {
        tracing::debug!(
            "enrollment connection {peer:?}: claim did not match any pending enrollment (wrong \
             secret, already claimed, or expired)"
        );
        return write_reply(stream, clock, |mut out| {
            pleochroma_net::messages::write_message(&mut out, &EnrollResponse::ClaimFailed)
        })
        .map_err(|e| e.to_string());
    };
    let listed_in = match allowlist_target(&claimed, registry, allowlist_path) {
        Ok(path) => path,
        Err(e) => return refuse_unlisted(stream, peer, &e, clock),
    };
    if let Some(path) = &listed_in
        && let Err(e) = append(
            path,
            &claimed.bundle.client_fingerprint,
            &claimed.name,
            claimed.bundle.client_not_after,
        )
    {
        // A failure of this server, not of the device: the code is put back and the device can
        // claim again.
        let _ = refuse_unlisted(stream, peer, &e, clock);
        let name = claimed.name.clone();
        let kept = registry.restore(claimed);
        tracing::warn!(
            "enrollment connection {peer:?}: the claim of {name:?} was rolled back because the allowlist could \
             not be written{}",
            if kept { "; the code stays valid" } else { "" }
        );
        return Err(format!("could not list the certificate: {e}"));
    }
    // The key goes from its wiping wrapper into one wiped encode buffer; no plain copy is made.
    #[cfg(test)]
    seam::note_claimed_reply_written_from_the_wrapper();
    if let Err(e) = write_reply(stream, clock, |mut out| {
        pleochroma_net::enroll::write_claimed_reply(
            &mut out,
            &claimed.bundle.ca_pem,
            &claimed.bundle.client_cert_pem,
            &claimed.bundle.client_key_pem,
        )
    }) {
        roll_back_claim(
            registry,
            claimed,
            listed_in.as_deref(),
            peer,
            &e.to_string(),
        );
        return Err(e.to_string());
    }
    registry.notify_claimed(&ClaimEvent {
        id: claimed.id,
        role: claimed.role,
        name: claimed.name.clone(),
        fingerprint: claimed.bundle.client_fingerprint,
        peer: peer.unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 0))),
    });
    Ok(())
}

/// The certificate must not be handed out without also being allowlisted -- an unlisted cert
/// would just fail the render listener's check later, confusingly far from this cause.
fn refuse_unlisted<S: Write + TimeoutWrite>(
    stream: &mut S,
    peer: Option<SocketAddr>,
    reason: &str,
    clock: &dyn Clock,
) -> Result<(), String> {
    tracing::error!(
        "enrollment connection {peer:?}: claim succeeded but listing the certificate failed, so it is \
         being reported as a failed claim instead: {reason}"
    );
    write_reply(stream, clock, |mut out| {
        pleochroma_net::messages::write_message(&mut out, &EnrollResponse::ClaimFailed)
    })
    .map_err(|e| e.to_string())
}

/// Undoes a claim whose reply never reached the device: the allowlist line goes away again and
/// the code becomes claimable again.
fn roll_back_claim(
    registry: &EnrollRegistry,
    claimed: ClaimedEnrollment,
    listed_in: Option<&Path>,
    peer: Option<SocketAddr>,
    reason: &str,
) {
    if let Some(path) = listed_in
        && let Err(e) =
            pleochroma_net::tls::Allowlist::remove(path, &claimed.bundle.client_fingerprint)
    {
        tracing::error!(
            "enrollment connection {peer:?}: could not remove the allowlist line of a pairing whose reply \
             was not delivered ({e}); remove {} by hand",
            claimed.name
        );
    }
    let name = claimed.name.clone();
    let kept = registry.restore(claimed);
    tracing::warn!(
        "enrollment connection {peer:?}: the reply to the claim of {name:?} could not be written ({reason}); the \
         pairing was rolled back{}",
        if kept {
            " and the code stays valid"
        } else {
            ""
        }
    );
}

#[cfg(test)]
mod issue_authorisation_tests {
    use super::*;
    use crate::enroll::tests::DuplexHalf;
    use pleochroma_net::messages::{read_message, write_message};
    use std::io::Cursor;
    use zeroize::Zeroizing;

    /// Sends one loopback `Issue` carrying `secret` through `registry`'s handler and
    /// returns the reply.
    fn issue_from_loopback(registry: &EnrollRegistry, secret: [u8; 32]) -> EnrollResponse {
        let mut request = Vec::new();
        write_message(
            &mut request,
            &EnrollRequest::IssueAuthorized {
                name: "laptop".to_string(),
                operator_secret: secret,
            },
        )
        .unwrap();
        let mut duplex = DuplexHalf::new(request);
        let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        handle_enroll_connection(&mut duplex, registry, Path::new("."), None, Some(peer)).unwrap();
        read_message(&mut Cursor::new(duplex.out)).unwrap()
    }

    /// Loopback alone is not authority: without the operator secret the `Issue` is refused.
    #[test]
    fn an_issue_from_loopback_without_the_operator_secret_is_refused() {
        let registry = EnrollRegistry::new().with_operator_secret(Zeroizing::new([7u8; 32]));
        let reply = issue_from_loopback(&registry, [0u8; 32]);
        assert!(
            matches!(&reply, EnrollResponse::IssueRefused { reason } if reason.contains("operator secret")),
            "{reply:?}"
        );
    }

    /// A registry nobody configured a secret for issues nothing.
    #[test]
    fn an_issue_is_refused_when_no_operator_secret_is_configured() {
        let reply = issue_from_loopback(&EnrollRegistry::new(), [0u8; 32]);
        assert!(
            matches!(reply, EnrollResponse::IssueRefused { .. }),
            "{reply:?}"
        );
    }
}
