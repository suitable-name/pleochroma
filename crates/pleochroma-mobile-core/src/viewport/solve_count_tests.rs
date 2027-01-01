//! How many solves the raster worker's jobs cost, counted through the solver seam
//! ([`RasterWorker::with_solver`]): one slow edit costs one, a redraw or a tier click none.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, DesignSolveError, PreformSpec, ScheduleMeta};
use pleochroma_solid::live_update::DirtySolver;

use super::{
    JobInputs, ViewportState,
    frame::{RasterFrame, RasterJob, RasterWorker},
};

/// A solver that counts the solves the planner asks for and answers them for real.
#[derive(Default)]
struct CountingSolver {
    solves: AtomicU32,
}

impl CountingSolver {
    fn solves(&self) -> u32 {
        self.solves.load(Ordering::Relaxed)
    }
}

impl DirtySolver for CountingSolver {
    fn solve(&self, design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
        self.solves.fetch_add(1, Ordering::Relaxed);
        design.solve()
    }

    fn resolve_dirty(
        &self,
        design: &Design,
        previous: &[SolvedTier],
        dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        self.solves.fetch_add(1, Ordering::Relaxed);
        design.resolve_dirty(previous, dirty)
    }
}

fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// One anchored tier and one free tier: planning it needs a real solve.
fn free_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::ScaleReference(0.6)),
            tier("C2", 40.0, MeetConstraint::MeetExisting),
        ],
    )
}

fn inputs(design: &Arc<Design>, solved: Option<Vec<SolvedTier>>, tier: Option<usize>) -> JobInputs {
    JobInputs {
        design: Arc::clone(design),
        generation: 1,
        solved,
        selected_tier: tier,
        multi_selected: BTreeSet::new(),
        high_contrast: false,
    }
}

/// One slow edit is one solve; the redraws after it (an orbit, a resize) and a tier click on
/// the same design (its masts come back with the frame) ask the solver for nothing more.
///
/// Fails when a reproject plans again (the count rises on the orbit), or when a tier click
/// plans from no masts (the count rises on the click).
#[test]
fn one_slow_edit_is_one_solve_and_a_redraw_or_a_tier_click_is_none() {
    let design = Arc::new(free_design());
    let solver = Arc::new(CountingSolver::default());
    let mut worker = RasterWorker::with_solver(solver.clone());
    let mut viewport = ViewportState::default();
    viewport.set_view(320.0, 200.0, 1.0, false);
    let mut frames: Vec<RasterFrame> = Vec::new();
    let run = |worker: &mut RasterWorker, frames: &mut Vec<RasterFrame>, job: RasterJob| {
        worker.run(&job, &|| true, &mut |frame| frames.push(frame));
    };

    // The edit: no masts of its own, so the worker solves once.
    run(
        &mut worker,
        &mut frames,
        viewport.job(1, inputs(&design, None, None)),
    );
    assert_eq!(solver.solves(), 1, "the edit's own solve");

    // An orbit and a resize are redraws.
    viewport.orbit(10.0, 5.0);
    run(
        &mut worker,
        &mut frames,
        viewport.job(2, inputs(&design, None, None)),
    );
    viewport.set_view(400.0, 240.0, 1.0, false);
    run(
        &mut worker,
        &mut frames,
        viewport.job(3, inputs(&design, None, None)),
    );
    assert_eq!(solver.solves(), 1, "a redraw solves nothing");

    // A tier click replans the same design; the app hands the masts of the edit back.
    let masts = frames
        .first()
        .and_then(|frame| frame.masts.clone())
        .expect("the edit's frame carries its masts");
    run(
        &mut worker,
        &mut frames,
        viewport.job(4, inputs(&design, Some(masts), Some(1))),
    );
    assert_eq!(solver.solves(), 1, "a tier click solves nothing");
    assert_eq!(frames.len(), 4, "every job drew a frame");
}
