//! The fixtures cutting mode's tests share: the standard round brilliant and the plan of a
//! design's solved masts.

use super::{CuttingPlan, build_plan};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

/// The standard round brilliant: the template's schedule on a block preform.
pub(super) fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The cutting plan of `design` from its solved flat tiers.
pub(super) fn plan_of(design: &Design) -> CuttingPlan {
    let solved = design.solve().expect("every flat tier solves");
    build_plan(design, &solved, &[]).expect("a design with tiers has a plan")
}
