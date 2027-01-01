//! The worker port's accept path (`accept_worker`) over real mutual TLS on loopback: the order of
//! the revocation re-check, the role gate of the `HELLO` and the per-certificate connection cap.
//! Each test runs one real connection through the real function; nothing is copied from it.

use super::{WorkerListenerConfig, accept_worker_with};
use crate::{
    blocks::thread_start::spawn_named,
    control::table::ConnectionTable,
    coordinator::Registry,
    pki,
    serve::{Auth, ConnectionLimiter, PreAuthGate, SlotClass},
    test_support::{FAST_LIVENESS, TempDir, server::tls_client},
};
use pleochroma_net::{
    handshake,
    messages::{
        Backend, ErrorMsg, Hello, PeerRole, RenderCapability, Welcome, error_codes, read_message,
        write_message,
    },
    tls::{Allowlist, Fingerprint},
};
use std::{
    net::{SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::Arc,
    thread::JoinHandle,
};

/// A CA, a server certificate and one listed worker bundle.
struct Pki {
    dir: TempDir,
    bundle: PathBuf,
}

impl Pki {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        pki::init(dir.path()).expect("the CA is made");
        pki::issue_server(
            dir.path(),
            &["localhost".to_string()],
            &["127.0.0.1".parse().expect("an address")],
        )
        .expect("the server certificate is issued");
        let bundle = dir.create_dir("bundle");
        pki::issue_client_with_role(dir.path(), "joiner", &bundle, PeerRole::Worker)
            .expect("the worker bundle is issued");
        Self { dir, bundle }
    }

    fn fingerprint(&self) -> Fingerprint {
        let certs = pleochroma_net::tls::load_certs(&self.bundle.join(pki::CLIENT_CERT_FILE))
            .expect("the certificate is read");
        pleochroma_net::tls::fingerprint(&certs[0])
    }

    /// The worker port's configuration over this PKI, with a limiter of `max` connections.
    fn config(&self, max: usize) -> WorkerListenerConfig {
        let dir: &Path = self.dir.path();
        let tls_config = pleochroma_net::tls::server_config(
            pleochroma_net::tls::load_ca(&dir.join(pki::CA_CERT_FILE)).expect("the CA"),
            pleochroma_net::tls::load_certs(&dir.join(pki::SERVER_CERT_FILE)).expect("certs"),
            pleochroma_net::tls::load_private_key(&dir.join(pki::SERVER_KEY_FILE)).expect("key"),
        )
        .expect("a server config");
        WorkerListenerConfig {
            bind_addr: "127.0.0.1:0".parse().expect("an address"),
            tls_config,
            auth: Auth::new(PeerRole::Worker, Some(pki::worker_allowlist_in(dir)))
                .with_pki_dir(dir.to_path_buf()),
            limiter: ConnectionLimiter::new(max),
            pre_auth: PreAuthGate::new(4, 4),
            max_connections: max,
            registry: Registry::new(FAST_LIVENESS),
            table: ConnectionTable::silent(),
        }
    }
}

/// Runs `accept_worker_with` on the one connection the returned address takes.
fn serve_one(
    config: WorkerListenerConfig,
    before_recheck: impl Fn() + Send + 'static,
) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let server = spawn_named("worker-port-test", move || {
        let (stream, peer) = listener.accept().expect("accept");
        accept_worker_with(stream, Some(peer), &config, &before_recheck);
    })
    .expect("the server thread starts");
    (addr, server)
}

/// A worker `HELLO` that reports `backend`.
fn worker_hello(backend: Backend) -> Hello {
    Hello {
        role: PeerRole::Worker,
        capability: Some(RenderCapability {
            backend,
            max_pixels: 1_000,
            min_cadence_ms: 100,
            hdr: false,
        }),
        ..handshake::local_hello()
    }
}

