//! One `join` connection.
//!
//! Dial the coordinator's worker port over mutual TLS, `HELLO` as a worker, expect
//! `WELCOME.registration`, then serve the coordinator's requests with the same loop a viewer
//! connection uses (`crate::serve::serve_requests`) until the connection ends.

use super::{classify, handle::Slot};
use crate::{
    assets::AssetCache,
    cli::ComputeMode,
    enroll_client::BundleAccess,
    pki,
    serve::{self, RequestContext},
    stream_emit::{TimeoutRead, TimeoutWrite},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::{
    client::{handshake_with_hello, verify_render_peer},
    handshake,
    messages::{
        ErrorMsg, Hello, NetError, PeerRole, RenderCapability, Welcome,
        adaptive::{PayloadChoice, encodings_after_welcome},
        error_codes,
    },
};
use rustls::pki_types::ServerName;
use std::{
    fmt,
    io::{Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::Path,
    sync::Arc,
    time::Duration,
};

/// How long a joined connection may sit idle between requests before reconnecting.
///
/// The coordinator pings idle connections every 10 s and drops them after 30 s of
/// silence, so 45 s of nothing means it is gone.
pub const JOIN_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// How long one TCP connect attempt may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Where to join and with which certificate: the coordinator's worker address and a
/// ready TLS client config built from a certificate bundle.
pub struct JoinTarget {
    /// The coordinator's worker port, `host:port`.
    pub addr: String,
    server_name: ServerName<'static>,
    client_config: Arc<rustls::ClientConfig>,
}

impl JoinTarget {
    /// Loads the bundle in `cert_dir` (`ca.pem`, `client.pem`, `client.key`) for
    /// dialling `addr`. Does not check the certificate's role -- see [`bundle_role`].
    ///
    /// # Errors
    ///
    /// A human-readable message if `addr` isn't `host:port` or a bundle file can't be
    /// loaded.
    pub fn from_bundle(addr: &str, cert_dir: &Path) -> Result<Self, String> {
        let access = BundleAccess::acquire(cert_dir).map_err(|error| error.to_string())?;
        access.recover().map_err(|error| error.to_string())?;
        Self::from_recovered_bundle(&access, addr)
    }

    fn from_recovered_bundle(access: &BundleAccess<'_>, addr: &str) -> Result<Self, String> {
        let cert_dir = access.folder();
        let host = pleochroma_net::tls::host_for_server_name(addr)
            .ok_or_else(|| format!("coordinator address {addr:?} must be host:port"))?;
        let server_name = ServerName::try_from(host.to_string())
            .map_err(|e| format!("coordinator address {addr:?}: invalid host for TLS: {e}"))?;
        let ca_path = cert_dir.join(pki::CA_CERT_FILE);
        let cert_path = cert_dir.join(pki::CLIENT_CERT_FILE);
        let key_path = cert_dir.join(pki::CLIENT_KEY_FILE);
        let ca = pleochroma_net::tls::load_ca(&ca_path).map_err(|e| e.to_string())?;
        let certs = pleochroma_net::tls::load_certs(&cert_path).map_err(|e| e.to_string())?;
        let key = pleochroma_net::tls::load_private_key(&key_path).map_err(|e| e.to_string())?;
        // Verified against the coordinator's fixed certificate name when it has one, so
        // joining by a host name, an address that changed or over a VPN keeps working; a
        // certificate from before the fixed name is checked against the dialed name, as
        // before.
        let client_config = pleochroma_net::tls::client_config_fixed_name(ca, certs, key)
            .map_err(|e| format!("failed to build the TLS client config: {e}"))?;
        Ok(Self {
            addr: addr.to_string(),
            server_name,
            client_config,
        })
    }
}

/// The role of the client certificate in `cert_dir` (`crate::pki::role`).
///
/// Finishes a certificate that a crash left half in place first, so ask on a worker thread.
///
/// # Errors
///
/// A human-readable message if the certificate can't be loaded or parsed.
pub fn bundle_role(cert_dir: &Path) -> Result<pleochroma_net::messages::PeerRole, String> {
    let access = BundleAccess::acquire(cert_dir).map_err(|error| error.to_string())?;
    bundle_role_with(&access)
}

pub fn bundle_role_with(
    access: &BundleAccess<'_>,
) -> Result<pleochroma_net::messages::PeerRole, String> {
    access.recover().map_err(|error| error.to_string())?;
    let certs = pleochroma_net::tls::load_certs(&access.folder().join(pki::CLIENT_CERT_FILE))
        .map_err(|e| e.to_string())?;
    pki::role_of_certificate(&certs[0])
}

/// Publishes any freshly claimed credentials and reads one consistent set for every address.
pub(super) fn prepare_targets(
    cert_dir: &Path,
    addresses: &[&str],
    claimed: Option<&pleochroma_net::enroll::ClaimedBundle>,
) -> Result<Vec<Arc<JoinTarget>>, String> {
    let access = BundleAccess::acquire(cert_dir).map_err(|error| {
        let error = error.to_string();
        if claimed.is_some() {
            crate::enroll_client::token_spent(error)
        } else {
            error
        }
    })?;
    if let Some(bundle) = claimed {
        access
            .publish(bundle)
            .map_err(crate::enroll_client::token_spent)?;
        tracing::info!(
            "pleochroma-worker join: claimed a worker certificate into {}",
            cert_dir.display()
        );
    }
    check_worker_bundle(&access)?;
    addresses
        .iter()
        .map(|address| JoinTarget::from_recovered_bundle(&access, address).map(Arc::new))
        .collect()
}

/// Refuses a bundle whose certificate is not a WORKER certificate, with the fix.
fn check_worker_bundle(access: &BundleAccess<'_>) -> Result<(), String> {
    let cert_dir = access.folder();
    match bundle_role_with(access).map_err(|e| format!("--cert-dir {}: {e}", cert_dir.display()))? {
        PeerRole::Worker => Ok(()),
        PeerRole::Viewer => Err(format!(
            "--cert-dir {}: this is a VIEWER certificate -- `join` needs a worker certificate (`cert issue-client \
             --role worker` on the coordinator, or `join --token` with a `cert issue-token --role worker` token)",
            cert_dir.display()
        )),
        PeerRole::Monitor | PeerRole::Admin => Err(format!(
            "--cert-dir {}: this is a MONITOR or ADMIN certificate -- `join` needs a worker certificate (`cert \
             issue-client --role worker` on the coordinator, or `join --token` with a `cert issue-token --role \
             worker` token)",
            cert_dir.display()
        )),
    }
}

/// What this worker contributes: its render engine and the capability it reports.
pub struct WorkerSetup {
    /// The process's GPU backend (shared by every slot; FIFO turns).
    pub gpu: Arc<GpuBackend>,
    /// CPU tracer threads (`0` = all cores).
    pub threads: usize,
    /// `--only-gpu`/`--only-cpu`/hybrid.
    pub compute_mode: ComputeMode,
    /// The process's batch setting, shared by every slot: with a usable GPU, the stream hub the
    /// coordinator's forwarded preview batches run on.
    pub batch: Arc<serve::stream_hub::BatchSetup>,
    /// The capability at start-up ([`serve::local_render_capability`]); `hdr` exactly when
    /// [`Self::assets`] is `Some`. Every field except the backend is advertised as given
    /// here; the backend is recomputed from [`Self::gpu`] by [`Self::current_capability`]
    /// on every connection, since a lost GPU device can come back (or go away) between
    /// reconnects.
    pub capability: RenderCapability,
    /// The HDR asset cache (shared by every slot): HDR scenes are resolved
    /// through it, missing maps asked of the coordinator. `None` (it could not be
    /// opened) refuses HDR scenes -- and the `HELLO` then says `hdr: false`, so the
    /// coordinator never sends any.
    pub assets: Option<Arc<AssetCache>>,
    /// `--payload-encoding`: how the frames sent to the coordinator are compressed.
    pub payload: PayloadChoice,
}

impl WorkerSetup {
    /// The capability the next `HELLO` reports: [`Self::capability`] with its backend
    /// taken from the GPU's state right now.
    ///
    /// Gives a lost device its chance to come back first ([`GpuBackend::try_recover`],
    /// which honours the backend's own cool-down and hourly attempt budget), so a worker
    /// whose GPU recovered re-registers as `Gpu`, and one whose GPU was lost registers as
    /// `Cpu` rather than advertising an adapter it cannot use.
    #[must_use]
    pub fn current_capability(&self) -> RenderCapability {
        if !self.gpu.try_recover() {
            tracing::debug!(
                "pleochroma-worker join: the GPU is lost and not yet recoverable; advertising \
                 the CPU backend"
            );
        }
        RenderCapability {
            backend: serve::local_render_capability(&self.gpu, self.threads).backend,
            ..self.capability.clone()
        }
    }
}

/// Why a join attempt did not get as far as registering.
#[derive(Debug)]
pub enum JoinError {
    /// No TCP connection (DNS, refused, unreachable, timeout).
    Connect(String),
    /// The connection broke during the handshake: a reset, a timeout or an end of the stream.
    Lost(String),
    /// The coordinator rejected this computer's certificate (a certificate alert, in the TLS
    /// handshake or on the first read after it).
    Tls(String),
    /// This computer could not verify the coordinator's certificate (wrong CA or name).
    PeerCertificate(String),
    /// The coordinator refused the `HELLO` in place of `WELCOME` (role, build, capacity).
    Refused(ErrorMsg),
    /// The two builds do not fit: an incompatible `WELCOME` found locally, or a protocol
    /// version alert. The only cause shown with the "update both computers" advice.
    Incompatible(String),
    /// Any other handshake failure (a reply that is not `WELCOME` or `ERROR`, a bad frame).
    Handshake(String),
    /// A `WELCOME` without a registration: the peer is not a coordinator's worker port.
    NotACoordinator,
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(e) => write!(f, "could not connect: {e}"),
            Self::Lost(e) => write!(f, "connection lost during the handshake: {e}"),
            Self::Tls(e) => write!(
                f,
                "the coordinator rejected this computer's certificate: {e}"
            ),
            Self::PeerCertificate(e) => {
                write!(f, "the coordinator's certificate was not accepted: {e}")
            }
            Self::Incompatible(e) => write!(f, "incompatible builds: {e}"),
            Self::Refused(e) if e.code == error_codes::ROLE_REFUSED => write!(
                f,
                "refused by the coordinator (ROLE_REFUSED): {} -- `join` needs a WORKER certificate on the \
                 coordinator's WORKER port",
                e.message
            ),
            Self::Refused(e) => write!(
                f,
                "refused by the coordinator (code {}): {}",
                e.code, e.message
            ),
            Self::Handshake(e) => write!(f, "handshake failed: {e}"),
            Self::NotACoordinator => write!(
                f,
                "the peer answered WELCOME without a worker registration -- that is a viewer port or a plain \
                 worker, not a coordinator's worker port (default 7880)"
            ),
        }
    }
}

