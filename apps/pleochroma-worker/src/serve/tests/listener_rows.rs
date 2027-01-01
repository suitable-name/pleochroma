//! What a running `serve` does at its edges, over real loopback sockets: the viewer port's
//! connection cap through the accept path, a certificate swapped into a listener that keeps
//! running, a shutdown while a render streams with a worker joined, and `--no-library`.
//!
//! No test here depends on a time bound of the server: the sockets carry the client's own
//! timeouts (`connect_client`, `tls_client`), and what each test waits for is an event of the
//! server (a frame, a refusal, a closed connection), never a sleep.

use super::{
    fixtures::{connect_client, final_only, live_progressive, read_stream_until_done, tiny_scene},
    mtls::{client_config_from, issued_pki, loopback_server_name, tls_args_over},
};
use crate::{
    blocks::thread_start::spawn_named,
    cli::{ComputeMode, Library},
    join::{JoinTarget, join_once},
    serve::{
        library::LIBRARY_ERROR_CODE,
        tls::{Transport, accept_tls, build_transport_with_cert},
    },
    test_support::{
        FAST_LIVENESS, ServerFixture, TempDir, WAIT, heavier_scene,
        server::{tls_client, wait_for},
    },
};
use pleochroma_net::{
    framing::FramingError,
    handshake,
    library::{LibraryRequest, LibraryResponse},
    messages::{
        ClientMessage, Done, ErrorMsg, NetError, PeerRole, RenderRequest, RequestIntent,
        StreamEvent, Welcome, error_codes, read_message, read_stream_event, write_message,
    },
};
use std::{
    io::ErrorKind,
    net::{SocketAddr, TcpListener},
    sync::{Arc, mpsc},
    time::Duration,
};

const DEADLINE: Duration = Duration::from_secs(10);

/// With `--max-connections 2` the viewer port serves two connections that said `HELLO` and
/// refuses the third with `CONNECTION_LIMIT_REACHED` in place of any `WELCOME`, through the real
/// accept loop; the two served connections are not disturbed. Fails when the accept path does
/// not take a slot per connection or does not consult the cap.
#[test]
fn the_viewer_port_refuses_a_connection_over_max_connections() {
    let fixture = ServerFixture::insecure_with("viewer-cap", |args| args.max_connections = 2);
    let addr = fixture.viewer_addr;
    let mut held: Vec<_> = (0..2)
        .map(|_| {
            let mut client = connect_client(addr);
            write_message(&mut client, &handshake::local_hello()).unwrap();
            let _welcome: Welcome = read_message(&mut client).expect("a served connection");
            client
        })
        .collect();

    let mut third = connect_client(addr);
    let refusal: ErrorMsg =
        read_message(&mut third).expect("a refusal comes in place of the WELCOME");

    assert_eq!(refusal.code, error_codes::CONNECTION_LIMIT_REACHED);
    assert!(
        refusal.message.contains("handling 2"),
        "{}",
        refusal.message
    );
    for client in &mut held {
        write_message(client, &ClientMessage::Ping { nonce: 4 }).unwrap();
        let (pong, _) = read_stream_event(client).expect("a served connection still answers");
        assert!(matches!(pong, StreamEvent::Pong { nonce: 4 }), "{pong:?}");
    }
}

