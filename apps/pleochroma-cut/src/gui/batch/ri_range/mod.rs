//! Background batch computation of the traced RI range of every design in the library
//! (the "Mine" designs first, then the catalog; ignored designs are left out).
//!
//! The range is `pleochroma_editor::ri_range::compute` over the design's resolved stone, stored
//! in the vault's `ri_ranges` table (`pleochroma_vault::model::ri_range::StoredRiRange`). It fills
//! the Material Reference window's list "Designs that work here"
//! (`gui::material_reference`). A design whose geometry cannot be used is skipped, and the
//! summary names the reason for every design that failed. The
//! editor's worker stores the range of the open design the same way, so the batch is only for
//! designs that were never opened since.
//!
//! The range depends on the design's own refractive index, so the batch needs the material the
//! design is shown in. It takes it as the previews and tilt curves do
//! (`gui::batch::catalogue_material`): the named material, else a built-in from a usable index.
//! The index pick traces rays with the database lock released. The batch skips a design
//! whose material cannot be resolved and whose index cannot select a built-in.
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
//! What becomes of a design that got no range is decided by `gui::batch::remote_peer`: a busy
//! coordinator is waited for and costs no design. A design the coordinator refuses, and one the
//! remote failed on, goes to the local lanes (`WorkQueue::return_to_local`); with `RemoteOnly`
//! a refused design counts failed, and a remote that keeps failing or is another build is given
//! up with its reason in the summary. Only the remote itself failing counts toward the backoff
//! (`gui::batch::remote_backoff`). "Lanes" in the dialog counts the busy local lanes plus the
//! designs on the remote, out of the local lanes plus the remote dispatchers.
//!
//! Split into [`engine`] (per-design resolve, trace and store, and the local lanes), [`remote`]
//! (the request and the round trip), [`remote_lane`] (the dispatchers)
//! and [`wiring`] (the `RiBatchModel` callbacks).

mod engine;
mod remote;
mod remote_lane;
mod wiring;

pub(in crate::gui) use wiring::setup;
