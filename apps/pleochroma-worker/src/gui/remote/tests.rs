use super::{
    connect::{ConnectFail, connect_addresses, io_failure, may_have_moved, rediscover_and_connect},
    session::link_after_loss,
    stub::{
        Mode, closing_peer, entry_for, fast_timing, make_pki, saved_addresses, shared_for,
        spawn_stub, spawn_stub_held,
    },
    *,
};
use crate::{
    blocks::thread_start::spawn_named,
    control::events::SUBSCRIBER_QUEUE,
    test_support::{TempDir, server},
};
use pleochroma_net::admin::status::{CoordinatorState as State, IssuedToken as Issued};
use std::{
    cell::Cell,
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    path::Path,
};

/// Waits up to twenty seconds for `condition`; panics naming `what` when it never holds.
fn until(what: &str, condition: impl FnMut() -> bool) {
    assert!(
        server::wait_for(Duration::from_secs(20), condition),
        "timed out waiting for: {what}"
    );
}

fn open_stubbed(
    base: &Path,
    addr: SocketAddr,
    role: AccessRole,
    timing: Timing,
) -> Arc<RemoteBackend> {
    let id = RemoteId("stub".to_owned());
    RemoteBackend::start(
        entry_for(addr, role),
        remotes::cert_dir_in(base, &id),
        None,
        timing,
    )
}

fn connected(backend: &RemoteBackend) {
    until("the stub's status", || {
        backend.status().name == "Stub PC" && backend.status().state == State::Running
    });
}

#[test]
fn before_the_session_is_up_the_status_says_connecting() {
    let dir = TempDir::new("remote-connecting");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub(&pki_dir, Mode::Normal);
    let backend = open_stubbed(
        base,
        stub.addr,
        AccessRole::Admin,
        fast_timing(Duration::from_secs(5)),
    );
    // `start` returns at once, long before the TLS handshake can have finished.
    let first = backend.status();
    assert_eq!(first.name, "Garage server");
    assert_eq!(first.state, State::Starting);
    connected(&backend);
}

#[test]
fn a_status_push_reaches_the_cache_with_events_and_logs() {
    let dir = TempDir::new("remote-push");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub_held(&pki_dir, Mode::Normal);
    let backend = open_stubbed(
        base,
        stub.addr,
        AccessRole::Admin,
        fast_timing(Duration::from_secs(5)),
    );
    let events = backend.events();
    // The stub pushes only now that the receiver exists.
    stub.release();
    connected(&backend);

    let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        event,
        CoordinatorEvent::Warning {
            text: "Disk is almost full".to_owned()
        }
    );
    until("the log line", || {
        !backend.logs(tracing::Level::WARN, 10).is_empty()
    });
    let logs = backend.logs(tracing::Level::WARN, 10);
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].message, "hello from the stub");
    assert_eq!(
        backend.logs(tracing::Level::ERROR, 10),
        [] as [pleochroma_net::admin::status::LogLine; 0]
    );
    assert_eq!(*stub.roles.lock().unwrap(), vec![PeerRole::Admin]);
}

/// A reconnect names the last line held and a line already held is not added twice;
/// a line of another run starts the cache again.
#[test]
fn the_log_cache_appends_only_what_is_new_and_starts_again_for_a_new_run() {
    let line = |run: u64, seq: u64, text: &str| LogLine {
        run,
        seq,
        time: 1,
        level: LogLevel::Info,
        target: "t".to_owned(),
        message: text.to_owned(),
    };
    let shared = Shared::new(
        entry_for("127.0.0.1:1".parse().unwrap(), AccessRole::Admin),
        PathBuf::new(),
        None,
        fast_timing(Duration::from_secs(5)),
    );
    let texts = |shared: &Shared| -> Vec<String> {
        lock(&shared.logs)
            .iter()
            .map(|l| l.message.clone())
            .collect()
    };
    assert_eq!(shared.log_cursor(), None, "nothing held: subscribe for all");

    shared.take_log(line(5, 1, "one"));
    shared.take_log(line(5, 2, "two"));
    assert_eq!(shared.log_cursor(), Some(LogCursor { run: 5, seq: 2 }));

    // The same backlog again (what a reconnect used to send) adds nothing.
    shared.take_log(line(5, 1, "one"));
    shared.take_log(line(5, 2, "two"));
    assert_eq!(texts(&shared), ["one", "two"]);

    shared.take_log(line(5, 3, "three"));
    assert_eq!(texts(&shared), ["one", "two", "three"]);

    // The coordinator restarted: its numbers began again under a new run id.
    shared.take_log(line(6, 1, "again"));
    assert_eq!(texts(&shared), ["again"]);
    assert_eq!(shared.log_cursor(), Some(LogCursor { run: 6, seq: 1 }));
}

