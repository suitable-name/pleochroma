//! The worker port (default 7880, separate from the viewer port): where `pleochroma-worker join`
//! workers dial in.
//!
//! Mutual TLS with WORKER client certificates only (`crate::serve::Auth` with role `Worker`,
//! `allowlist-workers.txt`), a `HELLO` that must say `PeerRole::Worker` and carry the worker's
//! `RenderCapability`, the full build-compatibility gate, then `WELCOME.registration =
//! Some(worker_id)` and the connection moves into the [`Registry`].

use super::registry::{MAX_REPORTED_BATCH_CREDITS, Registry, WorkerInfo};
use crate::{
    blocks::{
        accept_loop::{self, AcceptEnv, AcceptTiming, Acceptor, start_connection_thread},
        thread_start::{SystemThreads, ThreadStarter},
    },
    control::{
        shutdown::{ConnectionSet, Latch, ListenerStop},
        table::{ConnectionTable, TrackedConnection},
    },
    serve::{
        self, Auth, ConnectionLimiter, ConnectionSlot, HelloCheck, SlotClass, SlotRefusal,
        TlsStream, accept_tls,
    },
};
use pleochroma_net::{
    handshake,
    messages::{
        Backend, ErrorMsg, NetError, PeerRole, RenderCapability, Welcome, WorkerRegistration,
        error_codes, negotiate,
    },
};
use std::{
    net::{SocketAddr, TcpStream},
    sync::Arc,
};

/// Everything the worker port needs, gathered by `crate::serve::start`. Cloneable, so the port
/// can be closed and opened again while the coordinator runs.
#[derive(Clone)]
pub struct WorkerListenerConfig {
    /// Where to listen (default: the viewer host, port 7880).
    pub bind_addr: SocketAddr,
    /// The same server certificate and CA as the viewer port.
    pub tls_config: Arc<rustls::ServerConfig>,
    /// Role `Worker` and the worker allowlist.
    pub auth: Auth,
    /// The worker port's own `--max-connections` cap (separate from the viewers').
    pub limiter: ConnectionLimiter,
    /// The admission of connections that have not authenticated yet (per source, then in
    /// flight altogether), held from accept until the worker's certificate is checked.
    pub pre_auth: serve::PreAuthGate,
    /// `--max-connections`, for the refusal message.
    pub max_connections: usize,
    /// Where joined workers are registered.
    pub registry: Arc<Registry>,
    /// The coordinator's table of live connections: every worker that joins is listed in it
    /// (with a kill switch) until it leaves the registry, so the status shows it online and
    /// the window can disconnect it.
    pub table: ConnectionTable,
}

/// A running worker port: where it listens and what stops it.
pub struct WorkerListener {
    /// The bound address (the real port when the configured one was `0`).
    pub addr: SocketAddr,
    /// Stops the accept loop; see [`ListenerStop`].
    pub stop: ListenerStop,
    /// Raised when the accept loop thread has ended.
    pub exited: Latch,
    /// The worker sockets still in their TLS / `HELLO` handshake. A worker that finished
    /// joining is no longer here: it lives in the [`Registry`], which closes it.
    pub connections: ConnectionSet,
}

/// Binds the worker port and accepts joining workers on a background thread, one short-lived thread
/// per connection (TLS, `HELLO`, `WELCOME`, then hand-over to the registry).
///
/// Returns the bound address with what stops the listener.
///
/// The accept loop ends when [`WorkerListener::stop`] is raised, which also frees the port.
///
/// # Errors
///
/// A human-readable message if the bind fails.
pub fn spawn_worker_listener(config: WorkerListenerConfig) -> Result<WorkerListener, String> {
    spawn_worker_listener_with(&SystemThreads, config)
}

