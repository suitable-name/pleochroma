//! Planning a Design Paths preview candidate: a path's design planned from the masts the run
//! solved it with (`ReplanBasis::Current`), which the browser's solid stand-in pictures and
//! the candidate drawing on the Solid tab both use.

use super::*;
use crate::{
    live_update::DirtySolver,
    preview::{PlannedFrame, build_planned_frame_with, view::plan_job},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::DesignSolveError;
use std::cell::Cell;

/// A solver that counts every call and answers with a stone unlike the candidate's, so a test
/// sees at once when a basis that should draw its current masts hides a solve.
struct RecordingSolver {
    calls: Cell<usize>,
    answer: Vec<SolvedTier>,
}

impl DirtySolver for RecordingSolver {
    fn solve(&self, _design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
        self.calls.set(self.calls.get() + 1);
        Ok(self.answer.clone())
    }

    fn resolve_dirty(
        &self,
        _design: &Design,
        _previous: &[SolvedTier],
        _dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        self.calls.set(self.calls.get() + 1);
        Ok(self.answer.clone())
    }
}

/// The path design of the test: a free design of the fixture solved with another tier angle, so
/// it differs from the open design the run started from.
fn path_design() -> Design {
    let mut design = free_design();
    design.tiers[1].angle_deg = 36.0;
    design
}

/// The job of a candidate plan for `design` with `basis`, at the pin camera and small raster.
fn candidate_job(design: &Arc<Design>, basis: ReplanBasis) -> PlanJob {
    plan_job(ReplanInputs {
        design: Arc::clone(design),
        generation: 7,
        basis,
        camera: PIN_CAMERA,
        size: SMALL,
        selected_tier: None,
        custom_materials: &[],
        view_mode: ViewMode::Solid,
        tint_preform: false,
        enlarged_panel: None,
        cut_steps: None,
    })
}

/// Everything a planned frame draws or hands on, compared field by field except the view serial
/// (stamped anew for every job).
fn assert_same_frame(a: &PlannedFrame, b: &PlannedFrame) {
    assert_eq!(a.preform_plane_count, b.preform_plane_count);
    assert_eq!(a.planes, b.planes);
    assert_eq!(a.tools, b.tools);
    assert_eq!(a.placements, b.placements);
    assert_eq!(a.style.flagged, b.style.flagged);
    assert_eq!(a.style.selected, b.style.selected);
    assert_eq!(a.style.preform_facets, b.style.preform_facets);
    assert_eq!(a.tables.labels, b.tables.labels);
    assert_eq!(a.tables.hover_text, b.tables.hover_text);
    assert_eq!(a.tables.facet_tier, b.tables.facet_tier);
    assert_eq!(a.tables.facet_concave_tier, b.tables.facet_concave_tier);
    assert_eq!(a.tables.facet_index_on_gear, b.tables.facet_index_on_gear);
    assert_eq!(a.tables.meet_marker_pairs, b.tables.meet_marker_pairs);
    assert_eq!(a.tables.tool_facet_block, b.tables.tool_facet_block);
    assert_eq!(a.tables.numbering(), b.tables.numbering());
    assert_eq!(a.solved, b.solved);
    assert_eq!(a.unsolvable_status, b.unsolvable_status);
    assert_eq!(a.held_over, b.held_over);
    assert_eq!(a.visible_tiers, b.visible_tiers);
    assert_eq!(
        (a.camera, a.size, a.view_mode, a.generation),
        (b.camera, b.size, b.view_mode, b.generation)
    );
}

/// A path design planned from the masts `solve()` gave (`ReplanBasis::Current`) draws the frame a
/// full solve of that same design draws, and that frame is the path's, not the open design's.
///
/// Fails when `plan_job` ignores the current masts or plans another design (the open design's
/// stone) instead of the candidate path.
#[test]
fn a_design_plans_from_masts_it_was_not_solved_with() {
    let open = Arc::new(free_design());
    let path = Arc::new(path_design());
    let masts = path.solve().expect("the path design solves");
    let solver = RecordingSolver {
        calls: Cell::new(0),
        answer: masts
            .iter()
            .map(|tier| SolvedTier {
                mast: tier.mast * 1.25,
                ..tier.clone()
            })
            .collect(),
    };
    let current = build_planned_frame_with(
        candidate_job(
            &path,
            ReplanBasis::Current {
                masts: masts.clone(),
            },
        ),
        false,
        &solver,
    );
    assert_eq!(
        solver.calls.get(),
        0,
        "current masts are drawn as they are, without a solve"
    );
    let full = build_planned_frame(candidate_job(&path, ReplanBasis::FullSolve));
    assert_eq!(
        current.solved.as_ref(),
        Some(&masts),
        "a current basis hands the masts of this design on unchanged"
    );
    assert_same_frame(&current, &full);
    let open_frame = build_planned_frame(candidate_job(&open, ReplanBasis::FullSolve));
    assert_ne!(
        current.planes, open_frame.planes,
        "the candidate path draws its own stone, not the open design's"
    );
}
