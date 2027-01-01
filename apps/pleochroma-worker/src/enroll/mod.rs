//! Token-based enrollment.
//!
//! A one-time, time-limited token the operator reads out (or pastes) to the person enrolling
//! a new viewer, or on the coordinator's WORKER enrollment listener a new joining worker.
//!
//! # Two listeners, one per role
//!
//! `serve` runs one enrollment listener per client role: the VIEWER one next to the viewer
//! port (default 7879) and the WORKER one next to the worker port (default 7881). Each has
//! its own [`EnrollRegistry`], so a token only claims on the listener that issued it. Each
//! mints certificates of its own role only (a worker's Common Name is `worker:<name>`, see
//! `crate::pki::role`) and appends a claimed fingerprint to its own role's allowlist.
//! `cert issue-token` sends `IssueAuthorized`, with the operator secret; `--role worker` sends
//! the name as `worker:<name>`, and each listener refuses a name of the other role rather than
//! minting the wrong kind. A plain `Issue`, which carries no secret, is always refused.
//!
//! # Roles per token, cancelling, claim events, stopping
//!
//! A registry's role is only the default. [`EnrollRegistry::issue_for_role`] gives each
//! pending token its own role, and a claim of a role other than the registry's appends to
//! the path given to [`EnrollRegistry::register_allowlist`] (no path: the claim is refused).
//! [`EnrollRegistry::remove`] cancels a pending token by its [`TokenId`], and
//! [`EnrollRegistry::subscribe`] delivers a [`ClaimEvent`] (role, certificate fingerprint,
//! claiming address) for every successful claim. The accept loop ends when the
//! [`ListenerStop`] flag is set and an accept returns (see [`BoundEnrollListener`]).
//! Monitor and admin certificates enroll only on the VIEWER listener and only while remote
//! administration is on: `serve` then registers the two allowlists with the registry
//! ([`EnrollRegistry::register_allowlist`]), and `cert issue-token --role monitor|admin` (name
//! prefix `monitor:` or `admin:`) or the control API ([`EnrollRegistry::issue_for_role`]) mints
//! them. Without the registration they are refused. A claimed certificate's Common Name carries
//! the role prefix.
//!
//! # Why this needs its own listener, not the render port
//!
//! The render listener (`crate::serve`) requires mutual TLS: every connection must already
//! present a certificate signed by this worker's CA. An enrolling client has no such
//! certificate yet. Enrollment therefore has its own listener and TLS config that never
//! requires a client certificate. Its connection handler ([`handle_enroll_connection`])
//! decodes only `EnrollRequest` messages and has no `RenderRequest` handling, so a claim
//! connection cannot reach rendering even if the certificate check were skipped.
//!
//! # The token
//!
//! See `pleochroma_net::token`'s doc comment for the wire encoding. Three security
//! properties, all enforced here:
//!
//! 1. **The secret is a fresh 256-bit CSPRNG value, never the certificate's
//!    fingerprint** -- the fingerprint is public (it crosses the wire on every TLS
//!    handshake and is what the allowlists store), so a bearer secret must never
//!    double as it.
//! 2. **The server stores only [`sha2::Sha256`] of the secret**
//!    ([`PendingEnrollment::secret_hash`]), compared in [`EnrollRegistry::claim`] via
//!    [`subtle::ConstantTimeEq`], not `==`.
//! 3. **The token commits to the server's identity**: it carries the worker's CA
//!    fingerprint alongside the secret, and `pleochroma_net::enroll::claim` verifies the
//!    enrollment listener's certificate chains to that exact CA *before* sending the
//!    secret (`PinnedCaVerifier`) -- otherwise a MITM could impersonate the worker and
//!    walk away with a validly issued client certificate.
//!
//! # Lifecycle
//!
//! - Single use: [`EnrollRegistry::claim`] removes the entry before returning it. A claim whose
//!   reply cannot be written to the device is rolled back (the allowlist line is removed, no
//!   claim event is sent) and the code stays claimable for the rest of its lifetime.
//! - Fairness: a source holds at most `--max-preauth-per-ip` connections at once
//!   ([`ENROLL_PER_PEER_SLOTS`] for a listener built without it), and
//!   a peer has [`connection::ENROLL_REQUEST_TIMEOUT`] after the handshake to send its request.
//! - [`TOKEN_TTL_SECS`] (180s), checked server-side on every claim against the registry's clock
//!   (the system clock unless a test sets its own) -- never a client-side courtesy. A claim
//!   that is rolled back keeps the code's original expiry.
//! - The issued bundle lives only in [`EnrollRegistry`]'s in-memory `Vec`
//!   ([`crate::pki::issue_client_in_memory`]), never written to disk by this process; it
//!   reaches disk only on the claiming machine via `crate::enroll_client::claim`.
//! - The claimed fingerprint is appended to the claimed role's allowlist
//!   (`allowlist-viewers.txt`, `allowlist-workers.txt`, ...) only inside
//!   [`handle_enroll_connection`]'s `Claim` arm, strictly after
//!   [`EnrollRegistry::claim`] returns a match, never at issue time. An append that fails
//!   refuses the claim and puts the code back.
//! - On claim, expiry, or registry drop, pending key material is explicitly zeroized:
//!   [`PendingEnrollment`]/[`EnrollBundle`] hold sensitive fields as
//!   [`zeroize::Zeroizing`], so `Drop` overwrites the bytes before the allocator frees
//!   them. The same holds on the wire: a request frame is read into a wiped buffer
//!   (`read_message_bounded_zeroizing`) and the claimed reply is encoded from the key's
//!   wrapper into one fixed-size buffer that is wiped as soon as the frame is written
//!   (`write_claimed_reply`); the key is never copied into a plain `String`. Does not
//!   protect against the process being killed abruptly (`Drop` never runs).
//! - A `serve` restart starts with an empty [`EnrollRegistry`]: pending tokens are lost
//!   (fail-closed), and the operator issues a new one.
//!
//! # Where issuing happens
//!
//! Issuing and claiming must happen inside the *same* running `serve` process, since the
//! bundle lives only in memory from the moment it's minted. `cert issue-token`
//! (`crate::enroll_client::run_issue_token`) is a small TLS client that connects to this
//! listener using the operator's own `ca.pem` for normal server verification.
//!
//! Issuing is restricted twice. The peer must be on loopback, checked against the actual
//! accepted `TcpStream::peer_addr()` (the same listener also accepts non-loopback claim
//! connections under `--allow-remote`). And the request must carry the operator secret,
//! `<pki_dir>/issue.secret`: 32 random bytes, hex, created with owner-only permissions the
//! first time `serve` starts an enrollment listener and compared in constant time. A
//! loopback source alone is not authority -- any local user, and any port forward onto the
//! loopback listener, appears as loopback -- whereas reading `issue.secret` needs the same
//! access as reading `ca.key`, which already lets an operator mint certificates directly.
//! A registry built without a secret refuses every `Issue`.

