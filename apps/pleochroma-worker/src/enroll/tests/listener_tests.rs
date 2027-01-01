// The accept loop of a real enrollment listener on a loopback port.

use super::real_config;
use crate::{
    blocks::thread_start::RefusingThreads,
    control::shutdown::ListenerStop,
    enroll::{EnrollShared, bind_enroll_listener, run_enroll_loop, serve_enroll_stream},
};
use std::{io::Read, time::Duration};

/// An accept thread the system refuses is an error the caller reads, and the listener does not
/// stay half-open: its port is closed again when the call returns, so nothing accepts into a
/// loop that never runs.
#[test]
fn a_refused_accept_thread_reports_the_error_and_closes_the_port() {
    let (_temp, config) = real_config("refused-accept");
    let bound = bind_enroll_listener(config).unwrap();
    let addr = bound.local_addr();
    let outcome = bound.spawn_tracked_with(&RefusingThreads::always(), ListenerStop::new());
    let message = outcome.expect_err("the refused thread is an error");
    assert!(
        message.contains("could not start the enrollment accept thread"),
        "{message}"
    );
    assert!(
        std::net::TcpStream::connect(addr).is_err(),
        "the port stays closed after the refusal"
    );
}

/// A connection thread the system refuses ends that connection: the peer sees it closed, and the
/// source's admission slots are free again (three refusals in a row on a per-source cap of two
/// leave the source admittable).
#[test]
fn a_refused_connection_thread_closes_the_stream_and_frees_the_slots() {
    let (_temp, config) = real_config("refused-connection");
    let shared = std::sync::Arc::new(EnrollShared::from_config(config));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let refusing = RefusingThreads::always();
    let mut clients = Vec::new();
    for _ in 0..3 {
        let client = std::net::TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        serve_enroll_stream(&refusing, server, &shared);
        clients.push(client);
    }
    for mut client in clients {
        client
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut byte = [0_u8; 1];
        let read = client.read(&mut byte);
        assert!(
            matches!(read, Ok(0) | Err(_)),
            "closed by the server: {read:?}"
        );
        assert!(
            !matches!(&read, Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut),
            "the stream was closed, not left open: {read:?}"
        );
    }
    let peer = Some("127.0.0.1:1".parse().unwrap());
    assert!(
        shared.pre_auth.admit(peer).is_ok(),
        "no admission slot was left held by a refused thread"
    );
}

#[test]
fn the_accept_loop_exits_when_its_stop_flag_is_set_and_woken() {
    let (_temp, config) = real_config("stop-loop");
    let bound = bind_enroll_listener(config).unwrap();
    let addr = bound.local_addr();
    let stop = ListenerStop::new();
    let exited = bound
        .spawn_tracked(stop.clone())
        .expect("the accept thread starts");

    // Accepting: a plain TCP connection is taken.
    std::net::TcpStream::connect(addr).expect("the listener must accept before the stop");

    // Stop: raises the flag and wakes the accept.
    stop.stop();

    // The thread drops its listener before it raises the latch, so once the latch is up the port
    // refuses connections (the wait is on the latch, not on a sleep).
    assert!(
        exited.wait_until(std::time::Instant::now() + Duration::from_secs(30)),
        "the listener kept accepting after the stop flag"
    );
    assert!(std::net::TcpStream::connect(addr).is_err());
}

/// An accept error on the enrollment port backs off, is logged once per kind (led by the
/// listener's name) and does not end the loop: the next good connection is served. Fails when the
/// loop is a bare `incoming()` again.
#[test]
fn the_enrollment_loop_backs_off_logs_once_per_kind_and_keeps_serving() {
    let stop = ListenerStop::new();
    crate::blocks::accept_loop::test_double::assert_loop_backs_off_logs_once_per_kind_and_keeps_serving(
        "enrollment listener",
        &|| stop.stop(),
        |source, timing, env, serve| {
            run_enroll_loop(source, &|| stop.is_stopped(), timing, env, serve);
        },
    );
}