/// The certificate behind a listener that keeps running is swapped (`SwappableCert`, the one
/// `serve::start` hands the address watch): a connection made before presents the old
/// certificate and a connection made after presents the new one, over the same accept thread,
/// the same config and the same port; both are admitted as viewers. Fails when a swap needs a
/// new config or a restart to take effect.
#[test]
fn a_swapped_certificate_is_presented_to_the_next_connection_of_a_running_listener() {
    let pki = issued_pki("swap-pki");
    let bundle = TempDir::new("swap-bundle");
    crate::pki::issue_client(pki.path(), "swap-client", bundle.path()).unwrap();
    let (transport, certificate) =
        build_transport_with_cert(&tls_args_over(pki.path()), "127.0.0.1:0".parse().unwrap())
            .unwrap();
    let certificate = certificate.expect("a TLS transport has a swappable certificate");
    let Transport::Tls { config, auth, .. } = transport else {
        panic!("a TLS start must build a TLS transport");
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = spawn_named("test-swap-server", move || {
        (0..2)
            .map(|_| {
                let (stream, _) = listener.accept().unwrap();
                accept_tls(stream, &config, &auth, None)
                    .is_some_and(|(_, role)| role == PeerRole::Viewer)
            })
            .collect::<Vec<_>>()
    })
    .expect("the server thread starts");
    let client = client_config_from(pki.path(), bundle.path());

    let before = presented_certificate(addr, &client);
    crate::pki::issue_server(
        pki.path(),
        &["localhost".to_string()],
        &["127.0.0.1".parse().unwrap()],
    )
    .unwrap();
    certificate.swap(
        crate::certs::load_certified_key(
            &pki.join(crate::pki::SERVER_CERT_FILE),
            &pki.join(crate::pki::SERVER_KEY_FILE),
        )
        .unwrap(),
    );
    let after = presented_certificate(addr, &client);

    assert_ne!(
        before, after,
        "the next connection sees the swapped certificate"
    );
    assert_eq!(
        server.join().expect("the server thread ends"),
        [true, true],
        "both connections were admitted as viewers"
    );
}

/// The fingerprint of the certificate the server at `addr` presents to a client built from
/// `config`.
fn presented_certificate(
    addr: SocketAddr,
    config: &Arc<rustls::ClientConfig>,
) -> pleochroma_net::tls::Fingerprint {
    let mut tcp = connect_client(addr);
    let mut conn =
        rustls::ClientConnection::new(Arc::clone(config), loopback_server_name()).unwrap();
    conn.complete_io(&mut tcp).expect("the handshake completes");
    pleochroma_net::tls::fingerprint(
        conn.peer_certificates()
            .and_then(<[_]>::first)
            .expect("the server presented a certificate"),
    )
}

/// A coordinator shut down while a render streams to a viewer and a render computer is joined:
/// the shutdown reports clean inside the deadline, the viewer's stream ends without a `DONE` of
/// a finished render and its connection is closed (not left to time out), and the joined
/// worker's connection ends too. Fails when a shutdown waits for the render or leaves either
/// connection open.
#[test]
fn a_shutdown_while_a_render_streams_ends_the_stream_and_the_joined_worker() {
    let fixture = ServerFixture::coordinator_with("shutdown-streaming", FAST_LIVENESS, |args| {
        args.render = true;
        args.compute_mode = ComputeMode::OnlyCpu;
    });
    let viewer = fixture.bundle("viewer", PeerRole::Viewer);
    let worker = fixture.bundle("render-1", PeerRole::Worker);
    let worker_port = fixture
        .current_worker_addr()
        .expect("the worker port is open");
    let target = JoinTarget::from_bundle(&worker_port.to_string(), &worker).expect("a bundle");
    let setup = fixture.cpu_worker();
    let (ended_tx, ended) = mpsc::channel();
    let _joined = spawn_named("test-join", move || {
        let _ = join_once(&target, &setup);
        let _ = ended_tx.send(());
    })
    .expect("the join thread starts");
    let registry = Arc::clone(
        fixture
            .registry
            .as_ref()
            .expect("a coordinator has a registry"),
    );
    assert!(
        wait_for(WAIT, || registry.workers().len() == 1),
        "the worker joined"
    );

    let mut client = tls_client(fixture.viewer_addr, &viewer);
    write_message(&mut client, &handshake::local_hello()).unwrap();
    let _welcome: Welcome = read_message(&mut client).expect("the viewer is welcome");
    write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(RenderRequest {
            intent: RequestIntent::Batch,
            request_id: 1,
            scene: heavier_scene(),
            first_sample: 0,
            samples: 100_000,
            stream: live_progressive(50),
        })),
    )
    .unwrap();
    let (first, _) = read_stream_event(&mut client).expect("the render is streaming");
    let mut events = vec![first];

    let report = fixture.shutdown(DEADLINE);

    assert!(report.is_clean(), "{report:?}");
    let end = loop {
        match read_stream_event(&mut client) {
            Ok((event, _)) => events.push(event),
            Err(error) => break error,
        }
    };
    assert!(
        !matches!(&end, NetError::Framing(FramingError::Io(e))
            if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)),
        "the viewer's connection was closed, not left open: {end:?}"
    );
    assert!(
        !events.iter().any(|event| matches!(
            event,
            StreamEvent::Done(Done {
                cancelled: false,
                ..
            })
        )),
        "the render was cut short, it did not finish: {events:?}"
    );
    ended
        .recv_timeout(WAIT)
        .expect("the joined worker's connection ended with the coordinator");
}

/// `serve --render --no-library`: nothing is created for a library, a library request gets the
/// plain error, and the connection still renders to `DONE`. Fails when the anchor file of the
/// jobs and the asset cache is created, or the missing library fails the connection.
#[test]
fn a_coordinator_without_a_library_answers_the_library_plainly_and_still_renders() {
    let fixture = ServerFixture::coordinator_with("no-library", FAST_LIVENESS, |args| {
        args.library = Library::None;
        args.render = true;
        args.compute_mode = ComputeMode::OnlyCpu;
    });
    let viewer = fixture.bundle("viewer", PeerRole::Viewer);
    let mut client = tls_client(fixture.viewer_addr, &viewer);
    write_message(&mut client, &handshake::local_hello()).unwrap();
    let _welcome: Welcome = read_message(&mut client).expect("the viewer is welcome");

    write_message(
        &mut client,
        &ClientMessage::Library(Box::new(LibraryRequest::FilterOptions)),
    )
    .unwrap();
    let response: LibraryResponse = read_message(&mut client).expect("a library answer");
    let LibraryResponse::Error(error) = response else {
        panic!("expected LibraryResponse::Error, got {response:?}");
    };
    assert_eq!(error.code, LIBRARY_ERROR_CODE);
    assert!(error.message.contains("no design library"), "{error:?}");

    write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(RenderRequest {
            intent: RequestIntent::Batch,
            request_id: 5,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 2,
            stream: final_only(0),
        })),
    )
    .unwrap();
    let events = read_stream_until_done(&mut client);
    assert!(
        matches!(
            events.last().expect("a stream ends in an event").0,
            StreamEvent::Done(Done {
                cancelled: false,
                ..
            })
        ),
        "{:?}",
        events.last()
    );
    assert!(
        !fixture.dir().join("no-library.sqlite").exists(),
        "no library file is created for a coordinator that has none"
    );
}
