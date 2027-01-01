//! A live connection to a scripted coordinator: requests one after another, the map it asks for,
//! errors, idle time and a cancel while a picture arrives.

use super::{super::super::asset_upload, *};
use crate::bridge::remote::{
    remote_render::RemoteRenderHandle,
    scripted_peer::{PeerStream, ScriptedPeer, frame, render_request, welcome_as},
};
use pleochroma_net::{
    messages::{
        Cancel, RenderRequest, read_asset_payload, read_message, write_control_message,
        write_stream_event,
    },
    scene::{HdrEnvironment, SceneEnvironment},
};
use std::io::Write as _;

/// How long a test waits for the scripted coordinator.
const WAIT: Duration = Duration::from_secs(30);

/// A live connection to `peer`.
fn live(peer: &ScriptedPeer) -> RemoteConnectionHandle {
    spawn_remote_connection(peer.worker().clone(), || true).unwrap()
}

/// One request on a live connection.
struct LiveRender {
    handle: RemoteRenderHandle,
    accumulator: Arc<Mutex<Accumulator>>,
    updates: mpsc::Receiver<RemoteUpdate>,
}

impl LiveRender {
    /// Dispatches `request` of 8 x 8 pixels.
    fn start(connection: &RemoteConnectionHandle, request: RemoteRenderRequest) -> Self {
        let accumulator = Arc::new(Mutex::new(Accumulator::new(8, 8)));
        let (tx, updates) = mpsc::channel();
        let handle = connection
            .render(request, Arc::clone(&accumulator), move |update| {
                let _ = tx.send(update);
            })
            .expect("the connection takes it");
        Self {
            handle,
            accumulator,
            updates,
        }
    }

    /// The updates up to the end of the request.
    fn ended(&self) -> Vec<RemoteUpdate> {
        let mut seen = Vec::new();
        while let Ok(update) = self.updates.recv_timeout(WAIT) {
            seen.push(update);
        }
        seen
    }
}

fn assert_done(seen: &[RemoteUpdate], id: u32) {
    assert!(
        matches!(
            seen.last(),
            Some(RemoteUpdate::Done { request_id, cancelled: false }) if *request_id == id
        ),
        "{seen:?}"
    );
}

fn answer(stream: &mut PeerStream, request: &RenderRequest) {
    let (event, bytes) = frame(request);
    write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the frame");
    write_stream_event(&mut *stream, &done(request.request_id, 4, false), None).expect("the DONE");
    stream.flush().expect("sent");
}

fn read_request(stream: &mut PeerStream) -> Box<RenderRequest> {
    let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) else {
        panic!("a render request comes next");
    };
    request
}

#[test]
fn a_newer_request_goes_out_on_the_same_connection() {
    let (started_tx, started) = mpsc::channel();
    let (said_tx, said) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            let first = read_request(stream);
            started_tx.send(()).expect("the test listens");
            let cancel: ClientMessage = read_control_message(stream).expect("the cancel");
            let second = read_request(stream);
            said_tx
                .send((cancel, second.request_id))
                .expect("the test listens");
            write_stream_event(&mut *stream, &done(1, 0, true), None).expect("the old DONE");
            let (event, bytes) = frame(&first);
            write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the old frame");
            answer(stream, &second);
        },
    );
    let connection = live(&peer);
    let first = LiveRender::start(&connection, render_request(peer.worker(), 1, 8));
    started.recv_timeout(WAIT).expect("request 1 arrived");
    first.handle.cancel();
    let second = LiveRender::start(&connection, render_request(peer.worker(), 2, 8));
    let (cancel, second_id) = said.recv_timeout(WAIT).expect("both messages");
    assert!(
        matches!(cancel, ClientMessage::Cancel(Cancel { request_id: 1 })),
        "{cancel:?}"
    );
    assert_eq!(second_id, 2);
    let seen = second.ended();
    assert!(
        matches!(
            seen.as_slice(),
            [
                RemoteUpdate::Connected { .. },
                RemoteUpdate::Frame {
                    request_id: 2,
                    samples_done: 4
                },
                RemoteUpdate::Done {
                    request_id: 2,
                    cancelled: false
                },
            ]
        ),
        "{seen:?}"
    );
    assert_eq!(second.accumulator.lock().unwrap().buffer(), &[Vec3::ONE; 64]);
    assert_eq!(peer.connections(), 1);
}

