//! Tests of how a dial ends and of which ends start the search for the coordinator.

use super::*;
use pleochroma_net::{handshake::Incompatible, messages::ErrorMsg, tls::test_pki::loopback_mtls};
use std::{cell::Cell, io::ErrorKind, net::TcpListener};

const HOUR: Duration = Duration::from_secs(3600);

fn tls(error: rustls::Error) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, error)
}

fn framing(error: FramingError) -> RemoteError {
    RemoteError::Client(ClientError::Net(NetError::Framing(error)))
}

#[test]
fn a_coordinator_that_never_finishes_the_handshake_is_left_when_the_dial_is_unwanted() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let _config = loopback_mtls(dir.path());
    // Bound and never accepting: the system completes the TCP connect.
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let worker = WorkerSettings {
        address: listener.local_addr().expect("its address").to_string(),
        cert_dir: dir.path().to_str().expect("a UTF-8 path").to_string(),
        ..WorkerSettings::default()
    };
    let asked = Cell::new(0_u32);
    let result = connect_while(&worker, || {
        asked.set(asked.get() + 1);
        asked.get() <= 5
    });
    let Err(RemoteError::Io(error)) = result else {
        panic!("the dial is interrupted");
    };
    assert_eq!(error.kind(), ErrorKind::Interrupted);
    assert_eq!(error.to_string(), interrupted().to_string());
}

#[test]
fn a_lookup_that_hangs_is_given_up() {
    let waiting = || {
        let (release_tx, release_rx) = mpsc::channel::<u8>();
        let work = move || release_rx.recv().map_err(io::Error::other);
        (release_tx, work)
    };
    let (_hold, work) = waiting();
    let timed_out = on_dial_thread(Duration::ZERO, &|| true, work);
    assert_eq!(timed_out.expect_err("over the limit").kind(), ErrorKind::TimedOut);

    let (_hold, work) = waiting();
    let unwanted = on_dial_thread(HOUR, &|| false, work);
    assert_eq!(unwanted.expect_err("unwanted").kind(), ErrorKind::Interrupted);

    let (release, work) = waiting();
    release.send(5).expect("the work holds the receiver");
    assert_eq!(on_dial_thread(HOUR, &|| true, work).expect("an answer"), 5);

    let failed = on_dial_thread(HOUR, &|| true, || {
        Err::<u8, _>(ErrorKind::NotFound.into())
    });
    assert_eq!(failed.expect_err("the work failed").kind(), ErrorKind::NotFound);

    let panicked = on_dial_thread(HOUR, &|| true, || -> io::Result<u8> { panic!("boom") });
    assert_eq!(
        panicked.expect_err("the work panicked").to_string(),
        "the dial ended without an answer"
    );
}

#[test]
fn a_refused_dial_thread_is_the_error_of_the_dial() {
    let fault = crate::harness_support::refuse_next_thread("remote-dial");
    let dial = || on_dial_thread(HOUR, &|| true, || Ok(5));
    let refused = dial().expect_err("the thread is refused");
    assert_eq!(refused.to_string(), "refused by the UI harness");
    assert!(fault.reached());
    assert_eq!(dial().expect("the next dial runs"), 5);
}

#[test]
fn an_address_with_a_number_needs_no_lookup() {
    let fault = crate::harness_support::refuse_next_thread("remote-dial");
    for address in ["127.0.0.1:7878", "[::1]:7878"] {
        let found = resolve(address, &|| true).expect("a numbered address");
        assert_eq!(found, [address.parse::<SocketAddr>().expect("an address")]);
    }
    assert!(!fault.reached(), "no thread was started");
    let refused = resolve("name.invalid:7878", &|| true).expect_err("the lookup needs a thread");
    assert_eq!(refused.to_string(), "refused by the UI harness");
    assert!(fault.reached());

    let late = lookup_timed_out("coord.lan:7878");
    assert_eq!(late.kind(), ErrorKind::TimedOut);
    assert_eq!(late.to_string(), "the name coord.lan was not found within 10 s");
}

#[test]
fn only_a_coordinator_that_did_not_answer_is_searched_for() {
    let no_files = WorkerSettings {
        cert_dir: "Z:/no/such/folder".into(),
        ..WorkerSettings::default()
    };
    let unreadable = cached_client_config(&no_files, true).expect_err("no certificate files");
    assert!(matches!(unreadable, RemoteError::Tls(_)), "{unreadable:?}");
    let invalid = |fault| RemoteError::Io(tls(rustls::Error::InvalidCertificate(fault)));
    let alert = |alert| tls(rustls::Error::AlertReceived(alert));
    let cases = [
        (RemoteError::Io(ErrorKind::ConnectionRefused.into()), true),
        (RemoteError::Io(ErrorKind::TimedOut.into()), true),
        (invalid(rustls::CertificateError::UnknownIssuer), true),
        (framing(FramingError::TruncatedFrame), true),
        (framing(FramingError::Io(ErrorKind::UnexpectedEof.into())), true),
        (invalid(rustls::CertificateError::Expired), false),
        (
            RemoteError::Io(alert(rustls::AlertDescription::HandshakeFailure)),
            false,
        ),
        (
            framing(FramingError::Io(alert(
                rustls::AlertDescription::CertificateRevoked,
            ))),
            false,
        ),
        (
            RemoteError::Client(ClientError::Incompatible(
                Incompatible::ProtocolVersionMismatch {
                    local: 52,
                    remote: 51,
                },
            )),
            false,
        ),
        (
            RemoteError::Client(ClientError::Refused(ErrorMsg {
                code: 1,
                message: "full".into(),
                request_id: None,
            })),
            false,
        ),
        (unreadable, false),
        (RemoteError::InvalidServerName("a b".into()), false),
        (RemoteError::NoRenderCapacity, false),
    ];
    for (error, search) in cases {
        let result = Err::<(), _>(error);
        assert_eq!(should_search(&result, true, true), search, "{:?}", result.as_ref().err());
        assert!(!should_search(&result, false, true));
        assert!(!should_search(&result, true, false));
    }
    assert!(!should_search(&Ok::<(), RemoteError>(()), true, true));
}

#[test]
fn a_refusal_wins_over_the_silence_of_another_address() {
    let ends = |first: RemoteError, second: ErrorKind| {
        let mut errors = vec![RemoteError::Io(second.into()), first];
        try_candidates(
            &["a:1".into(), "b:1".into()],
            || true,
            |_| Ok(vec!["127.0.0.1:78".parse().expect("an address")]),
            |_, _| Err::<(), _>(errors.pop().expect("one dial each")),
        )
        .expect_err("both dials fail")
    };
    let refusal = RemoteError::Client(ClientError::Incompatible(
        Incompatible::ProtocolVersionMismatch {
            local: 52,
            remote: 51,
        },
    ));
    let kept = ends(refusal, ErrorKind::TimedOut);
    assert!(
        matches!(kept, RemoteError::Client(ClientError::Incompatible(_))),
        "{kept:?}"
    );

    let broken = ends(framing(FramingError::TruncatedFrame), ErrorKind::TimedOut);
    assert!(
        matches!(&broken, RemoteError::Io(e) if e.kind() == ErrorKind::TimedOut),
        "{broken:?}"
    );

    let expired = tls(rustls::Error::InvalidCertificate(
        rustls::CertificateError::Expired,
    ));
    let certificate = ends(RemoteError::Io(expired), ErrorKind::ConnectionRefused);
    assert!(
        matches!(&certificate, RemoteError::Io(e) if e.kind() == ErrorKind::InvalidData),
        "{certificate:?}"
    );
}
