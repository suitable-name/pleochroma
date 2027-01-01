//! The time bounds of a connection, over real loopback sockets and the real accept path: the
//! handshake, the wait for `HELLO`, the idle wait between requests and every write bound.
//!
//! Each test starts a server whose [`ConnectionTimeouts`] are 200 ms where the production ones are
//! seconds, bound to port 0, and puts a peer in front of it that stalls: it connects and then
//! sends nothing, or sends requests and never reads a reply to them. What each test asserts is the server's
//! own doing and nothing it has to be waited for with a sleep: the connection ends (the peer reads
//! the end), the slot it held comes back (a server with `--max-connections 1` welcomes a new
//! connection, polled with [`wait_for`]) and the shutdown report is clean.
//!
//! Only the bound a test is about is shortened; the others stay at their production value, so a
//! change that ignores the context for that one bound leaves the test waiting past [`STALL_WAIT`], which
//! is shorter than every production bound. Each test names the change that breaks it.

mod peer_end;

use super::{
    fixtures::{connect_client, live_progressive, tiny_scene},
    mtls::{client_config_from, loopback_server_name},
};
use crate::{
    cli::{ComputeMode, ServeArgs},
    serve::ConnectionTimeouts,
    test_support::{
        FAST_LIVENESS, ServerFixture, WAIT, scene,
        server::{tls_client, wait_for},
    },
};
use pleochroma_net::{
    handshake,
    messages::{
        BatchItem, BatchRenderRequest, BatchReply, ClientMessage, FrameHeader, Hello,
        PatternScoreRequest, PayloadEncoding, PeerRole, RenderRequest, RequestIntent, RiRangeRequest,
        StreamEvent, TiltCurvesRequest, Welcome, read_control_message, read_message,
        write_hello_message, write_message,
    },
};
use socket2::{Domain, Socket, Type};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    path::Path,
    time::{Duration, Instant},
};

/// The short value of the bound a test is about.
const BOUND: Duration = Duration::from_millis(200);

/// The bound of a test whose peer still has work to do inside it (finishing a TLS handshake,
/// sending a request after `WELCOME`): long enough that a loaded machine finishes that work
/// before the server's bound cuts the connection, so the cut-off the test is about is the only
/// thing the bound decides. The outcomes the tests assert are never elapsed times.
const SETUP_BOUND: Duration = Duration::from_secs(2);

/// How long a test waits for the server to end a stalled connection: shorter than every
/// production bound, longer than [`SETUP_BOUND`] by a margin for a loaded machine.
const STALL_WAIT: Duration = Duration::from_secs(8);

/// The deadline of a shutdown.
const DEADLINE: Duration = Duration::from_secs(5);

/// Pictures per batch of the batch write-bound test: the floor of a connection's batch credits
/// (`stream_hub::MIN_CREDITS`), so every batch is admitted.
const BATCH_ITEMS: usize = crate::serve::stream_hub::MIN_CREDITS;

/// Pixels per side of a picture of the batch write-bound test.
const BATCH_SIDE: u32 = 96;

/// One connection at a time, one pre-authentication slot, and a worker that renders on the CPU.
const fn one_slot(args: &mut ServeArgs) {
    args.max_connections = 1;
    args.max_preauth_per_ip = 1;
    args.render = true;
    args.compute_mode = ComputeMode::OnlyCpu;
}

/// True when a new connection to `addr` is welcomed: the slot is free.
fn slot_is_free(addr: SocketAddr) -> bool {
    let mut client = connect_client(addr);
    write_hello_message(&mut client, &handshake::local_hello()).is_ok()
        && read_message::<_, Welcome>(&mut client).is_ok()
}

/// True when a mutual-TLS viewer with the bundle in `bundle` is welcomed.
fn tls_slot_is_free(addr: SocketAddr, bundle: &Path) -> bool {
    let mut client = tls_client(addr, bundle);
    write_message(&mut client, &handshake::local_hello()).is_ok()
        && read_message::<_, Welcome>(&mut client).is_ok()
}

