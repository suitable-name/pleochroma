//! A scripted plain render worker on a loopback port, over real mutual TLS, whose answers
//! carry the lost light a test gives it.

use super::scripted_peer::{ScriptedPeer, done, frame, welcome_as};
use crate::settings::WorkerSettings;
use pleochroma_net::messages::{
    Backend, ClientMessage, LostLight, RenderRequest, StreamEvent, read_control_message,
    write_stream_event,
};
use std::io::Write;

/// The server and the settings that reach it. It serves every connection until the test
/// process ends.
pub struct LossyPeer(ScriptedPeer);

impl LossyPeer {
    /// Starts a CPU worker that answers each render request with one frame of the whole
    /// range, carrying `lost`, and a `DONE`.
    pub fn start(lost: LostLight) -> Self {
        Self(ScriptedPeer::start(
            |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
            move |_, stream| {
                while let Ok(message) = read_control_message::<_, ClientMessage>(stream) {
                    if let ClientMessage::RenderRequest(request) = message {
                        answer(stream, &request, lost);
                    }
                }
            },
        ))
    }

    /// The settings that reach this server.
    pub const fn worker(&self) -> &WorkerSettings {
        self.0.worker()
    }
}

fn answer(stream: &mut impl Write, request: &RenderRequest, lost: LostLight) {
    let (StreamEvent::Frame(header), bytes) = frame(request) else {
        unreachable!("`frame` makes a FRAME");
    };
    write_stream_event(
        &mut *stream,
        &StreamEvent::Frame(header.with_lost(lost)),
        Some(&bytes),
    )
    .expect("the frame is written");
    let done = done(request.request_id, request.samples, false);
    write_stream_event(&mut *stream, &done, None).expect("the DONE is written");
    stream.flush().expect("the answer is sent");
}
