//! Background batch computation of the catalogue's tilt-performance curves.
//!
//! The curves are `pleochroma_vault::model::tilt_curves::TiltPerformanceCurves`. The batch
//! follows the same shape as `gui::batch::preview`: two-level progress, cooperative
//! cancellation, per-design panic isolation and a `RenderContext::export_active` viewport pause.
//!
//! It is kept separate because the unit of work differs: one design's whole four-axis sweep
//! here, against independently dispatched views in preview. The Slint dialog is also its own
//! component (`tilt_batch_dialog.slint`, modelled on `preview_batch_dialog.slint`). Both
//! batches share the local/remote dispatch in `gui::batch::batch_queue`. This module uses
//! `gui::batch::preview`'s `RI_MATCH_TOLERANCE` and `target_ri_for_design`, and
//! `gui::batch::material_choice`, rather than re-deriving them.
//!
//! A design's four-axis sweep is far heavier than a preview image, so remote distribution
//! matters more here. A design without a usable material or index is skipped.
//!
//! Lane distribution follows `gui::batch::batch_queue`'s shared `WorkQueue`, as in
//! `gui::batch::preview` (see its `LiveComputeTarget`, `RemoteOnly` and `Both` modes). The
//! queue's unit here is one whole design. A single sweep is itself threaded
//! (`evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded`), so the local lanes cap each
//! sweep at `available_parallelism / local_lane_count` threads (at least 1). Lanes times
//! inner threads never exceeds the cores; the lanes, not the inner threads, spread a
//! whole-catalogue run across the machine.
//!
//! The sweep honours a design's frosting: a frosted facet scatters light instead of
//! reflecting and refracting it specularly, so a frosted design's curves differ from its
//! polished ones. The batch resolves the frosted planes with its geometry
//! (`gui::batch::record_planes_with_frosting_for_batch`, as the preview batch does), the
//! local sweep uses the facet finishes they give, and a remote request carries the planes
//! in its scene so the worker sweeps the same stone. The stored fingerprint therefore names
//! the frosting (`frosting=`): setting or clearing it changes the curves.
//!
//! Cancellation wakes parked lanes. A local sweep checks again at the existing pose checkpoints
//! in `engine::sweep::compute_tilt_curves_locally_with`.
//! A `catch_unwind` wraps each per-design attempt on every lane, so one bad design counts
//! as `failed` instead of killing its lane. A design's tilt curves are all-or-nothing:
//! `TiltPerformanceCurves` needs all four axes to construct. A cancel observed mid-design
//! therefore abandons that design without saving anything; designs that finished stay saved. An
//! abandoned design is counted neither as computed nor as failed: the summary line names it
//! among the designs that were not reached, and the next run computes it.
//!
//! `TILT_CURVES` is a single blocking request/response (unlike `RENDER`'s progressive
//! `StreamEvent` stream). A remote dispatch blocks for the whole round trip, but
//! a Cancel or the request's one deadline shuts its socket down in any phase (connect, handshake,
//! send, reply: `gui::batch::remote_phases`), so `tilt_remote_title` can only show the design a
//! dispatcher started most recently, never a fraction of its sweep.
//!
//! Progress is a completed count (`tilt_design_index`), not a current index, because several
//! designs are worked on at once. `tilt_local_active` counts how many of the
//! `tilt_local_lane_total` local lanes have a design claimed; `tilt_remote_in_flight` counts the
//! designs on the coordinator, and `tilt_remote_title` names the one started most recently.
//!
//! The remote side runs `AppSettings::remote_batch_lanes` dispatchers at once
//! (`batch_queue::remote_lane_count`), all claiming from the same queue, so a fast remote
//! is never left waiting on one claim. A design stays all-or-nothing on the remote too: one
//! dispatcher sends the whole design in one request, so there is nothing to split. They share
//! one record of how the coordinator is doing, so five failures in all pause every one of them,
//! and one design tests the coordinator afterwards.
//!
//! Split into [`scan`] (which designs have no current curves), [`sizing`] (how many lanes and
//! threads a batch gets), [`engine`] (resolving, sweeping and saving one design, and the local
//! lane), [`remote_lane`] (the dispatchers, which run the loop of `gui::batch::remote_dispatch`)
//! and [`wiring`] (`spawn_tilt_batch`, the dialog and the callbacks).