/// The page asks for the lines after the last one it holds.
#[test]
fn the_lines_after_a_cursor_are_only_the_newer_ones_of_that_run() {
    let line = |run: u64, seq: u64, level: LogLevel| LogLine {
        run,
        seq,
        time: 1,
        level,
        target: "t".to_owned(),
        message: format!("{run}/{seq}"),
    };
    let shared = Shared::new(
        entry_for("127.0.0.1:1".parse().unwrap(), AccessRole::Admin),
        PathBuf::new(),
        None,
        fast_timing(Duration::from_secs(5)),
    );
    for (seq, level) in [
        (1, LogLevel::Info),
        (2, LogLevel::Warn),
        (3, LogLevel::Info),
    ] {
        shared.take_log(line(5, seq, level));
    }
    let backend = RemoteBackend {
        shared: Arc::new(shared),
    };
    let texts =
        |lines: Vec<LogLine>| -> Vec<String> { lines.into_iter().map(|l| l.message).collect() };
    let cursor = |run, seq| Some(LogCursor { run, seq });
    let trace = tracing::Level::TRACE;
    assert_eq!(
        texts(backend.logs_after(trace, cursor(5, 1), 10)),
        ["5/2", "5/3"]
    );
    assert_eq!(
        texts(backend.logs_after(trace, cursor(5, 3), 10)),
        [] as [String; 0]
    );
    // The level filter and the limit still apply.
    assert_eq!(
        texts(backend.logs_after(tracing::Level::WARN, cursor(5, 0), 10)),
        ["5/2"]
    );
    assert_eq!(texts(backend.logs_after(trace, cursor(5, 0), 1)), ["5/3"]);
    // Another run (the coordinator restarted) or no cursor: the lines as `logs` gives them.
    assert_eq!(
        texts(backend.logs_after(trace, cursor(4, 9), 10)),
        ["5/1", "5/2", "5/3"]
    );
    assert_eq!(
        texts(backend.logs_after(trace, None, 10)),
        ["5/1", "5/2", "5/3"]
    );
}

#[test]
fn a_command_is_answered_by_its_own_req_id() {
    let dir = TempDir::new("remote-commands");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub(&pki_dir, Mode::Normal);
    let backend = open_stubbed(
        base,
        stub.addr,
        AccessRole::Admin,
        fast_timing(Duration::from_secs(5)),
    );
    connected(&backend);

    backend.rename(&[1_u8; 32], "Phone").unwrap();
    let token = backend.issue_token(PeerRole::Viewer, "Tablet").unwrap();
    assert_eq!(token.id, TokenId(9));
    assert!(!format!("{token:?}").contains("SECRET"));
    // A reply that claims a lifetime of u64::MAX seconds is clamped where it enters, so
    // the dialog's `Instant::now() + lifetime` cannot overflow and panic.
    assert_eq!(token.expires_in_secs, MAX_TOKEN_LIFETIME_SECS);
    assert!(
        Instant::now()
            .checked_add(Duration::from_secs(token.expires_in_secs))
            .is_some()
    );
    assert_eq!(token.name, "Tablet");
    backend.disconnect_worker(&[3_u8; 32]).unwrap();
    backend.restart().unwrap();

    let seen = stub.seen.lock().unwrap().clone();
    assert!(seen.iter().any(|r| matches!(
        r,
        AdminRequest::DisconnectWorker { fingerprint, .. }
            if *fingerprint == "03".repeat(32)
    )));
    assert!(seen.iter().any(|r| matches!(
        r,
        AdminRequest::Rename { fingerprint, name, .. }
            if *fingerprint == "01".repeat(32) && name == "Phone"
    )));
    assert!(
        seen.iter()
            .any(|r| matches!(r, AdminRequest::Restart { .. }))
    );
    // Every request got its own id.
    let mut ids: Vec<u64> = seen.iter().map(AdminRequest::req_id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), seen.len());
}