fn assert_slot_released(addr: SocketAddr, what: &str) {
    assert!(
        wait_for(STALL_WAIT, || slot_is_free(addr)),
        "{what}: the connection was not ended, its slot is still taken"
    );
}

/// Reads `client` to its end within [`STALL_WAIT`]. The server ended the connection only when
/// the read sees an end of stream or a reset; a timeout or any other failure fails the test.
fn assert_ended(mut client: TcpStream, what: &str) {
    let ended =
        peer_end::read_to_peer_end(&mut client, STALL_WAIT, Instant::now, |socket, left| {
            socket.set_read_timeout(Some(left))
        });
    if let Err(failure) = ended {
        panic!("{what}: the end of the connection was not seen: {failure:?}");
    }
}

fn assert_clean_shutdown(fixture: &ServerFixture) {
    let report = fixture.shutdown(DEADLINE);
    assert!(report.is_clean(), "{report:?}");
}

/// The peer reads WELCOME before stalling so a successful slot probe cannot race its
/// admission. Its receive queue and the server's send queue both need to be small.
fn stalled_client(addr: SocketAddr, zoning: bool) -> TcpStream {
    let hello = if zoning {
        handshake::local_hello_zoning()
    } else {
        handshake::local_hello()
    };
    stalled_client_with_hello(addr, &hello).0
}

fn stalled_client_with_hello(addr: SocketAddr, hello: &Hello) -> (TcpStream, Welcome) {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, None).expect("a socket");
    socket
        .set_recv_buffer_size(4096)
        .expect("a small receive buffer");
    socket.connect(&addr.into()).expect("the server accepts");
    let mut client = TcpStream::from(socket);
    client
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("a read timeout");
    write_hello_message(&mut client, hello).expect("the HELLO is sent");
    let frame = pleochroma_net::framing::read_frame(&mut client).expect("the server replies");
    let (body, _) = pleochroma_net::messages::split_welcome_tail(frame);
    let welcome = postcard::from_bytes(&body).expect("the stalled peer owns the slot");
    (client, welcome)
}

/// The request as it goes on the wire.
fn encoded(request: &ClientMessage) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_message(&mut bytes, request).expect("the request is encoded");
    bytes
}

/// Sends `bytes` (again and again with `repeat`) until a write fails for another reason than a
/// full path, which means the server ended the connection. A write that waits for room waits: the
/// server decides when it ends.
fn flood(mut client: TcpStream, bytes: &[u8], repeat: bool) {
    loop {
        match client.write_all(bytes) {
            Ok(()) if repeat => {}
            Ok(()) | Err(_) => return,
        }
    }
}

/// Shuts the socket down on a panic of the test, so the writer of a [`flood`] ends and the thread
/// scope can be left.
struct ReleaseOnPanic(TcpStream);

impl Drop for ReleaseOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.0.shutdown(Shutdown::Both);
        }
    }
}

/// A server with `timeouts` and a peer that stops reading after `request`, sent over and over
/// with `repeat`: the connection ends, its slot comes back and the shutdown is clean. The writer
/// runs on a scoped thread until the server ends the connection; the test polls the slot, then
/// joins the writer.
fn assert_stalled_reader_is_dropped(
    label: &str,
    timeouts: ConnectionTimeouts,
    zoning: bool,
    request: &ClientMessage,
    repeat: bool,
) {
    // A small receive window alone still lets the kernel queue megabytes on the sender.
    // Backpressure must depend on a few replies, not the rendering rate under parallel load.
    let timeouts = ConnectionTimeouts {
        send_buffer_bytes: Some(4096),
        ..timeouts
    };
    let fixture = ServerFixture::with_timeouts(label, timeouts, one_slot);
    let client = stalled_client(fixture.viewer_addr, zoning);
    let bytes = encoded(request);
    std::thread::scope(|scope| {
        let _release = ReleaseOnPanic(client.try_clone().expect("a second handle"));
        let writer = client.try_clone().expect("a handle for the writer");
        scope.spawn(move || flood(writer, &bytes, repeat));
        assert_slot_released(fixture.viewer_addr, label);
    });
    assert_ended(client, label);
    assert_clean_shutdown(&fixture);
}

