//! The VIEWER listener's accept loop.
//!
//! Per-socket tuning, the connection caps (the [`PreAuthGate`]: a per-source cap and a wider global
//! cap on connections that have not finished authenticating, then the real `--max-connections`
//! cap), the transport (mutual TLS or `--insecure-no-tls`), and one thread per connection running
//! the viewer handler. See `crate::serve`'s "Robustness" section for why the caps are acquired in
//! this order.
//!
//! The loop is [`crate::blocks::accept_loop::run_accept_loop`] (back-off on failing accepts, one log
//! line per error kind) and each connection's thread is started through
//! [`crate::blocks::accept_loop::start_connection_thread`], so a system that refuses a thread
//! refuses that one connection and the listener goes on.

use super::{
    ConnectionLimiter, ConnectionSlot, ConnectionTimeouts,
    connection::{self, report_connection_result},
    handshake,
    library::LibraryHandle,
    limiter::{SlotClass, SlotRefusal},
    pre_auth::{PreAuthGate, PreAuthSlots},
    socket::{apply_handshake_timeout_within, tune_accepted_socket},
    tls::{Transport, accept_tls_within},
};
use crate::{
    blocks::{
        accept_loop::{
            AcceptEnv, AcceptTiming, Acceptor, start_connection_thread, track_connection,
        },
        thread_start::{SystemThreads, ThreadStarter},
    },
    control::{
        shutdown::{ConnectionSet, ListenerStop},
        table::{ConnectionTable, TrackedConnection},
    },
};
use pleochroma_net::messages::{NetError, PeerRole};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    sync::Arc,
};

/// Everything the viewer listener's connection threads share, built once by [`super::start`] and
/// handed to every thread behind one `Arc`.
///
/// One argument instead of a positional parameter per setting.
pub struct ViewerListener {
    /// Mutual TLS (with the viewer [`super::tls::Auth`]) or plaintext.
    pub transport: Transport,
    /// The real `--max-connections` cap for authenticated viewer connections.
    pub limiter: ConnectionLimiter,
    /// The admission of connections that have not authenticated yet: the per-source cap
    /// (`--max-preauth-per-ip`) and the wider cap on bare connections in flight (see
    /// [`super::limiter::PRE_AUTH_HANDSHAKE_MULTIPLIER`]).
    pub pre_auth: PreAuthGate,
    /// The library database every connection opens its own read-only handle from, when
    /// it serves its first library request (see [`LibraryHandle`]). Still the anchor of the
    /// asset cache and the job directory when [`Self::library_present`] is false.
    pub db_path: PathBuf,
    /// Whether the library database could be opened at start-up. When it could not, the
    /// coordinator runs without a library: every library request is answered with a plain
    /// "no library" error ([`LibraryHandle::absent`]) and everything else works.
    pub library_present: bool,
    /// `--max-connections`, for the refusal message.
    pub max_connections: usize,
    /// Every accepted viewer socket, so shutdown can close them all at once.
    pub connections: ConnectionSet,
    /// The identified viewer connections (fingerprint, name, role) with a kill switch each,
    /// for the control API's device list and `revoke`.
    pub table: ConnectionTable,
    /// What a remote administration session acts through: the same control API the coordinator
    /// window uses (see [`crate::admin`]).
    pub core: Arc<super::ServeCore>,
    /// The time bounds every connection of this listener lives under: the pre-protocol
    /// deadline of the accept path, the idle read bound and the write bounds. Production runs
    /// on [`ConnectionTimeouts::default`].
    pub timeouts: ConnectionTimeouts,
    /// The render side of a `worker` build.
    #[cfg(feature = "worker")]
    pub render: RenderSetup,
}

