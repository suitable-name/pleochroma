//! Coordinator mode (`worker` builds only).
//!
//! - The worker-facing half: the worker port (separate from the viewer port)
//!   `pleochroma-worker join` dials ([`spawn_worker_listener`]), the [`Registry`] of
//!   joined worker connections with its liveness thread, and what the coordinator
//!   advertises to viewers ([`viewer_render_capability`]).
//! - Request execution: [`job`] fans a viewer's `RenderRequest` or
//!   `FinalImageRequest` out over [`Registry::checkout`]ed connections ([`lanes`]) and
//!   the own lane with `pleochroma-dispatch`'s `LanePool`; [`tilt`], `ri_range` and
//!   `pattern_score` route their single-reply analysis requests (the steps they share are in
//!   `forward`, the viewer poll's time budget in `budget`); `live_pass` (`adaptive-sampling`
//!   builds) forwards an adaptive `LivePassRequest` whole to one idle joined worker through
//!   the relay in `relay`;
//!   [`viewer`] sends
//!   `StreamEvent::CapabilityChanged` between requests, only on a connection that has made
//!   a stream request.
//! - Batch routing: [`Router`] keeps one queue for every viewer's preview batches, feeds each
//!   joined computer over one held connection and the own lane in process, and passes the
//!   finished pictures back ([`serve_batches`]).

mod batch;
mod budget;
mod forward;
#[cfg(test)]
mod forward_deadline_tests;
mod job;
mod lanes;
mod listener;
#[cfg(feature = "adaptive-sampling")]
mod live_pass;
mod liveness;
mod pattern_score;
mod ping;
mod registry;
#[cfg(test)]
mod registry_rule_tests;
#[cfg(feature = "adaptive-sampling")]
mod relay;
mod ri_range;
#[cfg(test)]
mod shared_steps_tests;
#[cfg(test)]
mod tests;
mod tilt;
mod viewer;

pub use batch::{CreditGrant, Router, serve_batches};
pub use job::{
    Coordinator, InteractivePin, JobConfig, LaneKey, OwnLaneSetup, OwnLaneSlot, OwnLaneState,
    RateBook, ViewerSession, job_bytes, lane_bytes, parked_bytes, serve_final_image, serve_render,
};
pub use lanes::{JobLanes, JoinedWorkerLane, LaneNeed, LaneTimeouts, OwnLane};
pub use listener::{
    WorkerListener, WorkerListenerConfig, spawn_worker_listener, spawn_worker_listener_with,
};
#[cfg(feature = "adaptive-sampling")]
pub use live_pass::serve_live_pass;
pub use pattern_score::serve_pattern_score;
#[cfg(test)]
pub use registry::test_fingerprint;
pub use registry::{
    Capacity, LivenessConfig, Registry, SlotState, Subscription, WorkerConn, WorkerEvent,
    WorkerHandle, WorkerInfo,
};
pub use ri_range::serve_ri_range;
pub use tilt::serve_tilt;
pub use viewer::{CapabilityWatch, is_idle_timeout, read_message_watching};

use pleochroma_net::messages::{Backend, RenderCapability};

/// The `WELCOME.render` a coordinator advertises to viewers.
///
/// Derived from its own lane's capability (`Some` iff `serve --render`) and the joined
/// workers' [`Capacity`] (`None` without a worker port):
///
/// - no own lane, no joined worker: `None` -- the GUI sees a library-only remote and
///   renders locally;
/// - own lane, no joined worker: the own lane's capability (`Cpu`/`Gpu`), so
///   `serve --render` looks exactly like the plain worker it replaces -- except `hdr`, which
///   follows the rule below like every other case;
/// - at least one joined worker: `Backend::Coordinator { workers, threads, gpus }`,
///   with `threads`/`gpus` summed over the own lane (if any) and every joined worker,
///   `max_pixels` the largest any lane accepts (a lane whose cap a request exceeds just
///   gets no share of it), and the own lane's cadence floor (else this build's
///   `MIN_CADENCE_FLOOR_MS`: the workers' reported floors are not consulted).
///
/// `hdr` follows `crate::assets::coordinator_advertises_hdr`: the coordinator
/// holds an asset cache (`holds_assets`) and some lane renders HDR. Without a cache the
/// coordinator refuses every HDR scene, so it must not advertise HDR even when its own lane
/// could trace one.
#[must_use]
pub fn viewer_render_capability(
    own: Option<&RenderCapability>,
    workers: Option<Capacity>,
    holds_assets: bool,
) -> Option<RenderCapability> {
    let workers = workers.filter(|c| c.workers > 0);
    let Some(workers) = workers else {
        return own.map(|own| RenderCapability {
            hdr: crate::assets::coordinator_advertises_hdr(
                Some(own),
                Capacity::default(),
                holds_assets,
            ),
            ..own.clone()
        });
    };
    let (own_threads, own_gpus) = match own.map(|o| &o.backend) {
        Some(Backend::Cpu { threads }) => (*threads, 0),
        Some(Backend::Gpu { .. }) => (0, 1),
        Some(Backend::Coordinator { threads, gpus, .. }) => (*threads, *gpus),
        None => (0, 0),
    };
    Some(RenderCapability {
        backend: Backend::Coordinator {
            workers: workers.workers,
            threads: workers.threads.saturating_add(own_threads),
            gpus: workers.gpus.saturating_add(own_gpus),
        },
        max_pixels: own.map_or(workers.max_pixels, |o| o.max_pixels.max(workers.max_pixels)),
        min_cadence_ms: own.map_or(crate::stream_emit::MIN_CADENCE_FLOOR_MS, |o| {
            o.min_cadence_ms
        }),
        // The rule lives in `crate::assets::policy`, next to the request-side one.
        hdr: crate::assets::coordinator_advertises_hdr(own, workers, holds_assets),
    })
}
