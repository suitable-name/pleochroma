//! Starting in the background, shutting down, and running without a design library.
//!
//! Most coordinators here use plaintext loopback. The pre-authentication tests need TLS
//! because plaintext connections enter the authenticated limiter before reading HELLO.

use super::fixtures::{
    DuplexHalf, connect_client, final_only, fresh_library_file, read_stream_until_done, tiny_scene,
};
use crate::{
    certs::AnnouncerFactory,
    cli::ServeArgs,
    control::shutdown::{Latch, ListenerStop},
    serve::{
        self, ServeHandle, handle_connection,
        library::{LIBRARY_ERROR_CODE, LibraryHandle},
    },
    settings::absent_for_test,
    test_support::{
        FAST_LIVENESS, ServerFixture, TempDir,
        server::{insecure_args, tls_client},
    },
};
use pleochroma_net::{
    handshake,
    library::{LibraryRequest, LibraryResponse},
    messages::{
        ClientMessage, Done, PeerRole, RenderRequest, RequestIntent, StreamEvent, Welcome,
        read_message, write_message,
    },
};
use std::{
    io::{Cursor, ErrorKind, Read},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

/// A coordinator on loopback without TLS, workers or enrollment, serving the library at `db`,
/// bound to `bind`.
fn args_on(bind: &str, db: PathBuf) -> ServeArgs {
    ServeArgs {
        bind: bind.to_string(),
        ..insecure_args(db)
    }
}

const DEADLINE: Duration = Duration::from_secs(10);

/// A folder that holds no database, and the path in it no database exists at.
fn missing_database() -> (TempDir, PathBuf) {
    let dir = TempDir::new("lifecycle");
    let path = dir.join("absent.sqlite");
    (dir, path)
}

fn start_insecure(bind: &str, db: PathBuf) -> ServeHandle {
    serve::start(&args_on(bind, db)).expect("the coordinator starts")
}

/// A start that had already finished when `cancel` was called arrives as a running
/// coordinator in the channel; `poll` must shut it down and report the cancellation, as the
/// documentation promises, instead of handing it out.
#[test]
fn cancelling_a_finished_start_shuts_down_what_it_started() {
    let _no_store = absent_for_test();
    let (_dir, db) = fresh_library_file();
    let handle = start_insecure("127.0.0.1:0", db);
    let addr = handle.viewer_addr;
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(handle)).expect("the result is queued");
    let mut starting = serve::lifecycle::StartingServe::from_channel(rx);
    starting.cancel();

    let outcome = starting.poll().expect("the outcome is there");
    assert!(
        matches!(&outcome, Err(message) if message.contains("cancelled")),
        "a cancelled start reports an error"
    );
    assert!(
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_err(),
        "nothing listens after the cancelled start was shut down"
    );
}

/// `wait` settles a finished start the same way `poll` does: after `cancel` it shuts down what
/// the start brought up and reports the cancellation.
#[test]
fn waiting_for_a_cancelled_finished_start_shuts_it_down_and_reports_the_cancellation() {
    let _no_store = absent_for_test();
    let (_dir, db) = fresh_library_file();
    let handle = start_insecure("127.0.0.1:0", db);
    let addr = handle.viewer_addr;
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(handle)).expect("the result is queued");
    let starting = serve::lifecycle::StartingServe::from_channel(rx);
    starting.cancel();

    let outcome = starting.wait();

    assert!(
        matches!(&outcome, Err(message) if message.contains("cancelled")),
        "a cancelled start reports an error"
    );
    assert!(
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_err(),
        "nothing listens after the cancelled start was waited for"
    );
}

/// A finished start that is dropped before its outcome was received leaves nothing running: the
/// result goes with the channel and the coordinator in it shuts down when dropped.
#[test]
fn dropping_a_finished_start_unreceived_shuts_the_coordinator_down() {
    let _no_store = absent_for_test();
    let (_dir, db) = fresh_library_file();
    let handle = start_insecure("127.0.0.1:0", db);
    let addr = handle.viewer_addr;
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(handle)).expect("the result is queued");
    let starting = serve::lifecycle::StartingServe::from_channel(rx);
    drop(tx);

    drop(starting);

    assert!(
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_err(),
        "the coordinator of a dropped start still listens"
    );
}