/// [`spawn_worker_listener`] with the step that starts the accept thread given. A refused start
/// closes the bound port again before the error is returned.
///
/// # Errors
///
/// As [`spawn_worker_listener`], and a message when `starter` refuses the thread.
pub fn spawn_worker_listener_with(
    starter: &impl ThreadStarter,
    config: WorkerListenerConfig,
) -> Result<WorkerListener, String> {
    let listener = serve::bind_listener(config.bind_addr)
        .map_err(|e| format!("failed to bind the worker port {}: {e}", config.bind_addr))?;
    let bound = listener
        .local_addr()
        .map_err(|e| format!("worker port bound but local_addr() failed: {e}"))?;
    tracing::info!(
        "pleochroma-worker serve: worker port on {bound} (`pleochroma-worker join {bound}`; worker certificates only)"
    );
    let config = Arc::new(config);
    let stop = ListenerStop::new();
    let loop_stop = stop.clone();
    let exited = Latch::new();
    let exit_guard = exited.exit_guard();
    let connections = ConnectionSet::new();
    let loop_connections = connections.clone();
    starter
        .start("worker-accept", move || {
            let _exit = exit_guard;
            // The stop is read between two polls of the listener and right after every accept,
            // before the stream is looked at.
            run_worker_loop(
                &listener,
                &|| loop_stop.is_stopped(),
                &AcceptTiming::default(),
                &AcceptEnv::system(),
                |stream| {
                    let peer = stream.peer_addr().ok();
                    serve::tune_accepted_socket(&stream, peer);
                    serve::apply_handshake_timeout(&stream, peer);
                    // Caps connections that have not authenticated: the slots are taken at accept
                    // and held until the certificate is checked, independent of the post-TLS
                    // `config.limiter`.
                    let handshake_slot = match config.pre_auth.admit(peer) {
                        Ok(slots) => slots,
                        Err(refusal) => {
                            serve::pre_auth_refusals().note(
                                peer,
                                "worker port refusing",
                                &refusal.to_string(),
                            );
                            return;
                        }
                    };
                    let label = peer.map_or_else(|| "unknown".to_owned(), |peer| peer.to_string());
                    // A connection shutdown could not close is not served (no handle to track it,
                    // or the port is already shutting down): the step all ports share.
                    let Some(tracked) = accept_loop::track_connection(
                        &loop_connections,
                        &stream,
                        ("worker port", &label),
                    ) else {
                        return;
                    };
                    let config = Arc::clone(&config);
                    start_connection_thread(
                        &SystemThreads,
                        "worker-connection",
                        &label,
                        move || {
                            let _handshake_slot = handshake_slot;
                            let _tracked = tracked;
                            accept_worker(stream, peer, &config);
                        },
                    );
                },
            );
            // Closed here, before `_exit` raises the latch: whoever waits for the loop's end
            // (shutdown) may reuse or probe the port at once.
            drop(listener);
        })
        .map_err(|e| format!("could not start the worker port thread: {e}"))?;
    Ok(WorkerListener {
        addr: bound,
        stop,
        exited,
        connections,
    })
}

/// The worker port's accept loop with its stop signal, timing, environment and serve step as
/// parameters (the program passes the system environment; a test passes a failing accept source,
/// a clock and a sleeper of its own).
fn run_worker_loop<A: Acceptor<Conn = TcpStream>>(
    listener: &A,
    stop: &dyn Fn() -> bool,
    timing: &AcceptTiming,
    env: &AcceptEnv<'_>,
    serve: impl FnMut(TcpStream),
) {
    accept_loop::run_accept_loop("worker port", listener, stop, timing, env, serve);
}

/// TLS (role + allowlist), the connection cap, then [`register_worker`].
fn accept_worker(
    stream: std::net::TcpStream,
    peer: Option<SocketAddr>,
    config: &WorkerListenerConfig,
) {
    accept_worker_with(stream, peer, config, &|| {});
}

