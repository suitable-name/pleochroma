//! Real mutual-TLS handshakes over real loopback sockets, against the server side exactly as
//! `serve::start` builds it ([`build_transport_with_cert`]): real throwaway CAs and certificates
//! from `crate::pki`, nothing mocked at the `rustls` layer, to catch what a mock would paper over
//! (a missing SAN, a wrong trust anchor, an allowlist that is not consulted, a verifier that lets
//! a certificate through).
//!
//! Every rejection is shown from both ends: the server's verdict of [`accept_tls`] and the way the
//! client's connection ends (a fatal alert names the reason; a close without one is a refusal
//! after the handshake). The wrong-role replies on both ports are covered end to end by
//! `pre_hello`.

use super::{final_only, fixtures::connect_client, read_stream_until_done, tiny_scene};
use crate::{
    blocks::thread_start::spawn_named,
    cli::ServeArgs,
    serve::{
        handle_connection,
        tls::{Auth, TlsStream, Transport, accept_tls, build_transport_with_cert},
    },
    test_support::TempDir,
};
use pleochroma_net::{
    handshake,
    messages::{Backend, ClientMessage, PeerRole, RenderRequest, StreamEvent, Welcome},
};
use rustls::pki_types::ServerName;
use std::{
    io::Read,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::Path,
    sync::Arc,
    thread::JoinHandle,
};

/// What the server side made of one connection.
type Accepted = Option<(TlsStream, PeerRole)>;

/// The arguments of a bare `serve` line: every default.
pub(super) fn default_serve_args() -> ServeArgs {
    let Ok(crate::cli::Command::Serve(args)) = crate::cli::parse(&["serve".to_owned()]) else {
        panic!("`serve` must parse to the serve command");
    };
    *args
}

/// `serve` over the certificates in `pki`, as the coordinator window starts it: no `--allowlist`,
/// so the viewer allowlist is the default one next to the CA.
pub(super) fn tls_args_over(pki: &Path) -> ServeArgs {
    let mut args = default_serve_args();
    args.ca = Some(pki.join(crate::pki::CA_CERT_FILE));
    args.cert = Some(pki.join(crate::pki::SERVER_CERT_FILE));
    args.key = Some(pki.join(crate::pki::SERVER_KEY_FILE));
    args
}

/// A folder with a CA and a server certificate for `localhost` and `127.0.0.1`.
pub(super) fn issued_pki(label: &str) -> TempDir {
    let pki = TempDir::new(label);
    crate::pki::init(pki.path()).unwrap();
    crate::pki::issue_server(
        pki.path(),
        &["localhost".to_string()],
        &["127.0.0.1".parse().unwrap()],
    )
    .unwrap();
    pki
}

/// The server config and the viewer [`Auth`] that `serve::start` builds from the certificates in
/// `pki` (the same call, not a copy of it).
pub(super) fn production_transport(pki: &Path) -> (Arc<rustls::ServerConfig>, Auth) {
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let (transport, _certificate) = build_transport_with_cert(&tls_args_over(pki), bind).unwrap();
    match transport {
        Transport::Tls { config, auth, .. } => (config, auth),
        Transport::Insecure => panic!("a TLS start must build a TLS transport"),
    }
}

/// Builds a client config that trusts `trust_ca_dir`'s CA and presents the client certificate
/// bundle in `bundle_dir` -- two separate directories, so a test can trust one CA while
/// presenting a certificate signed by a different one.
pub(super) fn client_config_from(
    trust_ca_dir: &Path,
    bundle_dir: &Path,
) -> Arc<rustls::ClientConfig> {
    let ca = pleochroma_net::tls::load_ca(&trust_ca_dir.join(crate::pki::CA_CERT_FILE)).unwrap();
    let certs =
        pleochroma_net::tls::load_certs(&bundle_dir.join(crate::pki::CLIENT_CERT_FILE)).unwrap();
    let key = pleochroma_net::tls::load_private_key(&bundle_dir.join(crate::pki::CLIENT_KEY_FILE))
        .unwrap();
    pleochroma_net::tls::client_config(ca, certs, key).unwrap()
}

pub(super) fn loopback_server_name() -> ServerName<'static> {
    ServerName::from(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST))
}

