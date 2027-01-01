//! TLS transport setup for the viewer and worker listeners.
//!
//! [`Transport`] and [`Auth`] are decided once at [`crate::serve::start`] by
//! [`build_transport_with_cert`]. Each connection then goes through [`accept_tls`] and [`check_auth`].
//! See the "TLS" section of `crate::serve`'s module docs for the full picture.
//!
//! # Roles
//!
//! Every listener expects one client-certificate role ([`Auth::role`]): the viewer port
//! viewers, the worker port joining workers (see `crate::pki::role` for how a role is
//! recorded). [`check_auth`] reads the presented certificate's role first:
//!
//! - the port's own role: the certificate must ALSO be on the port's allowlist (unless
//!   `--trust-any-client-cert`), else the connection is dropped after logging why;
//! - the other role: the certificate must be on its own role's list (read from
//!   [`Auth::pki_dir`]) or it is dropped; a listed one is handed on with its real role and
//!   refused with `ROLE_REFUSED` and a message that names the mix-up, before it takes a
//!   connection slot -- never served. Monitor and administrator certificates on the viewer port
//!   are handed on unjudged: the accept path admits them to remote administration (setting on
//!   and certificate listed) or refuses them in plain words, also before a slot.

use super::pre_hello_socket::PreHelloSocket;
use crate::{
    certs::{self, SwappableCert},
    cli::ServeArgs,
    pki,
};
use pleochroma_net::{messages::PeerRole, tls::Fingerprint};
use std::{
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// How [`accept_tls`] decides whether a client is trusted on one listener.
///
/// A certificate that chains to the CA is necessary but not sufficient. This is the
/// authorization decision that stands in for a password in this design.
#[derive(Debug, Clone)]
pub struct Auth {
    /// The client-certificate role this listener serves.
    pub role: PeerRole,
    /// The fingerprint allowlist for [`Self::role`], RE-READ on every connection (not
    /// cached at startup) -- so revoking a client by deleting its line from the file
    /// takes effect immediately, no restart required. It is kept while `--trust-any-client-cert`
    /// (or the "Accept any certificate" switch) is on, so switching that off later has a list to
    /// enforce. `None` is a listener that never had a list: it trusts any certificate that
    /// chains to the CA and carries the right role while the switch is on, and nobody once it is
    /// off.
    pub allowlist: Option<PathBuf>,
    /// The live "accept any certificate" switch, shared by the viewer and the worker listener.
    trust_any: TrustAny,
    /// The folder of the per-role allowlists, when the listener knows it: a viewer or worker
    /// certificate of the other port's role is then only answered (and refused at the `HELLO`
    /// gate) when it is on its own role's list there, and dropped otherwise.
    pub pki_dir: Option<PathBuf>,
}

/// The "accept any certificate" switch of a running coordinator: while it is on, a certificate
/// that chains to the CA and carries the listener's role is trusted without being on the
/// allowlist (never without the role check). Clones share the switch, so one change reaches
/// every listener's next handshake.
#[derive(Clone, Default)]
pub struct TrustAny {
    on: Arc<AtomicBool>,
    /// Test seam: runs once, right after an [`Auth::admit`] that was granted by the switch, so a
    /// test can turn the switch off between a handshake and the check after the connection was
    /// listed.
    #[cfg(test)]
    after_trusted: TrustedHook,
}

/// The shared slot of the [`TrustAny`] test seam: a one-shot hook that may be set or taken from
/// any listener's thread.
#[cfg(test)]
type TrustedHook = Arc<std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>>;

impl std::fmt::Debug for TrustAny {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("TrustAny").field(&self.is_on()).finish()
    }
}

impl TrustAny {
    /// A switch that starts `on`.
    #[must_use]
    pub fn new(on: bool) -> Self {
        Self {
            on: Arc::new(AtomicBool::new(on)),
            #[cfg(test)]
            after_trusted: Arc::default(),
        }
    }

