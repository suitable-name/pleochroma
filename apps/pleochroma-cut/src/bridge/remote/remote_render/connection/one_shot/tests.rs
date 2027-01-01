use super::*;

mod asset;
mod parked;
mod transfer;

use crate::bridge::{
    export_thread::{SceneSnapshot, scene_state_for_job},
    remote::{
        remote_render::RemoteRenderRequest,
        scripted_peer::{ScriptedPeer, done, frame, render_request, welcome_as},
    },
    render_thread::RenderContext,
};
use glam::Vec3;
use pleochroma_net::{
    messages::{
        Cancel, ClientMessage, DisplayEncoding, FinalImageHeader, FrameHeader, LostLight,
        RenderCapability, RequestIntent, TransferMode, read_control_message, write_control_message,
        write_stream_event,
    },
    radiance,
};
use pleochroma_net::tls::test_pki::loopback_mtls;
use std::{
    io::Read as _,
    net::TcpListener,
    sync::{Barrier, atomic::Ordering, mpsc},
    thread,
};

fn sample_frame(first: u32) -> (StreamEvent, Vec<u8>) {
    let bytes = radiance::as_bytes(&[Vec3::splat(4.0)]).to_vec();
    let header = FrameHeader::for_payload_sized(7, first, 4, (1, 1), &bytes);
    (StreamEvent::Frame(header), bytes)
}

/// Starts a one-shot render of `size x size` pixels on `peer`; the updates arrive on the channel.
fn start(
    peer: &ScriptedPeer,
    id: u32,
    size: u32,
) -> (RemoteRenderHandle, mpsc::Receiver<RemoteUpdate>) {
    let (tx, rx) = mpsc::channel();
    let handle = spawn_remote_render(
        render_request(peer.worker(), id, size),
        Arc::new(Mutex::new(Accumulator::new(size, size))),
        move |update| {
            let _ = tx.send(update);
        },
    );
    (handle, rx)
}

#[test]
fn a_cancel_goes_out_while_a_picture_is_still_arriving() {
    let (half_tx, half_rx) = mpsc::channel();
    let (read_tx, read_rx) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            let (event, bytes) = frame(&request);
            write_control_message(stream, &event).expect("the header is written");
            stream
                .write_all(&768_u32.to_le_bytes())
                .expect("the prefix is written");
            stream.write_all(&bytes[..384]).expect("half is written");
            stream.flush().expect("half is sent");
            half_tx.send(()).expect("the test listens");
            let message: ClientMessage = read_control_message(stream).expect("a second message");
            read_tx.send(message).expect("the test listens");
            stream.write_all(&bytes[384..]).expect("the rest");
            write_stream_event(&mut *stream, &done(7, 0, true), None).expect("the DONE");
            stream.flush().expect("the rest is sent");
        },
    );
    let (handle, updates) = start(&peer, 7, 8);
    half_rx
        .recv_timeout(Duration::from_secs(20))
        .expect("half of the picture is out");
    handle.cancel();
    let mut seen = Vec::new();
    while let Ok(update) = updates.recv_timeout(Duration::from_secs(20)) {
        seen.push(update);
    }
    assert!(
        matches!(
            read_rx.try_recv(),
            Ok(ClientMessage::Cancel(Cancel { request_id: 7 }))
        ),
        "the script reads the cancel"
    );
    assert!(
        matches!(
            seen.as_slice(),
            [
                RemoteUpdate::Connected { .. },
                RemoteUpdate::Frame {
                    request_id: 7,
                    samples_done: 4
                },
                RemoteUpdate::Done {
                    request_id: 7,
                    cancelled: true
                },
            ]
        ),
        "{seen:?}"
    );
}

/// How long a test waits for the other side.
const WAIT: Duration = Duration::from_secs(20);

#[test]
fn a_single_request_over_the_limit_is_refused_and_leaves_the_accumulator_alone() {
    let (said_tx, said) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| {
            let mut welcome = welcome_as(hello, Backend::Cpu { threads: 1 }, false);
            welcome.render.as_mut().expect("it renders").max_pixels = 63;
            welcome
        },
        move |_, stream| {
            let mut messages: Vec<ClientMessage> = Vec::new();
            while let Ok(message) = read_control_message(stream) {
                messages.push(message);
            }
            let _ = said_tx.send(messages);
        },
    );
    let accumulator = Arc::new(Mutex::new(Accumulator::new(8, 8)));
    accumulator.lock().unwrap().begin_request(3);
    let (tx, updates) = mpsc::channel();
    let _handle = spawn_remote_render(
        render_request(peer.worker(), 7, 8),
        Arc::clone(&accumulator),
        move |update| {
            let _ = tx.send(update);
        },
    );
    let seen = until_closed(&updates);
    assert!(
        matches!(
            seen.as_slice(),
            [
                RemoteUpdate::Connected { .. },
                RemoteUpdate::Failed { request_id: 7, message, .. },
            ] if message.contains("8 x 8 pixels")
        ),
        "{seen:?}"
    );
    let messages = said.recv_timeout(WAIT).expect("the hang-up");
    assert!(messages.is_empty(), "{messages:?}");
    assert_eq!(accumulator.lock().unwrap().current_request_id(), Some(3));
}