/// A reply with an absurd lifetime is clamped to a small multiple of the code lifetime,
/// and a sane one passes unchanged (no panic from `Instant + Duration`).
#[test]
fn a_pairing_reply_with_an_absurd_lifetime_is_clamped() {
    let reply = |expires_in_secs| Issued {
        id: TokenId(1),
        token: "t".to_owned(),
        link: "l".to_owned(),
        name: "n".to_owned(),
        expires_in_secs,
    };
    assert_eq!(
        clamp_lifetime(reply(u64::MAX)).expires_in_secs,
        MAX_TOKEN_LIFETIME_SECS
    );
    assert_eq!(clamp_lifetime(reply(0)).expires_in_secs, 0);
    let normal = crate::enroll::TOKEN_TTL_SECS;
    assert_eq!(clamp_lifetime(reply(normal)).expires_in_secs, normal);
    const { assert!(MAX_TOKEN_LIFETIME_SECS < 3_600) };
}

#[test]
fn a_denied_command_comes_back_as_the_reason() {
    let dir = TempDir::new("remote-denied");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Monitor);
    let stub = spawn_stub(&pki_dir, Mode::Normal);
    let backend = open_stubbed(
        base,
        stub.addr,
        AccessRole::Monitor,
        fast_timing(Duration::from_secs(5)),
    );
    connected(&backend);

    assert!(backend.capabilities().is_read_only());
    assert_eq!(
        backend.revoke(&[2_u8; 32]).unwrap_err(),
        "You have monitor access."
    );
    assert_eq!(*stub.roles.lock().unwrap(), vec![PeerRole::Monitor]);
}

#[test]
fn a_silent_coordinator_is_dropped_and_dialed_again() {
    let dir = TempDir::new("remote-silent");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub(&pki_dir, Mode::Silent);
    let backend = open_stubbed(
        base,
        stub.addr,
        AccessRole::Admin,
        fast_timing(Duration::from_millis(500)),
    );
    until("a second connection after the silence", || {
        stub.accepted.load(Ordering::SeqCst) >= 2
    });
    // Each connection subscribes again. The second one is accepted before its request
    // arrives, so wait for the request rather than count it at once.
    until("a second subscription", || {
        stub.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|r| matches!(r, AdminRequest::Subscribe { .. }))
            .count()
            >= 2
    });
    drop(backend);
}

#[test]
fn nothing_listening_says_cant_reach_with_the_name() {
    let dir = TempDir::new("remote-unreachable");
    let base = dir.path();
    make_pki(base, PeerRole::Admin);
    let peer = closing_peer();
    let backend = open_stubbed(
        base,
        peer.addr,
        AccessRole::Admin,
        fast_timing(Duration::from_secs(5)),
    );
    until("the failure to show", || {
        backend.status().state == State::Error("Can't reach Garage server".to_owned())
    });
    assert_eq!(backend.status().name, "Garage server");
    let err = backend.restart().unwrap_err();
    assert!(err.contains("Garage server"), "{err}");
}

