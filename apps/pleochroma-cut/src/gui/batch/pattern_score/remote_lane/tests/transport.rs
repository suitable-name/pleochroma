//! The retry loop and the wire tests of the remote lane.

use super::*;
use crate::gui::batch::remote_phases::tls_peer::TlsPeer;
use std::{
    cell::{Cell, RefCell},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread::{self, JoinHandle},
    time::Instant,
};

#[test]
fn pattern_scoring_requires_a_watcher_before_connecting() {
    use crate::harness_support::{refuse_next_thread, take_thread_refusal};

    let (stone, material) = gated_brilliant();
    let request =
        pattern_score_request(1, &stone, &material, TEST_RANGE_DEG).expect("a sound stone");
    let worker = WorkerSettings::default();
    let far = Instant::now() + Duration::from_secs(3600);

    let fault = refuse_next_thread("remote-watch");
    assert_eq!(
        fetch_once(&worker, &request, far, &never),
        Attempt::Failed {
            why: "The request could not be watched: the worker thread could not be created (refused by the UI harness).".to_owned(),
            retry: true,
        }
    );
    assert!(fault.reached());

    let fault = refuse_next_thread("remote-watch");
    assert_eq!(fetch_once(&worker, &request, far, &|| true), Attempt::Cancelled);
    assert!(!fault.reached());
    assert!(take_thread_refusal("remote-watch"));
}

fn failed(retry: bool) -> Attempt {
    Attempt::Failed {
        why: "no".to_string(),
        retry,
    }
}

/// A failed request is sent once more and then given up on; a refusal that would come back the same
/// is not sent again; a success needs no second try; a cancel ends the run of tries.
#[test]
fn a_failed_request_is_retried_once_then_given_up() {
    let tries = Cell::new(0_usize);
    let far = Instant::now() + Duration::from_secs(3600);
    let outcome = run_attempts(&never, far, |_| {
        tries.set(tries.get() + 1);
        failed(true)
    });
    assert_eq!(outcome, Err(ScoreFailure::Unavailable));
    assert_eq!(tries.get(), ATTEMPTS);
    assert_eq!(ATTEMPTS, 2, "the request and one retry");

    tries.set(0);
    let outcome = run_attempts(&never, far, |_| {
        tries.set(tries.get() + 1);
        failed(false)
    });
    assert_eq!(outcome, Err(ScoreFailure::Unavailable));
    assert_eq!(tries.get(), 1, "a final refusal is not sent again");

    tries.set(0);
    let outcome = run_attempts(&never, far, |_| {
        tries.set(tries.get() + 1);
        if tries.get() == 1 {
            failed(true)
        } else {
            match scored(1) {
                PatternScoreResponse::Scored(result) => Attempt::Scored(result),
                other => panic!("{other:?}"),
            }
        }
    });
    assert!(outcome.is_ok(), "the retry went through");
    assert_eq!(tries.get(), 2);

    tries.set(0);
    let outcome = run_attempts(&never, far, |_| {
        tries.set(tries.get() + 1);
        Attempt::Cancelled
    });
    assert_eq!(outcome, Err(ScoreFailure::Cancelled));
    assert_eq!(tries.get(), 1);

    // A failure that arrives with the cancel raised is the run's cancel, not the server's.
    let outcome = run_attempts(&|| true, far, |_| failed(true));
    assert_eq!(outcome, Err(ScoreFailure::Cancelled));
}

/// The retry gets the deadline of the first try, not a new one.
#[test]
fn a_request_and_its_retry_share_one_deadline() {
    let seen = RefCell::new(Vec::new());
    let deadline = Instant::now() + Duration::from_secs(3600);
    let outcome = run_attempts(&never, deadline, |at| {
        seen.borrow_mut().push(at);
        failed(true)
    });
    assert_eq!(outcome, Err(ScoreFailure::Unavailable));
    assert_eq!(seen.into_inner(), [deadline, deadline]);
}

