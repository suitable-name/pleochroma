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
//! `serve` and `join` each build one [`BatchSetup`] at start ([`BatchSetup::build`]; with the
//! GPU available, the hub) and hand it to every connection through their render setup. The
//! handshake grants the connection its credits (a joined worker reports them in `HELLO`) and
//! passes them on to the request loop that serves the batches.

use std::sync::Arc;

use crate::cli::ComputeMode;
use pleochroma::renderer::gpu_backend::GpuBackend;

#[cfg(feature = "gpu")]
mod gpu;
#[cfg(any(feature = "gpu", test))]
mod mux;
#[cfg(test)]
mod tests;

#[cfg(feature = "gpu")]
pub use gpu::{HubDelivery, HubHandle, HubItem, HubSubmit, HubTag, StreamHub};
#[cfg(test)]
pub use mux::HubCore;
#[cfg(any(feature = "gpu", test))]
pub use mux::WakeSubmitters;

/// Wakes the submits that wait for room at the hub. It does not keep
/// the connection registered.
///
/// It calls a [`WakeSubmitters`]: the hub's core in the program, a recording one in a test that
/// has no GPU.
#[cfg(any(feature = "gpu", test))]
#[derive(Clone)]
pub struct HubWaker {
    target: Arc<dyn WakeSubmitters>,
}

#[cfg(any(feature = "gpu", test))]
impl HubWaker {
    /// A waker that calls `target`.
    #[must_use]
    pub fn new(target: Arc<dyn WakeSubmitters>) -> Self {
        Self { target }
    }

    /// Makes every waiting submit test its `give_up` again.
    pub fn wake(&self) {
        self.target.wake_submitters();
    }
}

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

/// What [`BatchSetup::refresh`] does with its hub.
#[cfg(any(feature = "gpu", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubPlan {
    /// The hub that exists is the right one.
    Keep,
    /// None exists and the lane needs one: open it.
    Open,
    /// The hub belongs to another backend than the lane's now: replace it.
    Reopen,
    /// The lane is off, CPU only or has no adapter: drop the hub.
    Close,
}

/// Decides what the hub of a lane needs; pure, so every case is tested without an adapter.
///
/// `have` is the id of the backend the existing hub was opened on (`None`: no hub). `backend`
/// is the id of the lane's backend when it has an adapter (`None`: no adapter). A hub is wanted
/// only while the lane is on, in a mode that uses the GPU, on a backend with an adapter.
#[cfg(any(feature = "gpu", test))]
pub fn plan_hub(
    have: Option<usize>,
    lane_on: bool,
    mode: ComputeMode,
    backend: Option<usize>,
) -> HubPlan {
    let wanted = if lane_on && mode != ComputeMode::OnlyCpu {
        backend
    } else {
        None
    };
    match (have, wanted) {
        (_, None) => HubPlan::Close,
        (None, Some(_)) => HubPlan::Open,
        (Some(have), Some(wanted)) if have == wanted => HubPlan::Keep,
        (Some(_), Some(_)) => HubPlan::Reopen,
    }
}

/// The hub of a [`BatchSetup`] and the backend it was opened on.
#[cfg(feature = "gpu")]
#[derive(Default)]
struct HubSlot {
    hub: Option<Arc<StreamHub>>,
    /// The address of the backend the hub was opened on.
    backend: usize,
}

/// How the process serves batched previews: with a GPU stream, the hub.
///
/// The hub is made when the own lane first needs it, not only at start: a lane switched on
/// (or into a GPU mode) while the process runs gets it through [`Self::refresh`].
pub struct BatchSetup {
    /// The process's stream hub; empty without a usable GPU.
    #[cfg(feature = "gpu")]
    hub: std::sync::Mutex<HubSlot>,
    /// How long a batch session stays up with nothing in flight.
    linger: std::time::Duration,
}

/// How long a batch session stays up with nothing in flight, so that the next batch of a busy
/// client finds its threads and its hub registration ready: the default of
/// [`BatchSetup::linger`].
pub const DEFAULT_LINGER: std::time::Duration = std::time::Duration::from_secs(10);

impl Default for BatchSetup {
    fn default() -> Self {
        Self {
            #[cfg(feature = "gpu")]
            hub: std::sync::Mutex::default(),
            linger: DEFAULT_LINGER,
        }
    }
}

impl BatchSetup {
    /// This setting with the idle linger of its batch sessions set to `linger`.
    #[must_use]
    pub const fn with_linger(mut self, linger: std::time::Duration) -> Self {
        self.linger = linger;
        self
    }

    /// How long a batch session stays up with nothing in flight.
    #[must_use]
    pub const fn linger(&self) -> std::time::Duration {
        self.linger
    }

    /// Builds the process's batch setting for the lane as it is at start (see [`Self::refresh`]).
    #[must_use]
    pub fn build(gpu: &Arc<GpuBackend>, compute_mode: ComputeMode, render: bool) -> Arc<Self> {
        let setup = Self::default();
        setup.refresh(gpu, compute_mode, render);
        Arc::new(setup)
    }

    /// Follows the own lane: a stream hub on `gpu` exists only while `render` is set, the
    /// compute mode is not `OnlyCpu` and the backend has an adapter ([`plan_hub`] decides; this
    /// carries it out). It is opened the first time that holds, replaced for a different
    /// backend and dropped when the lane stops needing it.
    ///
    /// A build without `gpu` has no hub: this does nothing.
    #[cfg(feature = "gpu")]
    pub fn refresh(&self, gpu: &Arc<GpuBackend>, compute_mode: ComputeMode, render: bool) {
        let backend = Arc::as_ptr(gpu).addr();
        let mut slot = crate::blocks::lock::lock(&self.hub);
        let have = slot.hub.as_ref().map(|_| slot.backend);
        let adapter = gpu.adapter_label().is_some().then_some(backend);
        match plan_hub(have, render, compute_mode, adapter) {
            HubPlan::Keep => {}
            HubPlan::Open | HubPlan::Reopen => {
                slot.hub = StreamHub::open(gpu).map(Arc::new);
                slot.backend = backend;
            }
            HubPlan::Close => slot.hub = None,
        }
    }

    /// Follows the own lane; a build without `gpu` has no hub, so this does nothing.
    #[cfg(not(feature = "gpu"))]
    pub const fn refresh(&self, _gpu: &Arc<GpuBackend>, _compute_mode: ComputeMode, _render: bool) {
        let _ = self;
    }

    /// The hub batches use now: `None` while the lane is off, on the CPU only, or without a GPU.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub fn hub(&self) -> Option<Arc<StreamHub>> {
        crate::blocks::lock::lock(&self.hub).hub.clone()
    }

    /// The credits a connection starting now is granted: its share of the hub's credits, or
    /// the default credits where no hub exists (items then run on the CPU).
    #[must_use]
    pub fn credits_for_new_connection(&self) -> u16 {
        #[cfg(feature = "gpu")]
        let credits = self.hub().map_or_else(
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
