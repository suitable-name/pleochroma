//! One pass of the cadence loop ([`LoopState::step`]) on its own: what it waits on, and for how
//! long it lets the socket poll wait.
//!
//! A pass over a real socket (a [`Spy`] on loopback, a TLS stream) waits once, on the watcher and
//! the producer's channel together; a pass over a double without a socket ([`Quiet`]) falls back
//! to the timed poll, and its tests say so.

use super::*;
use crate::{
    blocks::thread_start::spawn_named,
    test_support::{TempDir, tiny_scene, wire::ScriptedWire},
};
use glam::Vec3;
use pleochroma_net::messages::{
    Cancel, ClientMessage, PreviewConfig, RequestIntent, StreamConfig, TransferMode,
    read_stream_event, write_message,
};
use stall::test_clock::StepClock;
use std::{io::ErrorKind, net::TcpStream};
use watch::loopback_pair;

/// The bound of a wait a test expects to end on an event, never on its deadline.
const LONG: Duration = Duration::from_secs(30);

/// A connection double with nothing to read and no socket under it; it records the read timeouts
/// set on it.
struct Quiet {
    read_timeouts: Vec<Option<Duration>>,
}

impl Quiet {
    const fn new() -> Self {
        Self {
            read_timeouts: Vec::new(),
        }
    }
}

impl Read for Quiet {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for Quiet {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Quiet {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.read_timeouts.push(duration);
        Ok(())
    }
}

impl TimeoutWrite for Quiet {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// A real loopback socket that records the read timeouts set on it.
struct Spy {
    tcp: TcpStream,
    read_timeouts: Vec<Option<Duration>>,
}

impl Spy {
    const fn new(tcp: TcpStream) -> Self {
        Self {
            tcp,
            read_timeouts: Vec::new(),
        }
    }
}

impl Read for Spy {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.tcp.read(buf)
    }
}

impl Write for Spy {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.tcp.flush()
    }
}

impl TimeoutRead for Spy {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.read_timeouts.push(duration);
        self.tcp.set_read_timeout(duration)
    }

    fn readiness_socket(&self) -> Option<TcpStream> {
        self.tcp.try_clone().ok()
    }
}

impl TimeoutWrite for Spy {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.tcp.set_write_timeout(duration)
    }
}

/// Everything one pass needs, and the sender of the producer's wake-ups.
struct Pass {
    request: RenderRequest,
    state: Arc<Mutex<SharedState>>,
    cancel: Arc<AtomicBool>,
    progress_tx: mpsc::Sender<()>,
    progress_rx: mpsc::Receiver<()>,
}

fn pass() -> Pass {
    let scene = tiny_scene();
    let pixels = scene.width as usize * scene.height as usize;
    let (progress_tx, progress_rx) = mpsc::channel();
    Pass {
        request: RenderRequest {
            intent: RequestIntent::Batch,
            request_id: 3,
            scene,
            first_sample: 0,
            samples: 8,
            stream: StreamConfig {
                transfer_mode: TransferMode::FinalOnly,
                cadence_ms: 250,
                preview: None,
            },
        },
        state: Arc::new(Mutex::new(SharedState::new(pixels))),
        cancel: Arc::new(AtomicBool::new(false)),
        progress_tx,
        progress_rx,
    }
}

fn loop_state(request: &RenderRequest) -> LoopState {
    let cadence = Duration::from_millis(u64::from(request.stream.cadence_ms));
    LoopState {
        streaming_start: Instant::now(),
        pacing: Pacing::new(stall::now(), cadence),
        emission_count: 0,
        cancelled: false,
        peer_closed: false,
        pipelined_next: None,
        wound_down: false,
        stall_watch: StallWatch::new(None),
        timeouts: TimeoutCache::new(),
        replies: crate::serve::ConnectionTimeouts::default()
            .replies(crate::serve::ConnectionTimeouts::default().stream_write),
        watch: None,
    }
}

/// Runs one pass of the loop over `wire` and returns whether it ended the loop.
fn run_pass<S: Read + Write + TimeoutRead + TimeoutWrite>(pass: &Pass, wire: &mut S) -> bool {
    let mut state = loop_state(&pass.request);
    step_once(pass, wire, &mut state)
}