impl std::error::Error for JoinError {}

/// A registered session that has ended: which id the coordinator had assigned, and how
/// the request loop finished (`Ok` for a clean close by the coordinator).
#[derive(Debug)]
pub struct Session {
    /// `WELCOME.registration.worker_id`.
    pub worker_id: u32,
    /// The request loop's result.
    pub ended: Result<(), NetError>,
}

impl JoinError {
    /// The problem in plain words for the window, with what to do about it.
    #[must_use]
    pub fn plain(&self, addr: &str) -> String {
        match self {
            Self::Connect(_) => format!(
                "Can't reach the coordinator at {addr}. Check that it is running and that both computers are on the same network."
            ),
            Self::Tls(_) => "The coordinator did not accept this computer's certificate. Connect again with a new link from \"Add a render computer\" on the coordinator.".to_owned(),
            Self::Refused(e) if e.code == error_codes::ROLE_REFUSED => "The coordinator does not accept this computer as a render computer. Connect again with a new link from \"Add a render computer\" on the coordinator.".to_owned(),
            Self::Refused(e) => format!("The coordinator refused this computer: {}", e.message),
            Self::Lost(_) => format!(
                "The connection to the coordinator at {addr} was lost while joining. Check that the coordinator is running and the network is up; this computer tries again."
            ),
            Self::PeerCertificate(_) => "This computer does not trust the coordinator's certificate. Connect again with a new link from \"Add a render computer\" on the coordinator.".to_owned(),
            Self::Incompatible(e) => format!(
                "This computer and the coordinator could not agree ({e}). Update Pleochroma on both computers to the same version."
            ),
            Self::Handshake(e) => format!(
                "The coordinator at {addr} answered in a way this computer did not understand ({e}). Check that the address is the coordinator's render-computer address."
            ),
            Self::NotACoordinator => format!(
                "{addr} is not a coordinator's render-computer address. Connect again with a new link."
            ),
        }
    }
}