/// A listener that takes one connection and never answers it.
struct MuteCoordinator {
    worker: WorkerSettings,
    /// Its first byte has arrived.
    dialed: mpsc::Receiver<()>,
    /// Every byte up to the end of the stream.
    read: mpsc::Receiver<Vec<u8>>,
    _certificates: tempfile::TempDir,
}

fn mute_coordinator() -> MuteCoordinator {
    let certificates = tempfile::tempdir().expect("a temporary folder");
    let _config = loopback_mtls(certificates.path());
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let worker = WorkerSettings {
        address: listener.local_addr().expect("its address").to_string(),
        cert_dir: certificates
            .path()
            .to_str()
            .expect("a UTF-8 path")
            .to_string(),
        ..WorkerSettings::default()
    };
    let (dialed_tx, dialed) = mpsc::channel();
    let (read_tx, read) = mpsc::channel();
    thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("the dial");
        socket.set_read_timeout(Some(WAIT)).expect("the timeout is set");
        let mut bytes = vec![0_u8; 1];
        socket.read_exact(&mut bytes).expect("a first byte");
        let _ = dialed_tx.send(());
        socket
            .read_to_end(&mut bytes)
            .expect("the end of the stream");
        let _ = read_tx.send(bytes);
    });
    MuteCoordinator {
        worker,
        dialed,
        read,
        _certificates: certificates,
    }
}

/// Starts request 7 on the settings `worker`; the updates arrive on the channel.
fn start_on(worker: &WorkerSettings) -> (RemoteRenderHandle, mpsc::Receiver<RemoteUpdate>) {
    let (tx, rx) = mpsc::channel();
    let handle = spawn_remote_render(
        render_request(worker, 7, 8),
        Arc::new(Mutex::new(Accumulator::new(8, 8))),
        move |update| {
            let _ = tx.send(update);
        },
    );
    (handle, rx)
}

fn until_closed(updates: &mpsc::Receiver<RemoteUpdate>) -> Vec<RemoteUpdate> {
    let mut seen = Vec::new();
    while let Ok(update) = updates.recv_timeout(WAIT) {
        seen.push(update);
    }
    seen
}

#[test]
fn a_cancel_during_the_dial_ends_the_request_and_sends_nothing() {
    let coordinator = mute_coordinator();
    let (handle, updates) = start_on(&coordinator.worker);
    coordinator.dialed.recv_timeout(WAIT).expect("the dial");
    handle.cancel();
    let seen = until_closed(&updates);
    assert!(
        matches!(
            seen.as_slice(),
            [RemoteUpdate::Done {
                request_id: 7,
                cancelled: true
            }]
        ),
        "{seen:?}"
    );
    let bytes = coordinator.read.recv_timeout(WAIT).expect("the end");
    assert_eq!(bytes[0], 0x16, "the TLS client hello");
}

#[test]
fn a_cancel_that_arrives_with_the_end_of_the_dial_is_not_followed_by_the_scene() {
    let (greeting_tx, greeting) = mpsc::channel();
    let (cancelled, cancelled_rx) = mpsc::channel::<()>();
    let (said_tx, said) = mpsc::channel();
    let greeting_tx = Mutex::new(greeting_tx);
    let cancelled_rx = Mutex::new(cancelled_rx);
    let peer = ScriptedPeer::start(
        move |hello| {
            let _ = greeting_tx.lock().unwrap().send(());
            let _ = cancelled_rx.lock().unwrap().recv();
            welcome_as(hello, Backend::Cpu { threads: 1 }, false)
        },
        move |_, stream| {
            let mut messages: Vec<ClientMessage> = Vec::new();
            while let Ok(message) = read_control_message(stream) {
                messages.push(message);
            }
            let _ = said_tx.send(messages);
        },
    );
    let (handle, updates) = start_on(peer.worker());
    greeting.recv_timeout(WAIT).expect("the greeting");
    handle.cancel();
    cancelled.send(()).expect("the server waits");
    let seen = until_closed(&updates);
    assert!(
        matches!(
            seen.as_slice(),
            [RemoteUpdate::Done {
                request_id: 7,
                cancelled: true
            }]
        ),
        "{seen:?}"
    );
    // The connection need not get as far as the script.
    if let Ok(messages) = said.recv_timeout(Duration::from_secs(5)) {
        assert!(messages.is_empty(), "{messages:?}");
    }
}