/// `serve::run` (no caller, `Ok` after the accept loop died) is gone, and no document
/// of the serve code still points at it; the entry points are `start` and `run_until`.
#[test]
fn serve_has_no_run_entry_point_and_no_document_points_at_one() {
    let module = include_str!("../mod.rs");
    assert!(!module.contains("pub fn run("), "serve::run came back");
    for (name, text) in [
        ("serve/mod.rs", module),
        ("serve/tls.rs", include_str!("../tls.rs")),
        ("serve/limiter.rs", include_str!("../limiter.rs")),
        ("lib.rs", include_str!("../../lib.rs")),
        ("cli/args.rs", include_str!("../../cli/args.rs")),
    ] {
        assert!(!text.contains("serve::run`"), "{name} mentions serve::run");
        assert!(!text.contains("serve::run]"), "{name} links serve::run");
    }
}

/// The module doc of `lifecycle.rs` names the address watch and the warm-up in the
/// shutdown order and no longer claims the call "never blocks"; `serve/mod.rs` and
/// `live_access.rs` carry no "as before" history sentence. (The needles are built from parts so
/// this test does not match its own text.)
#[test]
fn the_shutdown_docs_name_the_whole_order_and_carry_no_history_sentences() {
    let lifecycle = include_str!("../lifecycle.rs");
    let module_doc: String = lifecycle
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    for name in ["address watch", "warm-up", "batch router", "job executor"] {
        assert!(
            module_doc.contains(name),
            "the shutdown order omits the {name}"
        );
    }
    assert!(
        !module_doc.contains(&["never blocks", " past"].concat()),
        "the shutdown call can wait on its own steps before the deadline waits"
    );
    for (file, text) in [
        ("serve/mod.rs", include_str!("../mod.rs")),
        ("serve/live_access.rs", include_str!("../live_access.rs")),
    ] {
        for needle in [
            ["is refused as", " before"],
            ["work as", " before"],
            ["fails then, as", " before"],
        ] {
            let needle = needle.concat();
            assert!(
                !text.contains(&needle),
                "{file}: history sentence '{needle}'"
            );
        }
    }
}

/// With `--max-preauth-per-ip 2`, two
/// silent connections from one source are held as not-yet-authenticated and the third is closed
/// by the server at once (read returns end of stream), not left to wait for the handshake
/// deadline. With the default cap of 8 all three would stay open until the handshake deadline,
/// so the test fails if the gate ignores the setting or the accept loop skips the gate.
#[test]
fn the_accept_loop_closes_a_silent_connection_over_the_per_source_cap() {
    assert_pre_auth_cap("per-source-cap", 2, |args| args.max_preauth_per_ip = 2);
}

/// The global pre-authentication cap, end to end through the real accept loop: with
/// `--max-connections 1` four silent connections are in flight (a factor of four, see
/// `PRE_AUTH_HANDSHAKE_MULTIPLIER`) and the fifth is closed by the server at once, although the
/// per-source cap (set far above) would admit it. Fails if the accept loop skips the global gate
/// or the gate ignores `--max-connections`.
#[test]
fn the_accept_loop_closes_a_silent_connection_over_the_global_pre_auth_cap() {
    assert_pre_auth_cap("global-cap", 4, |args| {
        args.max_connections = 1;
        args.max_preauth_per_ip = 100;
    });
}

/// Silent TCP clients remain inside the TLS handshake. The gate runs synchronously on the
/// accept thread, so the rejection of the last client orders the checks of the earlier ones.
fn assert_pre_auth_cap(label: &str, cap: usize, edit: impl FnOnce(&mut ServeArgs)) {
    let fixture = ServerFixture::coordinator_with(label, FAST_LIVENESS, edit);
    let addr = fixture.viewer_addr;
    let held: Vec<_> = (0..cap).map(|_| connect_client(addr)).collect();
    let mut over = connect_client(addr);
    let mut byte = [0_u8; 1];
    match over.read(&mut byte) {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        other => panic!("{label}: the excess connection was not closed silently: {other:?}"),
    }
    // A lower cap or expiry of the handshake deadline would also close the last client.
    // In either case at least one of the first clients would already see EOF or a reset.
    for client in &held {
        client.set_nonblocking(true).expect("a non-blocking peek");
        assert!(
            matches!(client.peek(&mut byte), Err(e) if e.kind() == ErrorKind::WouldBlock),
            "{label}: the gate did not keep all {cap} handshakes open"
        );
    }
    drop(held);
    assert!(fixture.shutdown(DEADLINE).is_clean());
}