#[test]
fn a_different_build_is_named_in_plain_words() {
    let with_version = ConnectFail::Mismatch(Some("0.12.1".to_owned())).text("Garage server", None);
    assert_eq!(
        with_version,
        "Garage server runs a different Pleochroma build (0.12.1). Use the same version on both."
    );
    let cached = ConnectFail::Mismatch(None).text("Garage server", Some("0.11.1"));
    assert!(cached.contains("(0.11.1)"), "{cached}");
    assert!(ConnectFail::Mismatch(None).rank() > ConnectFail::Refused("x".to_owned()).rank());
    assert!(ConnectFail::Refused("x".to_owned()).rank() > ConnectFail::Unreachable.rank());
}

#[test]
fn an_unsaved_id_reports_it_instead_of_connecting() {
    let backend = RemoteBackend::unavailable(&RemoteId("gone".to_owned()));
    let status = backend.status();
    assert!(matches!(status.state, State::Error(ref text) if text.contains("no longer saved")));
    assert!(backend.restart().is_err());
    assert!(backend.capabilities().is_read_only());
}

/// The search of the network starts only for a failure another address could cure.
#[test]
fn only_a_failure_to_be_reached_or_accepted_sends_the_search() {
    assert!(may_have_moved(&ConnectFail::Unreachable));
    assert!(may_have_moved(&ConnectFail::Rejected));
    assert!(!may_have_moved(&ConnectFail::Credentials));
    assert!(!may_have_moved(&ConnectFail::Refused("no".to_owned())));
    assert!(!may_have_moved(&ConnectFail::Mismatch(None)));
}

/// A coordinator found at other addresses is saved only once it has answered there.
#[test]
fn a_moved_coordinator_is_saved_only_after_it_answered_at_the_new_address() {
    let dir = TempDir::new("remote-moved");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub(&pki_dir, Mode::Normal);
    let peer = closing_peer();
    let shared = shared_for(base, peer.addr, AccessRole::Admin);
    let found = vec![stub.addr.to_string()];
    let mut last_search = None;

    let tls = rediscover_and_connect(
        &shared,
        &ConnectFail::Unreachable,
        &mut last_search,
        &|_| Some(found.clone()),
    );

    assert!(tls.is_some(), "the coordinator answered at the new address");
    assert_eq!(saved_addresses(&shared), found);
    assert!(last_search.is_some());
}

/// Something that answers at the found address but cannot prove it holds the saved
/// certificate authority changes nothing: the saved addresses stay and the failure stands.
#[test]
fn a_candidate_that_cannot_prove_itself_is_not_saved() {
    let dir = TempDir::new("remote-impostor");
    let base = dir.path();
    make_pki(base, PeerRole::Admin);
    let impostor = TcpListener::bind("127.0.0.1:0").unwrap();
    let impostor_addr = impostor.local_addr().unwrap();
    spawn_named("impostor-accept", move || {
        // Takes the connection and closes it: no TLS answer.
        let _ = impostor.accept();
    })
    .expect("the impostor thread starts");
    let saved_peer = closing_peer();
    let saved = saved_peer.addr;
    let shared = shared_for(base, saved, AccessRole::Admin);
    let mut last_search = None;

    let tls = rediscover_and_connect(
        &shared,
        &ConnectFail::Unreachable,
        &mut last_search,
        &|_| Some(vec![impostor_addr.to_string()]),
    );

    assert!(tls.is_none());
    assert_eq!(saved_addresses(&shared), vec![saved.to_string()]);
}