/// With no time left there is no second try; the other ends of a try do not look at the clock.
#[test]
fn a_try_that_ended_on_the_deadline_is_not_repeated() {
    let passed = Instant::now();
    let tries = Cell::new(0_usize);
    let run = |attempt: Attempt, cancel: bool| {
        tries.set(0);
        let outcome = run_attempts(&move || cancel, passed, |_| {
            tries.set(tries.get() + 1);
            attempt.clone()
        });
        (outcome, tries.get())
    };

    assert_eq!(
        run(failed(true), false),
        (Err(ScoreFailure::Unavailable), 1)
    );
    assert_eq!(
        run(failed(false), false),
        (Err(ScoreFailure::Unavailable), 1)
    );
    assert_eq!(
        run(Attempt::Cancelled, false),
        (Err(ScoreFailure::Cancelled), 1)
    );
    let PatternScoreResponse::Scored(result) = scored(1) else {
        panic!("the helper scores");
    };
    assert_eq!(
        run(Attempt::Scored(result.clone()), false),
        (Ok(result), 1)
    );
    assert_eq!(run(failed(true), true), (Err(ScoreFailure::Cancelled), 1));
}

/// `fetch_once` waits no longer than the deadline it is given: a server that never answers ends
/// a try whose time is up as a failure, not as a cancel. The certificates are real, so a try that
/// ignored the deadline would sit in the TLS handshake until its own timeout.
#[test]
fn a_request_whose_time_is_up_does_not_wait() {
    let (stone, material) = gated_brilliant();
    let request =
        pattern_score_request(3, &stone, &material, TEST_RANGE_DEG).expect("aligned masts");
    let certificates = tempfile::tempdir().expect("a temporary folder");
    let _server_config = pleochroma_net::tls::test_pki::loopback_mtls(certificates.path());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let worker = WorkerSettings {
        address: listener.local_addr().unwrap().to_string(),
        cert_dir: certificates
            .path()
            .to_str()
            .expect("a UTF-8 path")
            .to_string(),
        ..WorkerSettings::default()
    };
    let started = Instant::now();
    let attempt = fetch_once(&worker, &request, started, &never);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the try ended on the deadline, not on the handshake timeout"
    );
    assert!(
        matches!(attempt, Attempt::Failed { retry: true, .. }),
        "{attempt:?}"
    );
}

/// The request survives the wire, in the envelope the worker reads.
#[test]
fn the_request_round_trips_on_the_wire() {
    let (stone, material) = gated_brilliant();
    let request =
        pattern_score_request(3, &stone, &material, TEST_RANGE_DEG).expect("aligned masts");
    let mut buf = Vec::new();
    pleochroma_net::client::send_pattern_score_request_for_peer(&mut buf, &request, true).unwrap();
    let decoded: pleochroma_net::messages::ClientMessage =
        pleochroma_net::messages::read_control_message(&mut std::io::Cursor::new(buf)).unwrap();
    let pleochroma_net::messages::ClientMessage::PatternScore(decoded) = decoded else {
        panic!("expected a pattern score request");
    };
    assert_eq!(*decoded, request);
}

/// A loopback pair: the client end and the server end of one connection.
fn loopback() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    (client, server)
}

/// One exchange over a plain connection, under the attempt's watcher, as `attempt_in_phases` runs
/// it.
fn exchanged(
    client: &mut TcpStream,
    cancel: &(dyn Fn() -> bool + Sync),
    deadline: Instant,
) -> Attempt {
    let (stone, material) = gated_brilliant();
    let request =
        pattern_score_request(1, &stone, &material, TEST_RANGE_DEG).expect("a sound stone");
    watched(cancel, deadline, |phases| {
        phases.adopt(client);
        exchange(client, true, &request, phases)
    })
    .expect("the watcher starts")
}