/// The normal revocation order is removal from the allowlist followed by a socket sweep.
/// Closing a socket alone leaves the certificate trusted and can leave a buffered `HELLO`.
fn revoke_before_join(label: &str, sweep: bool) {
    let pki = Pki::new(label);
    let config = pki.config(1);
    let registry = Arc::clone(&config.registry);
    let generation = registry.generation();
    let limiter = config.limiter.clone();
    let table = config.table.clone();
    let pending = table.clone();
    let fingerprint = pki.fingerprint();
    let allowlist = pki::worker_allowlist_in(pki.dir.path());
    let auth = config.auth.clone();
    auth.admit(&fingerprint).expect("the worker starts trusted");
    let (addr, server) = serve_one(config, move || {
        assert!(
            Allowlist::remove(&allowlist, &fingerprint).expect("revoke worker"),
            "the certificate was still listed after TLS"
        );
        assert!(pending.is_empty(), "a pending worker is not listed");
        if sweep {
            assert_eq!(
                pending.kill(&fingerprint),
                1,
                "the sweep reaches the pending worker"
            );
        }
    });

    let mut worker = tls_client(addr, &pki.bundle);
    // The server may already have closed: the answer is what counts.
    let _ = write_message(&mut worker, &worker_hello(Backend::Cpu { threads: 2 }));
    let welcome = read_message::<_, Welcome>(&mut worker);
    server.join().expect("the server thread ends");

    assert!(
        auth.admit(&fingerprint).is_err(),
        "the hook revoked the certificate"
    );
    assert!(welcome.is_err(), "a revoked worker is not welcomed");
    assert_eq!(registry.capacity().workers, 0, "no stale worker");
    assert_eq!(registry.generation(), generation, "no transient join");
    assert_eq!(table.kill(&fingerprint), 0, "no pending socket remains");
    drop(
        limiter
            .try_acquire_for(&fingerprint, SlotClass::Worker)
            .expect("the sole slot is free"),
    );
}

/// The sweep must reach a pending connection between TLS and the second trust check.
#[test]
fn a_revocation_between_the_tls_accept_and_the_join_closes_the_worker_connection() {
    revoke_before_join("worker-port-revoke", true);
}

/// Before the sweep, only the fresh allowlist check can prevent `WELCOME` and registration.
#[test]
fn removing_the_worker_from_the_allowlist_prevents_join_even_before_the_sweep() {
    revoke_before_join("worker-port-recheck", false);
}

/// A worker that reports a coordinator's backend is refused with `ROLE_REFUSED` after its
/// `HELLO`, and never registered: its counts would otherwise be summed into what every viewer is
/// told. Fails when the check in `register_worker` goes away (the worker is welcomed instead).
#[test]
fn a_worker_that_reports_a_coordinator_backend_is_refused_and_not_registered() {
    let pki = Pki::new("worker-port-coordinator-backend");
    let config = pki.config(8);
    let registry = Arc::clone(&config.registry);
    let (addr, server) = serve_one(config, || {});

    let mut worker = tls_client(addr, &pki.bundle);
    let nested = Backend::Coordinator {
        workers: 1,
        threads: u32::MAX,
        gpus: u32::MAX,
    };
    write_message(&mut worker, &worker_hello(nested)).expect("the HELLO is sent");
    let refusal: ErrorMsg = read_message(&mut worker).expect("a refusal arrives");
    server.join().expect("the server thread ends");

    assert_eq!(
        refusal.code,
        error_codes::ROLE_REFUSED,
        "{}",
        refusal.message
    );
    assert!(
        refusal.message.contains("render workers"),
        "{}",
        refusal.message
    );
    assert_eq!(registry.capacity().workers, 0, "no worker was registered");
}

/// A certificate that already holds as many worker connections as one certificate may is refused
/// at once with the capacity code and the certificate's own text, though the port has room:
/// the cap is counted per certificate, as on the viewer port. Fails when `accept_worker` takes a
/// plain slot.
#[test]
fn a_certificate_at_its_cap_is_refused_on_the_worker_port_while_the_port_has_room() {
    let pki = Pki::new("worker-port-certificate-cap");
    let config = pki.config(32);
    let cap = config.limiter.per_certificate();
    assert!(cap < 32, "premise: the certificate cap is below the port's");
    let fingerprint = pki.fingerprint();
    let held: Vec<_> = (0..cap)
        .map(|_| {
            config
                .limiter
                .try_acquire_for(&fingerprint, SlotClass::Worker)
                .expect("the certificate is under its cap")
        })
        .collect();
    let (addr, server) = serve_one(config, || {});

    let mut worker = tls_client(addr, &pki.bundle);
    let refusal: ErrorMsg = read_message(&mut worker).expect("a refusal arrives");
    server.join().expect("the server thread ends");
    drop(held);

    assert_eq!(
        refusal.code,
        error_codes::CONNECTION_LIMIT_REACHED,
        "{}",
        refusal.message
    );
    assert!(
        refusal.message.contains("this certificate already holds"),
        "{}",
        refusal.message
    );
}
