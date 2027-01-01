//! Loopback fixtures of the lane tests: a checked-out joined-worker connection over a real TCP
//! pair and fake workers that answer on the far end.

use crate::{
    blocks::thread_start::spawn_named,
    coordinator::{
        LivenessConfig,
        registry::{Registry, WorkerHandle, WorkerInfo},
    },
};
use pleochroma_net::messages::{
    Backend, ClientMessage, ErrorMsg, PayloadEncoding, RenderCapability, StreamEvent, read_message,
    write_stream_event,
};
use std::{
    net::{TcpListener, TcpStream},
    sync::Arc,
};

/// A checked-out [`WorkerHandle`] over a real loopback TCP pair, the far end (kept open so the
/// connection stays live) and the registry it came from.
pub(in crate::coordinator) fn checked_out_handle() -> (WorkerHandle, TcpStream, Arc<Registry>) {
    let registry = Registry::new(LivenessConfig::default());
    let (_, far) = insert_worker(&registry, None);
    let handle = Registry::checkout(&registry, |_| true).expect("the just-inserted worker is idle");
    (handle, far, registry)
}

/// Registers an idle loopback worker with `label` in `registry`; returns its id and the far end
/// of its connection (kept open so the connection stays live).
pub(in crate::coordinator) fn insert_worker(
    registry: &Registry,
    label: Option<&str>,
) -> (u32, TcpStream) {
    insert_batch_worker(registry, label, (1_000, 0))
}

/// [`insert_worker`] with the worker's `max_pixels` and batch credits given.
pub(in crate::coordinator) fn insert_batch_worker(
    registry: &Registry,
    label: Option<&str>,
    (max_pixels, batch_credits): (u32, u16),
) -> (u32, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
    let addr = listener
        .local_addr()
        .expect("a bound listener has a local address");
    let near = TcpStream::connect(addr).expect("connect to our own listener");
    let far = listener
        .accept()
        .expect("accept the connection just made")
        .0;
    let worker_id = registry.allocate_id();
    let info = WorkerInfo {
        worker_id,
        capability: RenderCapability {
            backend: Backend::Cpu { threads: 1 },
            max_pixels,
            min_cadence_ms: 100,
            hdr: false,
        },
        peer: None,
        label: label.map(str::to_owned),
        fingerprint: label.map(crate::coordinator::test_fingerprint),
        payload_encoding: PayloadEncoding::Raw,
        source_differs: false,
        batch_credits,
    };
    registry.insert(info, Box::new(near), None);
    (worker_id, far)
}

/// A peer that reads exactly one `PING` and answers `PONG` with the same nonce, then stops (a
/// stand-in for a joined worker's own request loop between chunks).
pub(in crate::coordinator) fn answer_one_ping(mut far: TcpStream) {
    spawn_named("test-ping-answer", move || {
        let message: ClientMessage =
            read_message(&mut far).expect("the heartbeat sends exactly one PING");
        let ClientMessage::Ping { nonce } = message else {
            panic!("expected ClientMessage::Ping, got {message:?}");
        };
        write_stream_event(&mut far, &StreamEvent::Pong { nonce }, None)
            .expect("writing PONG must not fail on a live loopback socket");
    })
    .expect("the ping answerer starts");
}

/// A peer that reads one render request and answers it with `ERROR` of `code`, then stops.
pub(in crate::coordinator) fn refuse_one_request(mut far: TcpStream, code: u32) {
    spawn_named("test-refuse-request", move || {
        let message: ClientMessage =
            read_message(&mut far).expect("the lane sends one render request");
        let ClientMessage::RenderRequest(request) = message else {
            panic!("expected a render request, got {message:?}");
        };
        let error = ErrorMsg {
            code,
            message: "the worker says no".to_string(),
            request_id: Some(request.request_id),
        };
        write_stream_event(&mut far, &StreamEvent::Error(error), None)
            .expect("writing ERROR must not fail on a live loopback socket");
    })
    .expect("the refusing peer starts");
}
