//! Tests of the enrollment wire types and the claiming client: the operator secret file,
//! address and token checks, `claim_any`'s selection rules, redaction in `Debug` output, and
//! `claim` against a stub TLS listener with a private test CA.

use super::*;
use crate::tls::{
    COORDINATOR_TLS_NAME, fingerprint,
    test_pki::{TestCa, Validity},
};
use rcgen::ExtendedKeyUsagePurpose::ServerAuth;
use std::io::Write;

#[test]
fn operator_secret_round_trips_through_its_file() {
    let dir = std::env::temp_dir().join(format!(
        "pleochroma-net-operator-secret-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let secret: [u8; OPERATOR_SECRET_LEN] = std::array::from_fn(|i| u8::try_from(i).unwrap());
    write_operator_secret(&dir, &secret).unwrap();
    assert_eq!(*read_operator_secret(&dir).unwrap(), secret);

    std::fs::write(operator_secret_path(&dir), "not hex\n").unwrap();
    assert!(read_operator_secret(&dir).is_err());

    // A sign is not a hex digit: `+a` repeated is not a secret.
    std::fs::write(operator_secret_path(&dir), format!("{}\n", "+a".repeat(32))).unwrap();
    assert!(read_operator_secret(&dir).is_err());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn claim_rejects_an_invalid_token_before_ever_touching_the_network() {
    // No listener at this address: a connection-error result would mean `claim`
    // tried to connect before validating the token.
    let err = claim("not-a-token", "127.0.0.1:1").unwrap_err();
    assert!(matches!(err, ClaimError::InvalidToken(_)), "{err}");
}

#[test]
fn claim_rejects_an_address_with_no_port() {
    let secret = [0u8; token::SECRET_LEN];
    let fp: crate::tls::Fingerprint = std::array::from_fn(|i| u8::try_from(i).unwrap());
    let token = token::encode(&secret, &fp);
    let err = claim(&token, "worker-with-no-port").unwrap_err();
    assert!(matches!(err, ClaimError::InvalidAddr(_)), "{err}");
}

/// An address that is never dialed: the tests below give the connection step their own.
fn some_addr(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

fn sample_token() -> String {
    let secret = [3u8; token::SECRET_LEN];
    let fp: crate::tls::Fingerprint = std::array::from_fn(|i| u8::try_from(i).unwrap());
    token::encode(&secret, &fp)
}

#[test]
fn claim_any_with_no_addresses_or_a_bad_code_fails_before_connecting() {
    assert_eq!(
        claim_any(&sample_token(), &[]).unwrap_err(),
        ClaimAnyError::NoAddresses
    );
    assert_eq!(
        claim_any("not-a-token", &[some_addr(1)]).unwrap_err(),
        ClaimAnyError::InvalidCode
    );
}

/// With a connection step that is refused at once, the outcome depends on neither a free
/// port, nor the operating system's refusal time, nor the wall clock.
#[test]
fn claim_any_with_only_refused_addresses_reports_refused() {
    let connect: Arc<Connect> =
        Arc::new(|_: SocketAddr| Err(io::Error::from(io::ErrorKind::ConnectionRefused)));
    let err = claim_any_with(
        &sample_token(),
        &[some_addr(1), some_addr(2)],
        CLAIM_TOTAL_TIMEOUT,
        &connect,
    )
    .unwrap_err();
    assert_eq!(err, ClaimAnyError::Refused, "{err}");

    let connect: Arc<Connect> = Arc::new(|addr: SocketAddr| {
        Err(io::Error::from(if addr.port() == 1 {
            io::ErrorKind::ConnectionRefused
        } else {
            io::ErrorKind::TimedOut
        }))
    });
    let err = claim_any_with(
        &sample_token(),
        &[some_addr(1), some_addr(2)],
        CLAIM_TOTAL_TIMEOUT,
        &connect,
    )
    .unwrap_err();
    assert_eq!(err, ClaimAnyError::Refused, "refused outranks timed out");
}

/// A host that accepts the connection and then sends one byte at a time, each well
/// inside the per-read timeout, must not hold `claim_any` past its deadline.
#[test]
fn claim_any_gives_up_on_a_peer_that_trickles_bytes() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let Ok((mut sock, _)) = listener.accept() else {
            return;
        };
        // The header of a 16 KiB handshake record, then zeros one at a time: every read
        // succeeds, but the record never completes.
        let header = [0x16u8, 0x03, 0x03, 0x40, 0x00];
        for i in 0..200 {
            let byte = header.get(i).copied().unwrap_or(0);
            if sock.write_all(&[byte]).is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    });

    let connect: Arc<Connect> =
        Arc::new(|addr: SocketAddr| TcpStream::connect_timeout(&addr, CLAIM_ANY_CONNECT_TIMEOUT));
    let started = Instant::now();
    let err =
        claim_any_with(&sample_token(), &[addr], Duration::from_secs(1), &connect).unwrap_err();
    assert_eq!(err, ClaimAnyError::AllTimedOut, "{err}");
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn claim_any_errors_have_plain_words_and_the_most_informative_one_wins() {
    assert!(ClaimAnyError::CodeExpiredOrUsed.rank() > ClaimAnyError::WrongCoordinator.rank());
    assert!(ClaimAnyError::WrongCoordinator.rank() > ClaimAnyError::Refused.rank());
    assert!(ClaimAnyError::Refused.rank() > ClaimAnyError::AllTimedOut.rank());
    let used = ClaimAnyError::CodeExpiredOrUsed.to_string();
    assert!(used.contains("already used"), "{used}");
    assert!(used.contains("someone else"), "{used}");
    let timed_out = ClaimAnyError::AllTimedOut.to_string();
    assert!(timed_out.contains("did not answer"), "{timed_out}");
}

#[test]
fn debug_output_never_shows_a_secret_or_the_key() {
    let request = EnrollRequest::Claim { secret: [0x5a; 32] };
    let text = format!("{request:?}");
    assert!(text.contains("<redacted>"), "{text}");
    assert!(!text.contains("90"), "{text}"); // 0x5a printed as a decimal byte
    let operator = format!(
        "{:?}",
        EnrollRequest::IssueAuthorized {
            name: "n".to_string(),
            operator_secret: [0x5a; 32],
        }
    );
    assert!(!operator.contains("90"), "{operator}");
    let issued = format!(
        "{:?}",
        EnrollResponse::Issued {
            token: "GW1-SECRET".to_string(),
            expires_in_secs: 180,
        }
    );
    assert!(!issued.contains("SECRET"), "{issued}");
    let claimed = format!(
        "{:?}",
        ClaimedBundle {
            ca_pem: "ca".to_string(),
            client_cert_pem: "cert".to_string(),
            client_key_pem: Zeroizing::new("PRIVATE-KEY".to_string()),
        }
    );
    assert!(!claimed.contains("PRIVATE-KEY"), "{claimed}");
    let bad = ClaimError::InvalidToken(token::TokenError::InvalidCharacter);
    assert!(!format!("{bad:?}").contains('Q'));
    assert!(!bad.to_string().contains('Q'));
}

#[test]
fn claim_error_display_distinguishes_ca_mismatch_from_an_ordinary_handshake_failure() {
    let mismatch = ClaimError::CaFingerprintMismatch {
        addr: "worker.lan:7879".to_string(),
    }
    .to_string();
    let handshake = ClaimError::Handshake {
        addr: "worker.lan:7879".to_string(),
        source: std::io::Error::other("boom"),
    }
    .to_string();
    assert_ne!(mismatch, handshake);
    assert!(mismatch.contains("attacker in the middle"), "{mismatch}");
    assert!(!handshake.contains("attacker in the middle"), "{handshake}");
}

/// The PEM check reads the first certificate and nothing else.
#[test]
fn a_ca_pem_matches_the_pin_only_by_its_first_certificate() {
    // The PEM reader only decodes base64, so a block need not hold a real certificate:
    // the three bytes of "abc" encode as "YWJj", and "def" as "ZGVm".
    let pem = "-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----\n".to_string();
    let cert = rustls::pki_types::CertificateDer::from(b"abc".to_vec());
    let pin = fingerprint(&cert);
    assert!(ca_pem_matches_pin(&pem, &pin));
    assert!(!ca_pem_matches_pin(&pem, &[0u8; 32]));
    assert!(!ca_pem_matches_pin("not a pem", &pin));
    assert!(!ca_pem_matches_pin("", &pin));
    // A second certificate does not stand in for the first.
    let other = "-----BEGIN CERTIFICATE-----\nZGVm\n-----END CERTIFICATE-----\n";
    assert!(!ca_pem_matches_pin(&format!("{other}{pem}"), &pin));
}

/// A TLS listener that behaves like the enrollment listener: it presents `chain`,
/// reads one claim request and answers with `reply`. Returns its address.
fn fake_listener(
    ca: &TestCa,
    reply: EnrollResponse,
) -> (SocketAddr, thread::JoinHandle<Option<EnrollRequest>>) {
    let leaf = ca.leaf(&[COORDINATOR_TLS_NAME], ServerAuth, Validity::Valid);
    let config = rustls::ServerConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
        .with_no_client_auth()
        .with_single_cert(vec![leaf.der.clone(), ca.der.clone()], leaf.key.clone_key())
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (sock, _) = listener.accept().ok()?;
        let conn = rustls::ServerConnection::new(Arc::new(config)).ok()?;
        let mut stream = rustls::StreamOwned::new(conn, sock);
        let request: EnrollRequest =
            crate::messages::read_message_bounded(&mut stream, 4096).ok()?;
        crate::messages::write_message(&mut stream, &reply).ok()?;
        stream.flush().ok()?;
        Some(request)
    });
    (addr, handle)
}

fn token_for(ca: &TestCa) -> String {
    token::encode(&[7u8; token::SECRET_LEN], &fingerprint(&ca.der))
}

#[test]
fn claim_returns_the_bundle_when_the_ca_is_the_pinned_one() {
    let ca = TestCa::new("pinned ca");
    let (addr, server) = fake_listener(
        &ca,
        EnrollResponse::Claimed {
            ca_pem: ca.pem.clone(),
            client_cert_pem: "client cert".to_string(),
            client_key_pem: "client key".to_string(),
        },
    );
    let bundle = claim(&token_for(&ca), &addr.to_string()).unwrap();
    assert_eq!(bundle.ca_pem, ca.pem);
    assert_eq!(bundle.client_cert_pem, "client cert");
    assert_eq!(bundle.client_key_pem.as_str(), "client key");
    let request = server.join().unwrap().expect("the server read the request");
    assert!(matches!(request, EnrollRequest::Claim { secret } if secret == [7u8; 32]));
}

/// A certified server that hands out another CA as the trust root is refused.
#[test]
fn claim_refuses_a_bundle_whose_ca_is_not_the_pinned_one() {
    let ca = TestCa::new("pinned ca");
    let other = TestCa::new("another ca");
    let (addr, server) = fake_listener(
        &ca,
        EnrollResponse::Claimed {
            ca_pem: other.pem,
            client_cert_pem: "client cert".to_string(),
            client_key_pem: "client key".to_string(),
        },
    );
    let err = claim(&token_for(&ca), &addr.to_string()).unwrap_err();
    assert!(matches!(err, ClaimError::UnexpectedResponse), "{err}");
    server.join().unwrap();
}

#[test]
fn claim_reports_a_refusal_and_a_foreign_ca_in_their_own_words() {
    let ca = TestCa::new("pinned ca");
    let (addr, server) = fake_listener(&ca, EnrollResponse::ClaimFailed);
    let err = claim(&token_for(&ca), &addr.to_string()).unwrap_err();
    assert!(matches!(err, ClaimError::Refused), "{err}");
    server.join().unwrap();

    // A listener whose chain does not contain the pinned CA is not trusted.
    let stranger = TestCa::new("stranger");
    let (addr, server) = fake_listener(&stranger, EnrollResponse::ClaimFailed);
    let err = claim(&token_for(&ca), &addr.to_string()).unwrap_err();
    assert!(
        matches!(err, ClaimError::CaFingerprintMismatch { .. }),
        "{err}"
    );
    server.join().unwrap();
}