/// A failure another address cannot cure, or a search made a moment ago, does not search.
#[test]
fn the_network_is_not_searched_for_other_failures_or_too_often() {
    let dir = TempDir::new("remote-no-search");
    let peer = closing_peer();
    let shared = shared_for(dir.path(), peer.addr, AccessRole::Admin);
    let searches = Cell::new(0_u32);
    let discover = |_: &Arc<Shared>| {
        searches.set(searches.get() + 1);
        None
    };

    let mut last_search = None;
    for fail in [
        ConnectFail::Credentials,
        ConnectFail::Refused("no".to_owned()),
        ConnectFail::Mismatch(None),
    ] {
        assert!(rediscover_and_connect(&shared, &fail, &mut last_search, &discover).is_none());
    }
    assert_eq!(searches.get(), 0);
    assert!(last_search.is_none());

    let recent = Some(Instant::now());
    let mut last_search = recent;
    assert!(
        rediscover_and_connect(
            &shared,
            &ConnectFail::Unreachable,
            &mut last_search,
            &discover
        )
        .is_none()
    );
    assert_eq!(searches.get(), 0, "a search was made a moment ago");

    let mut last_search = None;
    assert!(
        rediscover_and_connect(
            &shared,
            &ConnectFail::Unreachable,
            &mut last_search,
            &discover
        )
        .is_none()
    );
    assert_eq!(searches.get(), 1);
}

/// Only a certificate or alert problem is a refusal of this computer; a timeout, a
/// reset or an end of the stream is a coordinator that could not be reached.
#[test]
fn a_dropped_connection_is_unreachable_and_only_a_tls_refusal_is_rejected() {
    use std::io::{Error, ErrorKind};
    for kind in [
        ErrorKind::TimedOut,
        ErrorKind::WouldBlock,
        ErrorKind::ConnectionReset,
        ErrorKind::ConnectionAborted,
        ErrorKind::UnexpectedEof,
        ErrorKind::BrokenPipe,
    ] {
        assert_eq!(
            io_failure(&Error::from(kind)),
            ConnectFail::Unreachable,
            "{kind:?}"
        );
    }
    assert_eq!(
        io_failure(&Error::new(ErrorKind::InvalidData, "received fatal alert")),
        ConnectFail::Rejected
    );
}

/// A coordinator that restarts while the client connects (accepts, then closes) is
/// reported as not reachable, not as removed access.
#[test]
fn a_coordinator_that_closes_during_the_handshake_is_not_reported_as_removed_access() {
    let dir = TempDir::new("remote-closing");
    make_pki(dir.path(), PeerRole::Admin);
    let peer = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = peer.local_addr().unwrap();
    spawn_named("closing-peer", move || {
        let _ = peer.accept();
    })
    .expect("the peer thread starts");
    let shared = shared_for(dir.path(), addr, AccessRole::Admin);

    let failure = connect_addresses(&shared, &[addr.to_string()]).err();

    assert_eq!(failure, Some(ConnectFail::Unreachable));
}

/// An answer that is not TLS at all is a peer that does not accept this computer.
#[test]
fn a_peer_that_does_not_speak_tls_is_rejected() {
    let dir = TempDir::new("remote-not-tls");
    make_pki(dir.path(), PeerRole::Admin);
    let peer = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = peer.local_addr().unwrap();
    spawn_named("plain-peer", move || {
        if let Ok((mut stream, _)) = peer.accept() {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            // Stays open until the client has read it and goes away.
            let mut buffer = [0_u8; 64];
            while matches!(stream.read(&mut buffer), Ok(n) if n > 0) {}
        }
    })
    .expect("the peer thread starts");
    let shared = shared_for(dir.path(), addr, AccessRole::Admin);

    let failure = connect_addresses(&shared, &[addr.to_string()]).err();

    assert_eq!(failure, Some(ConnectFail::Rejected));
}

/// A handshake that gets no answer ends when the backend is dropped, not after the
/// full deadline.
#[test]
fn a_dropped_backend_ends_a_handshake_that_gets_no_answer() {
    let dir = TempDir::new("remote-silent-handshake");
    make_pki(dir.path(), PeerRole::Admin);
    let peer = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = peer.local_addr().unwrap();
    let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    spawn_named("silent-peer", move || {
        if let Ok((stream, _)) = peer.accept() {
            let _ = accepted_tx.send(());
            // Holds the connection open and says nothing until the test is done.
            let _ = release_rx.recv();
            drop(stream);
        }
    })
    .expect("the peer thread starts");
    let shared = shared_for(dir.path(), addr, AccessRole::Admin);
    let dialing = Arc::clone(&shared);
    let dial = spawn_named("dial-silent-peer", move || {
        connect_addresses(&dialing, &[addr.to_string()]).err()
    })
    .expect("the dial thread starts");

    accepted_rx.recv().expect("the peer accepted");
    shared.stop.store(true, Ordering::SeqCst);
    // Well inside the handshake deadline: it is the stop that ends it.
    assert!(
        server::wait_for(Duration::from_secs(5), || dial.is_finished()),
        "the stop did not end the handshake"
    );

    assert_eq!(dial.join().unwrap(), Some(ConnectFail::Unreachable));
    release_tx.send(()).ok();
}

