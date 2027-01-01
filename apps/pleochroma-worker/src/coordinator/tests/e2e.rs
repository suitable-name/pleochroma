//! Loopback end-to-end tests over real TLS: a coordinator started with `serve::start`
//! (ephemeral ports), real `join` connections, real enrollment tokens.

use super::{
    fake_workers::cpu_capability,
    fixtures::{bundles, coordinator},
    support::{Kind, Transcript, close, collect, send, spawn_joined, spawn_worker},
};
use crate::{
    coordinator::{Capacity, LivenessConfig},
    join::{JoinError, JoinTarget, join_once},
    render_core::trace_samples,
    test_support::{
        ServerFixture, WAIT,
        server::{FAST_LIVENESS, tls_client, wait_for},
        tiny_scene,
    },
};
use pleochroma_net::{
    client::{ClientError, handshake_with_hello},
    enroll::EnrollResponse,
    handshake,
    messages::{
        Backend, ClientMessage, PeerRole, RenderRequest, RequestIntent, StreamConfig, TransferMode,
        Welcome, error_codes,
    },
};
use std::{
    net::SocketAddr,
    path::Path,
    sync::{Arc, atomic::Ordering},
};

/// A viewer handshake with the viewer bundle; the `WELCOME` (or the refusal).
fn viewer_welcome(
    addr: SocketAddr,
    bundle_dir: &Path,
) -> (
    Result<Welcome, ClientError>,
    rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>,
) {
    let mut client = tls_client(addr, bundle_dir);
    let welcome = handshake_with_hello(&mut client, &handshake::local_hello());
    (welcome, client)
}

/// How many `FRAME`s a request's events hold.
fn frames(transcript: &Transcript) -> usize {
    let is_frame = |kind: &&Kind| **kind == Kind::Frame;
    transcript.order.iter().filter(is_frame).count()
}

fn render_request(request_id: u32) -> ClientMessage {
    ClientMessage::RenderRequest(Box::new(RenderRequest {
        request_id,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 3,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 0,
            preview: None,
        },
        intent: RequestIntent::Batch,
    }))
}

/// A bare coordinator (no `--render`) is a library-only remote until a worker
/// joins; then `WELCOME.render` is `Backend::Coordinator{..}` with the worker's counts,
/// the registry holds the worker's reported capability, and a `RenderRequest` is
/// rendered by the joined worker: the `FinalOnly` reply is one FRAME of all 3 samples, its sum the
/// local render of the same samples, then DONE.
#[test]
fn a_joined_worker_registers_and_turns_a_bare_coordinator_into_a_render_endpoint() {
    let handle = coordinator("join");
    let (viewer_bundle, worker) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());

    let (welcome, _client) = viewer_welcome(handle.viewer_addr, &viewer_bundle);
    let welcome = welcome.unwrap();
    assert_eq!(welcome.render, None, "a bare coordinator renders nothing");
    assert!(welcome.library && !welcome.tilt_curves);

    let changes = registry.subscribe();
    let _worker = spawn_worker(&handle, &worker);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    assert_eq!(
        changes.recv_timeout(WAIT).unwrap(),
        Capacity {
            workers: 1,
            threads: 2,
            gpus: 0,
            max_pixels: crate::validate::MAX_PIXELS,
            hdr_workers: 1,
        }
    );
    let workers = registry.workers();
    assert_eq!(workers[0].0.capability.backend, Backend::Cpu { threads: 2 });
    // The label is the `worker:box` Common Name of the worker certificate, parsed at
    // registration (it is what `--pin-interactive-worker` matches).
    assert_eq!(workers[0].0.label.as_deref(), Some("box"));

    let (welcome, mut client) = viewer_welcome(handle.viewer_addr, &viewer_bundle);
    let render = welcome.unwrap().render.unwrap();
    assert_eq!(
        render.backend,
        Backend::Coordinator {
            workers: 1,
            threads: 2,
            gpus: 0
        }
    );

    send(&mut client, &render_request(7));
    let transcript = collect(&mut client, (4, 4), |_, _| {});
    let done = transcript
        .done
        .unwrap_or_else(|| panic!("render failed: {:?}", transcript.error));
    assert!(!done.cancelled && done.request_id == 7);
    assert_eq!(done.stats.samples_done, 3);
    assert_eq!(frames(&transcript), 1, "{:?}", transcript.order);
    assert_eq!(transcript.frame_samples, 3);
    assert!(close(
        &transcript.sum,
        &trace_samples(&tiny_scene(), 0, 3, 2)
    ));
}

