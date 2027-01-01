//! A real coordinator's pairing listener held inside its serve step at shutdown.
//! Only the per-listener accept hook differs from an ordinary headless start.

use crate::{
    cli::{ServeArgs, Transport},
    control::shutdown::Latch,
    serve::{self, ConnectionTimeouts, Discovery, ServeHandle, SettingsSink},
    test_support::{
        FAST_LIVENESS, TempDir, WAIT,
        args::{coordinator_args, empty_library},
        connect_client, wait_for,
    },
};
use std::{
    net::{SocketAddr, TcpListener},
    sync::Arc,
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_secs(10);

/// One isolated coordinator with real TLS credentials and ephemeral ports.
fn coordinator(dir: &TempDir) -> ServeArgs {
    let pki = dir.create_dir("pki");
    crate::pki::init(&pki).expect("the CA is made");
    crate::pki::issue_server(
        &pki,
        &["localhost".to_string()],
        &["127.0.0.1".parse().expect("a literal address")],
    )
    .expect("the server certificate is issued");
    let mut args = coordinator_args(&pki, empty_library(dir, "library.sqlite"));
    args.asset_cache_dir = Some(dir.join(crate::assets::DEFAULT_DIR_NAME));
    args
}

/// Enter the real loop with a client. Drop the socket before releasing the accept thread,
/// so no TLS handshake needs to time out. The guard releases the loop even on a panic.
fn held_listener(
    args: &ServeArgs,
) -> (
    ServeHandle,
    SocketAddr,
    crate::control::shutdown::LatchGuard,
) {
    let entered = Latch::new();
    let release = Latch::new();
    let hold = {
        let entered = entered.clone();
        let release = release.clone();
        Arc::new(move || {
            entered.set();
            release.wait();
        })
    };
    let handle = serve::start_inner(
        args,
        FAST_LIVENESS,
        ConnectionTimeouts::default(),
        SettingsSink::LiveOnly,
        Discovery::Setting,
        Some(hold),
    )
    .expect("start the coordinator with pairing enabled");
    let guard = release.exit_guard();
    let addr = handle
        .current_viewer_enroll_addr()
        .expect("pairing listener");
    let client = connect_client(addr);
    assert!(
        entered.wait_until(Instant::now() + WAIT),
        "the accept thread did not reach its serve step"
    );
    drop(client);
    (handle, addr, guard)
}

/// The real shutdown must wait for the latch handed over by `LiveAccess::stop_all`. The report
/// stays cached on this handle. A fresh coordinator can use the same port after release.
#[test]
fn a_shutdown_names_an_enrollment_accept_thread_held_in_its_serve_step() {
    let dir = TempDir::new("enroll-hold-names");
    let mut args = coordinator(&dir);
    let (handle, addr, hold) = held_listener(&args);
    let report = handle.shutdown(Duration::from_millis(100));
    assert!(
        report.unfinished.contains(&"pairing listener"),
        "missing the held enrollment accept loop: {report:?}"
    );

    drop(hold);
    assert!(
        wait_for(WAIT, || TcpListener::bind(addr).is_ok()),
        "the released accept thread did not end and free its port"
    );
    assert_eq!(handle.shutdown(DEADLINE), report);
    drop(handle);

    let Transport::Tls(tls) = &mut args.transport else {
        panic!("the coordinator must use TLS");
    };
    tls.pairing.bind = Some(addr.to_string());
    let next = serve::start_headless(&args).expect("restart on the same enrollment port");
    assert_eq!(next.current_viewer_enroll_addr(), Some(addr));
    let report = next.shutdown(DEADLINE);
    assert!(report.is_clean(), "{report:?}");
}

/// Releasing the same held thread before shutdown makes the first shutdown clean.
#[test]
fn a_shutdown_is_clean_once_the_held_enrollment_accept_thread_is_released() {
    let dir = TempDir::new("enroll-hold-clean");
    let args = coordinator(&dir);
    let (handle, addr, hold) = held_listener(&args);
    drop(hold);
    let report = handle.shutdown(DEADLINE);
    assert!(report.is_clean(), "{report:?}");
    assert!(TcpListener::bind(addr).is_ok(), "the pairing port is free");
}
