//! Consuming payloads on every path that will not use them, including refused job uploads.

use crate::blocks::{
    clock::Clock,
    deadline_stream::{TimeoutRead, read_payload_within},
};
use pleochroma_net::messages::{ClientMessage, NetError};
use std::{io::Read, time::Duration};

/// The time a peer gets to send the payload frame of a message nobody asked for, before the
/// size-dependent part ([`DISCARD_MIN_RATE`]).
pub(super) const DISCARD_BASE: Duration = Duration::from_secs(60);

/// The slowest rate, in bytes per second, at which the payload of a message nobody asked for may
/// arrive. The whole exchange gets one deadline of [`DISCARD_BASE`] plus the payload at this
/// rate, so a peer that sends one byte per read timeout cannot keep the connection thread for
/// ever.
pub(super) const DISCARD_MIN_RATE: u64 = 128 * 1024;

pub(in crate::serve) fn discard<S: Read + TimeoutRead, C: Clock>(
    stream: &mut S,
    message: &ClientMessage,
    clock: &C,
) -> Result<(), NetError> {
    #[cfg(feature = "worker")]
    let len = match message {
        ClientMessage::Asset(header) => u64::from(header.len),
        ClientMessage::Contribution(header) => u64::from(header.payload_len),
        ClientMessage::Job(request) => match request.as_ref() {
            pleochroma_net::messages::JobRequest::PutAsset(header) => u64::from(header.len),
            _ => 0,
        },
        _ => 0,
    };
    #[cfg(not(feature = "worker"))]
    let len = 0_u64;
    let budget = DISCARD_BASE + Duration::from_secs(len / DISCARD_MIN_RATE);
    read_payload_within(stream, budget, clock, "discarded payload", |mut input| {
        message.discard_payload(&mut input)
    })
}
