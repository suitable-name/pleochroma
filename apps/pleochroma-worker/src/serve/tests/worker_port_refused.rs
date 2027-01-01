//! The worker port when the system refuses its accept thread: the start is an error that names
//! the thread, and the port that was bound for it is closed again (nothing accepts into a loop
//! that never runs, and the next start may bind the same port).

use super::mtls::{issued_pki, production_transport};
use crate::{
    blocks::thread_start::RefusingThreads,
    control::table::ConnectionTable,
    coordinator::{Registry, WorkerListenerConfig, spawn_worker_listener_with},
    serve::{Auth, ConnectionLimiter, PreAuthGate},
    test_support::FAST_LIVENESS,
};
use pleochroma_net::messages::PeerRole;
use std::{
    net::{SocketAddr, TcpListener, TcpStream},
    time::Duration,
};

/// A worker port configuration over a real throwaway PKI, bound to `bind_addr`.
fn config_on(pki: &std::path::Path, bind_addr: SocketAddr) -> WorkerListenerConfig {
    let (tls_config, _viewer_auth) = production_transport(pki);
    let args = super::mtls::tls_args_over(pki);
    WorkerListenerConfig {
        bind_addr,
        tls_config,
        auth: Auth::new(PeerRole::Worker, None),
        limiter: ConnectionLimiter::new(args.max_connections),
        pre_auth: PreAuthGate::from_args(&args),
        max_connections: args.max_connections,
        registry: Registry::new(FAST_LIVENESS),
        table: ConnectionTable::silent(),
    }
}

/// A refused accept thread is `Err` naming the worker port thread, the registry has no worker,
/// and the port is free again: it can be bound anew and a connect to it is not accepted by a
/// half-started listener.
#[test]
fn a_refused_worker_accept_thread_is_an_error_and_frees_the_port() {
    let pki = issued_pki("worker-port-refused");
    // A port nobody holds: bound and released, then asked for by the configuration.
    let free = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let config = config_on(pki.path(), free);
    let registry = std::sync::Arc::clone(&config.registry);

    let outcome = spawn_worker_listener_with(&RefusingThreads::always(), config);

    let message = outcome.err().expect("the refused thread is an error");
    assert!(
        message.contains("could not start the worker port thread"),
        "{message}"
    );
    assert_eq!(registry.capacity().workers, 0, "no worker was registered");
    assert!(
        TcpStream::connect_timeout(&free, Duration::from_secs(5)).is_err(),
        "nothing listens on the port"
    );
    TcpListener::bind(free).expect("the port can be bound again");
}