/// One connection's whole life: dial, register, serve until it ends.
///
/// # Errors
///
/// A [`JoinError`] if the connection never registered.
pub fn join_once(target: &JoinTarget, setup: &WorkerSetup) -> Result<Session, JoinError> {
    join_once_observed(target, setup, None)
}

/// [`join_once`], reporting to `slot` (the window's live status and the socket a stop shuts
/// down).
pub(super) fn join_once_observed(
    target: &JoinTarget,
    setup: &WorkerSetup,
    slot: Option<&Arc<Slot>>,
) -> Result<Session, JoinError> {
    let mut tls = dial(target, slot)?;
    // Recomputed per connection, not reused from start-up: see `WorkerSetup::capability`.
    // The batch credits are fixed for this connection here, like a viewer's granted credits.
    let credits = setup.batch.credits_for_new_connection();
    let hello = handshake::local_worker_hello(setup.current_capability(), credits);
    let welcome =
        handshake_with_hello(&mut tls, &hello).map_err(classify::classify_client_error)?;
    let worker_id = accept_welcome(&hello, &welcome)?;
    tracing::info!(
        "pleochroma-worker join: joined coordinator {} as worker #{worker_id} (payload encoding {:?})",
        target.addr,
        welcome.payload_encoding
    );
    if let Some(slot) = slot {
        slot.joined(&target.addr);
    }

    // No fixed timeout: the idle deadline of `IdleDeadlineStream` applies.
    let _ = tls.set_read_timeout(None);
    let _ = tls.set_write_timeout(None);
    // One adaptive link per connection to the coordinator, keyed by its address. This side
    // sent the `HELLO`, so all it knows about the coordinator's decoders is the encoding
    // `WELCOME` named: the link may use that one and `Raw`.
    let link = serve::LinkSettings {
        choice: setup.payload,
        peer: target.addr.clone(),
        loopback: serve::is_loopback_peer(tls.sock.tcp.peer_addr().ok()),
    }
    .open(&encodings_after_welcome(welcome.payload_encoding));
    // The color zones the coordinator sends ahead of a chunk belong to this connection only.
    let _zoning_guard = crate::serve::zoning::ConnectionGuard::new();
    let ended = serve::serve_requests(
        &mut tls,
        &RequestContext {
            threads: setup.threads,
            gpu: &setup.gpu,
            db: None,
            compute_mode: setup.compute_mode,
            payload_encoding: welcome.payload_encoding,
            link: Some(&link),
            own_lane: true,
            session: None,
            // The coordinator answers this worker's `NEED_ASSET`.
            assets: setup.assets.as_deref(),
            // A joined worker keeps no durable jobs; the coordinator does.
            jobs: None,
            // The coordinator lists the render this chunk belongs to; a chunk is not a viewer's.
            viewer: None,
            // The coordinator forwards preview batches here; they run on this process's
            // stream hub.
            batch: Some(setup.batch.as_ref()),
            // A joined worker's connection runs on the production bounds.
            timeouts: serve::ConnectionTimeouts::default(),
            granted_credits: credits,
            #[cfg(feature = "adaptive-sampling")]
            frames: crate::render_core::live::ConnectionFrames::default(),
        },
    );
    Ok(Session { worker_id, ended })
}