#[test]
fn an_old_request_for_the_map_is_not_answered_for_the_new_one() {
    let (_map, asset, bytes) = asset_upload::small_map("need-asset");
    let content_hash = *asset.content_hash();
    let (started_tx, started) = mpsc::channel();
    let (sent_tx, sent) = mpsc::channel();
    let (more_tx, more) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, true),
        move |_, stream| {
            let _first = read_request(stream);
            started_tx.send(()).expect("the test listens");
            let _cancel: ClientMessage = read_control_message(stream).expect("the cancel");
            let second = read_request(stream);
            let need = StreamEvent::NeedAsset { content_hash };
            write_stream_event(&mut *stream, &need, None).expect("the old question");
            write_stream_event(&mut *stream, &done(1, 0, true), None).expect("the old DONE");
            write_stream_event(&mut *stream, &need, None).expect("the new question");
            stream.flush().expect("sent");
            let Ok(ClientMessage::Asset(header)) = read_message(stream) else {
                panic!("the map comes next");
            };
            let payload = read_asset_payload(stream, &header).expect("its bytes");
            sent_tx
                .send((header.content_hash, payload))
                .expect("the test listens");
            answer(stream, &second);
            let mut assets = 0;
            while let Ok(message) = read_control_message::<_, ClientMessage>(stream) {
                assets += u32::from(matches!(message, ClientMessage::Asset(_)));
            }
            more_tx.send(assets).expect("the test listens");
        },
    );
    let request = |id| {
        let mut request = render_request(peer.worker(), id, 8);
        Arc::make_mut(&mut request.scene).environment = SceneEnvironment::Hdr(HdrEnvironment {
            content_hash,
            width: 6,
            height: 4,
        });
        request
    };
    let connection = live(&peer);
    let first = LiveRender::start(&connection, request(1));
    started.recv_timeout(WAIT).expect("request 1 arrived");
    first.handle.cancel();
    let second = LiveRender::start(&connection, request(2));
    let (hash, payload) = sent.recv_timeout(WAIT).expect("one map");
    assert_eq!(hash, content_hash);
    assert_eq!(payload, bytes);
    assert_done(&second.ended(), 2);
    drop(connection);
    assert_eq!(more.recv_timeout(WAIT).expect("the hang-up"), 0);
}

#[test]
fn a_live_request_refuses_a_second_question() {
    let (_map, asset, _bytes) = asset_upload::small_map("live-asks-twice");
    let content_hash = *asset.content_hash();
    let (maps_tx, maps) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, true),
        move |number, stream| {
            if number == 0 {
                asset_upload::ask_twice(stream, content_hash, &maps_tx);
            } else {
                let request = read_request(stream);
                answer(stream, &request);
            }
        },
    );
    let connection = live(&peer);
    let request = asset_upload::lit_by(render_request(peer.worker(), 1, 8), content_hash);
    let first = LiveRender::start(&connection, request);
    let seen = first.ended();
    assert!(
        matches!(
            seen.last(),
            Some(RemoteUpdate::Failed { request_id: 1, message, .. })
                if message.contains("asked twice")
        ),
        "{seen:?}"
    );
    assert_eq!(maps.recv_timeout(WAIT).expect("the hang-up"), 1);
    let second = LiveRender::start(&connection, render_request(peer.worker(), 2, 8));
    assert_done(&second.ended(), 2);
    assert_eq!(peer.connections(), 2);
}

#[test]
fn an_error_without_an_id_fails_the_request_and_drops_the_connection() {
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |number, stream| {
            let request = read_request(stream);
            if number == 0 {
                let error = StreamEvent::Error(ErrorMsg {
                    code: 9,
                    message: "boom".into(),
                    request_id: None,
                });
                write_stream_event(&mut *stream, &error, None).expect("the error");
                stream.flush().expect("sent");
            } else {
                answer(stream, &request);
            }
        },
    );
    let connection = live(&peer);
    let first = LiveRender::start(&connection, render_request(peer.worker(), 1, 8));
    let seen = first.ended();
    assert!(
        matches!(
            seen.last(),
            Some(RemoteUpdate::Failed { request_id: 1, message, .. }) if message == "boom"
        ),
        "{seen:?}"
    );
    let second = LiveRender::start(&connection, render_request(peer.worker(), 2, 8));
    assert_done(&second.ended(), 2);
    assert_eq!(peer.connections(), 2);
}

#[test]
fn a_live_connection_takes_a_second_request_after_it_was_idle() {
    let (ended_tx, ended) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            while let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) {
                answer(stream, &request);
            }
            ended_tx.send(()).expect("the test listens");
        },
    );
    let connection = live(&peer);
    for id in [1, 2] {
        let render = LiveRender::start(&connection, render_request(peer.worker(), id, 8));
        assert_done(&render.ended(), id);
    }
    assert_eq!(peer.connections(), 1);
    drop(connection);
    ended.recv_timeout(WAIT).expect("the end of the stream");
}

#[test]
fn a_live_cancel_goes_out_while_a_picture_is_still_arriving() {
    let (half_tx, half_rx) = mpsc::channel();
    let (said_tx, said_rx) = mpsc::channel();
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
            let next: Option<ClientMessage> = read_control_message(stream).ok();
            said_tx.send(next).expect("the test listens");
            stream.write_all(&bytes[384..]).expect("the rest is written");
            write_stream_event(&mut *stream, &done(7, 0, true), None).expect("the DONE");
            stream.flush().expect("the rest is sent");
        },
    );

    let connection = live(&peer);
    let (tx, rx) = mpsc::channel();
    let handle = connection
        .render(
            render_request(peer.worker(), 7, 8),
            Arc::new(Mutex::new(Accumulator::new(8, 8))),
            move |update| {
                let _ = tx.send(update);
            },
        )
        .unwrap();
    half_rx.recv_timeout(WAIT).expect("half of the picture");
    handle.cancel();
    let said = said_rx.recv_timeout(WAIT).expect("the next message");
    assert!(
        matches!(
            said,
            Some(ClientMessage::Cancel(Cancel { request_id: 7 }))
        ),
        "{said:?}"
    );
    let mut last = None;
    while let Ok(update) = rx.recv_timeout(WAIT) {
        last = Some(update);
    }
    assert!(
        matches!(
            last,
            Some(RemoteUpdate::Done {
                request_id: 7,
                cancelled: true
            })
        ),
        "{last:?}"
    );
}