/// The render side of the viewer listener (`worker` builds): the own lane (`--render`) and the
/// coordinator's joined-worker registry.
#[cfg(feature = "worker")]
pub struct RenderSetup {
    /// The joined-worker registry (`None` with `--no-workers` or `--insecure-no-tls`).
    pub registry: Option<Arc<crate::coordinator::Registry>>,
    /// Request execution over the own lane and joined workers. It also holds the own lane
    /// (`serve --render`, switchable while the coordinator runs): each connection reads the
    /// lane's threads, engines and GPU backend from it when it is accepted.
    pub coordinator: Arc<crate::coordinator::Coordinator>,
    /// The HDR asset cache: opened with `--render` or a worker port (the coordinator holds
    /// HDR jobs' maps through it), `None` otherwise (and when it cannot be opened), in which
    /// case HDR scenes are refused.
    pub assets: Option<Arc<crate::assets::AssetCache>>,
    /// The parts the own lane brings up when it is first on: the durable job service (jobs
    /// render on the own lane; with the lane never on, or its folder not openable, job requests
    /// are refused), the stream hub, the calibration and the warm-up.
    pub live: Arc<super::live_render::LiveRender>,
    /// `--payload-encoding`: how frames sent to a viewer are compressed.
    pub payload: pleochroma_net::messages::adaptive::PayloadChoice,
    /// How batched previews are served: the pipeline and the stream hub.
    pub batch: Arc<super::stream_hub::BatchSetup>,
}

/// What TLS established about a viewer: its certificate's role and the certificate
/// itself (both `None` without TLS).
type PeerAuth = (
    Option<PeerRole>,
    Option<rustls::pki_types::CertificateDer<'static>>,
);

/// The identity a viewer's jobs queue under (one active job per viewer certificate):
/// the client certificate's SHA-256 fingerprint, or -- without TLS -- the peer's IP
/// address.
#[cfg(feature = "worker")]
fn viewer_key(
    certificate: Option<&rustls::pki_types::CertificateDer<'_>>,
    peer: Option<SocketAddr>,
) -> String {
    certificate.map_or_else(
        || {
            format!(
                "address:{}",
                peer.map_or_else(|| "unknown".to_string(), |p| p.ip().to_string())
            )
        },
        |cert| {
            format!(
                "certificate:{}",
                pleochroma_net::tls::fingerprint_to_hex(&pleochroma_net::tls::fingerprint(cert))
            )
        },
    )
}

/// The library handle of one connection: lazy over the database, or the "no library" handle
/// when the coordinator started without one.
fn library_for(shared: &ViewerListener, peer: Option<SocketAddr>) -> LibraryHandle {
    if shared.library_present {
        LibraryHandle::lazy(shared.db_path.clone(), peer)
    } else {
        LibraryHandle::absent(peer)
    }
}

/// Accepts viewer connections on `listener` until `stop` is raised, one thread per
/// connection.
///
/// The flag is read between two polls of the listener and right after every accept, before
/// the new stream is looked at, so the loop returns soon after [`ListenerStop::stop`], which
/// drops `listener` and frees the port.
pub fn run_accept_loop(
    listener: &std::net::TcpListener,
    shared: &Arc<ViewerListener>,
    stop: &ListenerStop,
) {
    run_accept_loop_with(listener, shared, stop, &SystemThreads);
}

/// [`run_accept_loop`] with the thread starter of the connection threads as a parameter.
fn run_accept_loop_with<A, S>(
    listener: &A,
    shared: &Arc<ViewerListener>,
    stop: &ListenerStop,
    starter: &S,
) where
    A: Acceptor<Conn = TcpStream>,
    S: ThreadStarter,
{
    run_viewer_loop(
        listener,
        stop,
        &AcceptTiming::default(),
        &AcceptEnv::system(),
        |stream| admit_connection(stream, shared, starter),
    );
}

/// The viewer listener's loop with its timing, environment and serve step as parameters: a test
/// drives it with a failing accept source, a clock and a sleeper of its own.
fn run_viewer_loop<A: Acceptor<Conn = TcpStream>>(
    listener: &A,
    stop: &ListenerStop,
    timing: &AcceptTiming,
    env: &AcceptEnv<'_>,
    serve: impl FnMut(TcpStream),
) {
    crate::blocks::accept_loop::run_accept_loop(
        "viewer listener",
        listener,
        &|| stop.is_stopped(),
        timing,
        env,
        serve,
    );
}

/// The label a connection is named by in log lines.
fn peer_label(peer: Option<SocketAddr>) -> String {
    peer.map_or_else(|| "unknown peer".to_string(), |p| p.to_string())
}

