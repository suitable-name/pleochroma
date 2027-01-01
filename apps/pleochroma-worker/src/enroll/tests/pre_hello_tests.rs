//! The enrollment listener's time bounds before the request is read: the deadline under its TLS
//! stream (the handshake of a peer that checks no certificate) and the shorter deadline of the
//! request phase. The clock is moved by hand; nothing here waits for a deadline.

use super::{DuplexHalf, real_config};
use crate::{
    blocks::{clock::Clock, thread_start::spawn_named},
    enroll::{
        connection::{
            AppendFn, ENROLL_REQUEST_TIMEOUT, MAX_ENROLL_REQUEST_LEN, accept_enroll_tls_on,
            complete_enroll_handshake, handle_enroll_connection, handle_enroll_connection_on,
        },
        registry::EnrollRegistry,
    },
    pki,
    serve::{HANDSHAKE_TIMEOUT, PreHelloSocket},
    test_support::clock::ManualClock,
};
use pleochroma_net::{
    enroll::{EnrollRequest, EnrollResponse},
    messages::{read_message, write_message},
};
use std::{
    io::{self, Cursor, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

/// How long a test waits for a server thread that should have ended at once. Only a regression
/// reaches it (the thread is then still waiting for a peer that has gone quiet).
const HANG_BOUND: Duration = Duration::from_secs(30);

/// A peer that sends the header of a large TLS handshake record and then trickles its body
/// leaves the TLS handshake of the enrollment listener at the deadline of the socket under the
/// stream, whatever the socket timeout says. Fails when the handshake reads a raw stream (the
/// clock is then never consulted and the thread waits for the peer).
#[test]
fn a_handshake_trickled_to_the_enrollment_listener_is_cut_off_at_the_deadline() {
    let (_temp, config) = real_config("enroll-handshake-trickle");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let clock = Arc::new(ManualClock::new());
    let deadline = clock.now() + HANDSHAKE_TIMEOUT;
    let server_clock = Arc::clone(&clock);
    let tls_config = Arc::clone(&config.tls_config);
    let (done_tx, done_rx) = mpsc::channel::<io::Result<()>>();
    let server = spawn_named("enroll-handshake-server", move || {
        let (stream, _) = listener.accept().expect("accept");
        let socket = PreHelloSocket::with_clock(stream, deadline, server_clock);
        let outcome = complete_enroll_handshake(socket, &tls_config).map(|_| ());
        let _ = done_tx.send(outcome);
    })
    .expect("the server thread starts");

    let mut peer = TcpStream::connect(addr).expect("connect");
    // A handshake record header that claims 16 KiB, and one byte of its body.
    peer.write_all(&[0x16, 0x03, 0x01, 0x40, 0x00, 0x01])
        .expect("the header is sent");
    clock.advance(HANDSHAKE_TIMEOUT + Duration::from_secs(1));
    // The next byte comes inside any socket timeout; the server may already have ended.
    let _ = peer.write_all(&[0x01]);

    let outcome = done_rx.recv_timeout(HANG_BOUND);
    drop(peer);
    server.join().expect("the server thread ends");
    let outcome = outcome.expect("the handshake was cut off at the deadline, not left waiting");
    let error = outcome.expect_err("the record never completes");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
}

/// After the handshake the request phase has the shorter deadline of its own, and a peer that
/// then trickles a record is cut off when the clock passes it, though the handshake's deadline
/// is far off. Fails when `accept_enroll_tls_on` leaves the handshake deadline in force.
#[test]
fn a_record_trickled_after_the_enrollment_handshake_is_cut_off_at_the_request_deadline() {
    let (temp, config) = real_config("enroll-request-trickle");
    let ca = pleochroma_net::tls::load_ca(&temp.join(pki::CA_CERT_FILE)).expect("the CA");
    let client_config = Arc::new(
        rustls::ClientConfig::builder_with_provider(pleochroma_net::tls::crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3")
            .with_root_certificates(ca)
            .with_no_client_auth(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let clock = Arc::new(ManualClock::new());
    let deadline = clock.now() + HANDSHAKE_TIMEOUT;
    let server_clock = Arc::clone(&clock);
    let tls_config = Arc::clone(&config.tls_config);
    // The server says when its side of the handshake is done, and whether the request phase runs
    // under the request deadline counted from that moment on the socket's clock.
    let (handshaken_tx, handshaken_rx) = mpsc::channel::<bool>();
    let (done_tx, done_rx) = mpsc::channel::<io::Result<usize>>();
    let server = spawn_named("enroll-request-server", move || {
        let (stream, _) = listener.accept().expect("accept");
        let socket_clock = Arc::clone(&server_clock);
        let socket = PreHelloSocket::with_clock(stream, deadline, socket_clock);
        let mut tls = accept_enroll_tls_on(socket, &tls_config, None)
            .expect("the handshake finishes inside the budget");
        let expected = server_clock.now() + ENROLL_REQUEST_TIMEOUT;
        let _ = handshaken_tx.send(tls.sock.deadline() == Some(expected));
        let mut byte = [0_u8; 1];
        let outcome = tls.read(&mut byte);
        let _ = done_tx.send(outcome);
    })
    .expect("the server thread starts");

    let mut tcp = TcpStream::connect(addr).expect("connect");
    let mut conn = rustls::ClientConnection::new(
        client_config,
        rustls::pki_types::ServerName::from(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)),
    )
    .expect("a client connection");
    conn.complete_io(&mut tcp)
        .expect("the client side of the handshake");
    assert!(
        handshaken_rx
            .recv()
            .expect("the server finishes its side of the handshake"),
        "the request phase must run under the request deadline"
    );
    // An application-data record header that claims 16000 bytes, one byte of the body, then the
    // request deadline passes (the handshake's is still far off) and one more byte arrives.
    tcp.write_all(&[0x17, 0x03, 0x03, 0x3e, 0x80, 0x00])
        .expect("the header is sent");
    clock.advance(ENROLL_REQUEST_TIMEOUT + Duration::from_secs(1));
    let _ = tcp.write_all(&[0x00]);

    let outcome = done_rx.recv_timeout(HANG_BOUND);
    drop((tcp, conn));
    server.join().expect("the server thread ends");
    let outcome = outcome.expect("the request phase was cut off at its deadline");
    let error = outcome.expect_err("the record never completes");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
}

/// A stream that gives its bytes one per read and moves the clock `after_first` on its second
/// read, as a peer that stalls between two bytes of its request.
struct Stalling {
    bytes: Cursor<Vec<u8>>,
    clock: Arc<ManualClock>,
    after_first: Duration,
    reads: usize,
    out: Vec<u8>,
}

impl Stalling {
    fn new(bytes: Vec<u8>, clock: &Arc<ManualClock>, after_first: Duration) -> Self {
        Self {
            bytes: Cursor::new(bytes),
            clock: Arc::clone(clock),
            after_first,
            reads: 0,
            out: Vec::new(),
        }
    }
}

impl Read for Stalling {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.reads == 1 {
            self.clock.advance(self.after_first);
        }
        self.reads += 1;
        let one = buf.len().min(1);
        self.bytes.read(&mut buf[..one])
    }
}

impl crate::blocks::deadline_stream::TimeoutWrite for Stalling {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl Write for Stalling {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.out.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs one request, delivered a byte per read, through the handler on a hand-driven clock that
/// moves `after_first` after the first byte. Returns the handler's result and what it wrote.
fn run_stalling_request(after_first: Duration) -> (Result<(), String>, Vec<u8>) {
    let mut request = Vec::new();
    write_message(&mut request, &EnrollRequest::Claim { secret: [1; 32] }).expect("encoded");
    let clock = Arc::new(ManualClock::new());
    let mut stream = Stalling::new(request, &clock, after_first);
    let append: &AppendFn = &|_, _, _, _| Ok(());
    let result = handle_enroll_connection_on(
        &mut stream,
        &EnrollRegistry::new(),
        Path::new("."),
        None,
        None,
        append,
        &*clock,
    );
    (result, stream.out)
}

/// The request phase of `handle_enroll_connection_with` is bounded by the request deadline on its
/// clock: a request that is still incomplete when [`ENROLL_REQUEST_TIMEOUT`] has passed is cut
/// off, one that stalls for less is served. Fails when the handler uses no deadline, a longer
/// one (the handshake's) or one on another clock.
#[test]
fn an_enrollment_request_that_stalls_past_the_request_deadline_is_cut_off() {
    let (served, reply) = run_stalling_request(
        ENROLL_REQUEST_TIMEOUT
            .checked_sub(Duration::from_secs(1))
            .expect("the request deadline is longer than a second"),
    );
    served.expect("a request that stalls for less than the deadline is served");
    let reply: EnrollResponse = read_message(&mut Cursor::new(reply)).expect("a reply");
    assert!(matches!(reply, EnrollResponse::ClaimFailed), "{reply:?}");

    let (cut, reply) = run_stalling_request(ENROLL_REQUEST_TIMEOUT);
    let error = cut.expect_err("a request that stalls up to the deadline is cut off");
    assert!(error.contains("deadline exceeded"), "{error}");
    assert!(reply.is_empty(), "nothing is answered to half a request");
}

/// An enrollment request one byte over the limit is answered with a refusal that names the size
/// it claimed and the limit, and the connection ends with nothing after it.
#[test]
fn an_oversized_enrollment_request_is_answered_with_the_limit() {
    let len = MAX_ENROLL_REQUEST_LEN + 1;
    let mut duplex = DuplexHalf::new(len.to_le_bytes().to_vec());
    let result = handle_enroll_connection(
        &mut duplex,
        &EnrollRegistry::new(),
        Path::new("."),
        None,
        None,
    );
    assert!(result.is_err(), "the connection ends with an error");

    let mut out = Cursor::new(duplex.out);
    let reply: EnrollResponse = read_message(&mut out).expect("the refusal is written");
    let EnrollResponse::IssueRefused { reason } = reply else {
        panic!("a refusal that carries text, got {reply:?}");
    };
    assert!(
        reason.contains(&len.to_string()) && reason.contains(&MAX_ENROLL_REQUEST_LEN.to_string()),
        "the refusal names the claimed size and the limit: {reason}"
    );
    assert_eq!(
        usize::try_from(out.position()).expect("fits"),
        out.get_ref().len(),
        "the connection ends after the refusal"
    );
}

/// A request exactly at the limit is not answered as oversized (it is then read, and this one is
/// cut short): nothing is written for it.
#[test]
fn an_enrollment_request_at_the_limit_is_not_answered_as_oversized() {
    let mut duplex = DuplexHalf::new(MAX_ENROLL_REQUEST_LEN.to_le_bytes().to_vec());
    let result = handle_enroll_connection(
        &mut duplex,
        &EnrollRegistry::new(),
        Path::new("."),
        None,
        None,
    );
    assert!(result.is_err(), "the frame is cut short");
    assert!(duplex.out.is_empty(), "{:?}", duplex.out);
}
