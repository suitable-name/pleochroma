//! The enrollment listener presents the certificate the coordinator's swappable
//! resolver holds at the moment of the handshake, with the CA appended. `EnrollConfig::build`
//! takes that resolver, so a swap (a new network address) is seen by the next pairing and no
//! second copy of the key is loaded.

use super::super::EnrollConfig;
use crate::{
    certs::{SwappableCert, load_certified_key},
    pki,
    test_support::TempDir,
};
use pleochroma_net::messages::PeerRole;
use rustls::pki_types::{CertificateDer, ServerName};
use std::{path::Path, sync::Arc};

/// A CA and a server certificate in `dir`.
fn pki_in(dir: &Path) {
    pki::init(dir).unwrap();
    pki::issue_server(dir, &[], &["127.0.0.1".parse().unwrap()]).unwrap();
}

fn certified(dir: &Path) -> rustls::sign::CertifiedKey {
    load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .unwrap()
}

/// The chain the listener's TLS configuration presents to one real `ClientHello`: the client
/// side of a handshake only writes its hello, the server side reads it as far as the resolver.
fn presented_chain(config: &EnrollConfig) -> Vec<CertificateDer<'static>> {
    let client_config =
        rustls::ClientConfig::builder_with_provider(pleochroma_net::tls::crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_no_client_auth();
    let mut client = rustls::ClientConnection::new(
        Arc::new(client_config),
        ServerName::try_from("localhost").unwrap(),
    )
    .unwrap();
    let mut hello = Vec::new();
    client.write_tls(&mut hello).unwrap();

    let mut acceptor = rustls::server::Acceptor::default();
    acceptor.read_tls(&mut hello.as_slice()).unwrap();
    let accepted = acceptor
        .accept()
        .map_err(|(error, _)| error)
        .expect("a hello that reads")
        .expect("a whole hello");
    let key = config
        .tls_config
        .cert_resolver
        .resolve(accepted.client_hello())
        .expect("the resolver answers");
    key.cert.clone()
}

#[test]
fn the_enroll_listener_presents_the_certificate_the_swappable_resolver_holds_now() {
    let first = TempDir::new("enroll-swap-first");
    pki_in(first.path());
    let second = TempDir::new("enroll-swap-second");
    pki_in(second.path());

    let certificate = Arc::new(SwappableCert::new(certified(first.path())));
    let config = EnrollConfig::build(
        "127.0.0.1:0".parse().unwrap(),
        &first.join(pki::CA_CERT_FILE),
        Arc::clone(&certificate),
        Some(first.join(pki::VIEWER_ALLOWLIST_FILE)),
        PeerRole::Viewer,
    )
    .unwrap();
    let ca = pleochroma_net::tls::load_certs(&first.join(pki::CA_CERT_FILE)).unwrap();

    let before = presented_chain(&config);
    assert_eq!(before[0], certificate.current().cert[0]);
    assert_eq!(before.last(), ca.last(), "the CA certificate is appended");

    certificate.swap(certified(second.path()));
    let after = presented_chain(&config);
    assert_ne!(
        after[0], before[0],
        "the next handshake sees the swapped certificate"
    );
    assert_eq!(after[0], certificate.current().cert[0]);
    assert_eq!(after.last(), ca.last(), "the CA certificate stays appended");
}