/// A server thread that accepts one connection and runs [`accept_tls`] on it with `config` and
/// `auth`; joins to the verdict.
fn accept_one(config: Arc<rustls::ServerConfig>, auth: Auth) -> (SocketAddr, JoinHandle<Accepted>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = spawn_named("test-mtls-server", move || {
        let (stream, _) = listener.accept().unwrap();
        accept_tls(stream, &config, &auth, None)
    })
    .expect("the server thread starts");
    (addr, server)
}

/// How the client's side of a connection ends: the error text of the first failure while the
/// handshake completes or of the first read after it (a fatal alert reads "received fatal alert:
/// ..."), or `"closed"` for an end of stream.
fn client_end(config: Arc<rustls::ClientConfig>, addr: SocketAddr) -> String {
    let mut tcp = connect_client(addr);
    let mut conn = rustls::ClientConnection::new(config, loopback_server_name()).unwrap();
    if let Err(error) = conn.complete_io(&mut tcp) {
        return error.to_string();
    }
    let mut stream = rustls::Stream::new(&mut conn, &mut tcp);
    let mut byte = [0_u8; 1];
    match stream.read(&mut byte) {
        Ok(0) => "closed".to_owned(),
        Ok(_) => "data".to_owned(),
        Err(error) => error.to_string(),
    }
}

/// Signs a client certificate whose validity window is entirely in the past, bypassing
/// `crate::pki::issue_client`'s fixed lifetime -- there is no public API for issuing a
/// deliberately expired certificate, so this test-only helper builds one directly with `rcgen`.
fn issue_expired_client_bundle(pki_dir: &Path, out: &Path) {
    let ca_issuer = crate::pki::load_ca(pki_dir).unwrap();
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "expired-client");
    params.not_before = time::OffsetDateTime::now_utc() - time::Duration::days(10);
    params.not_after = time::OffsetDateTime::now_utc() - time::Duration::days(1);
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
    let key_pair = rcgen::KeyPair::generate().unwrap();
    let cert = params.signed_by(&key_pair, &ca_issuer).unwrap();

    std::fs::create_dir_all(out).unwrap();
    let ca_pem = std::fs::read_to_string(pki_dir.join(crate::pki::CA_CERT_FILE)).unwrap();
    std::fs::write(out.join(crate::pki::CA_CERT_FILE), ca_pem).unwrap();
    std::fs::write(out.join(crate::pki::CLIENT_CERT_FILE), cert.pem()).unwrap();
    std::fs::write(
        out.join(crate::pki::CLIENT_KEY_FILE),
        key_pair.serialize_pem(),
    )
    .unwrap();
}

/// The full path: `cert init`, `issue-server`, `issue-client`, a real TLS 1.3 handshake over
/// loopback against the production transport, HELLO/WELCOME, a `RenderRequest`, and a correctly
/// sized radiance buffer back -- proving the whole stack works together, not just each piece in
/// isolation. Fails when the connection negotiates anything but TLS 1.3, or the viewer's
/// certificate is not admitted as a viewer.
#[test]
fn full_round_trip_handshake_and_render_over_loopback() {
    let pki = issued_pki("roundtrip-pki");
    let bundle = TempDir::new("roundtrip-bundle");
    crate::pki::issue_client(pki.path(), "test-client", bundle.path()).unwrap();
    let (server_config, auth) = production_transport(pki.path());
    let client_cfg = client_config_from(pki.path(), bundle.path());

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = spawn_named("test-mtls-server", move || {
        let (stream, _) = listener.accept().unwrap();
        let (tls_stream, role) = accept_tls(stream, &server_config, &auth, None)
            .expect("handshake and allowlist check should both succeed");
        assert_eq!(role, PeerRole::Viewer);
        handle_connection(tls_stream, 2, &super::test_db()).unwrap();
    })
    .expect("the server thread starts");

    let tcp = connect_client(addr);
    let conn = rustls::ClientConnection::new(client_cfg, loopback_server_name()).unwrap();
    let mut client = rustls::StreamOwned::new(conn, tcp);

    pleochroma_net::messages::write_message(&mut client, &handshake::local_hello()).unwrap();
    let welcome: Welcome = pleochroma_net::messages::read_message(&mut client).unwrap();
    assert_eq!(
        client.conn.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3),
        "the connection negotiated TLS 1.3"
    );
    assert!(matches!(
        welcome.render.as_ref().unwrap().backend,
        Backend::Cpu { .. }
    ));

    let scene = tiny_scene();
    let request = RenderRequest {
        intent: pleochroma_net::messages::RequestIntent::Batch,
        request_id: 1,
        scene: scene.clone(),
        first_sample: 0,
        samples: 3,
        stream: final_only(0),
    };
    pleochroma_net::messages::write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(request)),
    )
    .unwrap();
    let events = read_stream_until_done(&mut client);
    let (header, payload) = events
        .iter()
        .find_map(|(e, p)| match e {
            StreamEvent::Frame(h) => Some((h, p.as_ref().unwrap())),
            _ => None,
        })
        .unwrap();
    assert_eq!(header.samples, 3);
    assert_eq!(
        payload.len(),
        scene.width as usize * scene.height as usize * pleochroma_net::radiance::BYTES_PER_PIXEL
    );

    drop(client);
    server.join().unwrap();
}