/// A scene the server refuses at once with a small error reply: cheap to answer thousands of times.
fn refused_scene() -> pleochroma_net::SceneState {
    let mut scene = tiny_scene();
    scene.planes.clear();
    scene
}

/// The timeouts with only the standing write bound shortened.
fn standing_only() -> ConnectionTimeouts {
    ConnectionTimeouts::default().with_standing_write(BOUND)
}

// ---- the wait for HELLO ----

/// A peer that connects to the insecure viewer port and trickles two bytes of a `HELLO` frame is
/// cut off at the handshake bound and its slot comes back. Fails when the insecure branch of
/// `serve_accepted` reads the `HELLO` under `HANDSHAKE_TIMEOUT` instead of
/// `ConnectionTimeouts::handshake` (`handshake::read_and_check_hello_within` or
/// `apply_handshake_timeout_within` given the constant).
#[test]
fn a_slow_hello_on_the_viewer_port_is_cut_off_at_the_handshake_bound() {
    let fixture = ServerFixture::with_timeouts(
        "slow-hello",
        ConnectionTimeouts::default().with_handshake(SETUP_BOUND),
        one_slot,
    );
    let mut client = connect_client(fixture.viewer_addr);
    client.write_all(&[0, 0]).expect("two bytes of a frame");

    assert_slot_released(fixture.viewer_addr, "a slow HELLO");
    assert_ended(client, "a slow HELLO");
    assert_clean_shutdown(&fixture);
}

/// A peer that finishes the TLS handshake and then sends no `HELLO` is cut off at the handshake
/// bound: the `HELLO` wait of `handle_viewer_connection` takes its bound from the context. Fails
/// when `handle_viewer_connection` reads the `HELLO` under `HANDSHAKE_TIMEOUT` instead of
/// `ctx.timeouts.handshake`.
#[test]
fn a_silent_peer_after_the_tls_handshake_is_cut_off_at_the_handshake_bound() {
    let fixture = ServerFixture::coordinator_timed(
        "silent-after-tls",
        FAST_LIVENESS,
        ConnectionTimeouts::default().with_handshake(SETUP_BOUND),
        one_slot,
    );
    let bundle = fixture.bundle("viewer", PeerRole::Viewer);
    let mut client = tls_client(fixture.viewer_addr, &bundle);
    client
        .conn
        .complete_io(&mut client.sock)
        .expect("the handshake finishes");

    assert!(
        wait_for(STALL_WAIT, || tls_slot_is_free(
            fixture.viewer_addr,
            &bundle
        )),
        "the silent connection kept its slot"
    );
    assert_ended(client.sock, "a silent peer after the TLS handshake");
    assert_clean_shutdown(&fixture);
}

// ---- the TLS handshake ----

/// A TLS peer that connects and sends nothing is cut off at the handshake bound and its
/// pre-authentication slot comes back (one slot per address, so the next viewer is refused until
/// it does). Fails when `serve_tls_connection` or `admit_connection` bounds the handshake with
/// the `HANDSHAKE_TIMEOUT` constant instead of `shared.timeouts.handshake`.
#[test]
fn a_tls_peer_that_sends_nothing_is_cut_off_at_the_handshake_bound() {
    let fixture = ServerFixture::coordinator_timed(
        "loris-silent",
        FAST_LIVENESS,
        ConnectionTimeouts::default().with_handshake(BOUND),
        one_slot,
    );
    let bundle = fixture.bundle("viewer", PeerRole::Viewer);
    let client = connect_client(fixture.viewer_addr);

    assert!(
        wait_for(STALL_WAIT, || tls_slot_is_free(
            fixture.viewer_addr,
            &bundle
        )),
        "the silent connection kept its pre-authentication slot"
    );
    assert_ended(client, "a TLS peer that sends nothing");
    assert_clean_shutdown(&fixture);
}