#[test]
fn a_dropped_handle_ends_the_thread_without_an_update() {
    let coordinator = mute_coordinator();
    let (handle, updates) = start_on(&coordinator.worker);
    coordinator.dialed.recv_timeout(WAIT).expect("the dial");
    drop(handle);
    assert!(matches!(
        updates.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    coordinator.read.recv_timeout(WAIT).expect("the end");

    let commands = OneShotCommands::default();
    commands.close();
    assert!(ended_before_sending(&commands, 7, &mut |update| panic!(
        "{update:?}"
    )));
}

#[test]
fn a_request_that_is_still_wanted_is_sent_and_ends_as_before() {
    let (go, gone) = mpsc::channel::<()>();
    let gone = Mutex::new(gone);
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            let _ = gone.lock().unwrap().recv();
            let (event, bytes) = frame(&request);
            write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the frame");
            write_stream_event(&mut *stream, &done(7, 4, false), None).expect("the DONE");
            stream.flush().expect("sent");
        },
    );
    let (handle, updates) = start_on(peer.worker());
    assert!(handle.contribute(vec![Vec3::ONE; 64]));
    go.send(()).expect("the script waits");
    let seen = until_closed(&updates);
    assert!(
        matches!(
            seen.as_slice(),
            [
                RemoteUpdate::Connected { .. },
                RemoteUpdate::Frame {
                    request_id: 7,
                    samples_done: 4
                },
                RemoteUpdate::Done {
                    request_id: 7,
                    cancelled: false
                },
            ]
        ),
        "{seen:?}"
    );

    let commands = OneShotCommands::default();
    assert!(!ended_before_sending(&commands, 7, &mut |update| panic!(
        "{update:?}"
    )));
}

#[test]
fn a_finished_picture_keeps_the_bytes_the_reader_made() {
    let accumulator = Mutex::new(Accumulator::new(1, 1));
    accumulator.lock().unwrap().begin_request(7);
    let event = StreamEvent::FinalImage(FinalImageHeader {
        request_id: 7,
        width: 1,
        height: 1,
        samples_done: 8,
        encoding: DisplayEncoding::Png,
        payload_len: 3,
        lost: LostLight::NONE,
    });
    let bytes = vec![1_u8, 2, 3];
    let pointer = bytes.as_ptr();
    let outcome = apply_if_open(&accumulator, None, &mut None, &event, Some(bytes));
    assert!(
        matches!(outcome, Ok(Some(ApplyOutcome::FinalImageReceived))),
        "{outcome:?}"
    );
    assert_eq!(
        accumulator
            .lock()
            .unwrap()
            .final_image()
            .unwrap()
            .bytes
            .as_ptr(),
        pointer
    );
}

/// A final-picture request for samples 0 to 4 at 8 x 8 pixels.
fn final_picture(worker: &WorkerSettings, viewer_samples: u32) -> RemoteFinalImageRequest {
    RemoteFinalImageRequest {
        worker: worker.clone(),
        request_id: 7,
        scene: Arc::unwrap_or_clone(render_request(worker, 7, 8).scene),
        first_sample: 0,
        samples: 4,
        color_space: pleochroma::color::ColorSpace::Srgb,
        viewer_samples,
    }
}

/// The messages a server reads between a final-picture request and its cancel, when the
/// viewer contributes a sum and then cancels.
fn read_before_the_cancel(viewer_samples: u32) -> Vec<ClientMessage> {
    let (asked_tx, asked) = mpsc::channel();
    let (said_tx, said) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            let Ok(ClientMessage::FinalImageRequest(_)) = read_control_message(stream) else {
                panic!("a final-picture request comes first");
            };
            asked_tx.send(()).expect("the test listens");
            let mut before = Vec::new();
            loop {
                let message: ClientMessage = read_control_message(stream).expect("a message");
                if matches!(message, ClientMessage::Cancel(_)) {
                    break;
                }
                if matches!(message, ClientMessage::Contribution(_)) {
                    pleochroma_net::framing::read_frame(stream).expect("the payload");
                }
                before.push(message);
            }
            said_tx.send(before).expect("the test listens");
            write_stream_event(&mut *stream, &done(7, 0, true), None).expect("the DONE");
            stream.flush().expect("sent");
        },
    );
    let (tx, updates) = mpsc::channel();
    let handle = spawn_final_image_request(
        final_picture(peer.worker(), viewer_samples),
        Arc::new(Mutex::new(Accumulator::new(8, 8))),
        Arc::new(ExportDispatch::for_final_image()),
        move |update| {
            let _ = tx.send(update);
        },
    );
    asked.recv_timeout(WAIT).expect("the request");
    assert!(handle.contribute(vec![Vec3::ONE; 64]));
    handle.cancel();
    let before = said.recv_timeout(WAIT).expect("the cancel");
    until_closed(&updates);
    before
}