/// A viewer certificate dialling the worker port is refused with `ROLE_REFUSED` (and
/// never registered); a worker certificate on the viewer port likewise.
#[test]
fn certificates_of_the_wrong_role_are_refused_on_both_ports() {
    let handle = coordinator("roles");
    let (viewer_bundle, worker) = bundles(&handle);
    let worker_addr = handle.worker_addr.unwrap();

    let target = JoinTarget::from_bundle(&worker_addr.to_string(), &viewer_bundle).unwrap();
    match join_once(&target, &handle.cpu_worker()) {
        Err(JoinError::Refused(e)) => {
            assert_eq!(e.code, error_codes::ROLE_REFUSED);
            assert!(e.message.contains("viewer certificate"), "{}", e.message);
        }
        other => panic!("expected ROLE_REFUSED, got {other:?}"),
    }
    assert_eq!(handle.registry.as_ref().unwrap().capacity().workers, 0);

    let (welcome, _client) = viewer_welcome(handle.viewer_addr, &worker);
    match welcome {
        Err(ClientError::Refused(e)) => {
            assert_eq!(e.code, error_codes::ROLE_REFUSED);
            assert!(e.message.contains("worker certificate"), "{}", e.message);
        }
        other => panic!("expected ROLE_REFUSED, got {other:?}"),
    }
}

/// Worker token enrollment over the worker enrollment port yields a WORKER certificate
/// that joins; a viewer token's certificate is refused on the worker port; a viewer
/// token cannot be claimed on the worker listener, and neither listener mints the other
/// role.
#[test]
fn worker_token_enrollment_yields_a_joinable_certificate_and_viewer_tokens_do_not() {
    let handle = coordinator("tokens");
    let ca = handle.pki().join(crate::pki::CA_CERT_FILE);
    let worker_enroll = handle.worker_enroll_addr.unwrap().to_string();
    let viewer_enroll = handle.viewer_enroll_addr.unwrap().to_string();
    let issue =
        |addr: &str, name: &str| match crate::enroll_client::issue_token_over_tls(&ca, addr, name)
            .unwrap()
        {
            EnrollResponse::Issued { token, .. } => Ok(token),
            EnrollResponse::IssueRefused { reason } => Err(reason),
            other => panic!("unexpected {other:?}"),
        };
    let claimed = std::cell::Cell::new(0_u32);
    let claim_into = |token: &str, addr: &str| {
        let bundle = pleochroma_net::enroll::claim(token, addr)?;
        claimed.set(claimed.get() + 1);
        let dir = handle
            .dir()
            .create_dir(format!("claimed-{}", claimed.get()));
        crate::enroll_client::write_bundle(&dir, &bundle).unwrap();
        Ok::<_, pleochroma_net::enroll::ClaimError>(dir)
    };

    // Each listener refuses to mint the other role.
    assert!(
        issue(&worker_enroll, "laptop")
            .unwrap_err()
            .contains("--role worker")
    );
    assert!(
        issue(&viewer_enroll, "worker:box")
            .unwrap_err()
            .contains("WORKER enrollment")
    );

    let worker_dir = claim_into(
        &issue(&worker_enroll, "worker:box").unwrap(),
        &worker_enroll,
    )
    .unwrap();
    assert_eq!(
        crate::join::bundle_role(&worker_dir).unwrap(),
        PeerRole::Worker
    );
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let _worker = spawn_worker(&handle, &worker_dir);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let viewer_token = issue(&viewer_enroll, "laptop").unwrap();
    assert!(
        claim_into(&viewer_token, &worker_enroll).is_err(),
        "a viewer token must not claim on the worker enrollment listener"
    );
    let viewer_dir =
        claim_into(&issue(&viewer_enroll, "laptop2").unwrap(), &viewer_enroll).unwrap();
    assert_eq!(
        crate::join::bundle_role(&viewer_dir).unwrap(),
        PeerRole::Viewer
    );
    let target =
        JoinTarget::from_bundle(&handle.worker_addr.unwrap().to_string(), &viewer_dir).unwrap();
    assert!(matches!(
        join_once(&target, &handle.cpu_worker()),
        Err(JoinError::Refused(e)) if e.code == error_codes::ROLE_REFUSED
    ));
    assert_eq!(registry.capacity().workers, 1);
}