/// The server's side of a TLS handshake that the peer never finishes: the `ClientHello` is sent
/// and the server's answer read (so the server is inside the handshake), then nothing more.
fn stalled_tls_handshake(fixture: &ServerFixture, bundle: &Path) -> TcpStream {
    let config = client_config_from(fixture.pki(), bundle);
    let mut tcp = connect_client(fixture.viewer_addr);
    let mut conn =
        rustls::ClientConnection::new(config, loopback_server_name()).expect("a client connection");
    while conn.wants_write() {
        conn.write_tls(&mut tcp).expect("the ClientHello is sent");
    }
    conn.read_tls(&mut tcp)
        .expect("the server answers the ClientHello");
    tcp
}

/// A TLS peer that starts the handshake and stops halfway (the slow-loris peer proper) is cut off
/// at the handshake bound and its slot comes back. Fails when the bound that
/// `tls::accept_tls_within` puts under the handshake is not the context's, or is a bound per
/// read that a peer answering every few milliseconds never reaches.
#[test]
fn a_tls_handshake_left_halfway_is_cut_off_at_the_handshake_bound() {
    let fixture = ServerFixture::coordinator_timed(
        "loris-halfway",
        FAST_LIVENESS,
        ConnectionTimeouts::default().with_handshake(SETUP_BOUND),
        one_slot,
    );
    let bundle = fixture.bundle("viewer", PeerRole::Viewer);
    let client = stalled_tls_handshake(&fixture, &bundle);

    assert!(
        wait_for(STALL_WAIT, || tls_slot_is_free(
            fixture.viewer_addr,
            &bundle
        )),
        "the halfway handshake kept its pre-authentication slot"
    );
    assert_ended(client, "a TLS handshake left halfway");
    assert_clean_shutdown(&fixture);
}

/// A shutdown while a TLS handshake is under way reports clean at once, without waiting for the
/// handshake bound (the production one, 20 s, longer than the deadline), and the handshake's
/// connection is closed. Fails when the shutdown does not close connections that have not said
/// `HELLO` yet, or the accept thread waits for the handshake.
#[test]
fn a_shutdown_during_a_tls_handshake_is_clean_and_closes_the_connection() {
    let fixture = ServerFixture::coordinator_with("shutdown-in-handshake", FAST_LIVENESS, one_slot);
    let bundle = fixture.bundle("viewer", PeerRole::Viewer);
    let client = stalled_tls_handshake(&fixture, &bundle);

    assert_clean_shutdown(&fixture);

    assert_ended(client, "a shutdown during a TLS handshake");
}

// ---- the wait between requests ----

/// A connection that said `HELLO` and then sends nothing is closed after the idle bound and its
/// slot comes back. Fails when the request loop waits under `IDLE_READ_TIMEOUT` instead of
/// `ConnectionTimeouts::idle_read` (`handle_viewer_connection`'s read timeout,
/// `next_message::idle_deadline` or `coordinator::read_message_watching`).
#[test]
fn an_idle_connection_is_closed_at_the_idle_bound_and_frees_its_slot() {
    let fixture = ServerFixture::with_timeouts(
        "idle",
        ConnectionTimeouts::default().with_idle_read(BOUND),
        one_slot,
    );
    let mut client = connect_client(fixture.viewer_addr);
    write_hello_message(&mut client, &handshake::local_hello()).expect("the HELLO is sent");
    let _welcome: Welcome = read_message(&mut client).expect("the connection is welcome");

    assert_slot_released(fixture.viewer_addr, "an idle connection");
    assert_ended(client, "an idle connection");
    assert_clean_shutdown(&fixture);
}

