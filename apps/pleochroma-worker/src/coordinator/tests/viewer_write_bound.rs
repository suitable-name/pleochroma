//! The write bound of a viewer a joined worker's reply is relayed to, over real sockets.
//!
//! A coordinator without a render lane relays a live pass to one joined worker and writes the
//! worker's reply to the viewer under the connection's request write bound
//! (`ConnectionTimeouts::request_write`, passed to `relay::forward`). A viewer that stops reading
//! must end its connection at that bound and give its slot back, whatever the production bound
//! is: the test starts the coordinator with 200 ms and waits less than the production 10 s.

use super::{
    fake_workers::{Step, cpu_capability, spawn_fake},
    fixtures::bundles,
    support::{send, viewer},
};
use crate::{
    coordinator::LivenessConfig,
    serve::ConnectionTimeouts,
    test_support::{
        ServerFixture,
        server::{tls_client, wait_for},
    },
};
use pleochroma::renderer::adaptive::LiveTiles;
use pleochroma_net::{
    SceneState,
    client::handshake_with_hello,
    handshake,
    messages::{ClientMessage, LivePassHeader, LivePassRequest, LiveTileSet, StreamEvent},
};
use std::{io::Read, net::SocketAddr, path::Path, time::Duration};

/// The short request write bound of the coordinator under test.
const BOUND: Duration = Duration::from_millis(200);

/// How long the test waits for the slot: shorter than the production request write bound (10 s),
/// so a relay that writes under that constant fails.
const SLOT_WAIT: Duration = Duration::from_secs(8);

/// The size of the worker's reply payload: more than a socket path to a reader that never reads
/// can hold, so one write to the viewer blocks.
const REPLY_BYTES: usize = 48 << 20;

/// True when a new viewer with `bundle` is welcomed: the viewer slot is free.
fn slot_is_free(addr: SocketAddr, bundle: &Path) -> bool {
    let mut client = tls_client(addr, bundle);
    handshake_with_hello(&mut client, &handshake::local_hello()).is_ok()
}

/// A live pass relayed to a viewer that never reads its reply ends the viewer's connection at the
/// request write bound and frees its slot. Fails when `coordinator::live_pass` hands `relay::forward` a constant instead of `session.timeouts.request_write`,
/// or when `forward` returns `Ok` after a failed viewer write (the stalled viewer then keeps its
/// connection until it is idle), or when the socket under the viewer's TLS stream hands rustls an
/// elapsed write timeout as Linux's `WouldBlock` (rustls then reads on, with no read timeout armed
/// during the relay, and the write never ends).
#[test]
fn a_relayed_reply_to_a_viewer_that_stopped_reading_ends_at_the_request_write_bound() {
    let fixture = ServerFixture::coordinator_timed(
        "relay-stalled-viewer",
        LivenessConfig::default(),
        ConnectionTimeouts::default().with_request_write(BOUND),
        |args| args.max_connections = 1,
    );
    let (viewer_bundle, worker_bundle) = bundles(&fixture);
    let registry = fixture
        .registry
        .clone()
        .expect("a coordinator has a registry");
    // A worker that answers the pass with one huge reply.
    spawn_fake(
        (
            fixture.worker_addr.expect("the worker port is open"),
            &worker_bundle,
        ),
        "fake-big-reply-worker",
        (cpu_capability(), 0),
        |tls, message| {
            let ClientMessage::LivePassRequest(request) = message else {
                return Step::Stay;
            };
            let payload = vec![0_u8; REPLY_BYTES];
            let header = LivePassHeader {
                request_id: request.request_id,
                first_sample: request.first_sample,
                samples: request.samples,
                live_pixels: 1,
                payload_len: u32::try_from(REPLY_BYTES).expect("the payload fits a frame"),
                lost: pleochroma_net::messages::LostLight::NONE,
            };
            let sent = pleochroma_net::messages::write_stream_event(
                tls,
                &StreamEvent::LivePass(header),
                Some(payload.as_slice()),
            );
            if sent.is_ok() {
                Step::Stay
            } else {
                Step::HangUp
            }
        },
    );
    assert!(
        wait_for(SLOT_WAIT, || registry.capacity().workers == 1),
        "the fake worker joined"
    );
    let (_, mut client) = viewer(fixture.viewer_addr, &viewer_bundle);
    let scene = SceneState {
        width: 16,
        height: 16,
        ..crate::test_support::tiny_scene()
    };
    let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
    send(
        &mut client,
        &ClientMessage::LivePassRequest(Box::new(LivePassRequest {
            request_id: 1,
            scene,
            first_sample: 0,
            samples: 2,
            live: LiveTileSet::from_live(&live),
        })),
    );

    assert!(
        wait_for(SLOT_WAIT, || slot_is_free(
            fixture.viewer_addr,
            &viewer_bundle
        )),
        "the stalled viewer kept its slot past the request write bound"
    );
    // The connection is ended: what it had sent is read to its end, never to a timeout.
    let mut sink = [0_u8; 8192];
    loop {
        match client.read(&mut sink) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                assert!(
                    !matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ),
                    "the coordinator left the viewer connection open: {error}"
                );
                break;
            }
        }
    }
    let report = fixture.shutdown(Duration::from_secs(5));
    assert!(report.is_clean(), "{report:?}");
}
