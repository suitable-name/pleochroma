//! The updates the tests of the remote export hand to a wait.

use crate::bridge::remote::remote_render::RemoteUpdate;

/// The update of a finished handshake with a peer of this build.
pub(super) fn connected(request_id: u32) -> RemoteUpdate {
    RemoteUpdate::Connected {
        request_id,
        info: pleochroma_net::client::ConnectionInfo {
            protocol_version: pleochroma_net::messages::PROTOCOL_VERSION,
            build_hash: [0; 8],
            render: None,
            services: pleochroma_net::client::PeerServices {
                library: false,
                tilt_curves: false,
                zoning: false,
            },
            payload_encoding: pleochroma_net::messages::PayloadEncoding::Raw,
            source_hashes_differ: false,
        },
    }
}