use crate::{
    blocks::{
        accept_loop::{self, AcceptEnv, AcceptTiming, Acceptor, start_connection_thread},
        thread_start::{SystemThreads, ThreadStarter},
    },
    certs::SwappableCert,
    control::shutdown::{Latch, ListenerStop},
    pki,
};
use pleochroma_net::{
    enroll::{
        OPERATOR_SECRET_LEN, operator_secret_path, read_operator_secret, write_operator_secret,
    },
    messages::PeerRole,
};
use std::{
    net::{SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

mod connection;
mod registry;
#[cfg(test)]
mod tests;

/// The one name-cleaning rule, shared with the control API's device names.
pub(crate) use registry::clean_enrollment_name;
/// The per-listener pending-enrollment table ([`EnrollRegistry`]) and why issuing one
/// failed ([`EnrollIssueError`]).
pub use registry::{ClaimEvent, EnrollIssueError, EnrollRegistry, IssuedEnrollment, TokenId};

/// How long an issued token remains claimable. Fixed, not operator-configurable -- the
/// TTL is enforced server-side, never a courtesy either side can override.
pub const TOKEN_TTL_SECS: u64 = 180;

/// Caps how many enrollments can be pending at once. This is a sanity bound on memory against
/// a misbehaving local caller: `Issue` already needs loopback and the operator secret.
const MAX_PENDING: usize = 64;

/// This listener's own cap on concurrent post-TLS-handshake connections.
///
/// Kept separate from the viewer/worker `--max-connections` limiter. Enrollment connections
/// need no client certificate, so sharing that limiter would let anonymous enrollment
/// traffic exhaust the real viewer and worker slots on the other port. A claim or issue
/// exchange is brief and one-shot, so a small cap is enough.
pub const ENROLL_MAX_CONNECTIONS: usize = 8;

/// How many connections (from the accept to the end of the thread, the handshake and the request
/// phase together) one source may hold at once when the listener is built without the
/// coordinator's `--max-preauth-per-ip` ([`EnrollConfig::with_pre_auth_per_ip`] replaces it with
/// that setting, the same value every listener of the coordinator uses). Without a per-source cap
/// one address could take every slot and keep pairing unavailable.
const ENROLL_PER_PEER_SLOTS: usize = 2;

/// Builds the enrollment listener's TLS server config: TLS 1.3 only, presenting the
/// coordinator's swappable server certificate with the CA certificate appended -- deliberately
/// including the CA certificate so a claiming client (which has no CA file of its own)
/// receives the bytes it needs to hash and compare against its token's fingerprint. See
/// `crate::enroll_client::PinnedCaVerifier`. The certificate is read at every handshake, so a
/// swap (new network address) is seen by the next pairing without a restart.
///
/// Requires no client certificate: an enrolling client has none yet, and `cert
/// issue-token` authenticates by connecting from loopback with the operator secret
/// instead -- a weaker TLS posture than the render listener's, hence a separate config on
/// a separate port.
///
/// # Errors
///
/// A human-readable message if the CA at `ca_path` can't be read or the TLS configuration
/// can't be built.
fn build_enroll_server_config(
    ca_path: &Path,
    server: Arc<SwappableCert>,
) -> Result<Arc<rustls::ServerConfig>, String> {
    let ca = pleochroma_net::tls::load_certs(ca_path)
        .map_err(|e| format!("--ca {}: {e}", ca_path.display()))?;
    let config =
        rustls::ServerConfig::builder_with_provider(pleochroma_net::tls::crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| format!("failed to build the enrollment TLS config: {e}"))?
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(ServerChainWithCa { server, ca }));
    Ok(Arc::new(config))
}

/// Configuration an enrollment listener ([`bind_enroll_listener`]) needs, gathered once at
/// `serve` startup from the same `--ca`/`--cert`/`--key` args the listeners validated.
pub struct EnrollConfig {
    /// Where to listen (already derived and loopback-checked by `crate::serve`).
    pub bind_addr: SocketAddr,
    /// The CA's directory (`ca.pem`, `ca.key`).
    pub pki_dir: PathBuf,
    /// `None` when `--trust-any-client-cert` is set: no allowlist to append to (any
    /// CA-signed client of the right role is already trusted), so a successful claim
    /// skips that step.
    pub allowlist_path: Option<PathBuf>,
    /// TLS with the server certificate and CA chain, no client auth.
    pub tls_config: Arc<rustls::ServerConfig>,
    /// This listener's own authenticated-connection cap; see [`ENROLL_MAX_CONNECTIONS`].
    pub limiter: crate::serve::ConnectionLimiter,
    /// The admission of bare, not-yet-handshaked connections (per source, then in flight
    /// altogether), checked in the accept loop before a thread is started. The same type the
    /// viewer and worker ports use.
    pub pre_auth: crate::serve::PreAuthGate,
    /// Which client role this listener enrolls by default (see the module doc comment).
    pub role: PeerRole,
    /// The listener's pending-token table, built by [`Self::build`] with the operator
    /// secret from (or created in) `<pki_dir>/issue.secret`. Clone this `Arc` before
    /// spawning to issue tokens per role ([`EnrollRegistry::issue_for_role`]), cancel them
    /// ([`EnrollRegistry::remove`]) and watch claims ([`EnrollRegistry::subscribe`]).
    pub registry: Arc<EnrollRegistry>,
}

impl EnrollConfig {
    /// Builds an [`EnrollConfig`] for `role` from the coordinator's `--ca` path, its swappable
    /// server certificate and the role's resolved allowlist path.
    ///
    /// Builds its own pair of limiters rather than taking them from the caller; see
    /// [`ENROLL_MAX_CONNECTIONS`].
    ///
    /// # Errors
    ///
    /// A human-readable message if the TLS config can't be built (see
    /// [`build_enroll_server_config`]) or the operator secret can't be loaded or created
    /// (see [`load_or_create_operator_secret`]).
    pub fn build(
        bind_addr: SocketAddr,
        ca_path: &Path,
        certificate: Arc<SwappableCert>,
        allowlist_path: Option<PathBuf>,
        role: PeerRole,
    ) -> Result<Self, String> {
        let tls_config = build_enroll_server_config(ca_path, certificate)?;
        let pki_dir = pki::role::pki_dir_of(ca_path);
        let operator_secret = load_or_create_operator_secret(&pki_dir)?;
        Ok(Self {
            bind_addr,
            pki_dir,
            allowlist_path,
            tls_config,
            limiter: crate::serve::ConnectionLimiter::new(ENROLL_MAX_CONNECTIONS),
            pre_auth: crate::serve::PreAuthGate::for_connections(
                ENROLL_PER_PEER_SLOTS,
                ENROLL_MAX_CONNECTIONS,
            ),
            role,
            registry: Arc::new(
                EnrollRegistry::for_role(role).with_operator_secret(operator_secret),
            ),
        })
    }
}

/// The enrollment listener's certificate: whatever the coordinator's swappable server
/// certificate is at the moment of the handshake, with the CA certificate appended (see
/// [`build_enroll_server_config`] for why the CA is in the chain).
struct ServerChainWithCa {
    server: Arc<SwappableCert>,
    ca: Vec<rustls::pki_types::CertificateDer<'static>>,
}

impl std::fmt::Debug for ServerChainWithCa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerChainWithCa").finish_non_exhaustive()
    }
}

