// One unauthenticated address cannot keep pairing unavailable for everybody. The
// per-source counting itself is `crate::serve::PreAuthGate`'s and is tested there.

use super::real_config;
use crate::enroll::{
    ENROLL_PER_PEER_SLOTS,
    connection::{ENROLL_REQUEST_TIMEOUT, arm_request_timeout, request_deadline},
};
use std::{
    io::Read,
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

#[test]
fn the_request_phase_has_a_deadline_shorter_than_the_handshake() {
    let request = ENROLL_REQUEST_TIMEOUT;
    let handshake = crate::serve::HANDSHAKE_TIMEOUT;
    assert!(request < handshake, "{request:?} against {handshake:?}");

    let now = Instant::now();
    assert_eq!(request_deadline(now), now + request);
}

#[test]
fn a_finished_handshake_shortens_the_socket_read_timeout_to_the_request_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server_side, _) = listener.accept().unwrap();
    server_side
        .set_read_timeout(Some(crate::serve::HANDSHAKE_TIMEOUT))
        .unwrap();

    arm_request_timeout(&server_side).unwrap();

    assert_eq!(
        server_side.read_timeout().unwrap(),
        Some(ENROLL_REQUEST_TIMEOUT)
    );
    drop(client);
}

/// A TLS connection to the listener at `addr`, handshake finished, that sends no request.
fn handshaked(
    addr: std::net::SocketAddr,
    config: &std::sync::Arc<rustls::ClientConfig>,
) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
    let connection = rustls::ClientConnection::new(std::sync::Arc::clone(config), name).unwrap();
    let socket = TcpStream::connect(addr).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut stream = rustls::StreamOwned::new(connection, socket);
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock).unwrap();
    }
    while stream.conn.wants_write() {
        stream.conn.write_tls(&mut stream.sock).unwrap();
    }
    // The server answers the client's last flight with its session tickets: bytes here mean it
    // has finished the handshake too and is in the request phase.
    let mut first = [0u8; 1];
    assert!(stream.sock.peek(&mut first).unwrap() > 0);
    stream
}

/// Fails when the share of an address is given back once its handshake is done, which
/// lets one address hold every post-handshake slot.
#[test]
fn handshaked_connections_of_one_address_keep_their_share_of_the_listener() {
    use crate::control::shutdown::ListenerStop;

    let (temp, config) = real_config("fair-share-handshaked");
    let ca = pleochroma_net::tls::load_certs(&temp.join(crate::pki::CA_CERT_FILE)).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(ca[0].clone()).unwrap();
    let client = std::sync::Arc::new(
        rustls::ClientConfig::builder_with_provider(pleochroma_net::tls::crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    let bound = crate::enroll::bind_enroll_listener(config).unwrap();
    let addr = bound.local_addr();
    let stop = ListenerStop::new();
    bound.spawn(stop.clone());

    let held: Vec<_> = (0..ENROLL_PER_PEER_SLOTS)
        .map(|_| handshaked(addr, &client))
        .collect();
    let mut over_share = TcpStream::connect(addr).unwrap();
    over_share
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut buffer = [0u8; 1];
    let outcome = over_share.read(&mut buffer);

    assert!(
        matches!(outcome, Ok(0) | Err(_))
            && !matches!(&outcome, Err(e) if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            )),
        "an address that holds its share after the handshake gets no more: {outcome:?}"
    );

    drop(held);
    stop.stop();
}

#[test]
fn idle_connections_of_one_address_cannot_take_every_listener_slot() {
    use crate::control::shutdown::ListenerStop;

    let (_temp, config) = real_config("fair-share");
    let bound = crate::enroll::bind_enroll_listener(config).unwrap();
    let addr = bound.local_addr();
    let stop = ListenerStop::new();
    bound.spawn(stop.clone());

    // The share of this address, taken by bare connections that never send a byte.
    let idle: Vec<TcpStream> = (0..ENROLL_PER_PEER_SLOTS)
        .map(|_| TcpStream::connect(addr).unwrap())
        .collect();
    // The next one is closed by the listener at once instead of getting a thread.
    let mut over_share = TcpStream::connect(addr).unwrap();
    over_share
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut buffer = [0u8; 1];
    let outcome = over_share.read(&mut buffer);

    assert!(
        matches!(outcome, Ok(0) | Err(_))
            && !matches!(&outcome, Err(e) if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            )),
        "the listener must close a connection beyond the share of its address: {outcome:?}"
    );

    drop(idle);
    stop.stop();
}
