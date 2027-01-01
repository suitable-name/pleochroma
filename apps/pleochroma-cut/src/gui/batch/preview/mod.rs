//! Generates the two preview images (front and top) of library designs in the background.
//!
//! [`scan`] lists the designs whose pictures are missing or outdated. [`wiring`] opens the
//! question, starts a batch and shows how it ended. [`launch`] decides the lanes before the first
//! picture.
//! [`engine`] resolves, draws and saves on this computer; [`remote_lane`] sends pictures to the
//! coordinator. [`offer_quality`] counts an open question again after a quality change,
//! [`import_choice`] remembers the answer given after an import, [`quality_controls`] wires the
//! picture settings and [`thumbnail_backdrop`] applies the backdrop the pictures are drawn on.
//!
//! The unit of work is one view of one design ([`engine::PreviewItem`]): one view can fail while the
//! other is stored. All lanes claim from one [`WorkQueue`](super::batch_queue::WorkQueue), whose
//! module says who may take what. The local lanes, the producers of the stream and the batched
//! remote mode claim whole designs and resolve each once. The single-picture remote mode claims one
//! view at a time and resolves the design for it.
//!
//! There are two local pipelines (`engine::pipeline_for`). Stream draws the path-traced batches of a
//! build with the `gpu` feature: a few producers prepare views, one graphics card stream traces
//! them, a pool encodes them. Lanes draw everything else, one design per lane.
//!
//! `LiveComputeTarget` is read when a batch starts and gives the
//! [`LanePlan`](super::batch_queue::LanePlan); a solid batch and a Ray-Traced draft run on this
//! computer only. Under `RemoteOnly` nothing is ever drawn here instead.
//!
//! Cancel stops the claims and the picture being traced. A view that was cut off is neither made
//! nor failed; its design counts as not reached. What is stored stays stored.
//!
//! A panic while a design is resolved, drawn or saved fails this design or view only. The batch
//! is owned by the window and posts its final summary while the window remains open.
//! For as long as it runs, the batch holds one claim in `RenderContext::export_active_count`,
//! which pauses the live view.
//!
//! Progress is the number of finished designs (`preview_design_index` of `preview_design_total`),
//! because lanes work on several designs at once. `preview_local_active` of
//! `preview_local_lane_total` says how many threads of this computer draw; while
//! `preview_stream_mode` is on it is the card's pictures in flight, with
//! `preview_gpu_busy_percent`. `preview_remote_in_flight` counts the pictures on the remote, and
//! `preview_remote_title` names the one started last.

mod engine;
#[cfg(test)]
mod frosting_tests;
mod import_choice;
mod launch;
mod offer_quality;
mod quality_controls;
mod remote_lane;
mod scan;
mod thumbnail_backdrop;
mod wiring;

pub use engine::{RI_MATCH_TOLERANCE, target_ri_for_design};
pub use import_choice::offer_import_previews;
pub(in crate::gui) use import_choice::setup_import_choice;
pub(in crate::gui) use thumbnail_backdrop::{apply_thumbnail_backdrop, redraw_on_new_backdrop};
pub use wiring::{offer_regeneration, setup_preview_batch_callbacks};

#[cfg(test)]
mod tests {
    use super::engine::{BatchContext, record_planes_with_frosting};
    use crate::gui::batch::test_records::{
        ASC_MAST, ASC_TEXT, ENTRY_ID, angle_table_planes, angle_table_record, assert_gem_geometry,
        gem_record, has_plane_at, record_with,
    };
    use pleochroma::geometry::GpuFacetPlane;
    use pleochroma_vault::{db::sqlite::Database, model::entry::FullDiagramRecord};
    use std::{
        collections::BTreeSet,
        sync::Mutex,
    };

    /// The preview engine's own geometry step for `full`, plus the ids its batch
    /// context counted as angle-table fallbacks.
    fn preview_planes(full: &FullDiagramRecord) -> (Option<Vec<GpuFacetPlane>>, BTreeSet<i64>) {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext::for_tests(&db, &angle_table_entries);
        let planes = record_planes_with_frosting(&ctx, full)
            .ok()
            .map(|(resolved, _)| resolved.planes);
        let fallbacks = angle_table_entries
            .into_inner()
            .expect("the fallback set is never poisoned in a test");
        (planes, fallbacks)
    }

    /// A record whose only design file is a `.gem` renders the `.gem`'s real
    /// masts, not the angle table's, and is not counted as a fallback.
    #[test]
    fn preview_batch_renders_a_gem_only_record_from_its_design_file() {
        let full = gem_record();
        let (planes, fallbacks) = preview_planes(&full);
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

    /// A record whose `.asc` masts differ from its angle table renders the `.asc`.
    #[test]
    fn preview_batch_prefers_the_asc_over_a_differing_angle_table() {
        let full = record_with("design.asc", ASC_TEXT.as_bytes().to_vec());
        let (planes, fallbacks) = preview_planes(&full);
        let planes = planes.expect("the .asc yields planes");
        assert!(has_plane_at(&planes, f64::from(ASC_MAST)));
        assert_ne!(planes, angle_table_planes(&full));
        assert!(fallbacks.is_empty());
    }

    /// A record with no design file keeps the angle-table geometry the batch
    /// always rendered, and is counted as a fallback.
    #[test]
    fn preview_batch_renders_a_record_without_a_design_file_from_its_angle_table() {
        let full = angle_table_record();
        let (planes, fallbacks) = preview_planes(&full);
        assert_eq!(planes, Some(angle_table_planes(&full)));
        assert_eq!(fallbacks, BTreeSet::from([ENTRY_ID]));
    }

    /// A design with concave tiers is rendered with its tools (the batch hands them to the
    /// job); a planar design hands none.
    #[test]
    fn preview_batch_resolves_the_tools_of_a_concave_design() {
        let concave = pleochroma_cut_core::Design::concave_fixture();
        let text = pleochroma_cut_core::native::design_to_string(
            &concave,
            None,
            &pleochroma_cut_core::native::DesignExtras::default(),
        )
        .expect("the fixture serializes");
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext::for_tests(&db, &angle_table_entries);
        let tools_of = |full: &FullDiagramRecord| {
            record_planes_with_frosting(&ctx, full)
                .ok()
                .map(|(resolved, _)| resolved.render_tools)
        };
        let carved = tools_of(&record_with("fixture.psdd", text.into_bytes()))
            .expect("the fixture yields planes");
        assert_eq!(carved.len(), concave.concave_placement_count());
        assert_eq!(tools_of(&gem_record()), Some(Vec::new()));
    }

    /// A corrupt `.gem` is not the designed stone (`GeometryFidelity::Approximate`): the batch
    /// skips it, without panicking, and does not count it as an angle-table fallback.
    #[test]
    fn preview_batch_skips_a_corrupt_gem_instead_of_drawing_a_placeholder() {
        let full = record_with("broken.gem", vec![1, 2, 3]);
        let (planes, fallbacks) = preview_planes(&full);
        assert_eq!(planes, None);
        assert!(fallbacks.is_empty());
    }
}
