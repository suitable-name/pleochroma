//! The preparation of the steps on a worker thread: the library's materials, the solve and the
//! plan. Nothing here touches the window.

use super::{gate::Again, picture::StepStone};
use crate::gui::{
    batch::stored_materials::StoredMaterials, optics::crystal_optics::stored_default_orientation_of,
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{CrystalOrientation, Design};
use pleochroma_editor::{
    cutting_mode::{CuttingPlan, PlanRefusal, build_plan_with_default},
    solve_policy::solve_cancellably,
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// What the worker that solves hands over.
pub(super) struct Prepared {
    pub(super) plan: CuttingPlan,
    pub(super) stone: StepStone,
}

/// Why there are no steps, and whether the same design is worth another try.
#[derive(Debug)]
pub(super) struct PrepareFailure {
    pub(super) sentence: String,
    pub(super) again: Again,
}

/// Reads what the steps need from the library, then solves `design` and builds them.
///
/// The library's custom materials let a custom material's own default axis show on the first
/// step (the cutting sheet resolves it the same way), and the material's stored default rides
/// along, so a default of tilt 0 shows too.
pub(super) fn prepare_from_library(
    db: &Mutex<Database>,
    design: &Design,
    cancel: &AtomicBool,
) -> Result<Prepared, PrepareFailure> {
    // An unreadable custom-material list or stored default blocks the steps instead of preparing
    // them without it.
    let custom =
        StoredMaterials::read(db).map_err(|error| unreadable_materials(&format!("{error:#}")))?;
    let stored_default = stored_default_orientation_of(db, design)
        .map_err(|error| unreadable_materials(&format!("{error:#}")))?;
    prepare_with_default(design, custom.materials(), stored_default, cancel)
}

/// The failure of a library read that did not work: another try may read it.
pub(super) fn unreadable_materials(error: &str) -> PrepareFailure {
    PrepareFailure {
        sentence: format!("{error}."),
        again: Again::Later,
    }
}

/// Solves `design` and builds its steps and what their pictures are drawn from. Runs on a
/// worker: the solve is the slow part. `custom` is the library's custom materials and
/// `stored_default` the stored default orientation of the design's material, both as for the
/// cutting sheet. `cancel` ends the solve.
pub(super) fn prepare_with_default(
    design: &Design,
    custom: &[GemMaterial],
    stored_default: Option<CrystalOrientation>,
    cancel: &AtomicBool,
) -> Result<Prepared, PrepareFailure> {
    // A solve of nothing fails with a text of its own.
    if design.tiers.is_empty() && design.concave_tiers.is_empty() {
        return Err(refused(&PlanRefusal::NoTiers));
    }
    let solved = solve_cancellably(design, cancel).map_err(|err| PrepareFailure {
        sentence: format!(
            "This design does not solve yet ({err}). Fix the problem shown in the status bar first."
        ),
        again: if cancel.load(Ordering::Relaxed) {
            Again::Later
        } else {
            Again::WhenTheDesignChanges
        },
    })?;
    steps_and_stone(design, solved, custom, stored_default, cancel)
}

/// What follows the solve: the plan and the stone of `design` from its masts `solved`.
pub(super) fn steps_and_stone(
    design: &Design,
    solved: Vec<SolvedTier>,
    custom: &[GemMaterial],
    stored_default: Option<CrystalOrientation>,
    cancel: &AtomicBool,
) -> Result<Prepared, PrepareFailure> {
    if cancel.load(Ordering::Relaxed) {
        return Err(PrepareFailure {
            sentence: "The preparation was stopped.".to_owned(),
            again: Again::Later,
        });
    }
    let plan = build_plan_with_default(design, &solved, custom, stored_default)
        .map_err(|refusal| refused(&refusal))?;
    Ok(Prepared {
        plan,
        stone: StepStone::new(Arc::new(design.clone()), solved, custom),
    })
}

/// A refused plan ends the same way until the design changes.
fn refused(refusal: &PlanRefusal) -> PrepareFailure {
    PrepareFailure {
        sentence: refusal.sentence(),
        again: Again::WhenTheDesignChanges,
    }
}

/// [`prepare_with_default`] for a test: no stored default, never cancelled.
#[cfg(test)]
pub(super) fn prepare(design: &Design, custom: &[GemMaterial]) -> Result<CuttingPlan, String> {
    prepare_with_default(design, custom, None, &AtomicBool::new(false))
        .map(|prepared| prepared.plan)
        .map_err(|failure| failure.sentence)
}