/// The announcement starts once, and only when the viewer accept loop already serves: the factory
/// that makes it finds the viewer port answering a `HELLO` with a `WELCOME` (a port that is bound
/// but not yet served would leave the probe unanswered until its read times out).
#[test]
fn the_announcement_starts_only_once_the_viewer_port_answers() {
    let _no_store = absent_for_test();
    let dir = TempDir::new("announce-order");
    let pki = dir.create_dir("pki");
    crate::pki::init(&pki).expect("the CA is made");
    crate::pki::issue_server(
        &pki,
        &["localhost".to_string()],
        &["127.0.0.1".parse().expect("a literal address")],
    )
    .expect("the server certificate is issued");
    let probe = dir.create_dir("probe");
    crate::pki::issue_client_with_role(&pki, "probe", &probe, PeerRole::Viewer)
        .expect("the probe bundle is issued");
    let db = crate::test_support::server::empty_library(&dir, "library.sqlite");
    let mut args = crate::test_support::server::coordinator_args(&pki, db);
    args.asset_cache_dir = Some(dir.join(crate::assets::DEFAULT_DIR_NAME));

    let answered = Arc::new(Mutex::new(Vec::new()));
    let factory: AnnouncerFactory = {
        let answered = Arc::clone(&answered);
        Arc::new(move |_: Option<&Path>, port: u16| {
            let mut client = tls_client(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), &probe);
            let welcomed = write_message(&mut client, &handshake::local_hello()).is_ok()
                && read_message::<_, Welcome>(&mut client).is_ok();
            answered.lock().expect("the record").push(welcomed);
            None
        })
    };
    let handle = serve::start_with_announcer(&args, factory).expect("the coordinator starts");

    assert_eq!(
        *answered.lock().expect("the record"),
        [true],
        "the announcement is made once, with the viewer port already answering"
    );
    assert!(handle.shutdown(DEADLINE).is_clean());
}

/// Without a cancel the finished start is handed out running.
#[test]
fn a_finished_start_that_was_not_cancelled_is_handed_out_running() {
    let _no_store = absent_for_test();
    let (_dir, db) = fresh_library_file();
    let handle = start_insecure("127.0.0.1:0", db);
    let addr = handle.viewer_addr;
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(handle)).expect("the result is queued");
    let mut starting = serve::lifecycle::StartingServe::from_channel(rx);

    let handle = starting
        .poll()
        .expect("the outcome is there")
        .expect("a running coordinator");
    drop(connect_client(addr));
    assert!(handle.shutdown(DEADLINE).is_clean());
}

#[test]
fn shutdown_stops_the_listeners_within_the_deadline_and_frees_the_port() {
    let _no_store = absent_for_test();
    let (_dir, db) = fresh_library_file();
    let handle = start_insecure("127.0.0.1:0", db);
    let addr = handle.viewer_addr;
    drop(connect_client(addr));

    // A clean report is the proof that every step ended inside the deadline.
    let report = handle.shutdown(DEADLINE);
    assert!(report.is_clean(), "{report:?}");

    assert!(
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_err(),
        "nothing listens after shutdown"
    );
    // A second call waits for nothing and reports the same.
    assert!(handle.shutdown(DEADLINE).is_clean());
}

#[test]
fn start_shutdown_start_works_on_the_same_port() {
    let _no_store = absent_for_test();
    let (_first_dir, first_db) = fresh_library_file();
    let (_second_dir, second_db) = fresh_library_file();
    let first = start_insecure("127.0.0.1:0", first_db);
    let addr = first.viewer_addr;
    assert!(first.shutdown(DEADLINE).is_clean());

    let second = start_insecure(&addr.to_string(), second_db);
    assert_eq!(second.viewer_addr, addr);
    assert!(second.shutdown(DEADLINE).is_clean());
}