/// [`accept_worker`] with a step run right before the allowlist is read again, after the
/// connection is in the table: a test revokes the certificate there, as a revocation that arrives
/// between the TLS accept and the join does.
fn accept_worker_with(
    stream: std::net::TcpStream,
    peer: Option<SocketAddr>,
    config: &WorkerListenerConfig,
    before_recheck: &dyn Fn(),
) {
    let Some((mut tls, cert_role)) = accept_tls(stream, &config.tls_config, &config.auth, peer)
    else {
        return; // accept_tls already logged why
    };
    // A certificate of another role (on its own list: `accept_tls` dropped the others) is
    // refused now, before it takes a worker slot and before its `HELLO` is read.
    if cert_role != PeerRole::Worker {
        serve::refuse_wrong_certificate_role(
            &mut tls,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
            peer,
            cert_role,
            PeerRole::Worker,
        );
        return;
    }
    // A second handle to the socket: the table's kill switch for this connection. Made only
    // now, so a connection that has not authenticated holds no extra descriptor.
    let kill_switch = tls.sock.try_clone().ok();
    let certificate = tls
        .conn
        .peer_certificates()
        .and_then(<[_]>::first)
        .map(|c| c.clone().into_owned());
    // In the table (pending: closable, not listed) from here on, before the allowlist is
    // read again and before the handshake: a revocation that sweeps the table at any moment
    // after this line finds the connection and closes it.
    let tracked = certificate.as_ref().map(|certificate| {
        track_before_join(&config.table, certificate, cert_role, peer, kill_switch)
    });
    before_recheck();
    // The "accept any certificate" switch may have been turned off since `accept_tls` read it.
    // The connection is in the table by now, so a change after this check finds it (the
    // switch's sweep ends it); a change before it is seen here.
    if let Some(certificate) = &certificate
        && let Err(reason) = config
            .auth
            .admit(&pleochroma_net::tls::fingerprint(certificate))
    {
        tracing::warn!("worker connection {peer:?}: {reason}");
        return;
    }
    let slot = match acquire_worker_slot(&config.limiter, certificate.as_ref()) {
        Ok(slot) => slot,
        Err(SlotRefusal::AtCapacity(active)) => {
            serve::refuse_for_capacity(
                &mut tls,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                peer,
                active,
                config.max_connections,
            );
            return;
        }
        Err(SlotRefusal::CertificateCap { held, cap }) => {
            serve::refuse_for_certificate_cap(
                &mut tls,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                peer,
                held,
                cap,
            );
            return;
        }
    };
    match register_worker(tls, peer, cert_role, slot, &config.registry) {
        Ok(Some(worker_id)) => {
            let capacity = config.registry.capacity();
            tracing::info!(
                "coordinator: worker #{worker_id} joined from {peer:?} -- now {} worker connection(s), {} CPU \
                 thread(s), {} GPU(s)",
                capacity.workers,
                capacity.threads,
                capacity.gpus
            );
            // Listed in the table once it has joined (a refused connection never shows); the
            // registry's entry owns the listing: it goes when the entry does.
            if let Some(tracked) = tracked {
                tracked.list_now();
                config.registry.attach_listing(worker_id, tracked);
            }
        }
        Ok(None) => {} // refused; already logged
        Err(e) => tracing::warn!("worker connection {peer:?}: handshake failed: {e}"),
    }
}

/// The worker port's connection slot, counted under the worker's certificate so that one
/// certificate cannot take every slot (the same per-certificate cap as the viewer port). The
/// worker port keeps no slots back for administration.
fn acquire_worker_slot(
    limiter: &ConnectionLimiter,
    certificate: Option<&rustls::pki_types::CertificateDer<'static>>,
) -> Result<ConnectionSlot, SlotRefusal> {
    let Some(certificate) = certificate else {
        return limiter.try_acquire().map_err(SlotRefusal::AtCapacity);
    };
    limiter.try_acquire_for(
        &pleochroma_net::tls::fingerprint(certificate),
        SlotClass::Worker,
    )
}