/// A client certificate signed by a different CA than the server trusts is rejected by the
/// handshake itself, before the allowlist is consulted, and the peer is told with an alert.
/// Fails when the production verifier stops checking the chain.
#[test]
fn client_certificate_signed_by_a_different_ca_is_rejected() {
    let pki_a = issued_pki("diffca-a");
    let pki_b = TempDir::new("diffca-b");
    let bundle_b = TempDir::new("diffca-bundle-b");
    crate::pki::init(pki_b.path()).unwrap();
    crate::pki::issue_client(pki_b.path(), "intruder", bundle_b.path()).unwrap();
    let (server_config, auth) = production_transport(pki_a.path());
    // Trusts CA A (so it accepts the server's own certificate), but presents a client
    // certificate signed by CA B.
    let client_cfg = client_config_from(pki_a.path(), bundle_b.path());

    let (addr, server) = accept_one(server_config, auth);
    let end = client_end(client_cfg, addr);

    assert!(
        server.join().unwrap().is_none(),
        "the server must refuse a client certificate signed by a CA it doesn't trust"
    );
    assert!(end.contains("alert"), "the client was told why: {end}");
}

/// Same CA on both sides (so the handshake itself succeeds), but the client's certificate was
/// never added to the allowlist -- proves the allowlist check in `check_auth` runs after the
/// handshake, not as a substitute for it. The client sees a finished handshake and then a closed
/// connection, no alert.
#[test]
fn client_certificate_not_on_the_allowlist_is_rejected_after_a_successful_handshake() {
    let pki = issued_pki("notallowed-pki");
    let bundle = TempDir::new("notallowed-bundle");
    crate::pki::issue_client(pki.path(), "stranger", bundle.path()).unwrap();
    let (server_config, auth) = production_transport(pki.path());
    // `issue_client` already added this fingerprint to the allowlist -- overwrite it with an
    // empty one so the certificate is valid but not trusted (the list is read per connection).
    std::fs::write(crate::pki::viewer_allowlist_in(pki.path()), "").unwrap();
    let client_cfg = client_config_from(pki.path(), bundle.path());

    let (addr, server) = accept_one(server_config, auth);
    let end = client_end(client_cfg, addr);

    assert!(
        server.join().unwrap().is_none(),
        "the server must refuse a certificate that isn't on the allowlist, even though the handshake succeeded"
    );
    assert!(
        !end.contains("alert"),
        "the handshake itself was accepted, the refusal came after it: {end}"
    );
}

/// An expired client certificate is rejected during the handshake by the production config, and
/// the peer's alert names expiry specifically, not a generic "handshake failed". Fails when the
/// verifier stops checking validity dates.
#[test]
fn an_expired_client_certificate_is_rejected_and_the_alert_names_expiry() {
    let pki = issued_pki("expired-pki");
    let bundle = TempDir::new("expired-bundle");
    issue_expired_client_bundle(pki.path(), bundle.path());
    let (server_config, auth) = production_transport(pki.path());
    let client_cfg = client_config_from(pki.path(), bundle.path());

    let (addr, server) = accept_one(server_config, auth);
    let end = client_end(client_cfg, addr);

    assert!(
        server.join().unwrap().is_none(),
        "the server must reject an expired client certificate"
    );
    assert!(
        end.to_lowercase().contains("expired"),
        "expected the alert to name expiry specifically, got: {end}"
    );
}