/// Tunes one just-accepted `stream`, asks the pre-authentication gate and starts the
/// connection's thread.
fn admit_connection<S: ThreadStarter>(
    stream: TcpStream,
    shared: &Arc<ViewerListener>,
    starter: &S,
) {
    let peer = stream.peer_addr().ok();
    tune_accepted_socket(&stream, peer);
    #[cfg(test)]
    if let Some(size) = shared.timeouts.send_buffer_bytes {
        socket2::SockRef::from(&stream)
            .set_send_buffer_size(size)
            .expect("the test viewer socket has a bounded send queue");
    }
    apply_handshake_timeout_within(&stream, peer, shared.timeouts.handshake);

    // Bounds bare, not-yet-authenticated connections regardless of transport -- checked before
    // starting a thread at all. The source comes first, so one source can never take more than
    // its share of the global pre-authentication slots.
    let pre_auth = match shared.pre_auth.admit(peer) {
        Ok(slots) => slots,
        Err(refusal) => {
            super::pre_auth_refusals().note(peer, "refusing", &refusal.to_string());
            return;
        }
    };
    start_connection_handler(starter, stream, peer, pre_auth, shared);
}

/// Dispatches one admitted `stream` on the listener's transport and starts its own thread
/// running the viewer handler.
///
/// `pre_auth` is released once the peer has authenticated, so an authenticated connection
/// counts only against `--max-connections`. The real slot is taken inside the thread: for
/// `Transport::Tls` only after [`accept_tls`] succeeds (reserving it earlier would let bare TCP
/// connects hold every real slot for up to `HANDSHAKE_TIMEOUT`, locking out certificate-holding
/// viewers), for `Transport::Insecure` (no authentication step) right away. `Err(active)` goes
/// to [`connection::refuse_for_capacity`].
///
/// When the system refuses the thread, [`start_connection_thread`] drops everything the thread
/// would have owned (the socket, the registration, the pre-authentication slots): that one
/// connection is refused and the listener goes on.
fn start_connection_handler<S: ThreadStarter>(
    starter: &S,
    stream: TcpStream,
    peer: Option<SocketAddr>,
    pre_auth: PreAuthSlots,
    shared_ref: &Arc<ViewerListener>,
) {
    let shared = Arc::clone(shared_ref);
    // Held by the connection's thread for its whole life; shutdown closes the socket
    // through the set, and dropping the guard takes it out again.
    let label = peer_label(peer);
    // A connection shutdown could not close is not served: out of handles, or already closing.
    let Some(tracked) = track_connection(&shared.connections, &stream, ("viewer port", &label))
    else {
        return;
    };
    match &shared_ref.transport {
        Transport::Insecure => {
            tracing::warn!(
                "--insecure-no-tls: accepted PLAINTEXT connection from {peer:?} -- no TLS, no \
                 authentication"
            );
            start_connection_thread(starter, "serve-viewer-conn", &label, move || {
                let _tracked = tracked;
                let mut stream = stream;
                match shared.limiter.try_acquire() {
                    // `_slot` releases this connection's counted slot when the arm ends.
                    Ok(_slot) => {
                        drop(pre_auth);
                        serve_accepted(stream, peer, (None, None), &shared, &|| {});
                    }
                    Err(active) => {
                        connection::refuse_for_capacity(
                            &mut stream,
                            &shared.timeouts.standing_replies(),
                            peer,
                            active,
                            shared.max_connections,
                        );
                        drop(pre_auth);
                    }
                }
            });
        }
        Transport::Tls { config, auth, .. } => {
            let config = Arc::clone(config);
            let auth = auth.clone();
            start_connection_thread(starter, "serve-viewer-conn", &label, move || {
                let _tracked = tracked;
                serve_tls_connection(stream, (&config, &auth), peer, pre_auth, &shared);
            });
        }
    }
}

