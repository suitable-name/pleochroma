//! Tests of the branch diagnosis of refused candidates.

use super::*;
use crate::meet_preservation::{BranchDiagnosis, PreservationPolicy, PreservationViolation};
use pleochroma::geometry::meet_solver::SolveControl;

fn diagnose(baseline: &MeetPreservationBaseline, candidate: &Design) -> BranchDiagnosis {
    baseline.diagnose_refusal(candidate, &SolveControl::default())
}

/// Half the width of the box of [`capped_box`], in x and in z; its half height is [`BOX_HEIGHT`].
const BOX_WIDTH: f64 = 1.0;

/// The box's half height, in y.
const BOX_HEIGHT: f64 = 0.6;

/// The mast at which a 45 degree facet at azimuth 45 degrees only touches the corner
/// `(1, 0.6, 1)` of the box: the highest of the box's corner levels along its normal
/// `(0.5, 1 / sqrt 2, 0.5)`.
fn first_touch_level() -> f64 {
    std::f64::consts::FRAC_1_SQRT_2.mul_add(BOX_HEIGHT, BOX_WIDTH)
}

/// The next corner level down, the one the solver's rank-1 rule gives that facet: it passes
/// through the corner `(1, -0.6, 1)` and so cuts the top corner off.
fn rank_one_level() -> f64 {
    std::f64::consts::FRAC_1_SQRT_2.mul_add(-BOX_HEIGHT, BOX_WIDTH)
}

/// A box capped by four walls, a table and a culet, with a fourth facet (tier 3) that
/// touches the top corner `(1, 0.6, 1)` and carries `constraint`.
///
/// With the facet pinned at [`first_touch_level`] it is a tangent plane through the corner:
/// the corner is a four-plane meet and the stone is the box. With the facet derived from the
/// meet (`MeetExisting`), the solver picks [`rank_one_level`] instead.
fn capped_box(constraint: MeetConstraint) -> Design {
    let tier = |name: &str, angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint| {
        ConstraintTier {
            name: name.to_owned(),
            angle_deg,
            indices,
            constraint,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    };
    let tiers = vec![
        tier(
            "Wall",
            90.0,
            vec![0.0, 24.0, 48.0, 72.0],
            MeetConstraint::ScaleReference(BOX_WIDTH),
        ),
        tier(
            "Table",
            0.0,
            Vec::new(),
            MeetConstraint::ScaleReference(BOX_HEIGHT),
        ),
        tier(
            "Culet",
            -0.0,
            Vec::new(),
            MeetConstraint::ScaleReference(BOX_HEIGHT),
        ),
        tier("Corner", 45.0, vec![12.0], constraint),
    ];
    Design::new(
        PreformSpec::block(4.0, 4.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    )
}

#[test]
fn a_split_apex_with_nothing_derived_is_infeasible() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("original network");
    let mut damaged = design;
    damaged.tiers[0].angle_deg += 1.0;
    assert!(
        matches!(
            diagnose(&baseline, &damaged),
            BranchDiagnosis::Infeasible { .. }
        ),
        "a split four-plane apex cannot be repaired by any mast"
    );
}

/// The one `BranchMismatch` test is not `#[ignore]`d, it runs.
/// A derived tier that the solver cut to another vertex than the original passes through
/// is a branch mismatch (this test runs; it is not ignored), and pinning it at its ideal mast reproduces the original network.
///
/// The original is the box with its fourth facet tangent at the top corner `(1, 0.6, 1)`.
/// Deriving that facet from the meet makes the solver take the second-highest corner level
/// (the rank-1 level, as in the solver's own `selects_the_rank1_vertex_level_against_a_capped_box`),
/// which passes through the corner `(1, -0.6, 1)` and cuts the top corner off: the original
/// four-plane meet separates. The ideal mast rebuilds that corner from the three planes of
/// the other tiers, which is the first-touch level again.
#[test]
fn a_derived_tier_that_picked_another_vertex_is_a_branch_mismatch() {
    let design = capped_box(MeetConstraint::ScaleReference(first_touch_level()));
    let baseline = MeetPreservationBaseline::capture(&design).expect("original network");
    let mut candidate = design;
    candidate.tiers[3].constraint = MeetConstraint::MeetExisting;
    let solved = candidate.solve().expect("the derived design solves");
    assert!(
        (solved[3].mast - rank_one_level()).abs() < 1e-6,
        "premise: the solver's own pick for the derived facet is the rank-1 level, got {}",
        solved[3].mast
    );
    assert!(
        matches!(
            baseline.validate_geometry(
                &candidate,
                PreservationPolicy::CENSUS,
                &SolveControl::default(),
                false
            ),
            Err(PreservationViolation::DetachedJunction(_))
        ),
        "premise: the picked vertex cuts the original corner off"
    );
    match diagnose(&baseline, &candidate) {
        BranchDiagnosis::BranchMismatch {
            tiers,
            ideal_spread,
        } => {
            assert_eq!(tiers, vec![3]);
            assert!(ideal_spread < 1e-5, "{ideal_spread}");
        }
        other => panic!("expected a branch mismatch, got {other:?}"),
    }
}

#[test]
fn a_candidate_with_other_surfaces_is_unresolved() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("original network");
    let mut other = design;
    other.tiers[0].indices = vec![0.0, 24.0];
    assert!(matches!(
        diagnose(&baseline, &other),
        BranchDiagnosis::Unresolved { .. }
    ));
}

#[test]
fn a_candidate_the_gate_would_accept_has_nothing_to_diagnose() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("original network");
    assert!(matches!(
        diagnose(&baseline, &design),
        BranchDiagnosis::Unresolved { .. }
    ));
}

#[test]
fn a_cancelled_diagnosis_is_unresolved() {
    let design = octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("original network");
    let flag = std::sync::atomic::AtomicBool::new(true);
    let control = SolveControl::with_cancel(&flag);
    assert!(matches!(
        baseline.diagnose_refusal(&design, &control),
        BranchDiagnosis::Unresolved { .. }
    ));
}