mod engine;
mod remote_lane;
mod scan;
mod sizing;
mod wiring;

pub use engine::{HeldRow, SingleOutcome, compute_saved_design};
pub(in crate::gui) use wiring::end_single;
pub use wiring::{offer_regeneration, refresh_filtered_list, setup_tilt_batch_callbacks};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::test_records::{
        ASC_MAST, ASC_TEXT, ENTRY_ID, angle_table_planes, angle_table_record, assert_gem_geometry,
        gem_record, has_plane_at, record_with,
    };
    use pleochroma::geometry::GpuFacetPlane;
    use pleochroma_vault::{
        db::sqlite::Database,
        model::entry::FullDiagramRecord,
    };
    use std::{collections::BTreeSet, sync::Mutex};

    /// The tilt engine's own geometry step for `full`, plus the ids its batch
    /// context counted as angle-table fallbacks.
    fn tilt_planes(full: &FullDiagramRecord) -> (Option<Vec<GpuFacetPlane>>, BTreeSet<i64>) {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = engine::BatchContext::for_tests(&db, &angle_table_entries);
        let planes = engine::record_planes_with_frosting(&ctx, full)
            .ok()
            .map(|(resolved, _)| resolved.planes);
        let fallbacks = angle_table_entries
            .into_inner()
            .expect("the fallback set is never poisoned in a test");
        (planes, fallbacks)
    }

    /// A record whose only design file is a `.gem` is swept with the `.gem`'s
    /// real masts, not the angle table's, and is not counted as a fallback.
    #[test]
    fn tilt_batch_sweeps_a_gem_only_record_from_its_design_file() {
        let full = gem_record();
        let (planes, fallbacks) = tilt_planes(&full);
        let planes = planes.expect("the .gem yields planes");
        assert_gem_geometry(&planes);
        assert_ne!(planes, angle_table_planes(&full));
        assert!(fallbacks.is_empty());
        // The detail view resolves the same record to the same stone.
        assert_eq!(
            planes,
            crate::gui::editor::resolve_catalogue_planes(&full).planes
        );
    }

    /// A record whose `.asc` masts differ from its angle table is swept from the
    /// `.asc`.
    #[test]
    fn tilt_batch_prefers_the_asc_over_a_differing_angle_table() {
        let full = record_with("design.asc", ASC_TEXT.as_bytes().to_vec());
        let (planes, fallbacks) = tilt_planes(&full);
        let planes = planes.expect("the .asc yields planes");
        assert!(has_plane_at(&planes, f64::from(ASC_MAST)));
        assert_ne!(planes, angle_table_planes(&full));
        assert!(fallbacks.is_empty());
    }

    /// A record with no design file keeps the angle-table geometry the batch
    /// always swept, and is counted as a fallback.
    #[test]
    fn tilt_batch_sweeps_a_record_without_a_design_file_from_its_angle_table() {
        let full = angle_table_record();
        let (planes, fallbacks) = tilt_planes(&full);
        assert_eq!(planes, Some(angle_table_planes(&full)));
        assert_eq!(fallbacks, BTreeSet::from([ENTRY_ID]));
    }

    /// A corrupt `.gem` is not the designed stone (`GeometryFidelity::Approximate`): the sweep
    /// skips it, without panicking, and does not count it as an angle-table fallback (a
    /// measurement never runs on a placeholder).
    #[test]
    fn tilt_batch_skips_a_corrupt_gem_instead_of_sweeping_a_placeholder() {
        let full = record_with("broken.gem", vec![1, 2, 3]);
        let (planes, fallbacks) = tilt_planes(&full);
        assert_eq!(planes, None);
        assert!(fallbacks.is_empty());
    }
}