impl rustls::server::ResolvesServerCert for ServerChainWithCa {
    fn resolve(
        &self,
        _client_hello: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        let current = self.server.current();
        let mut chain = current.cert.clone();
        chain.extend(self.ca.iter().cloned());
        Some(Arc::new(rustls::sign::CertifiedKey::new(
            chain,
            Arc::clone(&current.key),
        )))
    }
}

impl EnrollConfig {
    /// Makes the listener admit at most `per_source` not-yet-authenticated connections from one
    /// source: the coordinator's `--max-preauth-per-ip`, the same value the viewer and worker
    /// ports use. The in-flight total stays this listener's own.
    #[must_use]
    pub fn with_pre_auth_per_ip(mut self, per_source: usize) -> Self {
        self.pre_auth =
            crate::serve::PreAuthGate::for_connections(per_source, ENROLL_MAX_CONNECTIONS);
        self
    }
}

/// Loads `<pki_dir>/issue.secret`, creating it (32 fresh CSPRNG bytes, owner-only
/// permissions) when it does not exist yet.
///
/// # Errors
///
/// A human-readable message if an existing file is unreadable or malformed (never
/// silently replaced), or a new one can't be created.
fn load_or_create_operator_secret(
    pki_dir: &Path,
) -> Result<Zeroizing<[u8; OPERATOR_SECRET_LEN]>, String> {
    if operator_secret_path(pki_dir).exists() {
        return read_operator_secret(pki_dir);
    }
    let mut secret = Zeroizing::new([0u8; OPERATOR_SECRET_LEN]);
    registry::random_bytes(secret.as_mut_slice()).map_err(|e| e.to_string())?;
    write_operator_secret(pki_dir, &secret)?;
    tracing::info!(
        "pleochroma-worker serve: created the enrollment operator secret {} (`cert issue-token` reads it)",
        operator_secret_path(pki_dir).display()
    );
    Ok(secret)
}

