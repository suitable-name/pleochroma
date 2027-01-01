use super::peer_label;
use crate::{
    blocks::{accept_loop::start_connection_thread, thread_start::RefusingThreads},
    serve::pre_auth::PreAuthGate,
};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};

fn peer() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), 40_000)
}

/// A connected pair: (server side, client side).
fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let client = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
    let (server, _) = listener.accept().expect("accept");
    (server, client)
}

/// A refused thread start drops what the thread would have owned, so the
/// pre-authentication slots of that connection are free again and the listener can admit
/// the next one; the body never runs.
#[test]
fn a_refused_thread_start_refuses_that_connection_and_frees_its_slots() {
    let gate = PreAuthGate::new(1, 1);
    let (server, _client) = pair();
    let slots = gate.admit(Some(peer())).expect("the first is admitted");
    gate.admit(Some(peer()))
        .expect_err("the source and the global cap are full while the slots are held");

    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let body_ran = std::sync::Arc::clone(&ran);
    let started = start_connection_thread(
        &RefusingThreads::always(),
        "serve-viewer-conn-test",
        &peer_label(Some(peer())),
        move || {
            let _owned = (server, slots);
            body_ran.store(true, std::sync::atomic::Ordering::SeqCst);
        },
    );
    assert!(!started, "the system refused the thread");
    assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
    gate.admit(Some(peer()))
        .expect("the refused connection released its slots");
}

/// When the thread does start, it owns the slots until its body ends.
#[cfg(feature = "worker")]
#[test]
fn a_started_thread_owns_the_slots_until_its_body_ends() {
    let gate = PreAuthGate::new(1, 1);
    let (server, _client) = pair();
    let slots = gate.admit(Some(peer())).expect("admitted");
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let (end_tx, end_rx) = std::sync::mpsc::channel::<()>();
    let started = start_connection_thread(
        &crate::blocks::thread_start::SystemThreads,
        "serve-viewer-conn-test",
        &peer_label(Some(peer())),
        move || {
            let _owned = (server, slots);
            done_tx.send(()).expect("the test listens");
            let _ = end_rx.recv();
        },
    );
    assert!(started);
    done_rx.recv().expect("the body has started");
    gate.admit(Some(peer()))
        .expect_err("the running connection still holds its slots");
    end_tx.send(()).expect("the body waits");
    // The body ends and drops its slots; the condition is polled, not slept on.
    assert!(
        crate::test_support::server::wait_for(std::time::Duration::from_secs(10), || {
            gate.admit(Some(peer())).is_ok()
        }),
        "the slots are released when the body ends"
    );
}

/// The backstop of a connection thread: a body that panics is contained (the call returns,
/// `false`), the slot the caller holds is still held until the caller lets go and then
/// released, and the same thread serves the next body. Fails when the `catch_unwind` is
/// dropped (the panic would end the thread and skip the next connection).
#[test]
fn a_panicking_serve_body_is_contained_and_the_thread_serves_on() {
    let limiter = crate::serve::ConnectionLimiter::new(1);
    let slot = limiter.try_acquire().expect("the one slot");

    let survived = super::guarded(Some(peer()), || {
        let _held = &slot;
        panic!("injected panic in a serve body");
    });

    assert!(!survived, "the panic was caught and reported");
    limiter
        .try_acquire()
        .expect_err("the slot is the thread's, held until it lets go");
    drop(slot);
    let slot = limiter.try_acquire().expect("the slot is released after");
    assert!(
        super::guarded(Some(peer()), || Ok(())),
        "the next body runs"
    );
    assert!(
        super::guarded(None, || Err(
            pleochroma_net::messages::NetError::TrailingBytes { extra: 1 }
        )),
        "an error is not a panic"
    );
    drop(slot);
}

/// An accept source that plays a script, then stops the listener.
struct FailingSource<'a> {
    script: std::cell::RefCell<std::collections::VecDeque<std::io::Result<TcpStream>>>,
    stop: &'a crate::control::shutdown::ListenerStop,
}

