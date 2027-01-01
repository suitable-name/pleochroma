//! What a one-shot request does when the coordinator asks for its HDR map.

use super::{
    super::super::asset_upload::{ask_twice, count_maps, lit_by, small_map},
    *,
};
use pleochroma_net::messages::ContentHash;

/// Starts request 7, lit by the map `content_hash`, on `peer`.
fn start_lit(
    peer: &ScriptedPeer,
    content_hash: ContentHash,
) -> (RemoteRenderHandle, mpsc::Receiver<RemoteUpdate>) {
    let (tx, rx) = mpsc::channel();
    let handle = spawn_remote_render(
        lit_by(render_request(peer.worker(), 7, 8), content_hash),
        Arc::new(Mutex::new(Accumulator::new(8, 8))),
        move |update| {
            let _ = tx.send(update);
        },
    );
    (handle, rx)
}

#[test]
fn a_coordinator_that_keeps_asking_for_the_map_ends_the_request() {
    let (_map, asset, _bytes) = small_map("one-shot-asks-twice");
    let content_hash = *asset.content_hash();
    let (maps_tx, maps) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, true),
        move |_, stream| ask_twice(stream, content_hash, &maps_tx),
    );
    let (_handle, updates) = start_lit(&peer, content_hash);
    let seen = until_closed(&updates);
    assert!(
        matches!(
            seen.last(),
            Some(RemoteUpdate::Failed { request_id: 7, message, .. })
                if message.contains("asked twice")
        ),
        "{seen:?}"
    );
    assert_eq!(maps.recv_timeout(WAIT).expect("the hang-up"), 1);
}

#[test]
fn a_question_after_the_cancel_is_not_answered() {
    let (_map, asset, _bytes) = small_map("asked-after-cancel");
    let content_hash = *asset.content_hash();
    let (started_tx, started) = mpsc::channel();
    let (maps_tx, maps) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, true),
        move |_, stream| {
            let Ok(ClientMessage::RenderRequest(_)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            started_tx.send(()).expect("the test listens");
            let cancel: ClientMessage = read_control_message(stream).expect("the cancel");
            assert!(matches!(cancel, ClientMessage::Cancel(_)), "{cancel:?}");
            let need = StreamEvent::NeedAsset { content_hash };
            write_stream_event(&mut *stream, &need, None).expect("the question");
            write_stream_event(&mut *stream, &done(7, 0, true), None).expect("the DONE");
            stream.flush().expect("sent");
            maps_tx.send(count_maps(stream)).expect("the test listens");
        },
    );
    let (handle, updates) = start_lit(&peer, content_hash);
    started.recv_timeout(WAIT).expect("the request arrived");
    handle.cancel();
    let seen = until_closed(&updates);
    assert!(
        matches!(
            seen.last(),
            Some(RemoteUpdate::Done {
                request_id: 7,
                cancelled: true
            })
        ),
        "{seen:?}"
    );
    assert_eq!(maps.recv_timeout(WAIT).expect("the hang-up"), 0);
}