/// A handshake that gets no answer ends at its deadline, with nothing asking it to
/// stop. Fails when the handshake has only per-read timeouts.
#[test]
fn a_handshake_that_gets_no_answer_ends_at_its_deadline() {
    let dir = TempDir::new("remote-handshake-deadline");
    make_pki(dir.path(), PeerRole::Admin);
    let peer = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = peer.local_addr().unwrap();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    spawn_named("mute-peer", move || {
        if let Ok((stream, _)) = peer.accept() {
            let _ = release_rx.recv();
            drop(stream);
        }
    })
    .expect("the peer thread starts");
    let id = RemoteId("stub".to_owned());
    let mut timing = fast_timing(Duration::from_secs(5));
    timing.handshake_deadline = Duration::from_millis(300);
    let shared = Arc::new(Shared::new(
        entry_for(addr, AccessRole::Admin),
        remotes::cert_dir_in(dir.path(), &id),
        None,
        timing,
    ));
    let (done_tx, done) = std::sync::mpsc::channel();
    spawn_named("dial-mute-peer", move || {
        let _ = done_tx.send(connect_addresses(&shared, &[addr.to_string()]).err());
    })
    .expect("the dial thread starts");

    // Far above the 300 ms of this test and far below the program's deadline.
    let failure = done.recv_timeout(Duration::from_secs(5));
    release_tx.send(()).ok();

    assert_eq!(failure, Ok(Some(ConnectFail::Unreachable)));
}

/// A connection that ends after HELLO, before the WELCOME, is a coordinator that could
/// not be reached, not removed access. Fails when a transport error of that step counts as a
/// refusal.
#[test]
fn a_connection_that_ends_before_the_welcome_is_unreachable() {
    let dir = TempDir::new("remote-drop-welcome");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub(&pki_dir, Mode::DropsAfterHello);
    let shared = shared_for(base, stub.addr, AccessRole::Admin);

    let failure = connect_addresses(&shared, &[stub.addr.to_string()]).err();

    assert_eq!(failure, Some(ConnectFail::Unreachable));
    assert_eq!(
        *stub.roles.lock().unwrap(),
        vec![PeerRole::Admin],
        "the HELLO never arrived"
    );
}

/// A connection that ends inside the WELCOME is a dropped connection too. Fails when
/// a truncated frame counts as a refusal of this computer.
#[test]
fn a_connection_that_ends_inside_the_welcome_is_unreachable() {
    let dir = TempDir::new("remote-cut-welcome");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub(&pki_dir, Mode::CutsWelcome);
    let shared = shared_for(base, stub.addr, AccessRole::Admin);

    let failure = connect_addresses(&shared, &[stub.addr.to_string()]).err();

    assert_eq!(failure, Some(ConnectFail::Unreachable));
}

/// A connection thread the system refuses is said in words, not a panic.
#[test]
fn a_refused_connection_thread_is_said_in_words() {
    let backend = RemoteBackend::start_with(
        &crate::blocks::thread_start::RefusingThreads::always(),
        entry_for("127.0.0.1:1".parse().unwrap(), AccessRole::Admin),
        PathBuf::new(),
        None,
        fast_timing(Duration::from_secs(5)),
    );
    assert!(
        matches!(backend.status().state, State::Error(ref text)
            if text.contains("could not start the connection")),
        "{:?}",
        backend.status().state
    );
}

