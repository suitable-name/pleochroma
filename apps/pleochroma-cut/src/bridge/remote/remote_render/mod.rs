//! Owns the actual mutual-TLS socket to one configured remote worker and drives one
//! `RenderRequest` against it.
//!
//! The tests drive both lifecycles over real mutual TLS on loopback
//! (`bridge::remote::scripted_peer`); the decisions that need no socket have tests of their
//! own.
//!
//! # Why one thread owns both directions
//!
//! TLS record state (`rustls::ClientConnection`) cannot be safely split across two
//! threads the way a plaintext `TcpStream::try_clone` could be. A worker thread here
//! is the sole owner of the stream: it sleeps until data arrives or a command comes,
//! whichever is first, then reads the next [`pleochroma_net::messages::StreamEvent`] or
//! writes what the command asks for, so `CANCEL` is written at once.
//!
//! # Two connection lifecycles: one-shot and persistent
//!
//! [`connection::spawn_remote_render`] owns its connection for exactly one
//! `RenderRequest` (connect, handshake, stream to `DONE`, exit) -- used by
//! `bridge::export_thread::remote`'s one-shot dispatches.
//! [`connection::spawn_final_image_request`] is the same lifecycle for one
//! `FinalImageRequest` ("final picture only" transfer).
//!
//! [`connection::spawn_remote_connection`] returns a [`types::RemoteConnectionHandle`]
//! whose background thread outlives any single request, accepting a stream of
//! [`types::RemoteRenderRequest`]s and reusing one mutual-TLS connection across all of
//! them. A newer request goes out on the same connection right behind the cancel of the
//! older one; the connection is dialed again (full handshake) only when it broke, or when an
//! earlier cancel is more than 2 seconds late. Used by
//! `gui::remote::orchestrator`, which dispatches repeatedly against the same worker
//! across many camera settles in one session.
//!
//! # Timeouts and liveness
//!
//! Every blocking step has a deadline: [`connection::connect_and_handshake`] bounds the
//! name lookup, the TCP connect, the TLS handshake and `HELLO`/`WELCOME` exchange (one
//! limit for both), and every write. Both one-shot
//! and persistent connections also enforce a liveness deadline: no event
//! (`FRAME`/`PREVIEW`/`PROGRESS`/`DONE`/`ERROR`) within it fails the request. The deadline
//! has two tiers: a longer `FIRST_EVENT_TIMEOUT` for a dispatch's first event, and the
//! tighter `LIVENESS_TIMEOUT` for every wait after that. The timeout constants in
//! `connection` document the limits and the `liveness_deadline` decision. Every
//! [`types::RemoteUpdate`] carries a `request_id`, so a consumer can tell a stale update from
//! a current one.
//!
//! The export dispatcher in `bridge::export_thread::remote` keeps its own deadlines above
//! this layer.
//!
//! # Module split
//!
//! Split into [`types`] (handle/command/error types both lifecycles share) and
//! [`connection`] (the two lifecycles, plus the shared handshake and frame/event readers).

mod commands;
mod connection;
mod types;

pub use connection::{
    Answer, BatchClient, BatchEvent, BatchWatch, close_idle_connections,
    connect_and_handshake, connect_interruptible, set_payload_choice, spawn_remote_connection, spawn_remote_render, test_connection,
    verify_announced,
};
pub(in crate::bridge) use connection::{
    ExportDispatch, spawn_export_render, spawn_final_image_request,
};
pub use types::{
    Down, FailureCause, RemoteConnectionHandle, RemoteError, RemoteFinalImageRequest,
    RemoteRenderHandle, RemoteRenderRequest, RemoteStream, RemoteUpdate,
};
#[cfg(test)]
pub use types::{SentCommand, SentQueue, SentRender};