/// Puts a connection that finished TLS into `table` as a pending entry: it can be killed (a
/// revocation closes it through `kill_switch`) but is neither listed nor announced until
/// [`TrackedConnection::list_now`] runs once the worker has joined.
fn track_before_join(
    table: &ConnectionTable,
    certificate: &rustls::pki_types::CertificateDer<'_>,
    cert_role: PeerRole,
    peer: Option<SocketAddr>,
    kill_switch: Option<std::net::TcpStream>,
) -> TrackedConnection {
    table.register_certificate_pending(certificate, cert_role, peer, kill_switch)
}

/// The refusal of a `HELLO` whose capability is a coordinator's own backend: a worker port serves
/// render workers, and a peer that reports `Backend::Coordinator` would set the counts every
/// viewer is told. `None` for every other backend.
fn refuse_coordinator_backend(capability: &RenderCapability) -> Option<ErrorMsg> {
    matches!(capability.backend, Backend::Coordinator { .. }).then(|| ErrorMsg {
        code: error_codes::ROLE_REFUSED,
        message: "refusing to pair: the worker port takes render workers, and a coordinator's \
                  backend is not one"
            .to_owned(),
        request_id: None,
    })
}

/// The worker port's `HELLO`/`WELCOME`: role gate (worker `HELLO` and worker
/// certificate), build compatibility, a fresh `worker_id` in `WELCOME.registration`,
/// then the connection goes into `registry`, idle. `Ok(None)` if refused (the refusal
/// was sent).
///
/// # Errors
///
/// A transport failure reading `HELLO` or writing `WELCOME`.
fn register_worker(
    mut tls: TlsStream,
    peer: Option<SocketAddr>,
    cert_role: PeerRole,
    connection_slot: ConnectionSlot,
    registry: &Registry,
) -> Result<Option<u32>, NetError> {
    let replies = serve::ConnectionTimeouts::default().standing_replies();
    let hello = match serve::read_and_check_hello(&mut tls, PeerRole::Worker, Some(cert_role))? {
        HelloCheck::Accepted(hello) => hello,
        HelloCheck::Refused(refusal) => {
            serve::send_refusal_to(&mut tls, &replies, peer, &refusal);
            return Ok(None);
        }
    };
    let local_hello = handshake::local_hello();
    if let Err(incompatible) = handshake::verify_compatible(&local_hello, &hello) {
        serve::refuse_incompatible_handshake(
            &mut tls,
            &replies,
            &local_hello,
            &hello,
            incompatible,
        );
        return Ok(None);
    }
    let Some(capability) = hello.capability.clone() else {
        // Unreachable: the role gate only accepts a worker HELLO carrying one.
        return Ok(None);
    };
    if let Some(refusal) = refuse_coordinator_backend(&capability) {
        serve::send_refusal_to(&mut tls, &replies, peer, &refusal);
        return Ok(None);
    }

    // The WORKER encodes FRAMEs on this link and the coordinator decodes them; one build
    // runs on both ends, so every encoding the worker can decode it can also encode.
    let payload_encoding = negotiate(serve::payload_preference_for(peer), &hello.accept_encodings);
    // The certificate's `worker:<label>` -- the stable identity `--pin-interactive-worker`
    // names (the TLS layer already checked the role and the allowlist).
    let label = tls
        .conn
        .peer_certificates()
        .and_then(<[_]>::first)
        .and_then(|der| crate::pki::worker_label_of_certificate(der.as_ref()));
    // The certificate's fingerprint: the identity of the computer (two can share a label).
    let fingerprint = tls
        .conn
        .peer_certificates()
        .and_then(<[_]>::first)
        .map(pleochroma_net::tls::fingerprint);
    let worker_id = registry.allocate_id();
    // A worker connection is not a viewer: nothing to advertise to it (`Welcome::new` sets
    // the zoning bit false). The coordinator still sends zones ahead of a zoned chunk: the
    // worker runs the same protocol version and release, so it reads them.
    let welcome = Welcome::new(
        local_hello.build_hash,
        local_hello.source_hash,
        None,
        false,
        false,
        Some(WorkerRegistration { worker_id }),
        payload_encoding,
    );
    replies.message(&mut tls, "worker WELCOME", &welcome)?;
    // The registry (liveness, request execution) sets its own deadlines from here on.
    let _ = tls.sock.set_read_timeout(None);
    let _ = tls.sock.set_write_timeout(None);

    registry.insert(
        WorkerInfo {
            worker_id,
            capability,
            peer,
            label,
            fingerprint,
            payload_encoding,
            source_differs: handshake::source_hashes_differ(&local_hello, &hello),
            batch_credits: hello.batch_credits.min(MAX_REPORTED_BATCH_CREDITS),
        },
        Box::new(tls),
        Some(connection_slot),
    );
    Ok(Some(worker_id))
}