/// An HDR scene's map is fetched (`NEED_ASSET`, `ASSET`) and the request finishes; the connection
/// then sends nothing and is closed at the connection's idle bound, not the production one: the
/// payload read puts back the connection's own idle bound. Fails when `assets::fetch` restores
/// the read timeout to the `IDLE_READ_TIMEOUT` constant (the unit test
/// `an_uploaded_asset_is_read_verified_and_the_read_timeout_is_put_back` names the value; this
/// one pins what the connection does afterwards).
#[test]
fn a_connection_that_fetched_an_asset_and_fell_silent_is_closed_at_the_idle_bound() {
    use super::fixtures::{final_only, read_stream_until_done};
    use crate::test_support::{hdr_scene, unique_hdr};
    use pleochroma_net::messages::{read_stream_event, write_asset_message};

    // Longer than the peer's work between two requests, shorter than STALL_WAIT.
    let idle = SETUP_BOUND;
    let fixture = ServerFixture::with_timeouts(
        "asset-then-silence",
        ConnectionTimeouts::default().with_idle_read(idle),
        one_slot,
    );
    let bytes = unique_hdr(32, 16);
    let mut client = connect_client(fixture.viewer_addr);
    write_hello_message(&mut client, &handshake::local_hello()).expect("the HELLO is sent");
    let welcome: Welcome = read_message(&mut client).expect("the connection is welcome");
    assert!(
        welcome.render.is_some_and(|render| render.hdr),
        "the server takes HDR maps"
    );
    write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(RenderRequest {
            intent: RequestIntent::Batch,
            request_id: 1,
            scene: hdr_scene(&bytes, (32, 16), (4, 4)),
            first_sample: 0,
            samples: 2,
            stream: final_only(0),
        })),
    )
    .expect("the request is sent");
    let (asked, _) = read_stream_event(&mut client).expect("the map is asked for");
    assert!(
        matches!(
            asked,
            pleochroma_net::messages::StreamEvent::NeedAsset { .. }
        ),
        "{asked:?}"
    );
    write_asset_message(&mut client, &bytes).expect("the map is sent");
    let _events = read_stream_until_done(&mut client);

    assert_slot_released(
        fixture.viewer_addr,
        "a silent connection after an asset fetch",
    );
    assert_ended(client, "a silent connection after an asset fetch");
    assert_clean_shutdown(&fixture);
}

/// A streamed request leaves its socket watcher parked in `peek`, holding a duplicate of
/// the socket. When the worker then ends the connection at the idle bound, the peer still sees
/// the end of the stream, without sending anything: the connection's `CloseOnDrop` (in
/// `serve_requests`) shuts the socket down for every handle. Fails when the guard is missing:
/// the peer's read then waits out the client timeout and `assert_ended` reports an open
/// connection. The client timeout is only the bound a hung test fails at.
#[test]
fn a_connection_ended_after_a_stream_gives_the_peer_its_end_of_stream() {
    use super::fixtures::{final_only, read_stream_until_done};

    let fixture = ServerFixture::with_timeouts(
        "stream-then-silence",
        ConnectionTimeouts::default().with_idle_read(SETUP_BOUND),
        one_slot,
    );
    let mut client = connect_client(fixture.viewer_addr);
    write_hello_message(&mut client, &handshake::local_hello()).expect("the HELLO is sent");
    let _welcome: Welcome = read_message(&mut client).expect("the connection is welcome");
    write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(RenderRequest {
            intent: RequestIntent::Batch,
            request_id: 1,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 2,
            stream: final_only(0),
        })),
    )
    .expect("the request is sent");
    let _events = read_stream_until_done(&mut client);
    client
        .set_read_timeout(Some(STALL_WAIT))
        .expect("the hang bound is set");

    // The peer sends nothing more: the worker's idle bound ends the connection.
    assert_ended(client, "a silent connection after a stream");
    assert_slot_released(fixture.viewer_addr, "a silent connection after a stream");
    assert_clean_shutdown(&fixture);
}

