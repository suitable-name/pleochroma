//! Shared test fixtures for [`super`]'s topic modules: a real, small,
//! genuinely meet-derived design ("RBC-445") used across the free-tier,
//! candidate, search and optimize-outcome test suites.

use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    optimize::{
        AngleChange, FaceUpTone, MastChange, ObjectiveComponents, ObjectiveWeights,
        OptimizeCandidate, OptimizeOutcome,
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_vault::test_designs::{self, TestDesign};

/// "RBC-445" (PC 13.156), 12 tiers, with real prose `G` instructions ("G TCP"/"G PCP")
/// and named references that partially resolve. The text comes from the design library
/// (`pleochroma_vault::test_designs`), as it does for the `candidate_eval` bench; `None`
/// when the library or the design is missing. A test then still runs on its stand-in
/// ([`super::stand_ins`]). Small enough for repeated search tests; the 103-tier
/// CrackOtto-Step file is reserved for the cost probe.
pub(super) fn rbc_445_text() -> Option<String> {
    test_designs::asc(TestDesign::Rbc445)
}

/// The one shared helper that builds a real [`Design`] with meet-derived structure from a raw
/// `.asc` text (`crate::design::tests::fixtures`), under the name this module's tests use.
pub(super) use crate::design::tests::fixtures::design_with_real_meet_structure;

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

/// A hand-built ranked alternative that carries no provenance and no preservation baseline:
/// not certified against any network, so applying it must be refused. It changes `changes` and
/// `mast_changes`, measures `after` and scores `score`; its yield loss is zero and it has no
/// tone and no look.
pub(in crate::optimize) fn uncertified_candidate(
    changes: Vec<AngleChange>,
    mast_changes: Vec<MastChange>,
    after: ObjectiveComponents,
    score: f32,
) -> OptimizeCandidate {
    OptimizeCandidate {
        provenance: None,
        preservation_baseline: None,
        changes,
        mast_changes,
        after,
        score,
        yield_loss_pct: 0.0,
        tone: None,
        look: None,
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

/// The bits of the three figures of `tone`, for a comparison that must be exact.
pub(in crate::optimize) fn tone_bits(tone: &FaceUpTone) -> [u32; 3] {
    [
        tone.l_star.to_bits(),
        tone.chroma.to_bits(),
        tone.mean_path_units.to_bits(),
    ]
}

/// Every value of `columns` as its bits, for a comparison that must be exact.
pub(in crate::optimize) fn column_bits(columns: &[Vec<f64>]) -> Vec<Vec<u64>> {
    columns
        .iter()
        .map(|column| column.iter().copied().map(f64::to_bits).collect())
        .collect()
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

/// [`design_with_real_meet_structure`] applied to RBC-445 -- the small meet-derived fixture
/// most of this module's tests exercise. `None` without the design.
pub(in crate::optimize) fn rbc_445() -> Option<Design> {
    let text = rbc_445_text()?;
    Some(design_with_real_meet_structure("RBC-445", &text))
}

/// RBC-445 imported the way a catalogue file is: every tier a `ScaleReference`
/// at the file's own mast, nothing meet-derived -- the design the optimizer finds
/// nothing free in unless it is asked to vary anchored tiers. `None` without the design.
pub(super) fn imported_rbc() -> Option<Design> {
    let text = rbc_445_text()?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");
    Some(Design::from_asc_schedule(
        PreformSpec::block(2.0, 1.0, 2.0),
        &schedule,
    ))
}
