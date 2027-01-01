//! The connection slots of the viewer port over real mutual TLS: the per-certificate cap and the
//! slots kept back for administration, as `serve_tls_connection` and `acquire_slot` wire them.

use crate::test_support::{FAST_LIVENESS, ServerFixture, server::tls_client};
use pleochroma_net::{
    handshake::{self, UNKNOWN_BUILD_HASH},
    messages::{
        ErrorMsg, Hello, PROTOCOL_VERSION, PeerRole, Welcome, error_codes, read_message,
        write_message,
    },
};
use std::{net::SocketAddr, path::Path};

type Client = rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>;

/// Connects with the bundle in `bundle` and sends `hello`; the connection is returned with
/// whatever the coordinator answers still unread.
fn connect_with(addr: SocketAddr, bundle: &Path, hello: &Hello) -> Client {
    let mut client = tls_client(addr, bundle);
    write_message(&mut client, hello).expect("the HELLO is sent");
    client
}

/// One viewer connection that has been welcomed.
fn welcomed(addr: SocketAddr, bundle: &Path) -> Client {
    let mut client = connect_with(addr, bundle, &handshake::local_hello());
    let _welcome: Welcome = read_message(&mut client).expect("the viewer is welcomed");
    client
}

/// One certificate may hold only as many connections as one certificate may (8 here), whatever
/// room the port has (32): the ninth connection of that certificate gets the capacity code with
/// the certificate's own text, while another certificate is still welcomed. Fails when
/// `acquire_slot` takes a plain slot (the ninth is then welcomed).
#[test]
fn the_ninth_connection_of_one_certificate_is_refused_while_another_certificate_is_welcomed() {
    let fixture = ServerFixture::coordinator_with("certificate-cap", FAST_LIVENESS, |args| {
        args.max_connections = 32;
    });
    let tenant = fixture.bundle("tenant", PeerRole::Viewer);
    let other = fixture.bundle("other", PeerRole::Viewer);
    let addr = fixture.viewer_addr;

    let held: Vec<Client> = (0..8).map(|_| welcomed(addr, &tenant)).collect();
    let mut ninth = connect_with(addr, &tenant, &handshake::local_hello());
    let refusal: ErrorMsg = read_message(&mut ninth).expect("the ninth is refused");
    assert_eq!(
        refusal.code,
        error_codes::CONNECTION_LIMIT_REACHED,
        "{}",
        refusal.message
    );
    assert!(
        refusal.message.contains("this certificate already holds 8"),
        "{}",
        refusal.message
    );

    let _another = welcomed(addr, &other);
    drop(held);
}

/// Ordinary connections never take the slots kept back for administration, and a monitor or
/// administrator session may: with 8 slots, 7 viewer connections fill the ordinary ones, the next
/// viewer is refused as the port being full, and an administrator is still welcomed. Fails when
/// `acquire_slot` counts administrators as ordinary (the administrator is then refused too).
#[test]
fn an_administrator_takes_the_slot_kept_back_when_ordinary_connections_are_full() {
    let fixture = ServerFixture::coordinator_with("reserved-slot", FAST_LIVENESS, |args| {
        args.max_connections = 8;
        args.allow_remote_admin = true;
    });
    let viewer = fixture.bundle("viewer", PeerRole::Viewer);
    let admin = fixture.bundle("ops", PeerRole::Admin);
    let addr = fixture.viewer_addr;

    let held: Vec<Client> = (0..7).map(|_| welcomed(addr, &viewer)).collect();
    let mut eighth = connect_with(addr, &viewer, &handshake::local_hello());
    let refusal: ErrorMsg = read_message(&mut eighth).expect("the eighth viewer is refused");
    assert_eq!(
        refusal.code,
        error_codes::CONNECTION_LIMIT_REACHED,
        "{}",
        refusal.message
    );
    assert!(
        !refusal.message.contains("this certificate already holds"),
        "the port is full, not the certificate: {}",
        refusal.message
    );

    let hello = Hello {
        role: PeerRole::Admin,
        ..Hello::viewer(PROTOCOL_VERSION, UNKNOWN_BUILD_HASH, UNKNOWN_BUILD_HASH)
    };
    let mut operator = connect_with(addr, &admin, &hello);
    let _welcome: Welcome =
        read_message(&mut operator).expect("the administrator takes the reserved slot");
    drop(held);
}
