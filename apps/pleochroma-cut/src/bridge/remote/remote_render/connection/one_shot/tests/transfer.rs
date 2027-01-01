//! The moments at which bytes of a picture or an upload move, as the connection thread notes
//! them for the waiting side.

use super::{super::export_dispatch::TransferWriter, *};
use pleochroma_net::messages::{ErrorMsg, Progress, error_codes};
use std::io;

/// An export's request at 128 x 128 on `peer`, until the update `last` accepts arrives.
fn export_until(peer: &ScriptedPeer, last: fn(&RemoteUpdate) -> bool) -> Arc<ExportDispatch> {
    let dispatch = Arc::new(ExportDispatch::new(false));
    let (tx, updates) = mpsc::channel();
    let _handle = spawn_export_render(
        render_request(peer.worker(), 7, 128),
        Arc::new(Mutex::new(Accumulator::new(128, 128))),
        Arc::clone(&dispatch),
        move |update| {
            let _ = tx.send(update);
        },
    );
    loop {
        let update = updates.recv_timeout(WAIT).expect("the request ends");
        if last(&update) {
            return dispatch;
        }
    }
}

#[test]
fn a_picture_leaves_transfer_moments_and_an_error_does_not() {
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
    let dispatch = export_until(&peer, |update| matches!(update, RemoteUpdate::Done { .. }));
    let moved = dispatch.last_transfer().expect("the picture was noted");
    assert!(moved >= dispatch.dispatched_at().expect("the request was sent"));

    let failing = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |_, stream| {
            let Ok(ClientMessage::RenderRequest(_)) = read_control_message(stream) else {
                panic!("a render request comes first");
            };
            let progress = StreamEvent::Progress(Progress {
                request_id: 7,
                samples_done: 1,
                rows_done: 0,
            });
            write_stream_event(&mut *stream, &progress, None).expect("the heartbeat");
            let error = StreamEvent::Error(ErrorMsg {
                code: error_codes::TRACE_PANIC,
                message: "no".to_owned(),
                request_id: Some(7),
            });
            write_stream_event(&mut *stream, &error, None).expect("the error");
            stream.flush().expect("sent");
        },
    );
    let dispatch = export_until(&failing, |update| {
        matches!(update, RemoteUpdate::Failed { .. })
    });
    assert_eq!(dispatch.last_transfer(), None);
}

/// A writer that takes at most 5 bytes per call, or answers as `fails` says.
#[derive(Default)]
struct Narrow {
    taken: Vec<u8>,
    calls: usize,
    flushed: bool,
    fails: Option<fn() -> io::Result<usize>>,
}

impl io::Write for Narrow {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.calls += 1;
        if let Some(fails) = self.fails {
            return fails();
        }
        let take = buf.len().min(5);
        self.taken.extend_from_slice(&buf[..take]);
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushed = true;
        Ok(())
    }
}

#[test]
fn every_piece_of_an_upload_is_noted() {
    let bytes = [1_u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let dispatch = ExportDispatch::new(false);
    for noting in [Some(&dispatch), None] {
        let mut inner = Narrow::default();
        TransferWriter {
            inner: &mut inner,
            dispatch: noting,
        }
        .write_all(&bytes)
        .expect("all of it is written");
        assert_eq!((inner.calls, inner.taken.as_slice()), (3, &bytes[..]));
    }
    assert!(dispatch.last_transfer().is_some());

    let none: fn() -> io::Result<usize> = || Ok(0);
    let broken: fn() -> io::Result<usize> = || Err(io::ErrorKind::BrokenPipe.into());
    for fails in [none, broken] {
        let dispatch = ExportDispatch::new(false);
        let mut inner = Narrow {
            fails: Some(fails),
            ..Narrow::default()
        };
        let answer = TransferWriter {
            inner: &mut inner,
            dispatch: Some(&dispatch),
        }
        .write(&bytes);
        assert_eq!(
            answer.map_err(|error| error.kind()),
            fails().map_err(|error| error.kind())
        );
        assert_eq!(dispatch.last_transfer(), None);
    }

    let mut inner = Narrow::default();
    TransferWriter {
        inner: &mut inner,
        dispatch: None,
    }
    .flush()
    .expect("the flush");
    assert!(inner.flushed);
}

#[test]
fn a_share_that_was_uploaded_leaves_a_transfer_moment() {
    let (asked_tx, asked) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            let Ok(ClientMessage::FinalImageRequest(_)) = read_control_message(stream) else {
                panic!("a final-picture request comes first");
            };
            asked_tx.send(()).expect("the test listens");
            let Ok(ClientMessage::Contribution(_)) = read_control_message(stream) else {
                panic!("the share comes next");
            };
            pleochroma_net::framing::read_frame(stream).expect("the payload");
            write_stream_event(&mut *stream, &done(7, 0, true), None).expect("the DONE");
            stream.flush().expect("sent");
        },
    );
    let dispatch = Arc::new(ExportDispatch::for_final_image());
    let (tx, updates) = mpsc::channel();
    let handle = spawn_final_image_request(
        final_picture(peer.worker(), 2),
        Arc::new(Mutex::new(Accumulator::new(8, 8))),
        Arc::clone(&dispatch),
        move |update| {
            let _ = tx.send(update);
        },
    );
    asked.recv_timeout(WAIT).expect("the request");
    assert!(handle.contribute(vec![Vec3::ONE; 64]));
    loop {
        let update = updates.recv_timeout(WAIT).expect("the request ends");
        if matches!(update, RemoteUpdate::Done { .. }) {
            break;
        }
    }
    assert!(dispatch.last_transfer().is_some());
}