    /// Whether any certificate is trusted right now.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// Turns the switch on or off; the next handshake of every listener sees it.
    pub fn set(&self, on: bool) {
        self.on.store(on, Ordering::Release);
    }

    /// Runs `hook` once, right after the switch has granted a certificate.
    #[cfg(test)]
    pub fn on_next_trusted(&self, hook: impl FnOnce() + Send + 'static) {
        *crate::blocks::lock::lock(&self.after_trusted) = Some(Box::new(hook));
    }

    #[cfg(test)]
    fn fire_after_trusted(&self) {
        let hook = crate::blocks::lock::lock(&self.after_trusted).take();
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Outside tests there is no hook to run.
    #[cfg(not(test))]
    const fn fire_after_trusted(&self) {
        let _ = self;
    }
}

impl Auth {
    /// An authorization for `role` over `allowlist`; without a list every certificate of the
    /// role is trusted (the switch starts on).
    #[must_use]
    pub fn new(role: PeerRole, allowlist: Option<PathBuf>) -> Self {
        let trust_any = TrustAny::new(allowlist.is_none());
        Self {
            role,
            allowlist,
            trust_any,
            pki_dir: None,
        }
    }

    /// This authorization with the folder of the per-role allowlists (see [`Self::pki_dir`]).
    #[must_use]
    pub fn with_pki_dir(mut self, pki_dir: PathBuf) -> Self {
        self.pki_dir = Some(pki_dir);
        self
    }

    /// An authorization for `role` over `allowlist` that follows the shared `trust_any` switch.
    #[must_use]
    pub const fn with_trust(
        role: PeerRole,
        allowlist: Option<PathBuf>,
        trust_any: TrustAny,
    ) -> Self {
        Self {
            role,
            allowlist,
            trust_any,
            pki_dir: None,
        }
    }

    /// The live switch this authorization follows.
    #[must_use]
    pub const fn trust_switch(&self) -> &TrustAny {
        &self.trust_any
    }

    /// Whether this listener trusts any certificate of its role right now.
    #[must_use]
    pub fn trusts_any(&self) -> bool {
        self.trust_any.is_on()
    }

    /// Whether a certificate of this listener's own role with `fingerprint` is trusted now: the
    /// switch is on, or the fingerprint is on the allowlist (read afresh).
    ///
    /// # Errors
    ///
    /// A human-readable message (naming the fingerprint) when it is not trusted, including when
    /// the list cannot be read: a list that cannot be read trusts nobody.
    pub fn admit(&self, fingerprint: &Fingerprint) -> Result<(), String> {
        if self.trust_any.is_on() {
            self.trust_any.fire_after_trusted();
            return Ok(());
        }
        let hex = pleochroma_net::tls::fingerprint_to_hex(fingerprint);
        let role = pki::role::role_name(self.role);
        let Some(path) = &self.allowlist else {
            return Err(format!(
                "rejecting {role} certificate {hex}: this port has no list of trusted devices"
            ));
        };
        let allowlist = pleochroma_net::tls::Allowlist::load(path).map_err(|e| {
            format!(
                "rejecting {role} certificate {hex}: could not (re-)load allowlist {}: {e}",
                path.display()
            )
        })?;
        if allowlist.contains(fingerprint) {
            Ok(())
        } else {
            Err(format!(
                "rejecting {role} certificate {hex}: not present in {} (run `pleochroma-worker cert \
                 issue-client --role {role}` to trust it, or add this exact fingerprint by hand)",
                path.display()
            ))
        }
    }
}

/// How the viewer accept loop of [`crate::serve::start`] wraps each accepted `TcpStream`, decided
/// once at startup from `ServeArgs` rather than per-connection.
#[derive(Debug)]
pub enum Transport {
    /// Mutual TLS with the viewer listener's [`Auth`].
    Tls {
        config: Arc<rustls::ServerConfig>,
        auth: Auth,
        /// The server certificate behind `config`, which the address watch swaps and the
        /// enrollment listeners present too.
        certificate: Arc<SwappableCert>,
    },
    /// `--insecure-no-tls`. See the module doc comment.
    Insecure,
}

/// Builds a mutual-TLS server config, TLS 1.3 only, whose certificate comes from `resolver`
/// instead of being fixed at build time.
///
/// Same client side as [`pleochroma_net::tls::server_config`] (a client certificate signed by
/// `ca` is required); only the server certificate differs. The certificate is chosen per
/// handshake, so [`SwappableCert::swap`] takes effect for the next connection without
/// rebuilding the config or restarting a listener.
///
/// # Errors
///
/// A message if `ca` is empty or `rustls` refuses the configuration.
pub fn server_config_with_resolver(
    ca: rustls::RootCertStore,
    resolver: Arc<SwappableCert>,
) -> Result<Arc<rustls::ServerConfig>, String> {
    let provider = pleochroma_net::tls::crypto_provider();
    let verifier =
        rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(ca), provider.clone())
            .build()
            .map_err(|e| e.to_string())?;
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_client_cert_verifier(verifier)
        .with_cert_resolver(resolver);
    Ok(Arc::new(config))
}