/// Liveness: a registered connection that never answers `PING` is dropped after the
/// deadline; a real `join` connection answers and stays (it comes back idle after every ping
/// round, which moves the registry's change counter: the test waits for several rounds by
/// that counter, not by a sleep).
#[test]
fn a_silent_worker_is_dropped_by_liveness_while_a_live_one_stays() {
    let handle = ServerFixture::coordinator("liveness", FAST_LIVENESS);
    let worker = handle.bundle("box", PeerRole::Worker);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let worker_addr = handle.worker_addr.unwrap();

    let _live = spawn_worker(&handle, &worker);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    let live_id = registry.workers()[0].0.worker_id;

    // The subscription holds every capacity change until it is read, so a test thread that stalls
    // for longer than the silent worker lives cannot miss the moment both were registered.
    let changes = registry.subscribe();

    // Registers like a worker, then never reads or answers anything.
    let mut silent = tls_client(worker_addr, &worker);
    let hello = handshake::local_worker_hello(cpu_capability(), 0);
    let worker_setups = std::fs::read_dir(handle.dir().path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            name.to_string_lossy().starts_with("worker-assets-")
        })
        .count();
    assert_eq!(
        worker_setups, 1,
        "only the real worker has a setup folder: a capability is a literal"
    );
    let welcome = handshake_with_hello(&mut silent, &hello).unwrap();
    let silent_id = welcome.registration.unwrap().worker_id;
    loop {
        let capacity = changes
            .recv_timeout(WAIT)
            .expect("the silent worker registers");
        if capacity.workers == 2 {
            break;
        }
    }

    assert!(
        wait_for(WAIT, || registry.capacity().workers == 1),
        "the silent worker must be dropped after {:?}",
        FAST_LIVENESS.dead_after
    );
    let remaining: Vec<u32> = registry
        .workers()
        .iter()
        .map(|(w, _)| w.worker_id)
        .collect();
    assert_eq!(remaining, [live_id]);
    assert_ne!(live_id, silent_id);
    // Several more ping rounds: the live worker keeps answering (each answer moves the counter).
    let seen = registry.generation();
    assert!(
        wait_for(WAIT, || registry.generation() >= seen + 6),
        "the live worker answers every ping round"
    );
    assert_eq!(registry.capacity().workers, 1);
    drop(silent);
}

/// `serve --render` (here `--only-cpu`) renders a request end to end: plain `Backend::Cpu`
/// in `WELCOME`, one FRAME of every sample (equal to the local render), then DONE.
#[test]
fn serve_with_render_still_renders_a_request_end_to_end() {
    let handle = ServerFixture::coordinator_with("render", LivenessConfig::default(), |args| {
        args.render = true;
        args.compute_mode = crate::cli::ComputeMode::OnlyCpu;
    });
    let viewer_bundle = handle.bundle("laptop", PeerRole::Viewer);

    let (welcome, mut client) = viewer_welcome(handle.viewer_addr, &viewer_bundle);
    let welcome = welcome.unwrap();
    assert_eq!(
        welcome.render.as_ref().unwrap().backend,
        Backend::Cpu { threads: 2 }
    );
    assert!(welcome.tilt_curves && welcome.registration.is_none());

    send(&mut client, &render_request(1));
    let transcript = collect(&mut client, (4, 4), |_, _| {});
    let done = transcript
        .done
        .unwrap_or_else(|| panic!("render failed: {:?}", transcript.error));
    assert_eq!(done.request_id, 1);
    assert!(!done.cancelled);
    assert_eq!(frames(&transcript), 1, "{:?}", transcript.order);
    assert_eq!(transcript.frame_samples, 3);
    assert!(close(
        &transcript.sum,
        &trace_samples(&tiny_scene(), 0, 3, 2)
    ));
}

/// Shutting the coordinator down ends the connection of every joined worker (its `join` returns
/// and the worker could reconnect elsewhere), and a viewer connection is closed too.
#[test]
fn dropping_the_coordinator_ends_joined_workers_and_viewers() {
    let handle = coordinator("shutdown");
    let (viewer_bundle, worker) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let (_setup, ended) = spawn_joined(&handle, &worker, true);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    let (_welcome, mut client) = viewer_welcome(handle.viewer_addr, &viewer_bundle);
    assert!(!ended.load(Ordering::SeqCst), "the worker is serving");

    let folder = handle.dir().path().to_path_buf();

    drop(handle);

    assert!(!folder.exists(), "the fixture's folder went with it");
    assert!(
        wait_for(WAIT, || ended.load(Ordering::SeqCst)),
        "the joined worker's connection ended with the coordinator"
    );
    assert!(
        pleochroma_net::messages::read_stream_event(&mut client).is_err(),
        "the viewer connection was closed"
    );
}