/// [`run_pass`] on a loop state the test prepared (its pacing, for one).
fn run_pass_with<S: Read + Write + TimeoutRead + TimeoutWrite>(
    pass: &Pass,
    wire: &mut S,
    mut state: LoopState,
) -> bool {
    step_once(pass, wire, &mut state)
}

/// One pass on `state`, which the test keeps for the next one.
fn step_once<S: Read + Write + TimeoutRead + TimeoutWrite>(
    pass: &Pass,
    wire: &mut S,
    state: &mut LoopState,
) -> bool {
    let spec = StreamSpec {
        request: &pass.request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    };
    let pixels = pass.request.scene.width as usize * pass.request.scene.height as usize;
    let mut accum = EmitterAccum::new(pixels);
    state
        .step(
            wire,
            &spec,
            &pass.state,
            &pass.cancel,
            &pass.progress_rx,
            &mut accum,
        )
        .is_break()
}

/// A loop state whose last tick ran `ago` before the (frozen) clock's instant.
fn state_ticked_at(request: &RenderRequest, ago: Duration) -> LoopState {
    let mut state = loop_state(request);
    state.pacing.last_tick = stall::now()
        .checked_sub(ago)
        .expect("the frozen clock is far enough from its origin");
    state.pacing.last_event = stall::now();
    state
}

/// A stream without a socket (a double) is polled with a timeout. The
/// producer's wake-ups are drained without blocking, so none is left over to cut a later wait
/// short, and the only read timeout a quiet pass sets is the one poll window.
#[test]
fn a_stream_without_a_socket_is_polled_with_one_timed_window() {
    let _clock = StepClock::frozen();
    let pass = pass();
    for _ in 0..3 {
        pass.progress_tx.send(()).unwrap();
    }
    let mut wire = Quiet::new();

    let ended = run_pass_with(
        &pass,
        &mut wire,
        state_ticked_at(&pass.request, Duration::ZERO),
    );

    assert!(!ended, "a quiet pass goes round again");
    assert!(
        pass.progress_rx.try_recv().is_err(),
        "every pending wake-up was drained"
    );
    assert_eq!(wire.read_timeouts, vec![Some(EMITTER_POLL)]);
}

/// A tick that falls due inside the poll window cuts the window short, so
/// the poll cannot make the tick late; a tick that is due already polls for the shortest window.
#[test]
fn a_tick_falling_due_inside_the_poll_shortens_the_poll() {
    let _clock = StepClock::frozen();
    let pass = pass();
    let cadence = Duration::from_millis(u64::from(pass.request.stream.cadence_ms));
    let mut wire = Quiet::new();

    // 5 ms of the cadence are left: the poll waits those 5 ms, not the whole 20 ms.
    let left = Duration::from_millis(5);
    run_pass_with(
        &pass,
        &mut wire,
        state_ticked_at(&pass.request, cadence.saturating_sub(left)),
    );
    assert_eq!(wire.read_timeouts, vec![Some(left)]);

    // The tick is due already: only the shortest window, then the tick itself goes out.
    let mut wire = Quiet::new();
    run_pass_with(&pass, &mut wire, state_ticked_at(&pass.request, cadence));
    assert_eq!(wire.read_timeouts, vec![Some(FINISHED_POLL)]);
}

/// A finished producer polls for the shortest
/// window; otherwise the window is [`EMITTER_POLL`], cut at whichever of tick and heartbeat falls
/// due first, and never shorter than the shortest window.
#[test]
fn the_poll_window_follows_the_next_deadline() {
    let origin = Instant::now();
    let cadence = Duration::from_millis(250);
    let pacing = |tick_in: Duration, beat_in: Duration| Pacing {
        cadence,
        last_tick: (origin + tick_in)
            .checked_sub(cadence)
            .expect("the origin is far enough from the clock's start"),
        last_event: (origin + beat_in)
            .checked_sub(super::super::HEARTBEAT_INTERVAL)
            .expect("the origin is far enough from the clock's start"),
    };
    let far = Duration::from_secs(1);
    let ms = Duration::from_millis;

    assert_eq!(poll_window(&pacing(far, far), origin, true), FINISHED_POLL);
    assert_eq!(poll_window(&pacing(far, far), origin, false), EMITTER_POLL);
    assert_eq!(poll_window(&pacing(ms(7), far), origin, false), ms(7));
    assert_eq!(poll_window(&pacing(far, ms(3)), origin, false), ms(3));
    assert_eq!(
        poll_window(&pacing(Duration::ZERO, far), origin, false),
        FINISHED_POLL
    );
}