/// The unreachable wording has one spelling.
#[test]
fn the_unreachable_wording_is_spelled_one_way() {
    assert_eq!(
        ConnectFail::Unreachable.text("Garage server", None),
        "Can't reach Garage server"
    );
    for (name, source) in [
        ("remote.rs", include_str!("../remote.rs")),
        ("connect.rs", include_str!("connect.rs")),
        ("session.rs", include_str!("session.rs")),
        ("shell.rs", include_str!("../shell.rs")),
        ("app.rs", include_str!("../app.rs")),
        ("switcher.rs", include_str!("../switcher.rs")),
    ] {
        assert!(
            !source.contains("Cannot reach"),
            "{name} spells it another way"
        );
    }
}

/// A session that ends almost at once says why instead of "Connecting" forever.
#[test]
fn a_session_that_ends_at_once_says_why_and_a_long_one_is_a_plain_loss() {
    let short = link_after_loss(
        "Garage server",
        Duration::from_secs(1),
        "the coordinator closed the connection",
    );
    assert!(
        matches!(&short, Link::Down(text)
            if text.contains("Garage server") && text.contains("closed the connection")),
        "{short:?}"
    );
    let long = link_after_loss("Garage server", STABLE_SESSION, "the link dropped");
    assert!(matches!(long, Link::Connecting), "{long:?}");
}

/// A receiver that is never drained holds a bounded number of events, and one that is
/// gone is forgotten.
#[test]
fn an_undrained_event_receiver_holds_a_bounded_number_of_events() {
    let backend = RemoteBackend::unavailable(&RemoteId("events".to_owned()));
    let kept = backend.events();
    let event = CoordinatorEvent::Warning {
        text: "x".to_owned(),
    };
    for _ in 0..SUBSCRIBER_QUEUE + 10 {
        backend.shared.fan_out(&event);
    }
    assert_eq!(kept.try_iter().count(), SUBSCRIBER_QUEUE);
    assert_eq!(backend.shared.events.subscriber_count(), 1);
    // The receiver that fell behind is told how many events it missed, once.
    backend.shared.fan_out(&event);
    assert!(kept.try_recv().is_ok());
    assert_eq!(kept.take_lagged(), Some(10));
    assert_eq!(kept.take_lagged(), None);
    drop(kept);
    backend.shared.fan_out(&event);
    assert_eq!(backend.shared.events.subscriber_count(), 0);
}

/// A command does not wait for the next look of the session loop at the socket: the
/// loop waits on the command channel, so a command wakes it at once. The poll here (6 s) is
/// longer than the whole time the command may take (3 s), so only a session that is woken by
/// the command gets it to the coordinator. Fails when the session waits for commands by
/// reading the socket for `poll` (the command then sits in the channel until the poll ends and
/// the request times out).
#[test]
fn a_command_wakes_the_idle_session_instead_of_waiting_for_its_poll() {
    let dir = TempDir::new("remote-wake");
    let base = dir.path();
    let pki_dir = make_pki(base, PeerRole::Admin);
    let stub = spawn_stub(&pki_dir, Mode::Normal);
    let mut timing = fast_timing(Duration::from_secs(60));
    timing.poll = Duration::from_secs(6);
    timing.request_timeout = Duration::from_secs(3);
    let backend = open_stubbed(base, stub.addr, AccessRole::Admin, timing);
    connected(&backend);
    // The last push of the stub is cached: the session has nothing left to read and is idle.
    until("the log line", || {
        !backend.logs(tracing::Level::WARN, 10).is_empty()
    });

    assert_eq!(backend.rename(&[7; 32], "Tablet"), Ok(()));
    let seen = stub.seen.lock().unwrap().clone();
    assert!(
        seen.iter()
            .any(|request| matches!(request, AdminRequest::Rename { .. })),
        "the coordinator never got the command: {seen:?}"
    );
}