/// The join step after the handshake: the coordinator's `WELCOME` must carry a worker
/// registration (else the peer is not a coordinator's worker port) and its build must fit this
/// one. `handshake_with_hello` only re-checks build compatibility when a `WELCOME` advertises
/// render capacity, which a coordinator's worker `WELCOME` never does, so it is checked here.
/// Returns the id the coordinator assigned.
fn accept_welcome(hello: &Hello, welcome: &Welcome) -> Result<u32, JoinError> {
    let registration = welcome
        .registration
        .as_ref()
        .ok_or(JoinError::NotACoordinator)?;
    verify_render_peer(hello, welcome).map_err(classify::classify_client_error)?;
    Ok(registration.worker_id)
}

/// A TLS client stream to the coordinator.
type JoinStream = rustls::StreamOwned<rustls::ClientConnection, IdleDeadlineStream>;

/// TCP connect (first address that answers), socket tuning, the handshake deadline,
/// and the TLS handshake.
fn dial(target: &JoinTarget, slot: Option<&Arc<Slot>>) -> Result<JoinStream, JoinError> {
    let addrs: Vec<SocketAddr> = target
        .addr
        .to_socket_addrs()
        .map_err(|e| JoinError::Connect(format!("{}: {e}", target.addr)))?
        .collect();
    let mut last_error = format!("{}: no address", target.addr);
    let tcp = addrs
        .iter()
        .find_map(|addr| {
            TcpStream::connect_timeout(addr, CONNECT_TIMEOUT)
                .map_err(|e| last_error = format!("{addr}: {e}"))
                .ok()
        })
        .ok_or_else(|| JoinError::Connect(last_error.clone()))?;
    let peer = tcp.peer_addr().ok();
    serve::tune_accepted_socket(&tcp, peer);
    serve::apply_handshake_timeout(&tcp, peer);
    if let Some(slot) = slot {
        slot.attach_socket(&tcp);
    }

    let conn = rustls::ClientConnection::new(
        Arc::clone(&target.client_config),
        target.server_name.clone(),
    )
    .map_err(|e| classify::classify_tls(&e))?;
    let mut tls = rustls::StreamOwned::new(
        conn,
        IdleDeadlineStream {
            tcp: crate::serve::PreHelloSocket::new(tcp),
            idle: JOIN_IDLE_TIMEOUT,
            slot: slot.map(Arc::clone),
        },
    );
    tls.conn
        .complete_io(&mut tls.sock)
        .map_err(|e| classify::classify_io(&e))?;
    Ok(tls)
}