/// The longest wind-down gap between two heartbeats is the request's cadence, capped at
/// the heartbeat interval (computed by `LoopState` at each wind-down, not once by `run_stream`).
#[test]
fn the_wind_down_heartbeat_is_the_cadence_capped_at_the_interval() {
    use super::super::HEARTBEAT_INTERVAL;
    assert_eq!(
        heartbeat_bound(Duration::from_millis(250)),
        Duration::from_millis(250)
    );
    assert_eq!(heartbeat_bound(HEARTBEAT_INTERVAL * 5), HEARTBEAT_INTERVAL);
}

/// Once the producer has finished the pass only has the final write left: the socket poll is the
/// short one, and the pass ends the loop with the final emission.
#[test]
fn a_finished_producer_shortens_the_poll_and_ends_the_loop() {
    let pass = pass();
    {
        let mut guard = pass.state.lock().unwrap();
        guard.samples_done = 8;
        guard.finished = true;
    }
    let mut wire = Quiet::new();

    let ended = run_pass(&pass, &mut wire);

    assert!(ended, "the final emission ends the loop");
    assert_eq!(wire.read_timeouts, vec![Some(FINISHED_POLL)]);
}

fn final_pixels() -> [Vec3; 16] {
    let mut pixels = [Vec3::ZERO; 16];
    pixels[0] = Vec3::X * 4.0;
    pixels[15] = Vec3::Y * 4.0;
    pixels
}

/// First poll: a quiet cadence tick. Second: the producer finishes with eight pending
/// samples. Only the final gate can read the scripted CANCEL on the third poll.
struct FinalWire<'a> {
    state: &'a Mutex<SharedState>,
    peer: ScriptedWire,
    reads: usize,
}

impl Read for FinalWire<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.reads += 1;
        match self.reads {
            1 => Err(ErrorKind::WouldBlock.into()),
            2 => {
                let mut state = self.state.lock().unwrap();
                state.pending_delta.add(0, 8, &final_pixels());
                state.samples_done = 8;
                state.finished = true;
                drop(state);
                Err(ErrorKind::WouldBlock.into())
            }
            _ => self.peer.read(buf),
        }
    }
}

impl Write for FinalWire<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.peer.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.peer.flush()
    }
}

impl TimeoutRead for FinalWire<'_> {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.peer.set_read_timeout(duration)
    }
}

impl TimeoutWrite for FinalWire<'_> {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.peer.set_write_timeout(duration)
    }
}

fn check_final_wire(mut bytes: &[u8], preview: bool, cancelled: bool) {
    let (progress, _) = read_stream_event(&mut bytes).unwrap();
    assert!(matches!(progress, StreamEvent::Progress(p) if p.samples_done == 0));
    if preview && !cancelled {
        let (StreamEvent::Preview(header), Some(payload)) = read_stream_event(&mut bytes).unwrap()
        else {
            panic!("expected the finished preview first");
        };
        assert_eq!((header.request_id, header.samples_done), (3, 8));
        assert_eq!((header.width, header.height), (2, 2));
        let corners = [Vec3::X, Vec3::ZERO, Vec3::ZERO, Vec3::Y];
        assert_eq!(payload, pleochroma_net::radiance::encode(&corners));
    }
    if !cancelled {
        let (StreamEvent::Frame(header), Some(payload)) = read_stream_event(&mut bytes).unwrap()
        else {
            panic!("expected exactly one final frame");
        };
        assert_eq!(
            (header.request_id, header.first_sample, header.samples),
            (3, 0, 8)
        );
        assert_eq!((header.width, header.height), (4, 4));
        assert_eq!(payload, pleochroma_net::radiance::encode(&final_pixels()));
    }
    let (StreamEvent::Done(done), None) = read_stream_event(&mut bytes).unwrap() else {
        panic!("expected the terminal reply");
    };
    assert!(bytes.is_empty(), "nothing follows DONE");
    assert_eq!((done.request_id, done.cancelled), (3, cancelled));
    assert_eq!(done.stats.samples_done, 8);
    if cancelled {
        assert_eq!(done.stats.effective_cadence_ms, 0);
    } else {
        assert!(done.stats.effective_cadence_ms >= 250);
    }
}

