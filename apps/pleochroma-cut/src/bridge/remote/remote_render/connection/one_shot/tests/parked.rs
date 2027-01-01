//! When a one-shot connection is parked, and what happens before a parked one is used again.

use super::{
    super::super::{
        handshake::connect_and_handshake,
        pool::{self, PoolKey},
    },
    *,
};
use std::net::Shutdown;

/// An update, and for every update but `Connected` what the pool held for the request's
/// coordinator at that moment.
type Seen = (RemoteUpdate, Option<Option<Welcome>>);

/// Starts request 7 on `peer`; each update takes the parked connection on the spot.
fn start_and_take(peer: &ScriptedPeer) -> (RemoteRenderHandle, mpsc::Receiver<Seen>) {
    let (tx, rx) = mpsc::channel();
    let worker = peer.worker().clone();
    let handle = spawn_remote_render(
        render_request(peer.worker(), 7, 8),
        Arc::new(Mutex::new(Accumulator::new(8, 8))),
        move |update| {
            let parked = (!matches!(update, RemoteUpdate::Connected { .. }))
                .then(|| pool::take(&PoolKey::of(&worker)).map(|parked| parked.welcome));
            let _ = tx.send((update, parked));
        },
    );
    (handle, rx)
}

/// The next update that is not `Connected`.
fn next_seen(updates: &mpsc::Receiver<Seen>) -> Seen {
    loop {
        let seen = updates.recv_timeout(WAIT).expect("an update");
        if !matches!(seen.0, RemoteUpdate::Connected { .. }) {
            return seen;
        }
    }
}

#[test]
fn the_next_chunk_reuses_the_connection_when_it_starts_from_the_end_report() {
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |_, stream| {
            let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            let (event, bytes) = frame(&request);
            write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the frame");
            write_stream_event(&mut *stream, &done(7, 4, false), None).expect("the DONE");
            stream.flush().expect("sent");
        },
    );
    let (_handle, updates) = start_and_take(&peer);
    assert!(matches!(
        next_seen(&updates),
        (RemoteUpdate::Frame { .. }, Some(None))
    ));
    let end = next_seen(&updates);
    assert!(
        matches!(end, (RemoteUpdate::Done { .. }, Some(Some(_)))),
        "{end:?}"
    );
}

#[test]
fn only_a_clean_end_parks_the_connection() {
    let (started_tx, started) = mpsc::channel();
    let cancelled = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            let Ok(ClientMessage::RenderRequest(_)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            started_tx.send(()).expect("the test listens");
            let _cancel: ClientMessage = read_control_message(stream).expect("the cancel");
            write_stream_event(&mut *stream, &done(7, 0, true), None).expect("the DONE");
            stream.flush().expect("sent");
        },
    );
    let (handle, updates) = start_and_take(&cancelled);
    started.recv_timeout(WAIT).expect("the request arrived");
    handle.cancel();
    let end = next_seen(&updates);
    assert!(
        matches!(
            end,
            (
                RemoteUpdate::Done {
                    cancelled: true,
                    ..
                },
                Some(None)
            )
        ),
        "{end:?}"
    );

    let failing = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |_, stream| {
            let Ok(ClientMessage::RenderRequest(_)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            let error = StreamEvent::Error(pleochroma_net::messages::ErrorMsg {
                code: 9,
                message: "boom".into(),
                request_id: Some(7),
            });
            write_stream_event(&mut *stream, &error, None).expect("the error");
            stream.flush().expect("sent");
        },
    );
    let (_handle, updates) = start_and_take(&failing);
    let end = next_seen(&updates);
    assert!(
        matches!(&end, (RemoteUpdate::Failed { message, .. }, Some(None)) if message == "boom"),
        "{end:?}"
    );

    let running = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |_, stream| {
            let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            let (event, bytes) = frame(&request);
            write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the frame");
            stream.flush().expect("sent");
        },
    );
    let (_handle, updates) = start_and_take(&running);
    let running_update = next_seen(&updates);
    assert!(
        matches!(running_update, (RemoteUpdate::Frame { .. }, Some(None))),
        "{running_update:?}"
    );
}

/// The capability of [`welcome_as`] with room for `max_pixels`.
const fn capability(max_pixels: u32) -> RenderCapability {
    RenderCapability {
        backend: Backend::Cpu { threads: 1 },
        max_pixels,
        min_cadence_ms: 100,
        hdr: false,
    }
}