/// Builds this process's viewer [`Transport`] from `args`, per [`crate::serve::start`]'s doc comment.
///
/// Tests only: the server itself needs the certificate too and calls [`build_transport_with_cert`].
#[cfg(all(test, feature = "worker"))]
pub fn build_transport(args: &ServeArgs, bind_addr: SocketAddr) -> Result<Transport, String> {
    build_transport_with_cert(args, bind_addr).map(|(transport, _)| transport)
}

/// Builds this process's viewer [`Transport`] from `args`.
///
/// It also returns the swappable server certificate behind the TLS config (`None` for
/// `--insecure-no-tls`), so the caller can start a [`crate::certs::watch::AddressWatch`] over it.
pub fn build_transport_with_cert(
    args: &ServeArgs,
    bind_addr: SocketAddr,
) -> Result<(Transport, Option<Arc<SwappableCert>>), String> {
    if args.insecure_no_tls() {
        if !bind_addr.ip().is_loopback() {
            return Err(format!(
                "refusing --insecure-no-tls on non-loopback bind address {bind_addr} -- serving plaintext with no \
                 TLS and no authentication beyond localhost is not allowed; see --help"
            ));
        }
        tracing::warn!(
            "pleochroma-worker serve: --insecure-no-tls -- serving PLAINTEXT with no TLS and no authentication. For \
             local debugging only; every connection accepted this way is logged."
        );
        return Ok((Transport::Insecure, None));
    }

    let ca_path = args.ca.clone().ok_or_else(|| {
        "\"serve\" requires --ca <path> unless --insecure-no-tls is set (see --help)".to_string()
    })?;
    let cert_path = args.cert.clone().ok_or_else(|| {
        "\"serve\" requires --cert <path> unless --insecure-no-tls is set (see --help)".to_string()
    })?;
    let key_path = args.key.clone().ok_or_else(|| {
        "\"serve\" requires --key <path> unless --insecure-no-tls is set (see --help)".to_string()
    })?;

    let ca = pleochroma_net::tls::load_ca(&ca_path)
        .map_err(|e| format!("--ca {}: {e}", ca_path.display()))?;
    let initial = certs::load_certified_key(&cert_path, &key_path).map_err(|e| {
        format!(
            "--cert {} / --key {}: {e}",
            cert_path.display(),
            key_path.display()
        )
    })?;
    let server_cert = Arc::new(SwappableCert::new(initial));
    let config = server_config_with_resolver(ca, Arc::clone(&server_cert))
        .map_err(|e| format!("failed to build TLS config: {e}"))?;

    let trust = TrustAny::new(args.trust_any_client_cert());
    let allowlist = if args.trust_any_client_cert() {
        tracing::warn!(
            "pleochroma-worker serve: --trust-any-client-cert -- the fingerprint allowlists are DISABLED; any client \
             certificate signed by {} (and carrying the port's role) will be accepted",
            ca_path.display()
        );
        // Kept for the switch being turned off while running (and for listing devices).
        Some(
            args.allowlist
                .clone()
                .unwrap_or_else(|| pki::default_viewer_allowlist_path(&ca_path)),
        )
    } else {
        let allowlist_path = if let Some(path) = &args.allowlist {
            path.clone()
        } else {
            let path = pki::default_viewer_allowlist_path(&ca_path);
            create_missing_default_allowlist(&path)?;
            path
        };
        // Loaded once here purely to fail fast at startup on a bad or missing `--allowlist`
        // path -- accept_tls re-loads it on every connection; see Auth::allowlist.
        let preflight = pleochroma_net::tls::Allowlist::load(&allowlist_path).map_err(|e| {
            format!(
                "--allowlist {}: {e} (run `pleochroma-worker cert issue-client` to trust a viewer, or pass \
                 --trust-any-client-cert to skip this check)",
                allowlist_path.display()
            )
        })?;
        tracing::info!(
            "pleochroma-worker serve: {} trusted viewer certificate(s) in {}",
            preflight.len(),
            allowlist_path.display()
        );
        Some(allowlist_path)
    };

    Ok((
        Transport::Tls {
            config,
            auth: Auth::with_trust(PeerRole::Viewer, allowlist, trust)
                .with_pki_dir(pki::role::pki_dir_of(&ca_path)),
            certificate: Arc::clone(&server_cert),
        },
        Some(server_cert),
    ))
}