/// A peer with an administration certificate that finishes the TLS handshake and sends no `HELLO`
/// on the viewer port is cut off at the handshake bound: the administration `HELLO` read takes
/// the budget of the listener (`read_and_check_hello_admin`), the same one as the TLS handshake
/// before it. Fails when `admin::session::serve_connection` is given the `HANDSHAKE_TIMEOUT`
/// constant instead of `shared.timeouts.handshake`. What is observed is the peer's own read
/// ending, under a client timeout (`STALL_WAIT`) shorter than the production 20 s.
#[test]
fn a_silent_administration_peer_is_cut_off_at_the_handshake_bound() {
    let fixture = ServerFixture::coordinator_timed(
        "silent-admin",
        FAST_LIVENESS,
        ConnectionTimeouts::default().with_handshake(SETUP_BOUND),
        |args| {
            one_slot(args);
            args.allow_remote_admin = true;
        },
    );
    let bundle = fixture.bundle("operator", PeerRole::Admin);
    let mut client = tls_client(fixture.viewer_addr, &bundle);
    client
        .conn
        .complete_io(&mut client.sock)
        .expect("the handshake finishes");
    client
        .sock
        .set_read_timeout(Some(STALL_WAIT))
        .expect("a read timeout");

    assert_ended(client.sock, "a silent administration peer");
    assert_clean_shutdown(&fixture);
}

// ---- a peer that stopped reading ----

fn await_frame_header(client: &mut TcpStream, request_id: u32) -> FrameHeader {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "the worker did not start writing the frame");
        client.set_read_timeout(Some(left)).expect("frame readiness timeout");
        match read_control_message(client).expect("a streaming event before the payload") {
            StreamEvent::Progress(progress) if progress.request_id == request_id => {}
            StreamEvent::Frame(header) if header.request_id == request_id => return header,
            other => panic!("unexpected event before the frame: {other:?}"),
        }
    }
}

struct FrameTail {
    client: TcpStream,
    bytes: usize,
}

impl Read for FrameTail {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let bytes = self.client.read(buf)?;
        self.bytes += bytes;
        Ok(bytes)
    }
}

fn assert_stream_write_is_backpressured(
    fixture: &ServerFixture,
    label: &str,
    client: TcpStream,
    payload_len: u32,
) {
    // No payload bytes are read while waiting for the server to give up its slot.
    assert_slot_released(fixture.viewer_addr, label);
    let mut tail = FrameTail { client, bytes: 0 };
    peer_end::read_to_peer_end(&mut tail, STALL_WAIT, Instant::now, |tail, left| {
        tail.client.set_read_timeout(Some(left))
    })
    .expect("the connection ended after a blocked frame write");
    let payload_len = usize::try_from(payload_len).expect("the test frame size fits");
    assert!(
        tail.bytes < payload_len,
        "the server sent the whole payload before closing: {} received, payload {payload_len}",
        tail.bytes
    );
}