/// The joined connection's socket: "no read timeout" means [`JOIN_IDLE_TIMEOUT`].
///
/// So a coordinator that vanished without a FIN (and stopped pinging) is noticed while
/// this worker waits for its next request. Short timeouts the stream emitter sets while
/// streaming pass through unchanged.
pub struct IdleDeadlineStream {
    tcp: serve::PreHelloSocket,
    idle: Duration,
    /// The window's view of this connection, told about every write.
    slot: Option<Arc<Slot>>,
}

impl Read for IdleDeadlineStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.tcp.read(buf)
    }
}

/// A write whose write timeout elapsed fails with `TimedOut` on every platform
/// (`PreHelloSocket`): the TLS stream above then ends that `write` at the
/// emitter's write bound instead of reading on for up to [`JOIN_IDLE_TIMEOUT`].
impl Write for IdleDeadlineStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.tcp.write(buf)?;
        if let Some(slot) = &self.slot {
            slot.note_write(written);
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.tcp.flush()
    }
}

impl TimeoutRead for IdleDeadlineStream {
    fn set_payload_deadline(&mut self, deadline: Option<std::time::Instant>) {
        self.tcp.set_payload_deadline(deadline);
    }

    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.tcp
            .set_read_timeout(Some(duration.unwrap_or(self.idle)))
    }

    fn readiness_socket(&self) -> Option<std::net::TcpStream> {
        self.tcp.try_clone().ok()
    }
}