/// The server's end on a thread: reads one request, raises `seen`, sends `answer` when there is
/// one, and hands the connection back, so that it stays open until the test joins the thread.
fn serve_one(
    server: TcpStream,
    seen: Arc<AtomicBool>,
    answer: Option<PatternScoreResponse>,
) -> JoinHandle<TcpStream> {
    thread::spawn(move || {
        let mut server = server;
        let read = pleochroma_net::messages::read_control_message::<
            _,
            pleochroma_net::messages::ClientMessage,
        >(&mut server);
        if read.is_ok() {
            seen.store(true, Ordering::SeqCst);
            if let Some(answer) = answer {
                pleochroma_net::messages::write_single_reply(&mut server, &answer)
                    .expect("the answer is written");
            }
        }
        server
    })
}

/// A cancel that is raised while a server holds the request unanswered ends the try and the
/// scorer as a cancel, not as a failure of the server.
#[test]
fn a_cancel_while_the_request_is_out_is_a_cancel() {
    let (stone, material) = gated_brilliant();
    let request =
        pattern_score_request(1, &stone, &material, TEST_RANGE_DEG).expect("a sound stone");
    let far = Instant::now() + Duration::from_secs(3600);

    let peer = TlsPeer::start_silent(true);
    let seen = peer.request_seen();
    let attempt = fetch_once(peer.worker(), &request, far, &|| seen.load(Ordering::SeqCst));
    assert_eq!(attempt, Attempt::Cancelled);
    assert_eq!(peer.received(), ["pattern score"]);

    let peer = TlsPeer::start_silent(true);
    let seen = peer.request_seen();
    let scorer = RemoteScorer::new(peer.worker().clone(), "Studio PC".into());
    let measured = scorer.measure(&stone, &material, TEST_RANGE_DEG, &|| seen.load(Ordering::SeqCst));
    assert_eq!(measured, Err(ScoreFailure::Cancelled));
    assert_eq!(peer.received(), ["pattern score"]);
    assert!(!scorer.gave_up_seen());
}

/// The ends of `exchange`: the server's answer, a cancel while it waits, a read timeout, the
/// deadline, a cancel before the request is written and a connection that is gone.
#[test]
fn the_exchange_reads_what_the_server_sends() {
    let far = Instant::now() + Duration::from_secs(3600);
    let flag = || Arc::new(AtomicBool::new(false));
    let retried = |attempt: &Attempt| matches!(attempt, Attempt::Failed { retry: true, .. });

    let (mut client, server) = loopback();
    let answer = PatternScoreResponse::Cancelled { request_id: 1 };
    let server = serve_one(server, flag(), Some(answer));
    assert_eq!(
        exchanged(&mut client, &never, far),
        Attempt::Failed {
            why: "the worker cancelled the request".to_string(),
            retry: true,
        }
    );
    server.join().expect("the server thread finished");

    let (mut client, server) = loopback();
    let seen = flag();
    let server = serve_one(server, Arc::clone(&seen), None);
    let attempt = exchanged(&mut client, &|| seen.load(Ordering::SeqCst), far);
    assert_eq!(attempt, Attempt::Cancelled);
    server.join().expect("the server thread finished");

    let (mut client, server) = loopback();
    client
        .set_read_timeout(Some(Duration::from_millis(150)))
        .expect("a read timeout");
    let server = serve_one(server, flag(), None);
    let attempt = exchanged(&mut client, &never, far);
    assert!(retried(&attempt), "{attempt:?}");
    server.join().expect("the server thread finished");

    // No read timeout and no cancel: only the deadline ends this wait.
    let (mut client, server) = loopback();
    let server = serve_one(server, flag(), None);
    let attempt = exchanged(&mut client, &never, Instant::now());
    assert!(retried(&attempt), "{attempt:?}");
    server.join().expect("the server thread finished");

    // The socket is shut down before the request is written.
    let (mut client, _server) = loopback();
    assert_eq!(exchanged(&mut client, &|| true, far), Attempt::Cancelled);

    let (mut client, server) = loopback();
    drop(server);
    let attempt = exchanged(&mut client, &never, far);
    assert!(retried(&attempt), "{attempt:?}");
}
