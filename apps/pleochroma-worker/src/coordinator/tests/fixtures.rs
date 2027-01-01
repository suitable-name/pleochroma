//! Shared fixtures for the coordinator tests: a coordinator that owns its folder (the shared
//! [`ServerFixture`]: PKI, library, asset cache and bundles live in one guard, and the server
//! shuts down when the guard drops), and the two bundles nearly every test needs. Nothing is
//! mocked at the `rustls` layer; no GPU is ever acquired.

use crate::{coordinator::LivenessConfig, test_support::ServerFixture};
use pleochroma_net::messages::PeerRole;
use std::path::PathBuf;

/// A coordinator with its own throwaway folder, default liveness, no own render lane, splitting
/// every request over all its lanes. It shuts down (and its folder goes) when the value drops, so
/// a test holds it for its whole body.
pub fn coordinator(label: &str) -> ServerFixture {
    ServerFixture::coordinator(label, LivenessConfig::default())
}

/// The bundles of a viewer (`laptop`) and a worker (`box`) issued by `server`'s CA.
pub fn bundles(server: &ServerFixture) -> (PathBuf, PathBuf) {
    (
        server.bundle("laptop", PeerRole::Viewer),
        server.bundle("box", PeerRole::Worker),
    )
}