/// The thread body of one TLS viewer connection: [`accept_tls`], the role gate, the real
/// connection slot, then the administration session or the viewer handler.
fn serve_tls_connection(
    stream: TcpStream,
    (config, auth): (&Arc<rustls::ServerConfig>, &super::tls::Auth),
    peer: Option<SocketAddr>,
    pre_auth: PreAuthSlots,
    shared: &ViewerListener,
) {
    let Some((mut tls_stream, cert_role)) =
        accept_tls_within(stream, config, auth, peer, shared.timeouts.handshake)
    else {
        return; // accept_tls already logged why; `pre_auth` drops with the thread
    };
    // A viewer or worker certificate of the other port's role is refused now, without a real
    // slot (`accept_tls` has checked that it is on its own role's list).
    if cert_role != auth.role && matches!(cert_role, PeerRole::Viewer | PeerRole::Worker) {
        handshake::refuse_wrong_certificate_role(
            &mut tls_stream,
            &shared.timeouts.standing_replies(),
            peer,
            cert_role,
            auth.role,
        );
        return;
    }
    // A second handle to the socket: the table's kill switch for this connection. Made only now,
    // so a connection that has not authenticated holds no extra descriptor.
    let kill_switch = tls_stream.sock.try_clone().ok();
    // The real slot is acquired only now that accept_tls has succeeded.
    let certificate = tls_stream
        .conn
        .peer_certificates()
        .and_then(<[_]>::first)
        .map(|c| c.clone().into_owned());
    // Listed under its certificate's name and fingerprint until the thread ends;
    // revoking the device shuts the socket down through the kill switch. Only a
    // connection the role gate lets in is kept at all: a certificate of the port's
    // own role (its allowlist was checked by `accept_tls`), or a monitor or
    // administrator certificate that remote administration admits. A refused one
    // (a removed monitor) never shows as connected. Even then it is listed only once its
    // `HELLO` was accepted (the handler calls `list_now`), so a peer that connects and says
    // nothing, or whose `HELLO` is refused, is never shown.
    let admitted =
        cert_role == auth.role || administration_admits(shared, cert_role, certificate.as_ref());
    // A monitor or administrator certificate that remote administration does not admit (the
    // setting is off, or it is on no list: a removed one) is answered in plain words now,
    // before it takes a slot, is listed or waits for its `HELLO`.
    if matches!(cert_role, PeerRole::Monitor | PeerRole::Admin) && !admitted {
        handshake::refuse_unadmitted_administrator(
            &mut tls_stream,
            &shared.timeouts.standing_replies(),
            peer,
            cert_role,
            shared.core.info.remote_admin,
        );
        return;
    }
    let registered = register_then_recheck(
        &shared.table,
        auth,
        (certificate.as_ref(), cert_role, admitted),
        peer,
        kill_switch,
        &|| {},
    );
    let listed = match registered {
        Ok(listed) => listed,
        Err(reason) => {
            tracing::warn!("connection {peer:?}: {reason}");
            return;
        }
    };
    let list_now = || {
        if let Some(tracked) = &listed {
            tracked.list_now();
        }
    };
    match acquire_slot(shared, certificate.as_ref(), cert_role) {
        Ok(_slot) => {
            // Authenticated and counted against `--max-connections`: no
            // longer a pre-authentication connection.
            drop(pre_auth);
            serve_admitted(tls_stream, peer, cert_role, certificate, shared, &list_now);
        }
        Err(SlotRefusal::AtCapacity(active)) => {
            connection::refuse_for_capacity(
                &mut tls_stream,
                &shared.timeouts.standing_replies(),
                peer,
                active,
                shared.max_connections,
            );
        }
        Err(SlotRefusal::CertificateCap { held, cap }) => {
            handshake::refuse_for_certificate_cap(
                &mut tls_stream,
                &shared.timeouts.standing_replies(),
                peer,
                held,
                cap,
            );
        }
    }
}

/// Puts a connection that is let in into the table, then reads the trust of its certificate again.
///
/// The order closes the gap between the allowlist check of the TLS accept and the table: the
/// entry (pending, with its kill switch) exists before the second read, so a removal after that
/// read finds the connection and a removal before it is seen by the read. The second read also
/// catches the "accept any certificate" switch being turned off since the accept. It applies to a
/// certificate of the port's own role. `before_recheck` runs between the two steps, so a test
/// can revoke there.
///
/// `Ok(None)` for a connection that is not kept in the table (no certificate, or not let in).
///
/// # Errors
///
/// The reason the certificate is no longer trusted; its table entry is gone again then.
fn register_then_recheck(
    table: &ConnectionTable,
    auth: &super::tls::Auth,
    (certificate, cert_role, admitted): (
        Option<&rustls::pki_types::CertificateDer<'static>>,
        PeerRole,
        bool,
    ),
    peer: Option<SocketAddr>,
    kill_switch: Option<TcpStream>,
    before_recheck: &dyn Fn(),
) -> Result<Option<TrackedConnection>, String> {
    let listed = certificate.filter(|_| admitted).map(|certificate| {
        table.register_certificate_pending(certificate, cert_role, peer, kill_switch)
    });
    before_recheck();
    if cert_role == auth.role
        && let Some(certificate) = certificate
    {
        auth.admit(&pleochroma_net::tls::fingerprint(certificate))?;
    }
    Ok(listed)
}