fn check_final_pass(mode: TransferMode, preview: bool, cancelled: bool) {
    let _clock = StepClock::frozen();
    let mut pass = pass();
    pass.request.stream.transfer_mode = mode;
    pass.request.stream.preview = preview.then_some(PreviewConfig {
        width: 2,
        height: 2,
    });
    let spec = StreamSpec {
        request: &pass.request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    };
    let messages = [ClientMessage::Cancel(Cancel { request_id: 3 })];
    let mut wire = FinalWire {
        state: &pass.state,
        peer: ScriptedWire::kept_open(if cancelled { &messages } else { &[] }),
        reads: 0,
    };
    let mut accum = EmitterAccum::new(16);
    if preview {
        accum.record_preview_sent(4);
    }
    let timeouts = ConnectionTimeouts::default();
    // A phantom second emission must give a nonzero cadence, even on a fast test host.
    let start = Instant::now()
        .checked_sub(Duration::from_millis(250))
        .unwrap();
    let finished = run_stream_loop(
        &mut wire,
        &spec,
        (&pass.state, &pass.cancel, &pass.progress_rx),
        pass.progress_tx,
        &mut accum,
        (start, &timeouts),
    );
    assert!(matches!(&finished.result, Ok(StreamOutcome::Completed)));
    assert_eq!(finished.cancelled, cancelled);
    assert_eq!(pass.cancel.load(Ordering::Relaxed), cancelled);
    assert_eq!(finished.emission_count, if cancelled { 1 } else { 2 });
    assert_eq!(accum.preview_stale(8), !preview || cancelled);
    if cancelled {
        assert!(matches!(
            wire.peer.events().as_slice(),
            [StreamEvent::Progress(_)]
        ));
    }
    let (outcome, next) = finish_stream(
        &mut wire,
        &pass.request,
        &pass.state,
        start,
        &timeouts,
        finished,
    )
    .unwrap();
    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(next.is_none());
    check_final_wire(&wire.peer.out, preview, cancelled);
}

#[test]
fn the_final_only_gate_controls_the_preview_frame_and_cadence() {
    for preview in [false, true] {
        for cancelled in [false, true] {
            check_final_pass(TransferMode::FinalOnly, preview, cancelled);
        }
    }
}

#[test]
fn the_live_progressive_gate_controls_the_preview_frame_and_cadence() {
    for preview in [false, true] {
        for cancelled in [false, true] {
            check_final_pass(TransferMode::LiveProgressive, preview, cancelled);
        }
    }
}

/// A producer event arriving while the pass waits ends the wait at once, and the pass
/// puts no read timeout on the socket (it had nothing to read). A helper thread keeps sending
/// events until the pass is over, so one lands inside the wait whenever it starts; the pass
/// would otherwise sit out its whole bound (the next tick, a quarter second), and a timed poll
/// would have recorded a read timeout.
#[test]
fn a_producer_event_mid_wait_wakes_the_pass_at_once() {
    let _clock = StepClock::frozen();
    let pass = pass();
    let (server, _client) = loopback_pair();
    let mut wire = Spy::new(server);
    let mut state = state_ticked_at(&pass.request, Duration::ZERO);
    state.watch = SocketWatch::start(&wire, pass.progress_tx.clone());
    assert!(state.watch.is_some(), "a TCP stream has a watcher");

    let over = Arc::new(AtomicBool::new(false));
    let nudge = {
        let (tx, over) = (pass.progress_tx.clone(), Arc::clone(&over));
        spawn_named("test-step-nudge", move || {
            while !over.load(Ordering::Acquire) {
                let _ = tx.send(());
                std::thread::yield_now();
            }
        })
        .expect("the helper thread starts")
    };

    let ended = run_pass_with(&pass, &mut wire, state);
    over.store(true, Ordering::Release);
    nudge.join().expect("the helper ends");

    assert!(!ended, "an event with nothing to do goes round again");
    assert!(
        wire.read_timeouts.is_empty(),
        "no read was started, so no read timeout was set: {:?}",
        wire.read_timeouts
    );
}