/// Creates the default viewer allowlist, empty, when the certificate folder has none yet.
///
/// A new coordinator has its CA and server certificate but no paired viewer, and pairing
/// needs the coordinator running. An empty list trusts nobody, so every viewer is refused
/// until one is paired. Only the default path is created: a missing `--allowlist` path given
/// on the command line is likely a typo and still fails the start.
pub(super) fn create_missing_default_allowlist(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| {
            format!(
                "could not create the viewer allowlist {}: {e}",
                path.display()
            )
        })?;
    tracing::info!(
        "pleochroma-worker serve: created an empty viewer allowlist at {} -- every viewer is refused \
         until one is paired",
        path.display()
    );
    Ok(())
}

/// The worker port's [`Auth`]: role [`PeerRole::Worker`] and the `--worker-allowlist`
/// (default `allowlist-workers.txt` next to `--ca`), or none under `--trust-any-client-cert`.
///
/// Unlike an explicit `--allowlist`, a MISSING worker allowlist is not a startup error --
/// most coordinators start before any worker is enrolled -- it only means every worker
/// is refused until one is (logged at `info`). A malformed one still fails fast.
#[cfg(feature = "worker")]
pub fn worker_auth(args: &ServeArgs, trust: &TrustAny) -> Result<Auth, String> {
    let path = match (args.worker_allowlist(), &args.ca) {
        (Some(path), _) => path.to_path_buf(),
        (None, Some(ca)) => pki::default_worker_allowlist_path(ca),
        (None, None) => return Err("\"serve\" requires --ca <path> for the worker port".into()),
    };
    let pki_dir = args.ca.as_deref().map(pki::role::pki_dir_of);
    let auth = |path: PathBuf| {
        let auth = Auth::with_trust(PeerRole::Worker, Some(path), trust.clone());
        match &pki_dir {
            Some(dir) => auth.with_pki_dir(dir.clone()),
            None => auth,
        }
    };
    if args.trust_any_client_cert() {
        // The list is kept for the switch being turned off while running.
        return Ok(auth(path));
    }
    if path.exists() {
        let list = pleochroma_net::tls::Allowlist::load(&path)
            .map_err(|e| format!("--worker-allowlist {}: {e}", path.display()))?;
        tracing::info!(
            "pleochroma-worker serve: {} trusted worker certificate(s) in {}",
            list.len(),
            path.display()
        );
    } else {
        tracing::info!(
            "pleochroma-worker serve: no worker allowlist at {} yet -- every joining worker is refused until one \
             is enrolled (`cert issue-client --role worker` or `cert issue-token --role worker`)",
            path.display()
        );
    }
    Ok(auth(path))
}