impl TimeoutWrite for IdleDeadlineStream {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.tcp.set_write_timeout(duration)
    }

    fn set_reply_timeout(
        &mut self,
        deadline: std::time::Instant,
        remaining: Option<Duration>,
    ) -> std::io::Result<()> {
        self.tcp.set_reply_timeout(deadline, remaining)
    }
}

#[cfg(test)]
mod tests {
    use super::{IdleDeadlineStream, JoinError, accept_welcome};
    use crate::stream_emit::TimeoutWrite;
    use pleochroma_net::messages::{
        Hello, PROTOCOL_VERSION, PayloadEncoding, Welcome, WorkerRegistration,
    };
    use std::{
        io::{self, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };

    /// The join step refuses a coordinator of another build (the check
    /// `handshake_with_hello` skips for a worker `WELCOME`), refuses a `WELCOME` without a
    /// registration, and returns the assigned id for a matching build.
    #[test]
    fn the_join_step_checks_the_build_and_the_registration_of_the_welcome() {
        // A known build (a build without an id is refused as unknown, which is not what is
        // pinned here).
        let hello = Hello::viewer(PROTOCOL_VERSION, [0x11; 8], [0x22; 8]);
        let welcome = |build_hash: [u8; 8], registration| {
            Welcome::new(
                build_hash,
                hello.source_hash,
                None,
                false,
                false,
                registration,
                PayloadEncoding::Raw,
            )
        };
        let registered = Some(WorkerRegistration { worker_id: 7 });
        assert!(matches!(
            accept_welcome(&hello, &welcome(hello.build_hash, registered)),
            Ok(7)
        ));
        let mut other = hello.build_hash;
        other[0] ^= 0xFF;
        let refused = accept_welcome(&hello, &welcome(other, registered));
        assert!(
            matches!(refused, Err(JoinError::Incompatible(_))),
            "{refused:?}"
        );
        let bare = accept_welcome(&hello, &welcome(hello.build_hash, None));
        assert!(matches!(bare, Err(JoinError::NotACoordinator)), "{bare:?}");
    }

    /// A joined worker's write to a coordinator that stopped reading ends at the write timeout
    /// with `TimedOut`, also where the platform reports `WouldBlock` (Linux): rustls would read on
    /// for up to the idle timeout after a `WouldBlock`. Fails if the kind is left as the
    /// platform's.
    #[test]
    fn a_write_to_a_coordinator_that_stopped_reading_is_timed_out() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let tcp = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
        let (_never_reads, _) = listener.accept().expect("accept");
        let mut socket = IdleDeadlineStream {
            tcp: crate::serve::PreHelloSocket::new(tcp),
            idle: super::JOIN_IDLE_TIMEOUT,
            slot: None,
        };
        socket
            .set_write_timeout(Some(Duration::from_millis(50)))
            .expect("the timeout is set");
        let chunk = vec![0_u8; 1 << 16];
        let error = loop {
            if let Err(error) = socket.write(&chunk) {
                break error;
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    }
}
