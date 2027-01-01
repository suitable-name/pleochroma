//! The pre-`HELLO` phase of a TLS connection: the deadline under the TLS stream and the
//! refusal of a certificate of the other port's role before it takes a slot.

use super::fixtures::{connect_client, test_db};
use crate::{
    blocks::{clock::Clock, thread_start::spawn_named},
    serve::{
        PreHelloSocket, handle_connection,
        tls::{Auth, accept_tls_on},
    },
    test_support::{FAST_LIVENESS, ServerFixture, TempDir, clock::ManualClock, server::tls_client},
};
use pleochroma_net::{
    framing::FramingError,
    handshake,
    messages::{
        ClientMessage, ErrorMsg, NetError, PeerRole, StreamEvent, Welcome, error_codes,
        read_message, read_stream_event, write_message,
    },
};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener},
    sync::{Arc, mpsc},
    time::Duration,
};

/// A peer that finishes the TLS handshake and then sends the header of a large TLS
/// record and trickles its body, one byte at a time and always inside any socket timeout, is cut
/// off at the deadline of the pre-`HELLO` phase. One `read` on a TLS stream loops over socket
/// reads until a record is complete, so a deadline checked above the stream would never fire;
/// the deadline lives in the socket under it.
#[test]
fn a_tls_record_trickled_after_the_handshake_is_cut_off_at_the_pre_hello_deadline() {
    let dir = TempDir::new("pre-hello-trickle");
    let pki = dir.create_dir("pki");
    let bundle = dir.create_dir("bundle");
    crate::pki::init(&pki).expect("the CA is made");
    crate::pki::issue_server(&pki, &[], &["127.0.0.1".parse().expect("an address")])
        .expect("the server certificate is issued");
    crate::pki::issue_client(&pki, "trickler", &bundle).expect("the client is issued");

    let ca = pleochroma_net::tls::load_ca(&pki.join(crate::pki::CA_CERT_FILE)).expect("the CA");
    let server_config = pleochroma_net::tls::server_config(
        pleochroma_net::tls::load_ca(&pki.join(crate::pki::CA_CERT_FILE)).expect("the CA"),
        pleochroma_net::tls::load_certs(&pki.join(crate::pki::SERVER_CERT_FILE)).expect("certs"),
        pleochroma_net::tls::load_private_key(&pki.join(crate::pki::SERVER_KEY_FILE))
            .expect("the key"),
    )
    .expect("a server config");
    let client_config = pleochroma_net::tls::client_config(
        ca,
        pleochroma_net::tls::load_certs(&bundle.join(crate::pki::CLIENT_CERT_FILE)).expect("certs"),
        pleochroma_net::tls::load_private_key(&bundle.join(crate::pki::CLIENT_KEY_FILE))
            .expect("the key"),
    )
    .expect("a client config");
    let auth = Auth::new(
        PeerRole::Viewer,
        Some(pki.join(crate::pki::VIEWER_ALLOWLIST_FILE)),
    );

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let clock = Arc::new(ManualClock::new());
    let deadline = clock.now() + Duration::from_secs(20);
    let server_clock = Arc::clone(&clock);
    // The server says when its side of the handshake is done. A TLS 1.3 client is done first,
    // while the server still writes its session tickets: moving the clock before that would end
    // the handshake, not the trickled record.
    let (handshaken_tx, handshaken_rx) = mpsc::channel::<()>();
    let server = spawn_named("pre-hello-server", move || {
        let (stream, _) = listener.accept().expect("accept");
        let socket = PreHelloSocket::with_clock(stream, deadline, server_clock);
        let (mut tls, _role) = accept_tls_on(socket, &server_config, &auth, None)
            .expect("the handshake finishes inside the budget");
        handshaken_tx
            .send(())
            .expect("the test waits for the handshake");
        let mut byte = [0_u8; 1];
        tls.read(&mut byte)
    })
    .expect("the server thread starts");

    let mut tcp = connect_client(addr);
    let mut conn = rustls::ClientConnection::new(
        client_config,
        rustls::pki_types::ServerName::from(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)),
    )
    .expect("a client connection");
    conn.complete_io(&mut tcp)
        .expect("the client side of the handshake");
    // An application-data record header that claims 16000 bytes; the body never completes.
    tcp.write_all(&[0x17, 0x03, 0x03, 0x3e, 0x80])
        .expect("the header is sent");
    handshaken_rx
        .recv()
        .expect("the server finishes its side of the handshake");
    // The peer sends one byte per permission and says when it has sent it: no sleeps order
    // anything here. It hands its socket back instead of closing it: a close with the server's
    // session tickets unread is a reset, which could reach the server before its deadline check.
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let (sent_tx, sent_rx) = mpsc::channel::<()>();
    let trickler = spawn_named("pre-hello-trickler", move || {
        let mut tcp = tcp;
        while go_rx.recv().is_ok() {
            // A write error means the server has already ended the connection.
            let _ = tcp.write_all(&[0]);
            let _ = sent_tx.send(());
        }
        tcp
    })
    .expect("the trickler starts");
    go_tx.send(()).expect("the first byte is allowed");
    sent_rx.recv().expect("the first byte is sent");
    // The deadline passes between two bytes. Whatever the server was doing, its next socket
    // read finds no time left, even though every byte arrived inside any socket timeout.
    clock.advance(Duration::from_secs(21));
    go_tx.send(()).expect("the second byte is allowed");
    sent_rx.recv().expect("the second byte is sent");
    drop(go_tx);

    // The peer is still connected (`_peer`) while the server decides.
    let _peer = trickler.join().expect("the trickler ends");
    let outcome = server.join().expect("the server thread ends");
    let error = outcome.expect_err("the record never completes");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut, "{error}");
    // The end comes from the phase's one deadline, not from a timeout of a single read.
    assert!(error.to_string().contains("deadline exceeded"), "{error}");
}