/// Dispatches an authenticated peer while the caller holds its connection slot.
/// The session lists the connection only when it accepts the peer's HELLO.
fn serve_admitted(
    tls_stream: super::tls::TlsStream,
    peer: Option<SocketAddr>,
    cert_role: PeerRole,
    certificate: Option<rustls::pki_types::CertificateDer<'static>>,
    shared: &ViewerListener,
    list_now: &dyn Fn(),
) {
    if shared.core.info.remote_admin && matches!(cert_role, PeerRole::Monitor | PeerRole::Admin) {
        serve_admin(
            tls_stream,
            peer,
            cert_role,
            certificate.as_ref(),
            shared,
            list_now,
        );
    } else {
        serve_accepted(
            tls_stream,
            peer,
            (Some(cert_role), certificate),
            shared,
            list_now,
        );
    }
}

/// Whether remote administration admits a monitor or administrator certificate: the setting is
/// on and the certificate is on the list of its role (read afresh).
fn administration_admits(
    shared: &ViewerListener,
    cert_role: PeerRole,
    certificate: Option<&rustls::pki_types::CertificateDer<'static>>,
) -> bool {
    matches!(cert_role, PeerRole::Monitor | PeerRole::Admin)
        && shared.core.info.remote_admin
        && certificate.is_some_and(|certificate| {
            crate::admin::session::is_listed(
                &shared.core,
                cert_role,
                &pleochroma_net::tls::fingerprint(certificate),
            )
        })
}

/// The real connection slot of an authenticated TLS connection: counted under its certificate
/// (one certificate cannot take every slot) and, for an ordinary viewer, never from the slots
/// kept back for monitor and administrator sessions.
fn acquire_slot(
    shared: &ViewerListener,
    certificate: Option<&rustls::pki_types::CertificateDer<'static>>,
    cert_role: PeerRole,
) -> Result<ConnectionSlot, SlotRefusal> {
    let Some(certificate) = certificate else {
        return shared
            .limiter
            .try_acquire()
            .map_err(SlotRefusal::AtCapacity);
    };
    let class = if matches!(cert_role, PeerRole::Monitor | PeerRole::Admin) {
        SlotClass::Privileged
    } else {
        SlotClass::Ordinary
    };
    acquire_under_certificate(&shared.limiter, certificate, class)
}

/// A slot of `limiter` counted under the fingerprint of `certificate`: two connections of one
/// certificate share one cap, two certificates are counted apart.
fn acquire_under_certificate(
    limiter: &ConnectionLimiter,
    certificate: &rustls::pki_types::CertificateDer<'static>,
    class: SlotClass,
) -> Result<ConnectionSlot, SlotRefusal> {
    limiter.try_acquire_for(&pleochroma_net::tls::fingerprint(certificate), class)
}

#[cfg(test)]
mod certificate_slot_tests {
    use super::acquire_under_certificate;
    use crate::serve::limiter::{ConnectionLimiter, SlotClass, SlotRefusal};
    use rustls::pki_types::CertificateDer;

    /// The certificate is the key. Fails if the slot is counted per
    /// connection (no cap per certificate) or if all certificates share one count.
    #[test]
    fn one_certificate_is_counted_under_one_cap_and_two_certificates_apart() {
        let limiter = ConnectionLimiter::new(8);
        assert_eq!(limiter.per_certificate(), 8, "the cap of one certificate");
        let first = CertificateDer::from(vec![1_u8, 2, 3]);
        let second = CertificateDer::from(vec![4_u8, 5, 6]);
        let held: Vec<_> = (0..limiter.per_certificate() - 1)
            .map(|_| acquire_under_certificate(&limiter, &first, SlotClass::Privileged).unwrap())
            .collect();
        // The same certificate once more reaches its cap, and is refused beyond it.
        let last = acquire_under_certificate(&limiter, &first, SlotClass::Privileged).unwrap();
        assert_eq!(
            acquire_under_certificate(&limiter, &first, SlotClass::Privileged).unwrap_err(),
            SlotRefusal::CertificateCap { held: 8, cap: 8 }
        );
        drop(last);
        drop(held);
        // Another certificate has its own count: it is not refused for the first one's use.
        let one = acquire_under_certificate(&limiter, &second, SlotClass::Ordinary).unwrap();
        let two = acquire_under_certificate(&limiter, &second, SlotClass::Ordinary).unwrap();
        drop((one, two));
    }
}