/// A `CANCEL` arriving while the pass waits is read at once: the watcher wakes the wait,
/// the pass reads under the shortest window (not a poll window), cancels the producer, and puts
/// the socket back to blocking before the watcher peeks again.
#[test]
fn a_cancel_arriving_mid_wait_is_read_at_once() {
    let _clock = StepClock::frozen();
    let pass = pass();
    let (server, mut client) = loopback_pair();
    let mut wire = Spy::new(server);
    let mut state = state_ticked_at(&pass.request, Duration::ZERO);
    state.watch = SocketWatch::start(&wire, pass.progress_tx.clone());
    assert!(state.watch.is_some(), "a TCP stream has a watcher");
    write_message(
        &mut client,
        &ClientMessage::Cancel(Cancel { request_id: 3 }),
    )
    .expect("the cancel is sent");

    // The producer stops once the cancel flag is up, so the wind-down that follows ends.
    let stopper = {
        let (cancel, producer_state) = (Arc::clone(&pass.cancel), Arc::clone(&pass.state));
        spawn_named("test-step-stopper", move || {
            while !cancel.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            producer_state.lock().unwrap().finished = true;
        })
        .expect("the helper thread starts")
    };

    // A pass whose wait ended on its deadline before the watcher saw the byte goes round again.
    let mut ended = false;
    for _ in 0..1000 {
        if step_once(&pass, &mut wire, &mut state) {
            ended = true;
            break;
        }
    }
    stopper.join().expect("the helper ends");

    assert!(ended, "the cancel ends the loop");
    assert!(state.cancelled && pass.cancel.load(Ordering::Relaxed));
    assert_eq!(wire.read_timeouts.first(), Some(&Some(FINISHED_POLL)));
    assert_eq!(wire.read_timeouts.last(), Some(&None), "blocking again");
    assert!(
        !wire.read_timeouts.contains(&Some(EMITTER_POLL)),
        "no poll window: {:?}",
        wire.read_timeouts
    );
}

/// A stream that arrives with a short read timeout (an idle bound the connection layer
/// left) is put to blocking mode, through the cache, before the watcher starts, so the watcher
/// parks in `peek` instead of returning at every timeout and spinning. The cache's own
/// record agrees with the socket.
#[test]
fn the_watcher_starts_on_a_blocking_socket() {
    let (server, _client) = loopback_pair();
    let mut wire = Spy::new(server);
    wire.tcp
        .set_read_timeout(Some(Duration::from_millis(5)))
        .expect("a short timeout is left on the socket");
    let mut timeouts = TimeoutCache::new();
    let (wake, _woken) = mpsc::channel();

    let watch = start_watch(&mut wire, &mut timeouts, wake);

    assert!(watch.is_some(), "a TCP stream has a watcher");
    assert_eq!(
        wire.read_timeouts,
        vec![None],
        "blocking mode was applied once"
    );
    assert_eq!(wire.tcp.read_timeout().expect("readable"), None);
    // The cache knows: asking for blocking again sets nothing.
    let _ = timeouts.apply(&mut wire, None);
    assert_eq!(wire.read_timeouts, vec![None]);
}

