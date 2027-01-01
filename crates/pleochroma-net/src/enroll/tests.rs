//! Tests of the enrollment wire types and the claiming client: the operator secret file,
//! address and token checks, `claim_any`'s selection rules, redaction in `Debug` output, and
//! `claim` against a stub TLS listener with a private test CA.

use super::{
    claim_any::{Connect, StartAttempt, claim_any_with},
    *,
};
use crate::tls::{
    COORDINATOR_TLS_NAME, fingerprint,
    test_pki::{TestCa, Validity},
};
use rcgen::ExtendedKeyUsagePurpose::ServerAuth;
use std::{
    io::{Read, Write},
    net::SocketAddr,
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize},
        mpsc,
    },
    thread,
};

#[test]
fn operator_secret_round_trips_through_its_file() {
    let guard = crate::test_dir::TempDir::new("operator-secret");
    let dir = guard.path().to_path_buf();
    let secret: [u8; OPERATOR_SECRET_LEN] = std::array::from_fn(|i| u8::try_from(i).unwrap());
    write_operator_secret(&dir, &secret).unwrap();
    assert_eq!(*read_operator_secret(&dir).unwrap(), secret);

    std::fs::write(operator_secret_path(&dir), "not hex\n").unwrap();
    assert!(read_operator_secret(&dir).is_err());

    // A sign is not a hex digit: `+a` repeated is not a secret.
    std::fs::write(operator_secret_path(&dir), format!("{}\n", "+a".repeat(32))).unwrap();
    assert!(read_operator_secret(&dir).is_err());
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

/// with a connection step that is refused at once, the outcome depends on neither a
/// free port, nor the operating system's refusal time, nor the wall clock.
#[test]
fn claim_any_with_only_refused_addresses_reports_refused() {
    let connect: Arc<Connect> =
        Arc::new(|_: SocketAddr| Err(io::Error::from(io::ErrorKind::ConnectionRefused)));
    let err = claim_any_with(
        &sample_token(),
        &[some_addr(1), some_addr(2)],
        CLAIM_TOTAL_TIMEOUT,
        &connect,
        &real_clock(),
        &on_a_thread,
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
        &real_clock(),
        &on_a_thread,
    )
    .unwrap_err();
    assert_eq!(err, ClaimAnyError::Refused, "refused outranks timed out");
}

/// The starter `claim_any` uses, without the thread name.
fn on_a_thread(run: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    thread::Builder::new().spawn(run).map(drop)
}

/// A system that gives no thread at all.
fn refuse_all(run: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    drop(run);
    Err(io::Error::from(io::ErrorKind::OutOfMemory))
}

// Fails when an address whose thread is refused is dropped, or when the call panics for it.
#[test]
fn an_address_whose_thread_is_refused_is_tried_by_the_caller() {
    let calls = AtomicUsize::new(0);
    let refuse_second = |run: Box<dyn FnOnce() + Send>| {
        if calls.fetch_add(1, Ordering::SeqCst) == 1 {
            refuse_all(run)
        } else {
            on_a_thread(run)
        }
    };
    let starters: [(&str, &StartAttempt<'_>, &[u16]); 3] = [
        ("every start works", &on_a_thread, &[]),
        ("the second start is refused", &refuse_second, &[2]),
        ("every start is refused", &refuse_all, &[1, 2, 3]),
    ];
    for (case, start, on_the_caller) in starters {
        let dialed = Arc::<Mutex<Vec<(u16, thread::ThreadId)>>>::default();
        let seen = Arc::clone(&dialed);
        let connect: Arc<Connect> = Arc::new(move |addr: SocketAddr| {
            seen.lock()
                .unwrap()
                .push((addr.port(), thread::current().id()));
            Err(io::Error::from(if addr.port() == 2 {
                io::ErrorKind::ConnectionRefused
            } else {
                io::ErrorKind::TimedOut
            }))
        });
        let err = claim_any_with(
            &sample_token(),
            &[some_addr(1), some_addr(2), some_addr(3)],
            CLAIM_TOTAL_TIMEOUT,
            &connect,
            &real_clock(),
            start,
        )
        .unwrap_err();
        assert_eq!(err, ClaimAnyError::Refused, "{case}");
        let dialed = std::mem::take(&mut *dialed.lock().unwrap());
        let mut ports: Vec<u16> = dialed.iter().map(|(port, _)| *port).collect();
        ports.sort_unstable();
        assert_eq!(ports, [1, 2, 3], "{case}");
        let here: Vec<u16> = dialed
            .iter()
            .filter(|(_, id)| *id == thread::current().id())
            .map(|(port, _)| *port)
            .collect();
        assert_eq!(here, on_the_caller, "{case}");
    }
}

// Fails when the caller goes on to dial after one attempt has sent the secret.
#[test]
fn a_code_is_sent_once_when_some_attempts_run_on_the_caller() {
    let ca = TestCa::new("pinned ca");
    let (addr, server) = fake_listener(
        &ca,
        EnrollResponse::Claimed {
            ca_pem: ca.pem.clone(),
            client_cert_pem: "client cert".to_string(),
            client_key_pem: "client key".to_string().into(),
        },
    );
    let dialed = Arc::<Mutex<Vec<SocketAddr>>>::default();
    let seen = Arc::clone(&dialed);
    let connect: Arc<Connect> = Arc::new(move |to: SocketAddr| {
        seen.lock().unwrap().push(to);
        TcpStream::connect(to)
    });
    let outcome = claim_any_with(
        &token_for(&ca),
        &[addr, some_addr(1)],
        CLAIM_TOTAL_TIMEOUT,
        &connect,
        &real_clock(),
        &refuse_all,
    )
    .unwrap();
    assert_eq!(outcome.addr, addr);
    assert_eq!(outcome.bundle.client_cert_pem, "client cert");
    assert_eq!(*dialed.lock().unwrap(), [addr]);
    let request = server.join().unwrap().expect("the server read the request");
    assert!(matches!(request, EnrollRequest::Claim { .. }));
}

/// Milliseconds on a scripted clock, shared by the clock and the peer that advances it.
type FakeTime = Arc<AtomicU64>;

fn fake_clock(time: &FakeTime) -> Clock {
    let time = Arc::clone(time);
    Arc::new(move || Duration::from_millis(time.load(Ordering::SeqCst)))
}

/// How much time passes for each byte the trickling peer serves.
const TRICKLE_STEP_MS: u64 = 4_000;

/// Bytes the trickling peer holds in all (the header of a 16 KiB record, then zeros).
const TRICKLE_LEN: usize = 64;

/// A peer that serves one byte per read (the header of a 16 KiB handshake record, then
/// zeros, so the record never completes), lets four seconds pass on the shared fake clock
/// with each read, accepts every write and records every limit it is given.
struct TricklePeer {
    served: usize,
    time: FakeTime,
    read_limits: Arc<Mutex<Vec<Duration>>>,
    write_limits: Arc<Mutex<Vec<Duration>>>,
}

impl TricklePeer {
    fn new(time: &FakeTime, read_limits: &Arc<Mutex<Vec<Duration>>>) -> Self {
        Self {
            served: 0,
            time: Arc::clone(time),
            read_limits: Arc::clone(read_limits),
            write_limits: Arc::default(),
        }
    }
}

impl Read for TricklePeer {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        const HEADER: [u8; 5] = [0x16, 0x03, 0x03, 0x40, 0x00];
        if self.served >= TRICKLE_LEN {
            return Ok(0);
        }
        buf[0] = HEADER.get(self.served).copied().unwrap_or(0);
        self.served += 1;
        self.time.fetch_add(TRICKLE_STEP_MS, Ordering::SeqCst);
        Ok(1)
    }
}

impl Write for TricklePeer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl TimedIo for TricklePeer {
    fn set_read_limit(&mut self, limit: Duration) -> io::Result<()> {
        self.read_limits.lock().unwrap().push(limit);
        Ok(())
    }

    fn set_write_limit(&mut self, limit: Duration) -> io::Result<()> {
        self.write_limits.lock().unwrap().push(limit);
        Ok(())
    }
}

/// a peer that sends one byte per read, each well inside the per-read limit, is cut off
/// by the one absolute deadline of the single-address `claim`. Exactly four reads are served
/// (at 0, 4, 8 and 12 s); each is limited to the time left, capped at 10 s; the next call
/// fails before the transport is touched. Code without the absolute deadline reads on to the
/// end of the script and ends in `UnexpectedEof`.
#[test]
fn claim_gives_up_on_a_peer_that_trickles_bytes() {
    let time = FakeTime::default();
    let read_limits = Arc::<Mutex<Vec<Duration>>>::default();
    let connect =
        |_: &str| -> io::Result<TricklePeer> { Ok(TricklePeer::new(&time, &read_limits)) };
    let err = claim_with(
        &sample_token(),
        "127.0.0.1:7879",
        CLAIM_TOTAL_TIMEOUT,
        &connect,
        fake_clock(&time),
    )
    .unwrap_err();
    assert!(
        matches!(
            &err,
            ClaimError::Handshake { source, .. } if source.kind() == io::ErrorKind::TimedOut
        ),
        "{err:?}"
    );
    let secs = Duration::from_secs;
    assert_eq!(
        *read_limits.lock().unwrap(),
        [secs(10), secs(10), secs(7), secs(3)]
    );
    assert_eq!(time.load(Ordering::SeqCst), 4 * TRICKLE_STEP_MS);
}

/// the same trickling peer behind `claim_any`: its attempt ends at the deadline and the
/// call reports a timeout, not a failed handshake after the script is read to its end.
#[test]
fn claim_any_gives_up_on_a_peer_that_trickles_bytes() {
    let time = FakeTime::default();
    let read_limits = Arc::<Mutex<Vec<Duration>>>::default();
    let connect: Arc<Connect<TricklePeer>> = {
        let (time, read_limits) = (Arc::clone(&time), Arc::clone(&read_limits));
        Arc::new(move |_: SocketAddr| Ok(TricklePeer::new(&time, &read_limits)))
    };
    let err = claim_any_with(
        &sample_token(),
        &[some_addr(1)],
        CLAIM_TOTAL_TIMEOUT,
        &connect,
        &fake_clock(&time),
        &on_a_thread,
    )
    .unwrap_err();
    assert_eq!(err, ClaimAnyError::AllTimedOut, "{err}");
    assert_eq!(
        read_limits.lock().unwrap().len(),
        4,
        "four reads, then the deadline"
    );
}

/// `claim_any` returns at its own deadline (connect time plus the total) when no address
/// has answered, whatever the addresses still do. The clock is scripted: the first call (the
/// start) reads 0, every later one reads an hour; the connection step blocks until released.
#[test]
fn claim_any_gives_up_when_no_address_answers_in_time() {
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (release_rx, done_tx) = (Mutex::new(release_rx), Mutex::new(done_tx));
    let connect: Arc<Connect<TricklePeer>> =
        Arc::new(move |_: SocketAddr| -> io::Result<TricklePeer> {
            release_rx.lock().unwrap().recv().ok();
            done_tx.lock().unwrap().send(()).ok();
            Err(io::Error::from(io::ErrorKind::ConnectionRefused))
        });
    let calls = Arc::new(AtomicUsize::new(0));
    let clock: Clock = Arc::new(move || {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            Duration::ZERO
        } else {
            Duration::from_secs(3600)
        }
    });
    let err = claim_any_with(
        &sample_token(),
        &[some_addr(1)],
        CLAIM_TOTAL_TIMEOUT,
        &connect,
        &clock,
        &on_a_thread,
    )
    .unwrap_err();
    assert_eq!(err, ClaimAnyError::AllTimedOut, "{err}");
    // The attempt was still blocked in its connect: let it finish and wait for it.
    release_tx.send(()).unwrap();
    done_rx.recv().unwrap();
}

