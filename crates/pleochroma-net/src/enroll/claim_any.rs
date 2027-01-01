//! [`claim_any`]: redeeming an enrollment token against several addresses at once.

use super::{
    Attempt, CLAIM_TOTAL_TIMEOUT, ClaimError, ClaimedBundle, Clock, TimedIo, claim_on_socket,
    real_clock,
};
use crate::token;
use rustls::pki_types::ServerName;
use std::{
    fmt, io,
    net::{SocketAddr, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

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
    pub(super) const fn rank(&self) -> u8 {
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
            // The listener's words go to the log only: a screen shows no text another
            // computer chose.
            ClaimError::Rejected { reason } => {
                tracing::warn!("The coordinator refused the enrollment request: {reason:?}");
                Self::Failed("the coordinator refused the request".to_owned())
            }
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
pub(super) type Connect<S = TcpStream> = dyn Fn(SocketAddr) -> io::Result<S> + Send + Sync;

/// Starts one attempt on a thread of its own, or says that the system refused it; the attempt
/// has not run then.
pub(super) type StartAttempt<'a> = dyn Fn(Box<dyn FnOnce() + Send>) -> io::Result<()> + 'a;

/// One address from the connection to the reply; `None` when another address was first and
/// nothing was sent here.
fn attempt<S: TimedIo>(
    addr: SocketAddr,
    decoded: &token::EnrollToken,
    gate: &AtomicBool,
    connect: &Connect<S>,
    clock: Clock,
    total: Duration,
) -> Option<Result<ClaimAnyOutcome, ClaimAnyError>> {
    let label = addr.to_string();
    let result = connect(addr)
        .map_err(|source| {
            Attempt::Failed(ClaimError::Connect {
                addr: label.clone(),
                source,
            })
        })
        .and_then(|io| {
            let server_name = ServerName::IpAddress(addr.ip().into());
            let deadline = clock() + total;
            claim_on_socket(
                io,
                server_name,
                decoded,
                &label,
                Some(gate),
                clock,
                deadline,
            )
        });
    match result {
        Ok(bundle) => Some(Ok(ClaimAnyOutcome { bundle, addr })),
        // Dropped before the secret was sent: not a result.
        Err(Attempt::Superseded) => None,
        Err(Attempt::Failed(e)) => Some(Err(ClaimAnyError::from_claim_error(&e))),
    }
}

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
/// deadline. An address the system refuses a thread for is tried by the caller, one after the
/// other, each within its own two limits.
///
/// Never logs or returns the token, the secret or the claimed key.
///
/// # Errors
///
/// See [`ClaimAnyError`]: one plain reason, the most informative among the addresses.
pub fn claim_any(token: &str, addrs: &[SocketAddr]) -> Result<ClaimAnyOutcome, ClaimAnyError> {
    let connect: Arc<Connect> =
        Arc::new(|addr: SocketAddr| TcpStream::connect_timeout(&addr, CLAIM_ANY_CONNECT_TIMEOUT));
    claim_any_with(
        token,
        addrs,
        CLAIM_TOTAL_TIMEOUT,
        &connect,
        &real_clock(),
        &|run| {
            thread::Builder::new()
                .name("claim".to_owned())
                .spawn(run)
                .map(drop)
        },
    )
}

/// [`claim_any`] with the per-connection time limit, the way a connection is opened, the clock
/// and the way an attempt is started given, so the limits and a refused thread can be exercised.
pub(super) fn claim_any_with<S: TimedIo + Send + 'static>(
    token: &str,
    addrs: &[SocketAddr],
    total: Duration,
    connect: &Arc<Connect<S>>,
    clock: &Clock,
    start: &StartAttempt<'_>,
) -> Result<ClaimAnyOutcome, ClaimAnyError> {
    if addrs.is_empty() {
        return Err(ClaimAnyError::NoAddresses);
    }
    let decoded = Arc::new(token::decode(token).map_err(|_| ClaimAnyError::InvalidCode)?);
    let gate = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Result<ClaimAnyOutcome, ClaimAnyError>>();
    let give_up = clock() + CLAIM_ANY_CONNECT_TIMEOUT + total;

    let mut refused = Vec::new();
    for &addr in addrs {
        let decoded = Arc::clone(&decoded);
        let gate = Arc::clone(&gate);
        let connect = Arc::clone(connect);
        let clock = Arc::clone(clock);
        let tx = tx.clone();
        let started = start(Box::new(move || {
            if let Some(message) = attempt(addr, &decoded, &gate, &*connect, clock, total) {
                // The receiver is gone once a winner was returned.
                tx.send(message).ok();
            }
        }));
        if let Err(error) = started {
            tracing::warn!(%addr, %error, "no thread for this address; it is tried afterwards");
            refused.push(addr);
        }
    }
    for addr in refused {
        // Another attempt has sent the secret: only its answer counts.
        if gate.load(Ordering::SeqCst) {
            break;
        }
        if let Some(message) = attempt(
            addr,
            &decoded,
            &gate,
            &**connect,
            Arc::clone(clock),
            total,
        ) {
            tx.send(message).ok();
        }
    }
    drop(tx);

    let mut worst: Option<ClaimAnyError> = None;
    loop {
        let left = give_up.saturating_sub(clock());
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

#[cfg(test)]
mod tests {
    use super::{ClaimAnyError, ClaimError};

    #[test]
    fn a_refusal_with_text_reaches_the_pairing_without_the_text() {
        for (error, expected) in [
            (
                ClaimError::Rejected {
                    reason: "reason-of-the-listener".into(),
                },
                ClaimAnyError::Failed("the coordinator refused the request".to_owned()),
            ),
            (ClaimError::Refused, ClaimAnyError::CodeExpiredOrUsed),
            (
                ClaimError::Protocol("short read".into()),
                ClaimAnyError::Failed("short read".to_owned()),
            ),
            (
                ClaimError::UnexpectedResponse,
                ClaimAnyError::Failed(
                    "unexpected response from the enrollment listener".to_owned(),
                ),
            ),
        ] {
            assert_eq!(ClaimAnyError::from_claim_error(&error), expected);
        }
    }
}
