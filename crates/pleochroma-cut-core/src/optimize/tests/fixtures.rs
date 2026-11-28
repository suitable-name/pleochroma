//! Shared test fixtures for [`super`]'s topic modules: a real, small,
//! genuinely meet-derived design ("RBC-445") used across the free-tier,
//! candidate, search and optimize-outcome test suites.

use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    optimize::{AngleChange, ObjectiveComponents, ObjectiveWeights, OptimizeOutcome},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// "RBC-445" (PC 13.156), 12 tiers, with real prose `G` instructions ("G TCP"/"G PCP")
/// and named references that partially resolve. The text lives in one data file that the
/// `candidate_eval` bench reads too. Small enough for repeated search tests; the 103-tier
/// CrackOtto-Step file is reserved for the cost probe.
pub(super) const RBC_445: &str = include_str!("../../../tests/data/optimize_rbc_445.asc");

/// Builds a real [`Design`] with meet-derived structure from a raw `.asc` text. Every tier
/// keeps its file's own [`MeetConstraint`] (`MeetExisting`/`MeetNamed`), except that each
/// crown, pavilion and girdle block present gets exactly one bootstrapped
/// [`MeetConstraint::ScaleReference`], using that block's first tier's recorded mast when
/// the file gives no anchor ([`Design::from_asc_schedule_with_meets`]). Without one,
/// [`Design::solve`] could not produce a mast for the block.
pub(super) fn design_with_real_meet_structure(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("fixture must parse");
    Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}

/// The standard round brilliant in a rough deep enough that the preform never touches it.
///
/// Shared by every test module of the optimizer that needs a small, fully authored stone,
/// whether it sits under `tests` or beside the code it tests.
pub(in crate::optimize) fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The weights of a yield-only objective: the three optical weights are zero, so a score is
/// pure geometry and the fast score a search accepts on equals the full score its result is
/// gated on.
pub(in crate::optimize) fn yield_only_weights() -> ObjectiveWeights {
    ObjectiveWeights {
        windowing: 0.0,
        extinction: 0.0,
        tilt_brilliance: 0.0,
        yield_weight: 1.0,
        ..ObjectiveWeights::default()
    }
}

/// An outcome that proposes `changes` and carries no provenance: not certified against any
/// network, so applying it must be refused.
pub(in crate::optimize) fn uncertified_outcome(
    evaluations: usize,
    changes: Vec<AngleChange>,
) -> OptimizeOutcome {
    OptimizeOutcome {
        provenance: None,
        before: ObjectiveComponents {
            windowing_pct: 10.0,
            extinction_pct: 10.0,
            tilt_brilliance_pct: 80.0,
        },
        before_score: 10.0,
        before_yield_loss_pct: 0.0,
        after: ObjectiveComponents {
            windowing_pct: 5.0,
            extinction_pct: 10.0,
            tilt_brilliance_pct: 80.0,
        },
        after_score: 5.0,
        after_yield_loss_pct: 0.0,
        evaluations,
        changes,
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    }
}

/// The bits of the three figures of `components`, for a comparison that must be exact.
pub(in crate::optimize) fn component_bits(components: &ObjectiveComponents) -> [u32; 3] {
    [
        components.windowing_pct.to_bits(),
        components.extinction_pct.to_bits(),
        components.tilt_brilliance_pct.to_bits(),
    ]
}

/// The pinned `ScaleReference` mast of tier `index` of `design`.
///
/// # Panics
/// When the tier is not a `ScaleReference` tier.
pub(in crate::optimize) fn pinned_mast(design: &Design, index: usize) -> f64 {
    let MeetConstraint::ScaleReference(mast) = design.tiers[index].constraint else {
        panic!("tier {index} must be a ScaleReference tier");
    };
    mast
}

/// [`design_with_real_meet_structure`] applied to [`RBC_445`] -- the small
/// meet-derived fixture most of this module's tests exercise.
pub(in crate::optimize) fn rbc_445() -> Design {
    design_with_real_meet_structure(RBC_445)
}

/// [`RBC_445`] imported the way a catalogue file is: every tier a `ScaleReference`
/// at the file's own mast, nothing meet-derived -- the design the optimizer finds
/// nothing free in unless it is asked to vary anchored tiers.
pub(super) fn imported_rbc() -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(RBC_445).expect("fixture must parse");
    Design::from_asc_schedule(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}