#[test]
fn a_contribution_without_a_reserved_tail_writes_nothing() {
    let worker = WorkerSettings::default();
    assert_eq!(final_picture(&worker, 0).reserved_range(), None);
    assert_eq!(final_picture(&worker, 2).reserved_range(), Some((2, 2)));

    let nothing = read_before_the_cancel(0);
    assert!(nothing.is_empty(), "{nothing:?}");
    let tail = read_before_the_cancel(2);
    assert!(
        matches!(
            tail.as_slice(),
            [ClientMessage::Contribution(header)]
                if header.first_sample == 2 && header.samples == 2
        ),
        "{tail:?}"
    );
}

#[test]
fn a_single_preview_asks_for_the_same_stream_as_an_export() {
    let worker = WorkerSettings::default();
    let capability = |backend| RenderCapability {
        backend,
        max_pixels: 1 << 20,
        min_cadence_ms: 100,
        hdr: false,
    };
    let plain = capability(Backend::Cpu { threads: 1 });
    let coordinator = capability(Backend::Coordinator {
        workers: 2,
        threads: 2,
        gpus: 0,
    });
    let asked = |dispatch: Option<Arc<ExportDispatch>>, capability: &RenderCapability| {
        let request = OneShotRequest::Render(Box::new(render_request(&worker, 7, 8)), dispatch);
        let (WireRequest::Render(render), frame) = request.wire(capability) else {
            panic!("a render request");
        };
        (render.stream, frame.is_some())
    };
    let expected = worker.export_stream_config(100);
    assert_eq!(expected.transfer_mode, TransferMode::FinalOnly);
    assert!(expected.preview.is_none());
    let export = |coordinator| Some(Arc::new(ExportDispatch::new(coordinator)));
    assert_eq!(asked(None, &plain), (expected, false));
    assert_eq!(asked(export(false), &plain), (expected, false));
    assert_eq!(asked(None, &coordinator), (expected, false));
    assert_eq!(asked(export(true), &coordinator), (expected, true));

    let request = OneShotRequest::FinalImage(
        Box::new(final_picture(&worker, 2)),
        Arc::new(ExportDispatch::for_final_image()),
    );
    let (WireRequest::FinalImage(image), frame) = request.wire(&plain) else {
        panic!("a final-picture request");
    };
    assert!(frame.is_none());
    assert_eq!(
        (
            image.first_sample,
            image.samples,
            image.width,
            image.height,
            image.viewer_samples
        ),
        (0, 4, 8, 8, 2)
    );
}

/// A refused request thread fails the request with the reason, on the calling thread.
#[test]
fn a_refused_request_thread_fails_the_request_with_the_reason() {
    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let request = RemoteRenderRequest {
        worker: WorkerSettings::default(),
        request_id: 7,
        scene: Arc::new(scene_state_for_job(&snapshot, 1, 1)),
        first_sample: 0,
        samples: 1,
        width: 1,
        height: 1,
        intent: RequestIntent::Interactive,
        display_only: false,
    };
    let (tx, rx) = mpsc::channel();
    let fault = crate::harness_support::refuse_next_thread("remote-render");
    let handle = spawn(
        OneShotRequest::Render(Box::new(request), None),
        Arc::new(Mutex::new(Accumulator::new(1, 1))),
        move |update| tx.send(update).expect("the test listens"),
    );
    assert!(!handle.contribute(Vec::new()), "no thread takes it");
    assert!(fault.reached());
    assert!(matches!(
        rx.try_recv(),
        Ok(RemoteUpdate::Failed { request_id: 7, message, .. })
            if message.contains("The remote render could not start")
    ));
}

