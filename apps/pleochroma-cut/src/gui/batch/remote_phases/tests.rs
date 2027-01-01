//! A cancel and an expired deadline end a request in any phase, not
//! only the wait for its reply. A peer that accepts and never answers stands for a worker stuck
//! in its handshake or a send that cannot finish.

use super::*;
use std::{
    io::{ErrorKind, Read, Write},
    net::TcpListener,
};

/// A connected client socket and the peer's end, which accepts and stays silent.
fn silent_peer() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let client = TcpStream::connect(listener.local_addr().expect("an address")).expect("connects");
    let (peer, _) = listener.accept().expect("accepts");
    // The backstop of a regression: a read the watcher fails to end times out instead of hanging.
    client
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("a read timeout");
    (client, peer)
}

/// Reads one byte; `true` when the read ended because the connection was shut down.
fn read_ends_by_shutdown(client: &mut TcpStream) -> bool {
    match client.read(&mut [0u8; 1]) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => !matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock),
    }
}

/// A cancel raised while the request waits on its socket (the handshake or the reply) shuts the
/// socket down and ends the wait.
#[test]
fn a_cancel_ends_a_blocked_wait_on_the_adopted_socket() {
    let (mut client, _peer) = silent_peer();
    let cancel = AtomicBool::new(false);
    let ended = watched(
        &raised(&cancel),
        Instant::now() + Duration::from_secs(3600),
        |phases| {
            phases.adopt(&client);
            assert!(!phases.interrupted());
            cancel.store(true, Ordering::Relaxed);
            read_ends_by_shutdown(&mut client)
        },
    )
    .expect("the watcher starts");
    assert!(ended, "the watcher shut the socket down on the cancel");
}

#[test]
fn the_planner_and_the_watcher_survive_a_refused_thread() {
    use crate::harness_support::refuse_next_thread;
    use std::cell::Cell;

    let ran = Cell::new(false);
    let far = Instant::now() + Duration::from_secs(3600);
    let fault = refuse_next_thread("remote-watch");
    let error = watched(&|| false, far, |_| ran.set(true)).expect_err("the start is refused");
    assert_eq!(error.to_string(), "refused by the UI harness");
    assert!(fault.reached());
    assert!(!ran.get());

    watched(&|| false, far, |_| ran.set(true)).expect("the next watcher starts");
    assert!(ran.get());
}

/// An expired absolute deadline ends the wait the same way, with no cancel.
#[test]
fn an_expired_deadline_ends_a_blocked_wait_on_the_adopted_socket() {
    let (mut client, _peer) = silent_peer();
    let cancel = AtomicBool::new(false);
    let ended = watched(&raised(&cancel), Instant::now(), |phases| {
        phases.adopt(&client);
        assert!(phases.interrupted());
        assert!(!phases.cancelled());
        read_ends_by_shutdown(&mut client)
    })
    .expect("the watcher starts");
    assert!(ended, "the watcher shut the socket down at the deadline");
}

/// A connection that arrives after the stop (a cancel during connect) is shut down on adoption,
/// so the send that follows fails at once instead of filling the peer's buffer.
#[test]
fn a_socket_adopted_after_the_stop_fails_the_send() {
    let (mut client, _peer) = silent_peer();
    let cancel = AtomicBool::new(true);
    let sent = watched(
        &raised(&cancel),
        Instant::now() + Duration::from_secs(3600),
        |phases| {
            assert!(phases.interrupted());
            phases.adopt(&client);
            client.write_all(&vec![0u8; 4 << 20])
        },
    )
    .expect("the watcher starts");
    assert!(sent.is_err(), "the send to a shut-down socket fails");
}