/// Completes the TLS handshake for one just-accepted `stream` and checks the resulting
/// peer certificate against `auth`, returning the stream with the certificate's role.
///
/// `None` for anything short of a usable connection -- a handshake failure (wrong CA,
/// expired certificate, clock skew, a SAN that doesn't match how the peer connected: see
/// `pleochroma_net::tls`'s doc comment) or a certificate of the port's own role that isn't
/// on the allowlist -- having already logged specifically why via `peer`. A certificate
/// of the OTHER role comes back `Some` with that role, for the `HELLO` gate to refuse
/// (see the module doc comment).
///
/// The pre-protocol budget is the default [`super::HANDSHAKE_TIMEOUT`]: the worker port keeps it.
/// The viewer port calls [`accept_tls_within`] with its connection timeouts' `handshake`.
#[cfg(feature = "worker")]
pub fn accept_tls(
    stream: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    auth: &Auth,
    peer: Option<SocketAddr>,
) -> Option<(TlsStream, PeerRole)> {
    accept_tls_within(stream, config, auth, peer, super::HANDSHAKE_TIMEOUT)
}

/// [`accept_tls`] with the budget of the pre-protocol phase (the handshake and the `HELLO`
/// after it) as a parameter.
pub fn accept_tls_within(
    stream: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    auth: &Auth,
    peer: Option<SocketAddr>,
    budget: std::time::Duration,
) -> Option<(TlsStream, PeerRole)> {
    accept_tls_on(PreHelloSocket::within(stream, budget), config, auth, peer)
}

/// [`accept_tls`] over a socket that already carries its deadline (and the clock it is measured
/// on).
pub fn accept_tls_on(
    socket: PreHelloSocket,
    config: &Arc<rustls::ServerConfig>,
    auth: &Auth,
    peer: Option<SocketAddr>,
) -> Option<(TlsStream, PeerRole)> {
    let conn = match rustls::ServerConnection::new(Arc::clone(config)) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("connection {peer:?}: could not start TLS: {e}");
            return None;
        }
    };
    // The socket under the TLS stream carries ONE absolute deadline for the TLS handshake and
    // the `HELLO` that follows (`PreHelloSocket`): rustls loops over socket reads inside one
    // `read`, so a deadline checked above the stream could never cut off a peer that trickles
    // bytes. The connection handler ends the deadline by setting its own timeouts once the
    // `HELLO` is in.
    let mut tls_stream = rustls::StreamOwned::new(conn, socket);

    // Force the handshake to complete now (not lazily on first read/write) so a
    // failure is diagnosed here with the peer address in hand, rustls's own error text
    // naming the actual reason (expired, clock skew, wrong CA, no matching SAN). A timeout
    // surfaces as `WouldBlock`/`TimedOut` and is logged at `debug`: it is a routine outcome
    // of exposing a socket to the network.
    let handshake_result = tls_stream.conn.complete_io(&mut tls_stream.sock);
    if let Err(e) = handshake_result {
        if matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ) {
            tracing::debug!(
                "connection {peer:?}: TLS handshake timed out -- dropping (see \
                 serve::HANDSHAKE_TIMEOUT)"
            );
        } else {
            // Anyone who can reach the port can fail a handshake as often as they like:
            // `debug` for each, one rate-limited `warn` per minute (see `refusal_log`).
            super::pre_auth_refusals().note(peer, "TLS handshake failed", &e.to_string());
        }
        return None;
    }

    match check_auth(&tls_stream, auth) {
        Ok(role) => Some((tls_stream, role)),
        Err(msg) => {
            super::pre_auth_refusals().note(peer, "rejected", &msg);
            None
        }
    }
}