/// The connection handler lifts the deadline once `HELLO` is in: a viewer that was welcomed
/// still gets an answer to its `PING` after the socket's clock has passed the pre-`HELLO`
/// deadline. The handler takes the timeouts over before it writes the `WELCOME`, so a client
/// that has read the `WELCOME` can move the clock. Fails when the handler leaves the deadline
/// in force: a read after the clock moved then ends `TimedOut` and no `PONG` comes.
#[test]
fn a_welcomed_connection_outlives_the_pre_hello_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let clock = Arc::new(ManualClock::new());
    let deadline = clock.now() + Duration::from_secs(20);
    let server_clock = Arc::clone(&clock);
    let server = spawn_named("pre-hello-welcomed", move || {
        let (stream, _) = listener.accept().expect("accept");
        let socket = PreHelloSocket::with_clock(stream, deadline, server_clock);
        handle_connection(socket, 1, &test_db())
    })
    .expect("the server thread starts");

    let mut client = connect_client(addr);
    write_message(&mut client, &handshake::local_hello()).expect("the HELLO is sent");
    let _welcome: Welcome = read_message(&mut client).expect("the viewer is welcomed");
    clock.advance(Duration::from_secs(21));
    write_message(&mut client, &ClientMessage::Ping { nonce: 3 }).expect("the PING is sent");

    let (event, _) = read_stream_event(&mut client).expect("the connection is still served");
    assert_eq!(event, StreamEvent::Pong { nonce: 3 });
    drop(client);
    server
        .join()
        .expect("the server thread ends")
        .expect("a closed peer ends the connection cleanly");
}

/// A running coordinator whose viewer port has room for exactly one authenticated connection, with
/// that one connection held open by an authenticated viewer.
fn coordinator_with_its_only_viewer_slot_taken(remote_admin: bool) -> (ServerFixture, impl Sized) {
    let fixture = ServerFixture::coordinator_with("pre-hello-role", FAST_LIVENESS, |args| {
        args.max_connections = 1;
        args.allow_remote_admin = remote_admin;
    });
    let viewer = fixture.bundle("holder", PeerRole::Viewer);
    let mut holder = tls_client(fixture.viewer_addr, &viewer);
    write_message(&mut holder, &handshake::local_hello()).expect("the HELLO is sent");
    let _welcome: Welcome = read_message(&mut holder).expect("the viewer is welcomed");
    (fixture, holder)
}

/// A worker certificate on the viewer port is answered with `ROLE_REFUSED` as soon as the
/// handshake is done, without waiting for a `HELLO` and without a connection slot: the only slot
/// is taken, and the answer is still the role refusal, not the capacity refusal.
#[test]
fn a_listed_worker_certificate_on_the_viewer_port_is_refused_for_its_role_before_a_slot() {
    let (fixture, _holder) = coordinator_with_its_only_viewer_slot_taken(false);
    let worker = fixture.bundle("joiner", PeerRole::Worker);
    let mut intruder = tls_client(fixture.viewer_addr, &worker);
    let refusal: ErrorMsg = read_message(&mut intruder).expect("an early refusal arrives");
    assert_eq!(
        refusal.code,
        error_codes::ROLE_REFUSED,
        "{}",
        refusal.message
    );
    assert!(
        refusal
            .message
            .contains("cannot be used on this viewer port"),
        "{}",
        refusal.message
    );
}

/// A worker certificate that is on NO list is dropped after the handshake like any
/// unlisted certificate: it gets no answer at all.
#[test]
fn a_worker_certificate_on_no_list_is_dropped_on_the_viewer_port() {
    let (fixture, _holder) = coordinator_with_its_only_viewer_slot_taken(false);
    let worker = fixture.bundle("stranger", PeerRole::Worker);
    std::fs::write(crate::pki::worker_allowlist_in(fixture.pki()), "")
        .expect("the worker list is emptied");
    let mut stranger = tls_client(fixture.viewer_addr, &worker);
    let answer: Result<ErrorMsg, _> = read_message(&mut stranger);
    assert!(
        answer.is_err(),
        "an unlisted certificate must be dropped, not answered"
    );
}