/// a TCP stream takes the limits through [`TimedIo`], and a zero limit is an error (the
/// deadline code never passes one: it fails with `TimedOut` first).
#[test]
fn a_tcp_stream_takes_the_limits() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (_peer, _) = listener.accept().unwrap();
    client.set_read_limit(Duration::from_secs(7)).unwrap();
    assert_eq!(client.read_timeout().unwrap(), Some(Duration::from_secs(7)));
    client.set_write_limit(Duration::from_secs(5)).unwrap();
    assert_eq!(
        client.write_timeout().unwrap(),
        Some(Duration::from_secs(5))
    );
    assert!(client.set_read_limit(Duration::ZERO).is_err());
    assert!(client.set_write_limit(Duration::ZERO).is_err());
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

/// the PEM check reads the first certificate and nothing else.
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

/// the encoded claim request lives in a fixed, wiping buffer that already holds the whole
/// request, so the secret is never copied into a buffer that grows and is freed unwiped.
#[test]
fn the_claim_request_is_encoded_into_a_fixed_wiping_buffer() {
    let request = EnrollRequest::Claim { secret: [9u8; 32] };
    let (buffer, used) = encode_claim_request(&request).unwrap();
    assert_eq!(buffer.len(), CLAIM_REQUEST_BUFFER);
    assert!(used > 32 && used <= CLAIM_REQUEST_BUFFER, "{used}");
    assert!(buffer[used..].iter().all(|b| *b == 0));
    let back: EnrollRequest = postcard::from_bytes(&buffer[..used]).unwrap();
    assert!(matches!(back, EnrollRequest::Claim { secret } if secret == [9u8; 32]));
}