/// Stream replies to a peer that stopped reading fill the path. The server gives up on the
/// write at the stream bound, ends the connection and frees the slot. Fails when
/// `stream_emit::run_stream_timed` sets the `WRITE_TIMEOUT` constant (10 s) instead of
/// `ConnectionTimeouts::stream_write` on the stream.
#[test]
fn a_stream_to_a_peer_that_stopped_reading_ends_at_the_stream_write_bound() {
    let label = "stalled-stream";
    let timeouts = ConnectionTimeouts {
        send_buffer_bytes: Some(4096),
        ..ConnectionTimeouts::default().with_stream_write(BOUND)
    };
    let fixture = ServerFixture::with_timeouts(label, timeouts, one_slot);
    let mut hello = handshake::local_hello();
    hello.accept_encodings = vec![PayloadEncoding::Raw];
    let (mut client, welcome) = stalled_client_with_hello(fixture.viewer_addr, &hello);
    assert_eq!(welcome.payload_encoding, PayloadEncoding::Raw);

    // One sample is enough: its 48 KiB raw frame cannot fit in the two small socket queues.
    // Wait for the header before starting the write test so tracing time does not count.
    let (width, height) = (64, 64);
    let scene = scene(width, height);
    crate::validate::validate_request(&scene, 0, 1)
        .expect("premise: the request is streamed, not refused");
    let request = ClientMessage::RenderRequest(Box::new(RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 1,
        scene,
        first_sample: 0,
        samples: 1,
        stream: live_progressive(10),
    }));
    write_message(&mut client, &request).expect("the render request is sent");
    let header = await_frame_header(&mut client, 1);
    assert_eq!((header.width, header.height), (width, height));
    assert_eq!((header.first_sample, header.samples), (0, 1));
    assert_eq!(header.encoding, PayloadEncoding::Raw);
    assert_eq!(header.payload_len, width * height * 12);
    assert_stream_write_is_backpressured(&fixture, label, client, header.payload_len);
    assert_clean_shutdown(&fixture);
}

/// When a peer stops reading batch replies, the batch session gives up at the request
/// write bound. Fails when `serve_batch_session` arms the `REQUEST_WRITE_TIMEOUT` constant (10 s)
/// instead of `ConnectionTimeouts::request_write`.
///
/// The path must fill fast whatever the machine's load: the session answers one message per
/// pass (a pass waits up to 25 ms for the pipeline and the socket), so the copies the peer sends
/// while a batch runs get small refusals at about 40 a second, and tiny pictures would leave the
/// path filling for longer than [`STALL_WAIT`]. Each admitted batch therefore carries
/// [`BATCH_ITEMS`] one-sample pictures of [`BATCH_SIDE`] pixels, whose noisy PNGs are kilobytes
/// each, so a few batches fill it.
#[test]
fn batch_replies_to_a_peer_that_stopped_reading_end_at_the_request_write_bound() {
    let picture = scene(BATCH_SIDE, BATCH_SIDE);
    crate::validate::validate_request(&picture, 0, 1)
        .expect("premise: every item is traced, not refused");
    let items = (0..BATCH_ITEMS)
        .map(|index| BatchItem {
            item_id: u32::try_from(index).expect("a handful of items"),
            width: picture.width,
            height: picture.height,
            scene: picture.clone(),
            first_sample: 0,
            samples: 1,
        })
        .collect();
    let request = ClientMessage::BatchRenderRequest(Box::new(BatchRenderRequest {
        request_id: 1,
        reply: BatchReply::FinalPng,
        items,
    }));
    assert_stalled_reader_is_dropped(
        "stalled-batch",
        ConnectionTimeouts::default().with_request_write(BOUND),
        false,
        &request,
        true,
    );
}

/// The worker answers an invalid tilt scene with a small refusal. Repeating the request
/// until the socket fills exercises the standing deadline of `analysis::write_reply`.
/// Using the production standing bound there would leave the slot occupied past [`STALL_WAIT`].
#[test]
fn tilt_replies_to_a_peer_that_stopped_reading_end_at_the_standing_write_bound() {
    let request = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
        request_id: 1,
        scene: refused_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    }));
    assert_stalled_reader_is_dropped("stalled-tilt", standing_only(), false, &request, true);
}

/// A refractive-index range request with an invalid scene also uses `analysis::refuse`.
/// Fails if that path ignores the connection's standing write bound.
#[test]
fn ri_range_replies_to_a_peer_that_stopped_reading_end_at_the_standing_write_bound() {
    let request = ClientMessage::RiRangeRequest(Box::new(RiRangeRequest {
        request_id: 1,
        scene: refused_scene(),
        threshold_version: pleochroma_editor::ri_range::THRESHOLD_VERSION,
    }));
    assert_stalled_reader_is_dropped("stalled-ri", standing_only(), false, &request, true);
}