/// The same on the worker port: a listed viewer certificate is refused for its role at
/// once, without a `HELLO` and without a worker slot.
#[test]
fn a_listed_viewer_certificate_on_the_worker_port_is_refused_for_its_role_before_a_slot() {
    let fixture = ServerFixture::coordinator_with("pre-hello-worker-port", FAST_LIVENESS, |args| {
        args.max_connections = 1;
    });
    let viewer = fixture.bundle("visitor", PeerRole::Viewer);
    let worker_port = fixture
        .worker_addr
        .expect("the coordinator has a worker port");
    let mut visitor = tls_client(worker_port, &viewer);
    let refusal: ErrorMsg = read_message(&mut visitor).expect("an early refusal arrives");
    assert_eq!(
        refusal.code,
        error_codes::ROLE_REFUSED,
        "{}",
        refusal.message
    );
    assert!(
        refusal
            .message
            .contains("cannot be used on this worker port"),
        "{}",
        refusal.message
    );
}

/// The connection was ended by the server, not left waiting: an error that is no timeout.
fn assert_dropped(answer: Result<ErrorMsg, NetError>, what: &str) {
    let Err(error) = answer else {
        panic!("{what} must be dropped, not answered");
    };
    if let NetError::Framing(FramingError::Io(io)) = &error {
        assert!(
            !matches!(
                io.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
            "{what} was left waiting instead of dropped: {io}"
        );
    }
}

/// Removes every entry of `role`'s list in the coordinator's certificate folder.
fn empty_list_of(fixture: &ServerFixture, role: PeerRole) {
    std::fs::write(crate::pki::role::allowlist_in(fixture.pki(), role), "")
        .expect("the list is emptied");
}

/// A removed monitor or administrator certificate (on no list) with remote administration on is
/// answered at once on the viewer port, before a connection slot: the only slot is taken, and the
/// answer is the refusal that names the list, not the capacity refusal. Fails when the accept path
/// lets such a certificate on to the slot.
#[test]
fn a_removed_monitor_or_admin_certificate_is_refused_before_a_slot_on_the_viewer_port() {
    let (fixture, _holder) = coordinator_with_its_only_viewer_slot_taken(true);
    for (name, role) in [("wall", PeerRole::Monitor), ("ops", PeerRole::Admin)] {
        let bundle = fixture.bundle(name, role);
        empty_list_of(&fixture, role);
        let mut removed = tls_client(fixture.viewer_addr, &bundle);
        let refusal: ErrorMsg = read_message(&mut removed).expect("an early refusal arrives");
        assert_eq!(
            refusal.code,
            error_codes::ROLE_REFUSED,
            "{role:?}: {}",
            refusal.message
        );
        assert!(
            refusal.message.contains("not on the coordinator's list"),
            "{role:?}: {}",
            refusal.message
        );
    }
}

/// A listed monitor or administrator certificate with remote administration off is answered in
/// plain words before a slot as well: the only slot is taken and the answer is still the refusal
/// of the setting.
#[test]
fn a_monitor_or_admin_certificate_is_refused_before_a_slot_while_remote_administration_is_off() {
    let (fixture, _holder) = coordinator_with_its_only_viewer_slot_taken(false);
    for (name, role) in [("wall", PeerRole::Monitor), ("ops", PeerRole::Admin)] {
        let bundle = fixture.bundle(name, role);
        let mut remote = tls_client(fixture.viewer_addr, &bundle);
        let refusal: ErrorMsg = read_message(&mut remote).expect("an early refusal arrives");
        assert_eq!(
            refusal.code,
            error_codes::ROLE_REFUSED,
            "{role:?}: {}",
            refusal.message
        );
        assert!(
            refusal
                .message
                .contains("remote administration is not available"),
            "{role:?}: {}",
            refusal.message
        );
    }
}

/// The worker port serves no administration: a listed monitor or administrator certificate is
/// refused for its role at once, without a `HELLO` and without a worker slot, and one that is on
/// no list is dropped like any unlisted certificate.
#[test]
fn a_monitor_or_admin_certificate_on_the_worker_port_is_refused_when_listed_and_dropped_when_not() {
    let fixture =
        ServerFixture::coordinator_with("pre-hello-worker-admin", FAST_LIVENESS, |args| {
            args.max_connections = 1;
        });
    let worker_port = fixture
        .worker_addr
        .expect("the coordinator has a worker port");
    for (name, role) in [("wall", PeerRole::Monitor), ("ops", PeerRole::Admin)] {
        let bundle = fixture.bundle(name, role);
        let mut listed = tls_client(worker_port, &bundle);
        let refusal: ErrorMsg = read_message(&mut listed).expect("an early refusal arrives");
        assert_eq!(
            refusal.code,
            error_codes::ROLE_REFUSED,
            "{role:?}: {}",
            refusal.message
        );
        assert!(
            refusal
                .message
                .contains("cannot be used on this worker port"),
            "{role:?}: {}",
            refusal.message
        );

        empty_list_of(&fixture, role);
        let mut removed = tls_client(worker_port, &bundle);
        assert_dropped(read_message(&mut removed), "a removed administrator");
    }
}