/// A step the accept thread of an enrollment listener runs for every accepted connection.
///
/// It runs before the connection is handed to its own thread. The program passes none; a test
/// passes one that holds the accept thread inside its serve step, so a real listener can be held
/// un-ended at a shutdown.
pub type AcceptHook = Arc<dyn Fn() + Send + Sync>;

/// An enrollment listener that is bound but not accepting yet. See [`bind_enroll_listener`].
///
/// The accept loop reads the stop between two polls of the listener and exits when it is set;
/// stopping is "raise the flag" (see [`ListenerStop`]) and needs no connection.
pub struct BoundEnrollListener {
    listener: TcpListener,
    addr: SocketAddr,
    config: EnrollConfig,
    on_accept: Option<AcceptHook>,
}

impl BoundEnrollListener {
    /// This listener with `hook` run by its accept thread for every accepted connection (see
    /// [`AcceptHook`]); `None` runs nothing.
    #[must_use]
    pub fn with_accept_hook(mut self, hook: Option<AcceptHook>) -> Self {
        self.on_accept = hook;
        self
    }

    /// The address the listener really bound (the OS-picked port when `0` was asked).
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Starts the accept thread. It runs until `stop` is raised.
    ///
    /// A thread the system refuses is logged and leaves the listener dead; use
    /// [`Self::spawn_tracked`] to learn about it and to wait for the loop's end.
    pub fn spawn(self, stop: ListenerStop) {
        if let Err(error) = self.spawn_tracked(stop) {
            tracing::warn!("pleochroma-worker serve: {error}");
        }
    }