/// A mutual-TLS pair over a loopback socket, handshake done: `(guard, server, client)`. Real
/// throwaway certificates from `crate::pki`, the production server configuration.
fn tls_pair() -> (
    TempDir,
    rustls::StreamOwned<rustls::ServerConnection, TcpStream>,
    rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
) {
    let dir = TempDir::new("step-tls");
    crate::pki::init(dir.path()).unwrap();
    crate::pki::issue_server(
        dir.path(),
        &["localhost".to_string()],
        &["127.0.0.1".parse().unwrap()],
    )
    .unwrap();
    let bundle = dir.create_dir("bundle");
    crate::pki::issue_client(dir.path(), "step-client", &bundle).unwrap();

    let ca = pleochroma_net::tls::load_ca(&dir.join(crate::pki::CA_CERT_FILE)).unwrap();
    let identity = crate::certs::load_certified_key(
        &dir.join(crate::pki::SERVER_CERT_FILE),
        &dir.join(crate::pki::SERVER_KEY_FILE),
    )
    .unwrap();
    let server_config = crate::serve::server_config_with_resolver(
        ca,
        Arc::new(crate::certs::SwappableCert::new(identity)),
    )
    .unwrap();

    let client_ca = pleochroma_net::tls::load_ca(&bundle.join(crate::pki::CA_CERT_FILE)).unwrap();
    let certs =
        pleochroma_net::tls::load_certs(&bundle.join(crate::pki::CLIENT_CERT_FILE)).unwrap();
    let key =
        pleochroma_net::tls::load_private_key(&bundle.join(crate::pki::CLIENT_KEY_FILE)).unwrap();
    let client_config = pleochroma_net::tls::client_config(client_ca, certs, key).unwrap();

    let (tcp_server, tcp_client) = loopback_pair();
    let client = spawn_named("test-step-tls-client", move || {
        let conn = rustls::ClientConnection::new(
            client_config,
            rustls::pki_types::ServerName::from(std::net::IpAddr::V4(
                std::net::Ipv4Addr::LOCALHOST,
            )),
        )
        .unwrap();
        let mut stream = rustls::StreamOwned::new(conn, tcp_client);
        stream.conn.complete_io(&mut stream.sock).unwrap();
        stream
    })
    .expect("the client thread starts");
    let conn = rustls::ServerConnection::new(server_config).unwrap();
    let mut server = rustls::StreamOwned::new(conn, tcp_server);
    server.conn.complete_io(&mut server.sock).unwrap();
    (
        dir,
        server,
        client.join().expect("the client handshake ends"),
    )
}

/// Bytes TLS has already decrypted are invisible to the watcher's `peek`. Two messages
/// arrive in one TLS record: the first read decrypts both and leaves the second inside rustls,
/// with nothing on the socket. The wait must still return at once for it (it would otherwise sit
/// out its whole bound with a message waiting).
#[test]
fn a_message_already_decrypted_by_tls_is_read_without_waiting_on_the_socket() {
    let (_dir, mut server, mut client) = tls_pair();
    let (wake, events) = mpsc::channel();
    let mut watch = SocketWatch::start(&server, wake).expect("TLS over TCP has a socket");

    let mut bytes = Vec::new();
    for nonce in [1_u64, 2] {
        write_message(&mut bytes, &ClientMessage::Ping { nonce }).unwrap();
    }
    client.write_all(&bytes).unwrap();
    client.flush().unwrap();

    // The socket turned readable: the watcher wakes the wait.
    assert!(await_input(&mut server, &mut watch, &events, LONG));
    let mut timeouts = TimeoutCache::new();
    let first = poll_for_client_message(
        &mut server,
        &crate::serve::ConnectionTimeouts::default().standing_replies(),
        3,
        FINISHED_POLL,
        &mut timeouts,
    )
    .unwrap();
    assert!(matches!(first, ClientPoll::Ping(1)));
    timeouts.apply(&mut server, None).unwrap();
    watch.acknowledge();

    // The second ping is decrypted already: nothing to peek at, yet input is ready at once.
    assert!(server.has_buffered_input());
    assert!(await_input(&mut server, &mut watch, &events, LONG));
    let second = poll_for_client_message(
        &mut server,
        &crate::serve::ConnectionTimeouts::default().standing_replies(),
        3,
        FINISHED_POLL,
        &mut timeouts,
    )
    .unwrap();
    assert!(matches!(second, ClientPoll::Ping(2)));
}