#[test]
fn a_parked_connection_learns_a_changed_capability_before_it_is_used() {
    let (asked_tx, asked) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |number, stream| {
            while let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) {
                asked_tx.send(number).expect("the test listens");
                let (event, bytes) = frame(&request);
                write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the frame");
                let mut end = Vec::new();
                let ended = done(request.request_id, 4, false);
                write_stream_event(&mut end, &ended, None).expect("the DONE");
                if number == 0 {
                    let change = StreamEvent::CapabilityChanged { render: None };
                    write_stream_event(&mut end, &change, None).expect("the change");
                }
                stream.write_all(&end).expect("one record");
                stream.flush().expect("sent");
            }
        },
    );
    for id in [1, 2] {
        let (_handle, updates) = start(&peer, id, 8);
        let seen = until_closed(&updates);
        assert!(
            matches!(
                seen.last(),
                Some(RemoteUpdate::Done { request_id, cancelled: false }) if *request_id == id
            ),
            "{seen:?}"
        );
    }
    assert_eq!(asked.try_iter().collect::<Vec<_>>(), [0, 1]);
}

/// What the script of a connection says after its first `PONG`, in one record with it.
fn after_the_pong(number: usize) -> Vec<u8> {
    let pong = StreamEvent::Pong { nonce: 1 };
    let change = |max_pixels| StreamEvent::CapabilityChanged {
        render: Some(capability(max_pixels)),
    };
    let progress = StreamEvent::Progress(pleochroma_net::messages::Progress {
        request_id: 1,
        samples_done: 1,
        rows_done: 0,
    });
    let events = match number {
        1 => vec![pong],
        2 | 3 => vec![change(77)],
        5 => vec![progress],
        6 => vec![pong; 65],
        _ => Vec::new(),
    };
    let mut bytes = Vec::new();
    write_stream_event(&mut bytes, &StreamEvent::Pong { nonce: 0 }, None).expect("the first");
    for event in &events {
        write_stream_event(&mut bytes, event, None).expect("an event");
    }
    if number == 4 {
        bytes.extend_from_slice(&[9, 0, 0]);
    }
    bytes
}

/// A connection of `peer` whose first `PONG` has been read.
fn after_first_pong(peer: &ScriptedPeer) -> (Link, Welcome) {
    let (stream, welcome) = connect_and_handshake(peer.worker()).expect("the handshake");
    let mut link = Link::new(stream);
    loop {
        match link.poll(Duration::from_millis(100)).expect("the first pong") {
            EventPoll::Event(event, _) => {
                assert_eq!(event, StreamEvent::Pong { nonce: 0 });
                return (link, welcome);
            }
            EventPoll::Reading | EventPoll::Quiet => {}
        }
    }
}

#[test]
fn a_parked_connection_that_was_closed_or_left_half_a_message_is_not_used() {
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |number, stream| {
            stream
                .write_all(&after_the_pong(number))
                .expect("one record");
            stream.flush().expect("sent");
            if number == 7 {
                let _ = stream.sock.shutdown(Shutdown::Both);
            }
        },
    );
    // Nothing, a pong, a change, a change of another build, half a message, an event of a
    // request, more events than are looked at, the end of the stream. One connection each, in
    // the order of the script's numbers.
    let cases = [true, true, true, false, false, false, false, false];
    for (number, usable) in cases.into_iter().enumerate() {
        let (mut link, mut welcome) = after_first_pong(&peer);
        if number == 3 {
            welcome.build_hash = [0; 8];
        }
        if number == 7 {
            while link.poll_now().is_ok() {}
        }
        assert_eq!(freshen(&mut link, &mut welcome), usable, "case {number}");
        if number == 2 {
            let room = welcome.render.map(|render| render.max_pixels);
            assert_eq!(room, Some(77));
        }
    }
}

#[test]
fn a_capability_change_inside_a_request_is_parked_with_the_connection() {
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |_, stream| {
            let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            let change = StreamEvent::CapabilityChanged {
                render: Some(capability(77)),
            };
            write_stream_event(&mut *stream, &change, None).expect("the change");
            let (event, bytes) = frame(&request);
            write_stream_event(&mut *stream, &event, Some(&bytes)).expect("the frame");
            write_stream_event(&mut *stream, &done(7, 4, false), None).expect("the DONE");
            stream.flush().expect("sent");
        },
    );
    let (_handle, updates) = start_and_take(&peer);
    assert!(matches!(
        next_seen(&updates).0,
        RemoteUpdate::CapabilityChanged { .. }
    ));
    assert!(matches!(next_seen(&updates).0, RemoteUpdate::Frame { .. }));
    let (end, parked) = next_seen(&updates);
    assert!(matches!(end, RemoteUpdate::Done { .. }), "{end:?}");
    let room = parked
        .flatten()
        .and_then(|welcome| welcome.render)
        .map(|render| render.max_pixels);
    assert_eq!(room, Some(77));
}