/// A client that presents no certificate at all is rejected by the handshake: the server
/// requires client authentication. Fails when the verifier allows unauthenticated clients.
#[test]
fn a_client_without_any_certificate_is_rejected() {
    let pki = issued_pki("nocert-pki");
    let (server_config, auth) = production_transport(pki.path());
    let ca = pleochroma_net::tls::load_ca(&pki.join(crate::pki::CA_CERT_FILE)).unwrap();
    let anonymous =
        rustls::ClientConfig::builder_with_provider(pleochroma_net::tls::crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(ca)
            .with_no_client_auth();

    let (addr, server) = accept_one(server_config, auth);
    let end = client_end(Arc::new(anonymous), addr);

    assert!(
        server.join().unwrap().is_none(),
        "a connection without a client certificate must not be served"
    );
    assert!(end.contains("alert"), "the client was told why: {end}");
}

/// The server's own certificate (it carries the server-authentication purpose only) cannot be
/// used as a client certificate, although the same CA signed it. Fails when the verifier stops
/// checking the certificate's purpose.
#[test]
fn the_server_certificate_cannot_be_presented_as_a_client_certificate() {
    let pki = issued_pki("serverascli-pki");
    let (server_config, auth) = production_transport(pki.path());
    // The pki folder holds the server's certificate and key under other names than a client
    // bundle's: a bundle folder with the CA and the server files under the client names.
    let bundle = TempDir::new("serverascli-bundle");
    for (from, to) in [
        (crate::pki::CA_CERT_FILE, crate::pki::CA_CERT_FILE),
        (crate::pki::SERVER_CERT_FILE, crate::pki::CLIENT_CERT_FILE),
        (crate::pki::SERVER_KEY_FILE, crate::pki::CLIENT_KEY_FILE),
    ] {
        std::fs::copy(pki.join(from), bundle.join(to)).unwrap();
    }
    let client_cfg = client_config_from(pki.path(), bundle.path());

    let (addr, server) = accept_one(server_config, auth);
    let end = client_end(client_cfg, addr);

    assert!(
        server.join().unwrap().is_none(),
        "a server certificate must not authenticate a client"
    );
    assert!(end.contains("alert"), "the client was told why: {end}");
}

/// A client that speaks TLS 1.2 only is refused: the production config is TLS 1.3 only. Fails
/// when a second protocol version is added to the server config.
#[test]
fn a_tls_1_2_only_client_is_refused() {
    let pki = issued_pki("tls12-pki");
    let bundle = TempDir::new("tls12-bundle");
    crate::pki::issue_client(pki.path(), "old-client", bundle.path()).unwrap();
    let (server_config, auth) = production_transport(pki.path());
    let ca = pleochroma_net::tls::load_ca(&pki.join(crate::pki::CA_CERT_FILE)).unwrap();
    let certs =
        pleochroma_net::tls::load_certs(&bundle.join(crate::pki::CLIENT_CERT_FILE)).unwrap();
    let key =
        pleochroma_net::tls::load_private_key(&bundle.join(crate::pki::CLIENT_KEY_FILE)).unwrap();
    let old = rustls::ClientConfig::builder_with_provider(pleochroma_net::tls::crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .with_root_certificates(ca)
        .with_client_auth_cert(certs, key)
        .unwrap();

    let (addr, server) = accept_one(server_config, auth);
    let end = client_end(Arc::new(old), addr);

    assert!(
        server.join().unwrap().is_none(),
        "a TLS 1.2 handshake must not be served"
    );
    assert!(end.contains("alert"), "the client was told why: {end}");
}

/// A worker certificate on the viewer port's [`Auth`] comes back with its real role (the `HELLO`
/// gate then answers it `ROLE_REFUSED`, see `pre_hello`), and the reverse on a worker port's
/// [`Auth`]. A worker certificate that is on no list is dropped instead. Fails when the role of
/// the certificate stops being read, or the other role's list stops being consulted.
#[test]
fn a_certificate_of_the_other_role_is_handed_on_when_listed_and_dropped_when_not() {
    let pki = issued_pki("roles-pki");
    let worker_bundle = TempDir::new("roles-worker");
    let viewer_bundle = TempDir::new("roles-viewer");
    crate::pki::issue_client_with_role(
        pki.path(),
        "joiner",
        worker_bundle.path(),
        PeerRole::Worker,
    )
    .unwrap();
    crate::pki::issue_client(pki.path(), "visitor", viewer_bundle.path()).unwrap();
    let (server_config, viewer_auth) = production_transport(pki.path());
    let worker_auth = Auth::new(
        PeerRole::Worker,
        Some(crate::pki::worker_allowlist_in(pki.path())),
    )
    .with_pki_dir(pki.path().to_path_buf());

    // A listed worker certificate on the viewer port.
    let (addr, server) = accept_one(Arc::clone(&server_config), viewer_auth.clone());
    let mut tcp = connect_client(addr);
    let mut conn = rustls::ClientConnection::new(
        client_config_from(pki.path(), worker_bundle.path()),
        loopback_server_name(),
    )
    .unwrap();
    conn.complete_io(&mut tcp).unwrap();
    let (_stream, role) = server
        .join()
        .unwrap()
        .expect("a listed certificate is handed on");
    assert_eq!(
        role,
        PeerRole::Worker,
        "the viewer port sees a worker certificate"
    );

    // A listed viewer certificate on the worker port.
    let (addr, server) = accept_one(Arc::clone(&server_config), worker_auth);
    let mut tcp = connect_client(addr);
    let mut conn = rustls::ClientConnection::new(
        client_config_from(pki.path(), viewer_bundle.path()),
        loopback_server_name(),
    )
    .unwrap();
    conn.complete_io(&mut tcp).unwrap();
    let (_stream, role) = server
        .join()
        .unwrap()
        .expect("a listed certificate is handed on");
    assert_eq!(
        role,
        PeerRole::Viewer,
        "the worker port sees a viewer certificate"
    );

    // The worker certificate is taken off the worker list: now it is dropped on the viewer port.
    std::fs::write(crate::pki::worker_allowlist_in(pki.path()), "").unwrap();
    let (addr, server) = accept_one(server_config, viewer_auth);
    let end = client_end(client_config_from(pki.path(), worker_bundle.path()), addr);
    assert!(
        server.join().unwrap().is_none(),
        "a worker certificate on no list is dropped"
    );
    assert!(!end.contains("alert"), "dropped after the handshake: {end}");
}

/// A certificate carrying only a DNS SAN can never validate a connection made by IP address,
/// since `rustls` ignores Common Name entirely. Pinned down so nobody "fixes" the resulting
/// failure by loosening verification instead of adding the right SAN with
/// `cert issue-server --ip`.
#[test]
fn connecting_by_ip_against_a_dns_only_san_certificate_fails() {
    let pki = TempDir::new("dnsonly-pki");
    let bundle = TempDir::new("dnsonly-bundle");
    crate::pki::init(pki.path()).unwrap();
    // Deliberately only a DNS SAN -- no --ip.
    crate::pki::issue_server(pki.path(), &["worker.lan".to_string()], &[]).unwrap();
    crate::pki::issue_client(pki.path(), "test-client", bundle.path()).unwrap();
    let (server_config, auth) = production_transport(pki.path());
    let client_cfg = client_config_from(pki.path(), bundle.path());

    let (addr, server) = accept_one(server_config, auth);
    let mut tcp = connect_client(addr);
    // Connecting by IP -- the certificate only carries a DNS SAN, so the client itself must
    // refuse to validate it.
    let mut conn = rustls::ClientConnection::new(client_cfg, loopback_server_name()).unwrap();
    let err = conn.complete_io(&mut tcp).expect_err(
        "connecting by IP against a DNS-only-SAN certificate must fail, not silently succeed",
    );
    assert!(
        err.to_string()
            .to_lowercase()
            .contains("not valid for name"),
        "{err}"
    );
    drop(tcp);
    assert!(
        server.join().unwrap().is_none(),
        "the server saw no usable handshake"
    );
}