#[cfg(test)]
mod worker_port_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn capability(backend: Backend) -> RenderCapability {
        RenderCapability {
            backend,
            max_pixels: 1_000,
            min_cadence_ms: 100,
            hdr: false,
        }
    }

    /// A connection is in the table, closable, as soon as it is tracked after TLS, before
    /// any handshake: a revocation sweep that runs then (between the TLS accept and the join)
    /// closes its socket, while it stays unlisted until `list_now`. Fails if the worker port
    /// registers the connection only after the join (the sweep would find nothing).
    #[test]
    fn a_revocation_between_tls_and_join_closes_the_tracked_connection() {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let _client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        let table = ConnectionTable::silent();
        let der = rustls::pki_types::CertificateDer::from(vec![7_u8; 8]);
        let fingerprint = pleochroma_net::tls::fingerprint(&der);

        let tracked = track_before_join(
            &table,
            &der,
            PeerRole::Worker,
            None,
            server.try_clone().ok(),
        );
        assert!(table.list().is_empty(), "not listed before the join");

        // The revocation: it reaches the pending entry and closes the socket at once.
        assert_eq!(
            table.kill(&fingerprint),
            1,
            "the sweep finds the connection"
        );
        let mut byte = [0_u8; 1];
        let outcome = server.read(&mut byte);
        assert!(matches!(outcome, Ok(0) | Err(_)), "{outcome:?}");

        tracked.list_now();
        assert_eq!(table.list().len(), 1, "listed once it has joined");
    }

    /// An accept error on the worker port backs off, is logged once per kind (led by the port's
    /// name) and does not end the loop: the next good connection is served. Fails when the loop
    /// is a bare `incoming()` again.
    #[test]
    fn the_worker_loop_backs_off_logs_once_per_kind_and_keeps_serving() {
        let stop = ListenerStop::new();
        crate::blocks::accept_loop::test_double::assert_loop_backs_off_logs_once_per_kind_and_keeps_serving(
            "worker port",
            &|| stop.stop(),
            |source, timing, env, serve| {
                run_worker_loop(source, &|| stop.is_stopped(), timing, env, serve);
            },
        );
    }

    /// A peer on the worker port may not report a coordinator's backend; a CPU or GPU
    /// worker is not refused.
    #[test]
    fn a_worker_may_not_report_a_coordinator_backend() {
        let nested = capability(Backend::Coordinator {
            workers: 1,
            threads: u32::MAX,
            gpus: u32::MAX,
        });
        let refusal =
            refuse_coordinator_backend(&nested).expect("a coordinator backend is refused");
        assert_eq!(refusal.code, error_codes::ROLE_REFUSED);
        assert!(refuse_coordinator_backend(&capability(Backend::Cpu { threads: 4 })).is_none());
        assert!(
            refuse_coordinator_backend(&capability(Backend::Gpu {
                adapter: "test".to_string()
            }))
            .is_none()
        );
    }
}