    /// [`Self::spawn`] that returns the latch raised when the accept thread has ended.
    ///
    /// The thread drops the listener before it raises the latch, so whoever saw the latch may
    /// bind the port again at once.
    ///
    /// # Errors
    ///
    /// A message when the system refuses the thread; the listener is closed then.
    pub fn spawn_tracked(self, stop: ListenerStop) -> Result<Latch, String> {
        self.spawn_tracked_with(&SystemThreads, stop)
    }

    /// [`Self::spawn_tracked`] with the step that starts the accept thread given. A refused
    /// start drops the listener, so its port is free again when this returns.
    ///
    /// # Errors
    ///
    /// A message when `starter` refuses the thread; the listener is closed then.
    pub fn spawn_tracked_with(
        self,
        starter: &impl ThreadStarter,
        stop: ListenerStop,
    ) -> Result<Latch, String> {
        run_accept_loop(starter, self.listener, self.config, self.on_accept, stop)
    }
}

/// Binds `config.bind_addr` and logs it, without accepting yet; [`BoundEnrollListener::spawn`]
/// starts the accept thread.
///
/// Exists so a caller can learn the bound port before the accept thread starts.
///
/// # Errors
///
/// A human-readable message if the bind fails or the role cannot enroll yet.
pub fn bind_enroll_listener(config: EnrollConfig) -> Result<BoundEnrollListener, String> {
    let role_flag = match config.role {
        PeerRole::Viewer => "",
        PeerRole::Worker => " --role worker",
        PeerRole::Monitor | PeerRole::Admin => {
            return Err(format!(
                "an enrollment listener cannot be made for {} certificates: they enroll on the \
                 viewer listener",
                pki::role::role_name(config.role)
            ));
        }
    };
    let listener = crate::serve::bind_listener(config.bind_addr).map_err(|e| {
        format!(
            "failed to bind enrollment listener {}: {e}",
            config.bind_addr
        )
    })?;
    let bound_addr = listener
        .local_addr()
        .map_err(|e| format!("enrollment listener bound but local_addr() failed: {e}"))?;
    tracing::info!(
        "pleochroma-worker serve: {} enrollment listener on {bound_addr} (token TTL {TOKEN_TTL_SECS}s; \
         `pleochroma-worker cert issue-token{role_flag} --admin-addr {bound_addr}` to mint one)",
        pki::role::role_name(config.role)
    );

    Ok(BoundEnrollListener {
        listener,
        addr: bound_addr,
        config,
        on_accept: None,
    })
}

/// What the connection threads of one enrollment listener share.
struct EnrollShared {
    registry: Arc<EnrollRegistry>,
    tls_config: Arc<rustls::ServerConfig>,
    pki_dir: PathBuf,
    allowlist_path: Option<PathBuf>,
    limiter: crate::serve::ConnectionLimiter,
    /// Each source's share of the connection threads and the total in flight. The slots are held
    /// from the accept to the end of the thread, so they also bound post-handshake connections.
    pre_auth: crate::serve::PreAuthGate,
}

