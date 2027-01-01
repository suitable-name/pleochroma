//! `--max-preauth-per-ip` reaches the pre-authentication gate of every port. Each test
//! builds one port's configuration from the `serve` arguments and reads the per-source cap the
//! port ended up with; the value is neither the default of the setting (8) nor the enrollment
//! listener's own default (2), so a port that ignores the setting fails its test.

use crate::{
    cli::{DEFAULT_MAX_PREAUTH_PER_IP, ServeArgs},
    control::{events::EventHub, table::ConnectionTable},
    serve::{
        PreAuthGate, access_glue,
        tls::{self, Transport},
        worker_side,
    },
    test_support::{
        FAST_LIVENESS, TempDir,
        server::{coordinator_args, empty_library},
    },
};
use pleochroma_net::messages::PeerRole;
use std::{net::SocketAddr, sync::Arc};

/// The value every test sets; it differs from every default in play.
const CONFIGURED: usize = 3;

/// A coordinator's `serve` arguments over a fresh CA, with the setting changed.
fn configured_args(label: &str) -> (TempDir, ServeArgs) {
    let dir = TempDir::new(label);
    let pki = dir.create_dir("pki");
    crate::pki::init(&pki).expect("the CA is made");
    crate::pki::issue_server(&pki, &[], &["127.0.0.1".parse().expect("an address")])
        .expect("the server certificate is issued");
    let db = empty_library(&dir, "library.sqlite");
    let mut args = coordinator_args(&pki, db);
    args.max_preauth_per_ip = CONFIGURED;
    (dir, args)
}

fn loopback() -> SocketAddr {
    "127.0.0.1:0".parse().expect("an address")
}

#[test]
fn the_setting_differs_from_every_default_the_tests_could_mistake_it_for() {
    assert_ne!(CONFIGURED, DEFAULT_MAX_PREAUTH_PER_IP);
    assert_ne!(CONFIGURED, 2, "the enrollment listener's own default");
}

#[test]
fn the_viewer_port_gate_takes_the_configured_per_source_cap() {
    let (_dir, args) = configured_args("pre-auth-viewer");
    assert_eq!(PreAuthGate::from_args(&args).per_source(), CONFIGURED);
}

#[test]
fn the_worker_port_config_takes_the_configured_per_source_cap() {
    let (_dir, args) = configured_args("pre-auth-worker");
    let (transport, _certificate) =
        tls::build_transport_with_cert(&args, loopback()).expect("the transport is built");
    let Transport::Tls {
        config,
        auth: viewer_auth,
        ..
    } = transport
    else {
        panic!("a coordinator over TLS");
    };
    let worker_auth = tls::worker_auth(&args, viewer_auth.trust_switch()).expect("the worker auth");
    let registry = crate::coordinator::Registry::new(FAST_LIVENESS);
    let table = ConnectionTable::new(EventHub::new());
    let worker_config = worker_side::worker_listener_config(
        &args,
        loopback(),
        (config, worker_auth),
        Arc::clone(&registry),
        table,
    );
    assert_eq!(worker_config.pre_auth.per_source(), CONFIGURED);
}

/// The enrollment listener of `role`, built from the arguments the way `serve` builds it.
fn enrollment_per_source(role: PeerRole, label: &str) -> usize {
    let (_dir, args) = configured_args(label);
    let (transport, certificate) =
        tls::build_transport_with_cert(&args, loopback()).expect("the transport is built");
    let Transport::Tls {
        auth: viewer_auth, ..
    } = transport
    else {
        panic!("a coordinator over TLS");
    };
    let auth = match role {
        PeerRole::Worker => tls::worker_auth(&args, viewer_auth.trust_switch()).expect("auth"),
        _ => viewer_auth,
    };
    let certificate = certificate.expect("a server certificate");
    let spec = access_glue::enroll_spec(&args, loopback(), &auth, &certificate)
        .expect("the certificate paths are given");
    crate::serve::live_access::enroll_config(&spec, loopback())
        .expect("the enrollment config is built")
        .pre_auth
        .per_source()
}

#[test]
fn the_viewer_enrollment_listener_takes_the_configured_per_source_cap() {
    assert_eq!(
        enrollment_per_source(PeerRole::Viewer, "pre-auth-viewer-enroll"),
        CONFIGURED
    );
}

#[test]
fn the_worker_enrollment_listener_takes_the_configured_per_source_cap() {
    assert_eq!(
        enrollment_per_source(PeerRole::Worker, "pre-auth-worker-enroll"),
        CONFIGURED
    );
}