/// A shutdown that reports clean has ended the enrollment accept threads too, so a
/// restart in the same process finds every port of the coordinator free at once (no waiting, no
/// retry).
#[test]
fn a_clean_shutdown_leaves_every_port_including_the_enrollment_ports_free() {
    let fixture = ServerFixture::coordinator("lifecycle-enroll-ports", FAST_LIVENESS);
    let ports = [
        ("viewer port", Some(fixture.viewer_addr)),
        (
            "viewer enrollment port",
            fixture.current_viewer_enroll_addr(),
        ),
        ("worker port", fixture.current_worker_addr()),
        (
            "worker enrollment port",
            fixture.current_worker_enroll_addr(),
        ),
    ];
    for (name, addr) in ports {
        assert!(addr.is_some(), "the {name} is open before the shutdown");
    }

    let report = fixture.shutdown(DEADLINE);
    assert!(report.is_clean(), "{report:?}");

    for (name, addr) in ports {
        let addr = addr.expect("checked above");
        assert!(
            TcpListener::bind(addr).is_ok(),
            "the {name} {addr} is bound again right after a clean shutdown"
        );
    }
}

/// What `stop_all` hands the shutdown to wait for contains both enrollment accept threads and
/// the worker port's, so a shutdown that reports clean has joined them (an enrollment thread that
/// is not tracked would leave its port to a race). Every latch is raised once the stop took
/// effect.
#[test]
fn the_access_stop_hands_over_both_enrollment_accept_threads_to_wait_for() {
    let fixture = ServerFixture::coordinator("lifecycle-enroll-latches", FAST_LIVENESS);

    let stopped = fixture.access.stop_all();

    let names: Vec<&str> = stopped.loops.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "pairing listener",
            "worker pairing listener",
            "worker listener"
        ]
    );
    for (name, exited) in &stopped.loops {
        assert!(
            exited.wait_until(Instant::now() + DEADLINE),
            "the {name} did not end after it was told to stop"
        );
    }
}

/// An accept thread that never ends makes a shutdown with a short deadline report it by name
/// instead of claiming a clean stop, and the report is the same for a second call.
#[test]
fn a_shutdown_names_an_accept_thread_that_did_not_end_inside_the_deadline() {
    let mut lifecycle = serve::lifecycle::Lifecycle::new();
    let never_ends = Latch::new();
    lifecycle.add_loop("stuck listener", ListenerStop::new(), never_ends.clone());

    let report = lifecycle.shutdown(Duration::from_millis(50));

    assert_eq!(report.unfinished, ["stuck listener"]);
    assert_eq!(lifecycle.shutdown(DEADLINE), report);
    never_ends.set();
}

#[test]
fn shutdown_closes_a_live_connection() {
    let _no_store = absent_for_test();
    let (_dir, db) = fresh_library_file();
    let handle = start_insecure("127.0.0.1:0", db);
    let mut client = connect_client(handle.viewer_addr);
    // Say HELLO and read WELCOME, so the connection is fully served.
    write_message(&mut client, &handshake::local_hello()).unwrap();
    let _welcome: Welcome = read_message(&mut client).unwrap();

    assert!(handle.shutdown(DEADLINE).is_clean());
    // The server end must be closed: end of stream, or a reset. A read that times out means the
    // socket is still open, which a shutdown that reported clean must never leave.
    let mut byte = [0_u8; 1];
    match client.read(&mut byte) {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        other => panic!("the server end is not closed after a clean shutdown: {other:?}"),
    }
}

#[test]
fn start_returns_before_the_listeners_are_ready() {
    let _no_store = absent_for_test();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (_dir, db) = fresh_library_file();
    let mut starting = serve::lifecycle::spawn_start(args_on("127.0.0.1:0", db), move || {
        let _ = release_rx.recv();
    });
    // The start-up thread is held before it binds anything, yet the call has returned.
    assert!(starting.poll().is_none(), "still starting");
    assert!(starting.poll().is_none(), "polling never blocks");

    release_tx.send(()).unwrap();
    let handle = starting
        .wait_timeout(DEADLINE)
        .expect("the start finished inside the deadline")
        .expect("the coordinator starts");
    drop(connect_client(handle.viewer_addr));
    assert!(starting.poll().is_none(), "the outcome is delivered once");
    assert!(handle.shutdown(DEADLINE).is_clean());
}