/// the operator secret line (hex and newline) is built with room for its newline, so the
/// 64-byte hex text is not reallocated (and freed unwiped) by the push of `\n`.
#[test]
fn the_operator_secret_line_is_built_without_reallocating() {
    let secret: [u8; OPERATOR_SECRET_LEN] = std::array::from_fn(|i| u8::try_from(i).unwrap());
    let line = operator_secret_line(&secret);
    assert_eq!(line.len(), OPERATOR_SECRET_LEN * 2 + 1);
    assert!(line.ends_with('\n'));
    assert_eq!(line.capacity(), line.len());
}

/// A TLS listener that behaves like the enrollment listener: it presents `chain`,
/// reads one claim request and answers with `reply`. Returns its address.
fn fake_listener(
    ca: &TestCa,
    reply: EnrollResponse,
) -> (SocketAddr, thread::JoinHandle<Option<EnrollRequest>>) {
    let leaf = ca.leaf(&[COORDINATOR_TLS_NAME], ServerAuth, Validity::Valid);
    let config = rustls::ServerConfig::builder_with_provider(crate::tls::crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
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

// Would fail if the key text of a reply stayed in memory after the reply dropped, or if the bytes
// of the reply changed from those of a plain string field.
#[test]
fn a_reply_key_is_taken_and_wiped_on_drop_and_travels_as_a_plain_string() {
    let mut secret = SecretText::new("PRIVATE-KEY".to_string());
    assert_eq!(format!("{secret:?}"), "<redacted>");
    let taken = secret.take();
    assert_eq!(taken, "PRIVATE-KEY");
    assert_eq!(secret.as_str(), "", "nothing is left for the drop to wipe");

    // The drop wipes what is still there: `zeroize` by hand on a copy shows what it does.
    let mut copy = SecretText::new("PRIVATE-KEY".to_string());
    copy.0.zeroize();
    assert_eq!(copy.as_str(), "");

    // Same bytes as a plain `String` in that place.
    let wrapped = postcard::to_allocvec(&SecretText::new("abc".to_string())).unwrap();
    assert_eq!(wrapped, postcard::to_allocvec(&"abc".to_string()).unwrap());
    let back: SecretText = postcard::from_bytes(&wrapped).unwrap();
    assert_eq!(back.as_str(), "abc");
}

// Would fail if the server's reply bytes differed from the owned variant's (the client would
// decode something else), or if the key were encoded into a buffer that is not wiped.
#[test]
fn a_claimed_reply_is_encoded_without_a_plain_key_copy_to_the_same_wire_bytes() {
    let owned = EnrollResponse::Claimed {
        ca_pem: "CA PEM".to_string(),
        client_cert_pem: "CERT PEM".to_string(),
        client_key_pem: "KEY PEM".to_string().into(),
    };
    let mut expected = Vec::new();
    crate::messages::write_message(&mut expected, &owned).unwrap();

    crate::messages::wipe_seam::take();
    let mut actual = Vec::new();
    write_claimed_reply(&mut actual, "CA PEM", "CERT PEM", "KEY PEM").unwrap();
    assert_eq!(actual, expected, "no protocol change");

    // The encode buffer was wiped as a whole, right after the frame was written.
    let (used, all_zero) = crate::messages::wipe_seam::take().expect("a wipe ran");
    assert_eq!(
        used + 4,
        actual.len(),
        "the wiped region is the encoded payload"
    );
    assert!(all_zero, "the encode buffer reads zero after the wipe");

    // And the client reads it back as the owned variant.
    let back: EnrollResponse = crate::messages::read_message(&mut actual.as_slice()).unwrap();
    assert!(matches!(back, EnrollResponse::Claimed { .. }));
}

// Would fail if a reply too big for the bounded buffer were written anyway (growing a plain Vec).
#[test]
fn a_claimed_reply_larger_than_the_reply_limit_is_refused_not_grown() {
    let huge = "A".repeat(MAX_CLAIM_REPLY_LEN as usize);
    let mut sink = Vec::new();
    let err = write_claimed_reply(&mut sink, &huge, "cert", "key").unwrap_err();
    assert!(
        matches!(err, crate::messages::NetError::Postcard(_)),
        "{err:?}"
    );
    assert!(sink.is_empty(), "nothing is written for a refused reply");
}

fn token_for(ca: &TestCa) -> String {
    token::encode(&[7u8; token::SECRET_LEN], &fingerprint(&ca.der))
}

/// the same exchange with the pinned CA gives the bundle (the control of the refusal test).
#[test]
fn claim_returns_the_bundle_when_the_ca_is_the_pinned_one() {
    let ca = TestCa::new("pinned ca");
    let (addr, server) = fake_listener(
        &ca,
        EnrollResponse::Claimed {
            ca_pem: ca.pem.clone(),
            client_cert_pem: "client cert".to_string(),
            client_key_pem: "client key".to_string().into(),
        },
    );
    let bundle = claim(&token_for(&ca), &addr.to_string()).unwrap();
    assert_eq!(bundle.ca_pem, ca.pem);
    assert_eq!(bundle.client_cert_pem, "client cert");
    assert_eq!(bundle.client_key_pem.as_str(), "client key");
    let request = server.join().unwrap().expect("the server read the request");
    assert!(matches!(request, EnrollRequest::Claim { secret } if secret == [7u8; 32]));
}

/// a certified server that hands out another CA as the trust root is refused. The test
/// fails when the `ca_pem_matches_pin` check in `claim_on_socket` is removed: `claim` then
/// returns the foreign bundle.
#[test]
fn claim_refuses_a_bundle_whose_ca_is_not_the_pinned_one() {
    let ca = TestCa::new("pinned ca");
    let other = TestCa::new("another ca");
    let (addr, server) = fake_listener(
        &ca,
        EnrollResponse::Claimed {
            ca_pem: other.pem,
            client_cert_pem: "client cert".to_string(),
            client_key_pem: "client key".to_string().into(),
        },
    );
    let err = claim(&token_for(&ca), &addr.to_string()).unwrap_err();
    assert!(matches!(err, ClaimError::UnexpectedResponse), "{err}");
    server.join().unwrap();
}

/// A listener that answers a claim with its refusal text (what it does for a request over the
/// size limit) is reported as a refusal that carries the reason, not as an unexpected reply. Fails
/// when an `IssueRefused` answer maps to `UnexpectedResponse` again.
#[test]
fn claim_reports_a_listener_refusal_with_its_reason() {
    let ca = TestCa::new("pinned ca");
    let reason = "the request is 5000 bytes, over the 4096-byte limit of one enrollment request";
    let (addr, server) = fake_listener(
        &ca,
        EnrollResponse::IssueRefused {
            reason: reason.to_string(),
        },
    );
    let err = claim(&token_for(&ca), &addr.to_string()).unwrap_err();
    assert!(
        matches!(&err, ClaimError::Rejected { reason: given } if given == reason),
        "{err}"
    );
    assert!(err.to_string().contains(reason), "{err}");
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