/// The pattern-score scene is valid, but the grid is below the minimum in `validate_fields`.
/// Fails if that refusal ignores the connection's standing write bound.
#[test]
fn pattern_score_replies_to_a_peer_that_stopped_reading_end_at_the_standing_write_bound() {
    use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternRequest};

    let request = ClientMessage::PatternScore(Box::new(PatternScoreRequest {
        request_id: 1,
        scene: tiny_scene(),
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 3,
        // A grid below the minimum is refused at once, with a small reply.
        rock: PatternRequest {
            grid: 2,
            ..PatternRequest::rock()
        },
        second: PatternRequest {
            grid: 16,
            ..PatternRequest::second_grid()
        },
        dark_pocket_min_poses: 10,
    }));
    assert_stalled_reader_is_dropped("stalled-pattern", standing_only(), false, &request, true);
}

/// When the peer stops reading live-pass replies, the pass served on the server's own render
/// lane, gives up at the request write bound. Fails when `connection::live_pass` arms the
/// `REQUEST_WRITE_TIMEOUT` constant instead of `ConnectionTimeouts::request_write`. The relay to
/// a joined worker is pinned in `coordinator::tests::viewer_write_bound`.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn live_pass_replies_to_a_peer_that_stopped_reading_end_at_the_request_write_bound() {
    use pleochroma::renderer::adaptive::LiveTiles;
    use pleochroma_net::messages::{LivePassRequest, LiveTileSet};

    let scene = pleochroma_net::SceneState {
        width: 16,
        height: 16,
        ..tiny_scene()
    };
    let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
    let request = ClientMessage::LivePassRequest(Box::new(LivePassRequest {
        request_id: 1,
        scene,
        first_sample: 0,
        samples: 2,
        live: LiveTileSet::from_live(&live),
    }));
    assert_stalled_reader_is_dropped(
        "stalled-live-pass",
        ConnectionTimeouts::default().with_request_write(BOUND),
        true,
        &request,
        true,
    );
}

/// Sends `bytes` on the non-blocking `client` until the path to the server is full (a write
/// answers `WouldBlock`) and returns the client, blocking again.
///
/// That is the one fact of the server's state the peer can see without a clock: the server's
/// receive buffer and the peer's send buffer are both full, so the server stopped reading, and a
/// connection thread that has stopped reading is the one blocked in a write of its own (it
/// reads again as soon as the reply it writes is out). The server keeps no state of its own
/// that says a write is blocked (the connection table lists a connection, not what its thread
/// does), so this is what the test orders on.
fn fill_the_path(client: TcpStream, bytes: &[u8]) -> TcpStream {
    client.set_nonblocking(true).expect("a non-blocking socket");
    let mut writer = client.try_clone().expect("a handle for the writer");
    std::thread::scope(|scope| {
        scope.spawn(move || while writer.write_all(bytes).is_ok() {});
    });
    client.set_nonblocking(false).expect("a blocking socket");
    client
}

/// A shutdown while a write is blocked (the peer stopped reading, the write bound is the
/// production 30 s) reports clean inside the deadline and closes the connection. The write is
/// blocked when the peer's path to the server is full (see [`fill_the_path`]). Fails when a
/// shutdown leaves a connection whose thread is blocked in a write to run out its write bound
/// (30 s here, against a shutdown deadline of 5 s).
#[test]
fn a_shutdown_while_a_write_is_blocked_is_clean_and_closes_the_connection() {
    let fixture = ServerFixture::with_timeouts(
        "shutdown-blocked-write",
        ConnectionTimeouts::default(),
        one_slot,
    );
    let request = ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
        request_id: 1,
        scene: refused_scene(),
        model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
    }));
    let client = fill_the_path(
        stalled_client(fixture.viewer_addr, false),
        &encoded(&request),
    );

    assert_clean_shutdown(&fixture);

    assert_ended(client, "a shutdown while a write is blocked");
}