impl crate::blocks::accept_loop::Acceptor for FailingSource<'_> {
    type Conn = TcpStream;

    fn accept(&self) -> std::io::Result<TcpStream> {
        let next = self.script.borrow_mut().pop_front();
        next.unwrap_or_else(|| {
            self.stop.stop();
            Err(std::io::Error::other("script over"))
        })
    }
}

struct HandClock {
    base: std::time::Instant,
    elapsed: std::cell::Cell<std::time::Duration>,
}

impl crate::blocks::clock::Clock for HandClock {
    fn now(&self) -> std::time::Instant {
        self.base + self.elapsed.get()
    }
}

/// The viewer listener's loop survives a persistent accept error: one log line per
/// error kind (led by the listener's name), a growing wait through the injected sleeper, and
/// the next good connection is still served. Fails when the loop ends on an error, spins
/// without waiting, or logs every failure.
#[test]
fn the_viewer_loop_backs_off_logs_once_per_kind_and_keeps_serving() {
    use std::{
        cell::{Cell, RefCell},
        io,
        time::Duration,
    };
    let stop = crate::control::shutdown::ListenerStop::new();
    let (good, _client) = pair();
    let fail = |kind| Err(io::Error::new(kind, "too many open files"));
    let script = std::collections::VecDeque::from(vec![
        fail(io::ErrorKind::Other),
        fail(io::ErrorKind::Other),
        fail(io::ErrorKind::Other),
        fail(io::ErrorKind::PermissionDenied),
        Ok(good),
    ]);
    let source = FailingSource {
        script: RefCell::new(script),
        stop: &stop,
    };
    let clock = HandClock {
        base: std::time::Instant::now(),
        elapsed: Cell::new(Duration::ZERO),
    };
    let sleeps = RefCell::new(Vec::new());
    let lines = RefCell::new(Vec::new());
    let env = crate::blocks::accept_loop::AcceptEnv::new(
        &clock,
        |wait| {
            sleeps.borrow_mut().push(wait);
            clock.elapsed.set(clock.elapsed.get() + wait);
        },
        |line| lines.borrow_mut().push(line.to_owned()),
    );
    let mut served = 0_u32;
    super::run_viewer_loop(
        &source,
        &stop,
        &crate::blocks::accept_loop::AcceptTiming::default(),
        &env,
        |_| served += 1,
    );
    drop(env);
    assert_eq!(served, 1, "the good connection after the errors is served");
    let timing = crate::blocks::accept_loop::AcceptTiming::default();
    let waits = sleeps.into_inner();
    assert_eq!(
        waits[..3],
        [
            timing.backoff_for(1),
            timing.backoff_for(2),
            timing.backoff_for(3)
        ]
    );
    let lines = lines.into_inner();
    assert_eq!(lines.len(), 2, "one line per error kind: {lines:?}");
    assert!(lines.iter().all(|line| line.starts_with("viewer listener")));
}

/// The kill switch of a connection (the second handle its table entry shuts it down with) is
/// taken only once the TLS handshake succeeded, on the viewer port and on the worker port, so
/// a connection that has not authenticated holds no descriptor for it. Fails when either
/// clone moves ahead of its handshake or a second one is added.
#[test]
fn the_kill_switch_clone_is_taken_only_after_the_tls_handshake() {
    for (file, source, handshake) in [
        (
            "serve/accept.rs",
            include_str!("../accept.rs"),
            "accept_tls_within(stream, config",
        ),
        (
            "coordinator/listener.rs",
            include_str!("../../coordinator/listener.rs"),
            "accept_tls(stream, &config.tls_config",
        ),
    ] {
        let accepted = source.find(handshake).expect("the handshake call");
        let clone = source
            .find("sock.try_clone()")
            .expect("the kill switch clone");
        assert!(
            accepted < clone,
            "{file}: the clone is taken before the handshake"
        );
        assert_eq!(
            source.matches("sock.try_clone()").count(),
            1,
            "{file}: one kill switch clone per connection"
        );
    }
}

#[test]
fn a_peer_is_named_by_its_address_or_as_unknown() {
    assert_eq!(peer_label(Some(peer())), "10.0.0.9:40000");
    assert_eq!(peer_label(None), "unknown peer");
}
