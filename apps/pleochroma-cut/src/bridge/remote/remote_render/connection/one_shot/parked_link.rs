//! What happens to a parked connection before it is used again.

use super::super::link::Link;
use pleochroma_net::messages::{EventPoll, StreamEvent, Welcome};

/// The most looks [`freshen`] takes at a parked connection.
const FRESHEN_TURNS: usize = 64;

/// Takes in what the coordinator said while the connection was parked. `false`: dial instead.
pub(super) fn freshen(link: &mut Link, welcome: &mut Welcome) -> bool {
    for _ in 0..FRESHEN_TURNS {
        match link.poll_now() {
            Ok(EventPoll::Event(StreamEvent::CapabilityChanged { render }, _)) => {
                if pleochroma_net::client::apply_capability_change(welcome, render.as_ref())
                    .is_err()
                {
                    return false;
                }
            }
            Ok(EventPoll::Event(StreamEvent::Pong { .. }, _) | EventPoll::Reading) => {}
            // Half a message is no usable connection.
            Ok(EventPoll::Quiet) => return link.next_deadline().is_none(),
            Ok(EventPoll::Event(..)) | Err(_) => return false,
        }
    }
    false
}
