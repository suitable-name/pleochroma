//! Coordinator tests.
//!
//! [`registry`] covers check-out, notifications and the `WELCOME` advertisement on loopback socket
//! pairs; [`e2e`] covers a real coordinator on ephemeral loopback ports with TLS, `join`,
//! enrollment tokens, liveness and shutdown. [`jobs`], [`pictures`], [`small_pictures`], [`hdr`]
//! and [`late`] run render requests through it; [`batches`] runs batch requests (with
//! [`batch_support`]) through its router. `live_pass` (`adaptive-sampling` builds) covers adaptive live
//! passes. [`viewers`] covers what viewers do to a running job (hang-up, cancel, a map that never
//! comes, bad or late contributions); [`faults`] covers a wrong `PONG` and a job that fits one lane
//! only; [`relayed_replies`] covers the replies of a joined worker to forwarded tilt, RI range and
//! pattern score requests; `viewer_write_bound` (`adaptive-sampling` builds) covers the write bound of a viewer a
//! relayed reply goes to.
//!
//! [`fixtures`] makes a coordinator that owns its folder and shuts down with the test, [`support`]
//! is the test viewer (events in order, under a deadline) and the real `join` workers, and
//! [`fake_workers`] the scripted workers (dying, gated, confused, or serving a real picture).
//! [`corrupt_chunks`] covers replies of a worker that must never be merged, [`split_requests`] a
//! request above the sample bound of one request, and `module_docs` this list. `lost_light`
//! covers that the light joined workers lose to failed boundary solves reaches the viewer.

mod batch_support;
mod batches;
mod corrupt_chunks;
mod e2e;
mod fake_workers;
mod faults;
mod fixtures;
mod hdr;
mod jobs;
mod late;
#[cfg(feature = "adaptive-sampling")]
mod live_pass;
mod lost_light;
mod module_docs;
mod pictures;
mod registry;
mod relayed_replies;
mod small_pictures;
mod split_requests;
mod support;
#[cfg(feature = "adaptive-sampling")]
mod viewer_write_bound;
mod viewers;