/// Runs one remote administration session inside `catch_unwind`: the `HELLO` gate with the
/// administration policy, then [`crate::admin::session::run`]. `certificate` is the peer's
/// authenticated client certificate.
fn serve_admin<S>(
    stream: S,
    peer: Option<SocketAddr>,
    role: PeerRole,
    certificate: Option<&rustls::pki_types::CertificateDer<'static>>,
    shared: &ViewerListener,
    admitted: &dyn Fn(),
) where
    S: crate::admin::SessionIo + crate::blocks::deadline_stream::TimeoutWrite,
{
    guarded(peer, || {
        crate::admin::serve_connection(
            stream,
            role,
            certificate,
            peer,
            &shared.core,
            admitted,
            &shared.timeouts,
        )
    });
}

/// Runs one connection's serve body as the last backstop of its thread: a panic that got past
/// every handler of its own is caught here, logged with the peer, and the connection is dropped;
/// the thread (and with it the slots its caller holds) ends normally and the listener is not
/// touched. Returns whether the body ended without panicking.
fn guarded(peer: Option<SocketAddr>, body: impl FnOnce() -> Result<(), NetError>) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    let survived = result.is_ok();
    report_connection_result(peer, result);
    survived
}

/// Runs the viewer handler inside `catch_unwind` (`worker` builds: the render-capable
/// handler with the coordinator's `WELCOME` advertisement).
///
/// The library database is not opened here: the connection's [`LibraryHandle`] opens it
/// when (and only if) the peer sends a library request.
#[cfg(feature = "worker")]
fn serve_accepted<S>(
    stream: S,
    peer: Option<SocketAddr>,
    (cert_role, certificate): PeerAuth,
    shared: &ViewerListener,
    admitted: &dyn Fn(),
) where
    S: Read + Write + crate::stream_emit::TimeoutRead + crate::stream_emit::TimeoutWrite,
{
    let library = library_for(shared, peer);
    let render = &shared.render;
    // This thread's renders, progress and warm-up go to this coordinator's own book.
    let _book = render.live.renders().bind_thread();
    let viewer = viewer_key(certificate.as_ref(), peer);
    let preference = super::socket::payload_preference_for_choice(render.payload, peer);
    // The own lane as it is when this connection starts: a lane switched later reaches the
    // coordinator's own requests, and the next connection sees it here.
    let own = render.coordinator.own_slot().state();
    let jobs = render.live.jobs().filter(|_| own.enabled);
    let ctx = connection::ViewerContext {
        threads: own.setup.threads,
        gpu: &own.setup.gpu,
        db: &library,
        compute_mode: own.setup.compute_mode,
        encodings: &preference,
        link: Some(connection::LinkSettings {
            choice: render.payload,
            peer: viewer.clone(),
            loopback: connection::is_loopback_peer(peer),
        }),
        own_lane: own.enabled,
        registry: render.registry.as_ref(),
        cert_role,
        peer_addr: peer,
        coordinator: Some((&render.coordinator, viewer)),
        assets: render.assets.as_deref(),
        // Durable jobs render on the own lane: with it switched off they are refused.
        jobs: jobs.as_ref(),
        admitted: Some(admitted),
        batch: Some(render.batch.as_ref()),
        timeouts: shared.timeouts,
    };
    guarded(peer, || connection::handle_viewer_connection(stream, &ctx));
}

/// Library-only counterpart of the `worker` build's `serve_accepted`.
#[cfg(not(feature = "worker"))]
fn serve_accepted<S: Read + Write + connection::ClearHandshakeTimeout>(
    stream: S,
    peer: Option<SocketAddr>,
    (cert_role, _certificate): PeerAuth,
    shared: &ViewerListener,
    admitted: &dyn Fn(),
) {
    // The library-only handler has no `HELLO` hook: the connection is listed as it starts.
    admitted();
    let library = library_for(shared, peer);
    guarded(peer, || {
        connection::handle_connection(stream, &library, cert_role, peer, &shared.timeouts)
    });
}

#[cfg(test)]
mod revocation_tests;
#[cfg(test)]
mod tests;