/// A start-up thread the system refuses is an error the caller reads at once: the answer names
/// the thread, `before` never runs, the outcome is delivered once, and nothing was started that
/// could be left running (nothing hangs in the wait).
#[test]
fn a_refused_start_up_thread_is_the_answer_of_the_start() {
    let _no_store = absent_for_test();
    let (_dir, db) = fresh_library_file();
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&ran);
    let refusing = crate::blocks::thread_start::RefusingThreads::always();
    let mut starting =
        serve::lifecycle::spawn_start_with(&refusing, args_on("127.0.0.1:0", db), move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        });
    let outcome = starting
        .wait_timeout(DEADLINE)
        .expect("a refused start answers inside the deadline");
    assert!(
        matches!(&outcome, Err(message) if message.contains("could not start the start-up thread")),
        "the refusal is the start's error"
    );
    assert!(
        !ran.load(std::sync::atomic::Ordering::SeqCst),
        "no start ran"
    );
    assert!(starting.poll().is_none(), "the outcome is delivered once");
}

/// A cancelled start undoes itself: after the start-up thread has been released and the start has
/// ended in an error, the typed [`CancelledStart`] names the address it had bound and its shutdown
/// report is clean, and a connect to exactly that address is refused. Fails when the cancelled
/// start leaves a listener up or a part unfinished.
#[test]
fn a_cancelled_start_leaves_nothing_running() {
    let _no_store = absent_for_test();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (_dir, db) = fresh_library_file();
    let mut starting = serve::lifecycle::spawn_start(args_on("127.0.0.1:0", db), move || {
        let _ = release_rx.recv();
    });
    starting.cancel();
    release_tx.send(()).unwrap();

    let outcome = starting
        .wait_timeout(DEADLINE)
        .expect("the cancelled start ended inside the deadline");
    assert!(
        matches!(&outcome, Err(message) if message.contains("cancelled")),
        "a cancelled start reports the cancellation"
    );
    let undone = starting
        .cancelled_start()
        .expect("a cancelled start that had started reports what it undid");
    assert!(undone.report.is_clean(), "{:?}", undone.report);
    assert!(
        TcpStream::connect_timeout(&undone.addr, Duration::from_secs(2)).is_err(),
        "the address {} still accepts connections",
        undone.addr
    );
}

#[test]
fn a_missing_library_does_not_fail_the_start_and_library_requests_get_a_plain_error() {
    let _no_store = absent_for_test();
    let (_dir, missing) = missing_database();
    let handle = start_insecure("127.0.0.1:0", missing);
    let mut client = connect_client(handle.viewer_addr);
    write_message(&mut client, &handshake::local_hello()).unwrap();
    let _welcome: Welcome = read_message(&mut client).unwrap();
    write_message(
        &mut client,
        &ClientMessage::Library(Box::new(LibraryRequest::FilterOptions)),
    )
    .unwrap();
    let response: LibraryResponse = read_message(&mut client).unwrap();
    let LibraryResponse::Error(error) = response else {
        panic!("expected LibraryResponse::Error, got {response:?}");
    };
    assert_eq!(error.code, LIBRARY_ERROR_CODE);
    assert!(error.message.contains("no design library"), "{error:?}");
    drop(client);
    assert!(handle.shutdown(DEADLINE).is_clean());
}

#[test]
fn a_library_less_connection_still_renders() {
    let library = LibraryHandle::absent(None);
    let mut input = Vec::new();
    write_message(&mut input, &handshake::local_hello()).unwrap();
    write_message(
        &mut input,
        &ClientMessage::Library(Box::new(LibraryRequest::FilterOptions)),
    )
    .unwrap();
    write_message(
        &mut input,
        &ClientMessage::RenderRequest(Box::new(RenderRequest {
            intent: RequestIntent::Batch,
            request_id: 3,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 2,
            stream: final_only(0),
        })),
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_connection(&mut duplex, 1, &library).unwrap();

    let mut out = Cursor::new(duplex.out);
    let _welcome: Welcome = read_message(&mut out).unwrap();
    let response: LibraryResponse = read_message(&mut out).unwrap();
    assert!(
        matches!(&response, LibraryResponse::Error(e) if e.code == LIBRARY_ERROR_CODE),
        "{response:?}"
    );
    let events = read_stream_until_done(&mut out);
    assert!(matches!(
        events.last().unwrap().0,
        StreamEvent::Done(Done {
            cancelled: false,
            ..
        })
    ));
    assert!(!library.is_open());
}