impl EnrollShared {
    /// What the connection threads share, taken from the listener's `config`.
    fn from_config(config: EnrollConfig) -> Self {
        Self {
            registry: config.registry,
            tls_config: config.tls_config,
            pki_dir: config.pki_dir,
            allowlist_path: config.allowlist_path,
            limiter: config.limiter,
            pre_auth: config.pre_auth,
        }
    }
}

/// The accept thread of one enrollment listener; see [`BoundEnrollListener`]. Returns the
/// latch raised when the thread has ended (after it dropped the listener).
fn run_accept_loop(
    starter: &impl ThreadStarter,
    listener: TcpListener,
    config: EnrollConfig,
    on_accept: Option<AcceptHook>,
    stop: ListenerStop,
) -> Result<Latch, String> {
    let shared = Arc::new(EnrollShared::from_config(config));
    let exited = Latch::new();
    let exit_guard = exited.exit_guard();
    starter
        .start("enroll-accept", move || {
            let _exit = exit_guard;
            // Checked before and after every accept. Connections still being handled keep their own
            // threads.
            run_enroll_loop(
                &listener,
                &|| stop.is_stopped(),
                &AcceptTiming::default(),
                &AcceptEnv::system(),
                |stream| {
                    if let Some(hook) = &on_accept {
                        hook();
                    }
                    serve_enroll_stream(&SystemThreads, stream, &shared);
                },
            );
            // Closed here, before `_exit` raises the latch: whoever waits for the loop's end may
            // bind the port again at once.
            drop(listener);
        })
        .map_err(|e| format!("could not start the enrollment accept thread: {e}"))?;
    Ok(exited)
}

/// The enrollment listener's accept loop with its stop signal, timing, environment and serve
/// step as parameters (the program passes the system environment; a test passes a failing accept
/// source, a clock and a sleeper of its own).
fn run_enroll_loop<A: Acceptor<Conn = std::net::TcpStream>>(
    listener: &A,
    stop: &dyn Fn() -> bool,
    timing: &AcceptTiming,
    env: &AcceptEnv<'_>,
    serve: impl FnMut(std::net::TcpStream),
) {
    accept_loop::run_accept_loop("enrollment listener", listener, stop, timing, env, serve);
}

/// Hands one accepted enrollment `stream` to a thread of its own.
///
/// A thread the system refuses ends the connection: the stream is closed and the source's
/// admission slots are free again.
fn serve_enroll_stream(
    starter: &impl ThreadStarter,
    stream: std::net::TcpStream,
    shared: &Arc<EnrollShared>,
) {
    let peer = stream.peer_addr().ok();
    // Bounds connections per source and, for not-yet-handshaked ones, in total; checked before a
    // thread is started (the source share first, so a refused source takes no total slot).
    let slots = match shared.pre_auth.admit(peer) {
        Ok(slots) => slots,
        Err(refusal) => {
            crate::serve::pre_auth_refusals().note(
                peer,
                "enrollment refusing",
                &refusal.to_string(),
            );
            return;
        }
    };
    let shared = Arc::clone(shared);
    let label = peer.map_or_else(|| "unknown".to_owned(), |peer| peer.to_string());
    start_connection_thread(starter, "enroll-connection", &label, move || {
        // Held for this thread's whole lifetime.
        let _slots = slots;
        let Some(tls_stream) = connection::accept_enroll_tls(stream, &shared.tls_config, peer)
        else {
            return;
        };
        // Taken only after the TLS handshake succeeds, so a connection that never completes TLS
        // holds no slot. `accept_enroll_tls` bounds that handshake with `HANDSHAKE_TIMEOUT`.
        let Ok(_slot) = shared.limiter.try_acquire() else {
            crate::serve::pre_auth_refusals().note(
                peer,
                "enrollment refusing",
                "already at this listener's own enrollment connection cap",
            );
            return;
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            connection::handle_enroll_connection(
                tls_stream,
                &shared.registry,
                &shared.pki_dir,
                shared.allowlist_path.as_deref(),
                peer,
            )
        }));
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                crate::serve::pre_auth_refusals().note(peer, "enrollment ended with an error", &e);
            }
            Err(_) => {
                tracing::warn!("enrollment connection {peer:?} panicked and was dropped");
            }
        }
    });
}
