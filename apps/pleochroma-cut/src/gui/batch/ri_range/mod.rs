//! Background batch computation of the traced RI range of every design in the library
//! (the "Mine" designs first, then the catalog; ignored designs are left out).
//!
//! The range is `pleochroma_editor::ri_range::compute` over the design's resolved stone, stored
//! in the vault's `ri_ranges` table (`pleochroma_vault::model::ri_range::StoredRiRange`). It fills
//! the Material Reference window's list "Designs that work here"
//! (`gui::material_reference`). A design whose geometry cannot be resolved counts as failed. The
//! editor's worker stores the range of the open design the same way, so the batch is only for
//! designs that were never opened since.
//!
//! The range depends on the design's own refractive index, so the batch needs the material the
//! design is shown in. It takes it as the previews and tilt curves do
//! (`gui::batch::catalogue_material`): the design file's material, else the index pick among the
//! built-ins. A catalog design that names no material and has no preview material yet therefore
//! gets the pick stored as its preview material (`diagram_previews.preview_material`); the pick
//! traces rays, which the batch does without holding the database lock.
//!
//! The batch follows `gui::batch::tilt`: a confirm step, progress with Cancel, a summary, a
//! `RenderContext::export_active_count` pause of the live viewport, and one `catch_unwind` per
//! design so a bad design counts as failed. It differs in three ways:
//!
//! - Resume and staleness are one rule. Every claimed design is resolved, its geometry hashed and
//!   its own index taken from its material; a stored row of the current `THRESHOLD_VERSION`, the
//!   same hash and the same index (`pleochroma_editor::ri_range::n0_key`) is skipped, any other
//!   row (an older version, an edited design, another material) is traced again. A cancelled run
//!   therefore continues where it stopped, with no list kept between runs. The rule is in one
//!   function that the local lanes and the remote dispatchers both resolve through.
//! - A design cancelled mid-trace stores nothing and counts as neither done nor failed.
//! - A range is about 350 poses of one design, so the unit sent to a worker is one design and a
//!   Cancel does not wait for the reply: it shuts the connection down and the worker stops.
//!
//! # Where it computes
//!
//! It computes on this computer and, when a remote worker is set up, on the worker too, as the
//! tilt batch does (`AppSettings::live_compute_target`, `gui::batch::batch_queue::LanePlan`):
//! local lanes and `AppSettings::remote_batch_lanes` remote dispatchers claim designs from one
//! `WorkQueue`. A dispatcher sends one `RI_RANGE` request per design
//! (`pleochroma_net::messages::ri_range`) and stores the reply through the same vault write as a
//! local range (`put_ri_range`, with the geometry hash, the index and `THRESHOLD_VERSION`).
//! Anything the remote falls short of (no connection, a refused handshake, an error reply, a
//! timeout; a build from before the request existed is refused at the handshake by the build-hash
//! check) returns the design to the local lanes (`WorkQueue::return_to_local`). Only the remote
//! itself failing counts toward the backoff that parks a failing remote
//! (`gui::batch::remote_backoff`); an error reply that refuses one design (a busy coordinator, a
//! refused scene, a panicked trace, other thresholds) does not. An old worker therefore never
//! breaks a batch. With `RemoteOnly` such a design counts failed instead. "Lanes" in the dialog counts the busy local lanes plus the
//! designs on the remote, out of the local lanes plus the remote dispatchers.
//!
//! Split into [`engine`] (per-design resolve, trace and store, and the local lanes), [`remote`]
//! (the request and the round trip), [`remote_lane`] (the dispatchers and their failure policy)
//! and [`wiring`] (the `RiBatchModel` callbacks).

mod engine;
mod remote;
mod remote_lane;
mod wiring;

pub(in crate::gui) use wiring::setup;
