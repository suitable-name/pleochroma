//! The order on the viewer port: the table entry exists before the allowlist is read again, so a
//! removal in between reaches the connection.

use super::register_then_recheck;
use crate::{control::table::ConnectionTable, serve::Auth, test_support::TempDir};
use pleochroma_net::{
    messages::PeerRole,
    tls::{Allowlist, append_to_allowlist, fingerprint},
};
use rustls::pki_types::CertificateDer;
use std::{
    cell::Cell,
    io::Read,
    net::{TcpListener, TcpStream},
    time::Duration,
};

/// A connected pair of sockets: the client end and the server end.
fn socket_pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let client = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
    let (server, _) = listener.accept().expect("accept");
    (client, server)
}

/// A viewer revoked while it is being let in (the line removed, then the table swept) is
/// found by the sweep, refused by the second read and closed. Fails when the connection is
/// registered after that read (the sweep finds nothing) or when the read is dropped.
#[test]
fn a_revocation_between_the_registration_and_the_recheck_closes_and_refuses_the_viewer() {
    let dir = TempDir::new("viewer-port-revoke");
    let list = dir.join("allowlist-viewers.txt");
    let certificate = CertificateDer::from(vec![7_u8; 16]);
    let device = fingerprint(&certificate);
    append_to_allowlist(&list, &device, "laptop").expect("listed");
    let auth = Auth::new(PeerRole::Viewer, Some(list.clone()));
    auth.admit(&device).expect("the viewer starts trusted");
    let table = ConnectionTable::silent();
    let (mut client, server) = socket_pair();
    let swept = Cell::new(0);

    let registered = register_then_recheck(
        &table,
        &auth,
        (Some(&certificate), PeerRole::Viewer, true),
        None,
        server.try_clone().ok(),
        &|| {
            assert!(Allowlist::remove(&list, &device).expect("revoke the viewer"));
            swept.set(table.kill(&device));
        },
    );

    assert_eq!(swept.get(), 1, "the sweep reaches the pending viewer");
    assert!(registered.is_err(), "a revoked viewer is not served");
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read timeout");
    let mut byte = [0_u8; 1];
    assert!(
        matches!(client.read(&mut byte), Ok(0)),
        "the socket is shut"
    );
    assert_eq!(table.kill(&device), 0, "no entry stays behind");
}

/// A viewer that stays listed is let in and stays in the table, open for a later sweep.
#[test]
fn a_listed_viewer_is_admitted_and_registered() {
    let dir = TempDir::new("viewer-port-listed");
    let list = dir.join("allowlist-viewers.txt");
    let certificate = CertificateDer::from(vec![8_u8; 16]);
    let device = fingerprint(&certificate);
    append_to_allowlist(&list, &device, "tablet").expect("listed");
    let auth = Auth::new(PeerRole::Viewer, Some(list));
    let table = ConnectionTable::silent();
    let (_client, server) = socket_pair();

    let registered = register_then_recheck(
        &table,
        &auth,
        (Some(&certificate), PeerRole::Viewer, true),
        None,
        server.try_clone().ok(),
        &|| {},
    );

    assert!(matches!(registered, Ok(Some(_))), "the viewer is let in");
    assert_eq!(table.kill(&device), 1, "its entry can be swept");
}