/// A server-side mutual-TLS stream over an accepted socket, which holds the pre-`HELLO` deadline
/// until the handler sets its own timeouts (see [`PreHelloSocket`]).
pub type TlsStream = rustls::StreamOwned<rustls::ServerConnection, PreHelloSocket>;

/// The authorization decision described in the module doc comment: CA-chain validity
/// (already established by the completed handshake) is necessary but not sufficient,
/// so this is where the role and the allowlist actually get checked. Returns the
/// certificate's role.
///
/// # Errors
///
/// A human-readable message (naming the offending fingerprint) if the peer presented no
/// certificate at all (should be unreachable -- the server config requires one), its
/// subject can't be parsed, or a certificate of the port's own role isn't on the
/// allowlist.
fn check_auth(stream: &TlsStream, auth: &Auth) -> Result<PeerRole, String> {
    let peer_certs = stream
        .conn
        .peer_certificates()
        .filter(|certs| !certs.is_empty())
        .ok_or_else(|| {
            "TLS handshake succeeded but the peer presented no client certificate".to_string()
        })?;
    let fingerprint = pleochroma_net::tls::fingerprint(&peer_certs[0]);
    let fingerprint_hex = pleochroma_net::tls::fingerprint_to_hex(&fingerprint);
    let role = pki::role_of_certificate(&peer_certs[0])
        .map_err(|e| format!("rejecting client certificate {fingerprint_hex}: {e}"))?;

    if role != auth.role {
        // A certificate of the OTHER port's role is answered with ROLE_REFUSED (the caller does
        // that before it takes a connection slot), but only when it is on its own role's list:
        // a certificate that is on no list is dropped here like any other unlisted one. Monitor
        // and administrator certificates on the viewer port are judged by the caller instead,
        // which has its own friendly refusals.
        return foreign_role_verdict(auth, role, &fingerprint, &fingerprint_hex).map(|()| role);
    }
    // The switch (CA chain + role are enough while it is on) or the allowlist, read afresh.
    auth.admit(&fingerprint).map(|()| role)
}

/// Whether a certificate of the other port's role (`role`, not this listener's own) may go on to
/// be answered at the `HELLO` gate.
///
/// Every role is judged here, and only when the listener knows the folder of the lists
/// ([`Auth::pki_dir`]): such a certificate must be on its own role's list (or the "accept any
/// certificate" switch must be on), else it is dropped like any unlisted certificate instead of
/// holding a connection until its `HELLO`. A list that cannot be read trusts nobody.
///
/// The one exception is a monitor or administrator certificate on the viewer port, which may
/// serve remote administration: the accept path judges it against the setting and the list
/// before it takes a slot, and answers it in plain words ([`super::handshake::refuse_unadmitted_administrator`]).
fn foreign_role_verdict(
    auth: &Auth,
    role: PeerRole,
    fingerprint: &Fingerprint,
    fingerprint_hex: &str,
) -> Result<(), String> {
    let judged_by_the_administration_gate =
        auth.role == PeerRole::Viewer && matches!(role, PeerRole::Monitor | PeerRole::Admin);
    if judged_by_the_administration_gate || auth.trust_any.is_on() {
        return Ok(());
    }
    let Some(dir) = &auth.pki_dir else {
        return Ok(());
    };
    let name = pki::role::role_name(role);
    let path = pki::role::allowlist_in(dir, role);
    match pleochroma_net::tls::Allowlist::load(&path) {
        Ok(list) if list.contains(fingerprint) => Ok(()),
        Ok(_) => Err(format!(
            "rejecting {name} certificate {fingerprint_hex} on this {} port: it is not on the {name} \
             list either ({})",
            pki::role::role_name(auth.role),
            path.display()
        )),
        Err(e) => Err(format!(
            "rejecting {name} certificate {fingerprint_hex} on this {} port: could not load the \
             {name} list {}: {e}",
            pki::role::role_name(auth.role),
            path.display()
        )),
    }
}
