//! The worker's process-wide streaming GPU hub and the batch pipeline setting.
//!
//! One `pleochroma` GPU stream serves every connection's batch items. Each connection gets a
//! bounded sub-queue (its credits); a pump thread moves items into the stream round-robin
//! across the non-empty sub-queues, so one client cannot starve another, and a router thread
//! maps every outcome back to the connection, request and item that asked (see `gpu` for the
//! threads and `mux` for the routing and the round-robin, which are pure and tested without a
//! GPU).
//!
//! # Credits
//!
//! With ring depth `R` the hub's default credits per connection are `2 * R + 4`, its total is
//! four times that, and a connection that registers with `n` active connections is granted
//! `min(default, total / n)`, but at least [`MIN_CREDITS`]. The grant goes into
//! `Welcome::batch_credits` and also bounds the connection's lane; the connection admits
//! batches only while its outstanding items fit it (`pleochroma_net::messages::admits_items`).
//! `R` is the ring depth the stream really uses (`GpuBackend::stream_ring`: three on a discrete
//! adapter, two on an integrated one, or `PLEOCHROMA_STREAM_RING`); without a hub (no GPU) the
//! credits use [`FALLBACK_RING`].
//!
//! # The setting
//!
//! `serve` builds one [`BatchSetup`] at start (with the GPU available, the hub) and hands it
//! to every connection through its render setup. The handshake grants the connection its
//! credits and passes them on to the request loop that serves the batches.

#[cfg(feature = "gpu")]
use std::sync::Arc;

#[cfg(feature = "gpu")]
mod gpu;
#[cfg(any(feature = "gpu", test))]
mod mux;
#[cfg(test)]
mod tests;

#[cfg(feature = "gpu")]
pub use gpu::{HubDelivery, HubHandle, HubItem, HubSubmit, HubTag, StreamHub};

/// The ring depth the credits use where no hub (and so no real stream) exists.
pub const FALLBACK_RING: usize = 3;

/// The fewest credits a connection is ever granted.
#[cfg(any(feature = "gpu", test))]
pub const MIN_CREDITS: usize = 4;

/// The credits per connection of a hub with ring depth `ring`: `2 * ring + 4`.
#[must_use]
pub const fn credits_default(ring: usize) -> usize {
    2 * ring + 4
}

/// The credits the hub hands out in total: four times [`credits_default`].
#[cfg(any(feature = "gpu", test))]
#[must_use]
pub const fn credits_total(ring: usize) -> usize {
    4 * credits_default(ring)
}

/// The credits one connection is granted when `active` connections (itself included) use the
/// hub: `min(default, total / active)`, at least [`MIN_CREDITS`].
#[cfg(any(feature = "gpu", test))]
#[must_use]
pub fn credits_per_connection(ring: usize, active: usize) -> usize {
    (credits_total(ring) / active.max(1))
        .min(credits_default(ring))
        .max(MIN_CREDITS)
}

/// How the process serves batched previews: with a GPU stream, the hub.
#[derive(Default)]
pub struct BatchSetup {
    /// The process's stream hub; `None` without a usable GPU.
    #[cfg(feature = "gpu")]
    pub hub: Option<Arc<StreamHub>>,
}

impl BatchSetup {
    /// The credits a connection starting now is granted: its share of the hub's credits, or
    /// the default credits where no hub exists (items then run on the CPU).
    #[must_use]
    pub fn credits_for_new_connection(&self) -> u16 {
        #[cfg(feature = "gpu")]
        let credits = self.hub.as_ref().map_or_else(
            || credits_default(FALLBACK_RING),
            |hub| hub.credits_for_new_connection(),
        );
        // Without the GPU feature there is no hub to ask.
        #[cfg(not(feature = "gpu"))]
        let credits = {
            let _ = self;
            credits_default(FALLBACK_RING)
        };
        u16::try_from(credits).unwrap_or(u16::MAX)
    }
}

/// The credits a connection admits batches against: `granted` (what its handshake granted),
/// or the default where the handshake recorded none.
#[must_use]
pub fn session_credits(setup: &BatchSetup, granted: u16) -> u16 {
    match granted {
        0 => setup.credits_for_new_connection(),
        granted => granted,
    }
}