/// A parked connection with the old greeting is replaced, and the fresh one fits: nothing of
/// the old greeting is handed on.
#[test]
fn an_old_greeting_on_a_parked_connection_is_forgotten_when_the_fresh_one_fits() {
    let greeted = std::sync::atomic::AtomicUsize::new(0);
    let peer = ScriptedPeer::start(
        move |hello| {
            let backend = if greeted.fetch_add(1, Ordering::SeqCst) == 0 {
                Backend::Cpu { threads: 1 }
            } else {
                Backend::Coordinator {
                    workers: 1,
                    threads: 1,
                    gpus: 0,
                }
            };
            welcome_as(hello, backend, false)
        },
        |_, stream| {
            while let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) {
                let (event, bytes) = frame(&request);
                write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the frame");
                let end = done(request.request_id, 4, false);
                write_stream_event(&mut *stream, &end, None).expect("the DONE");
                stream.flush().expect("sent");
            }
        },
    );
    let ask = |id, coordinator| {
        let dispatch = Arc::new(ExportDispatch::new(coordinator));
        let (tx, updates) = mpsc::channel();
        let _handle = spawn_export_render(
            render_request(peer.worker(), id, 8),
            Arc::new(Mutex::new(Accumulator::new(8, 8))),
            Arc::clone(&dispatch),
            move |update| {
                let _ = tx.send(update);
            },
        );
        let seen = until_closed(&updates);
        assert!(
            matches!(
                seen.last(),
                Some(RemoteUpdate::Done {
                    cancelled: false,
                    ..
                })
            ),
            "{seen:?}"
        );
        dispatch
    };
    ask(1, false);
    let second = ask(2, true);
    assert_eq!(peer.connections(), 2);
    assert!(second.take_found().is_none());
}

#[test]
fn coordinator_export_rejects_reversed_and_duplicate_ranges_before_credit() {
    for ranges in [
        &[(37, 4), (33, 4)][..],
        &[(33, 4), (33, 4)],
        &[(33, 8), (33, 8)],
    ] {
        let accumulator = Mutex::new(Accumulator::new(1, 1));
        accumulator
            .lock()
            .unwrap()
            .begin_request_for_range(7, 33, 8);
        let dispatch = ExportDispatch::new(true);
        let mut config = WorkerSettings::default().export_stream_config(500);
        let mut pending = CoordinatorFrame::for_render(
            &Backend::Coordinator {
                workers: 2,
                threads: 2,
                gpus: 0,
            },
            &mut config,
            33,
            8,
        );
        let mut rejected = false;
        for &(first, count) in ranges {
            let bytes = radiance::as_bytes(&[Vec3::splat(count as f32)]).to_vec();
            let event = StreamEvent::Frame(FrameHeader::for_payload_sized(
                7,
                first,
                count,
                (1, 1),
                &bytes,
            ));
            rejected = apply_if_open(
                &accumulator,
                Some(&dispatch),
                &mut pending,
                &event,
                Some(bytes),
            )
            .is_err();
            if rejected {
                break;
            }
        }
        assert!(rejected);
        assert_eq!(dispatch.seal(&accumulator, Accumulator::samples_done), 0);
        assert_eq!(accumulator.lock().unwrap().buffer(), &[Vec3::ZERO]);
    }
}

#[test]
fn sealing_delivery_excludes_a_late_frame_from_count_and_pixels() {
    let accumulator = Mutex::new(Accumulator::new(1, 1));
    accumulator
        .lock()
        .unwrap()
        .begin_request_contiguous(7, 33, 8);
    let dispatch = ExportDispatch::new(false);
    let (first, bytes) = sample_frame(33);
    assert!(matches!(
        apply_if_open(
            &accumulator,
            Some(&dispatch),
            &mut None,
            &first,
            Some(bytes)
        ),
        Ok(Some(ApplyOutcome::FrameSummed { samples_done: 4 }))
    ));

    let sealed = Barrier::new(2);
    thread::scope(|scope| {
        let late = scope.spawn(|| {
            sealed.wait();
            let (event, bytes) = sample_frame(37);
            assert!(matches!(
                apply_if_open(
                    &accumulator,
                    Some(&dispatch),
                    &mut None,
                    &event,
                    Some(bytes)
                ),
                Ok(None)
            ));
        });
        assert_eq!(dispatch.seal(&accumulator, Accumulator::samples_done), 4);
        sealed.wait();
        late.join().unwrap();
    });
    let accepted = accumulator.lock().unwrap();
    assert_eq!(accepted.samples_done(), 4);
    assert_eq!(accepted.buffer(), &[Vec3::splat(4.0)]);
    // Completing the verified gap matches the same eight samples in one pass.
    assert_eq!(accepted.buffer()[0] + Vec3::splat(4.0), Vec3::splat(8.0));
}
