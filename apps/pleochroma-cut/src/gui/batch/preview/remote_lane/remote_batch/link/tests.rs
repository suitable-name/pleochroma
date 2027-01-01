//! The dial of the batch connection: it stops with the batch, and the three ends of a dial
//! that was not cancelled.

use super::*;
use crate::{
    bridge::remote::scripted_peer::{ScriptedPeer, welcome_as},
    gui::batch::remote_phases::tls_peer::TlsPeer,
    harness_support::refuse_next_thread,
};
use pleochroma_net::{messages::Backend, tls::test_pki::loopback_mtls};
use std::{
    io::{ErrorKind, Read as _},
    net::TcpListener,
    sync::{Arc, atomic::Ordering},
    thread,
};

/// The settings that reach `listener`, with certificates written into `folder`.
fn worker_at(listener: &TcpListener, folder: &std::path::Path) -> WorkerSettings {
    let _server_config = loopback_mtls(folder);
    WorkerSettings {
        address: listener.local_addr().expect("its address").to_string(),
        cert_dir: folder.to_str().expect("a UTF-8 path").to_string(),
        ..WorkerSettings::default()
    }
}

#[test]
fn a_cancel_ends_a_dial_that_hangs_in_its_handshake() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let worker = worker_at(&listener, folder.path());
    let cancel = Arc::new(AtomicBool::new(false));
    let raise = Arc::clone(&cancel);
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("the client connects");
        // Half of the handshake's limit: the backstop when the dial does not end.
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("a read timeout");
        raise.store(true, Ordering::Relaxed);
        let mut scratch = [0_u8; 1024];
        loop {
            match socket.read(&mut scratch) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(error) => {
                    return !matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock);
                }
            }
        }
    });

    assert!(connect_client(&worker, &cancel).is_err());
    assert!(
        server.join().expect("the server thread finished"),
        "the far end saw the connection closed"
    );
}

#[test]
fn a_dial_after_the_cancel_does_not_reach_the_network() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    listener.set_nonblocking(true).expect("a listener that does not wait");
    let worker = worker_at(&listener, folder.path());

    let dialled = connect_client(&worker, &AtomicBool::new(true));

    assert!(matches!(
        dialled,
        Err(RemoteError::Io(error)) if error.kind() == ErrorKind::Interrupted
    ));
    assert!(matches!(
        listener.accept(),
        Err(error) if error.kind() == ErrorKind::WouldBlock
    ));
}

#[test]
fn a_batch_client_is_built_from_what_the_server_says() {
    let cancel = AtomicBool::new(false);
    let peer = ScriptedPeer::start(
        |hello| {
            let mut welcome = welcome_as(hello, Backend::Cpu { threads: 1 }, false);
            welcome.batch_credits = 8;
            welcome
        },
        |_, _| {},
    );
    let link = connect_client(peer.worker(), &cancel)
        .unwrap_or_else(|error| panic!("a link: {error}"));
    assert!(link.takes_batches());
    assert_eq!(link.batch_credits(), 8);
    assert!(!link.streams_batches());

    let library_only = TlsPeer::start(false);
    assert!(matches!(
        connect_client(library_only.worker(), &cancel),
        Err(RemoteError::NoRenderCapacity)
    ));

    let fault = refuse_next_thread("remote-watch");
    assert!(matches!(
        connect_client(&WorkerSettings::default(), &cancel),
        Err(RemoteError::Io(_))
    ));
    assert!(fault.reached());
}
