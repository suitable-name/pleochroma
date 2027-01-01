//! The strategy, mast and report text of every solve origin, on solids worked out by hand.
//!
//! Gear 4: index 0 faces `+x`, 1 faces `+z`, 2 `-x`, 3 `-z`, 0.5 the `+x+z` diagonal.

use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

use super::{super::solve_meet_points_with_facts, *};
use crate::geometry::meet_solver::{
    MeetConstraint, MeetPick, MeetPickPlane, MeetTierInput, NamedFallback,
};

/// `0.6 / sqrt(2)`: the height share of a 45 degree normal on the box of half-height 0.6.
const C: f64 = 0.6 * FRAC_1_SQRT_2;

fn tier(angle_deg: f64, indices: &[f64], constraint: MeetConstraint, name: &str) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: (!name.is_empty())
            .then(|| name.to_owned())
            .into_iter()
            .collect(),
        pick: None,
    }
}

fn fixed(angle_deg: f64, indices: &[f64], mast: f64, name: &str) -> MeetTierInput {
    tier(
        angle_deg,
        indices,
        MeetConstraint::ScaleReference(mast),
        name,
    )
}

fn named(angle_deg: f64, refs: &[&str], name: &str) -> MeetTierInput {
    let refs = refs.iter().map(|&r| r.to_owned()).collect();
    tier(angle_deg, &[0.5], MeetConstraint::MeetNamed(refs), name)
}

/// The box `[-1,1] x [-0.6,0.6] x [-1,1]` of three anchored tiers.
fn capped_box() -> Vec<MeetTierInput> {
    vec![
        fixed(90.0, &[0.0, 1.0, 2.0, 3.0], 1.0, "girdle"),
        fixed(0.0, &[], 0.6, "table"),
        fixed(-0.0, &[], 0.6, "culet"),
    ]
}

fn boxed(extra: MeetTierInput) -> Vec<MeetTierInput> {
    let mut tiers = capped_box();
    tiers.push(extra);
    tiers
}

fn solve(tiers: &[MeetTierInput]) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>) {
    solve_meet_points_with_facts(4, tiers, &SolveControl::default()).expect("small design")
}

#[track_caller]
fn assert_tier(solved: &SolvedTier, strategy: SolveStrategy, mast: f64, detail: &str) {
    assert_eq!(solved.strategy, strategy, "{}", solved.detail);
    assert!(
        (solved.mast - mast).abs() < 1e-9,
        "mast {} vs {mast}",
        solved.mast
    );
    assert_eq!(solved.detail, detail);
}

const RANK_ONE: &str = "constructive vertex incidence (file-order pipeline, rank-1 prior), then \
                        level 1 of 3 after 1 refinement sweep(s) (converged)";

/// An anchor stays bare, the unnamed facet takes the second corner level of the box.
/// Fails when the two origin labels are swapped or a fallback is shown without a request.
#[test]
fn an_anchor_and_a_rank_one_tier_report_their_own_rule() {
    let tiers = boxed(tier(45.0, &[0.5], MeetConstraint::MeetExisting, ""));
    let (solved, _) = solve(&tiers);
    assert_eq!(solved[1], SolvedTier::given(0.6));
    assert_tier(
        &solved[3],
        SolveStrategy::DependencyOrder,
        1.0 - C,
        RANK_ONE,
    );
}

/// A forced level is the first-touch corner and says so. Fails when the override note
/// is lost or the level number is reported one-based.
#[test]
fn a_repair_override_is_named_in_the_detail() {
    let tiers = boxed(tier(45.0, &[0.5], MeetConstraint::MeetExisting, ""));
    let context = SolveContext::new(4, &tiers);
    let control = SolveControl::default();
    let run = context
        .run_pipeline(&BTreeMap::from([(3, 0)]), &BTreeMap::new(), &control)
        .expect("forced level");
    let (solved, _) = context.finish(&run, &control).expect("report");
    assert_tier(
        &solved[3],
        SolveStrategy::DependencyOrder,
        1.0 + C,
        "constructive vertex incidence (file-order pipeline, rank-1 prior), then level 0 of 3 \
         after 1 refinement sweep(s) (converged) [repair level override]",
    );
}

/// Named references put the facet on the first-touch corner; the text counts the tiers
/// from one, the facts from zero. Fails when either numbering is used for the other.
#[test]
fn a_named_tier_reports_one_based_text_and_zero_based_facts() {
    let (solved, facts) = solve(&boxed(named(45.0, &["girdle", "table"], "X")));
    assert_tier(
        &solved[3],
        SolveStrategy::DependencyOrder,
        1.0 + C,
        "constructive named vertex incidence (file-order pipeline), then level 0 of 3 after 1 \
         refinement sweep(s) (converged) [named tiers: resolved [1, 2], available [1, 2], \
         enforced [1, 2], waiting [], unknown []; final corner [1, 2]]",
    );
    assert_eq!(facts[3].resolved_named, [0, 1]);
    assert_eq!(facts[3].constructive.enforced_named, [0, 1]);
    assert_eq!(facts[3].final_incident_named, [0, 1]);
    assert_eq!(facts[3].named_fallback, None);

    let (solved, facts) = solve(&boxed(named(
        45.0,
        &["girdle", "table", "othergirdle"],
        "X",
    )));
    assert!(
        solved[3].detail.contains("unknown [\"othergirdle\"]"),
        "{}",
        solved[3].detail
    );
    assert!(!facts[3].used_named);
}

/// Table and culet never share a corner, so the rank-1 rule applies and names why.
/// Fails when the explanation is missing or is the one for unsettled references.
#[test]
fn a_named_tier_without_a_common_corner_explains_the_fallback() {
    let (solved, facts) = solve(&boxed(named(45.0, &["table", "culet"], "X")));
    assert_eq!(
        facts[3].named_fallback,
        Some(NamedFallback::NoIncidentLevel)
    );
    let corner = facts[3].final_incident_named.clone();
    assert!(corner == [1] || corner == [2], "{corner:?}");
    let want = format!(
        "constructive vertex incidence (file-order pipeline, rank-1 prior [named fallback: no \
         feasible level incident to all settled refs]), then level 1 of 3 after 1 refinement \
         sweep(s) (converged) [named tiers: resolved [2, 3], available [2, 3], enforced [], \
         waiting [], unknown []; final corner [{}]]",
        corner[0] + 1
    );
    assert_tier(&solved[3], SolveStrategy::DependencyOrder, 1.0 - C, &want);
}

/// Two facets naming each other: the released one says its reference was not settled.
/// The coincident partner keeps the corner. Fails when the release or its cause is dropped.
#[test]
fn a_released_tier_names_the_unsettled_reference() {
    let mut tiers = boxed(named(30.0, &["X"], "S"));
    tiers.push(named(30.0, &["S"], "X"));
    let (solved, facts) = solve(&tiers);
    assert_eq!(facts[3].named_fallback, Some(NamedFallback::RefsNotSettled));
    assert!(facts[3].constructive.released);
    // Corner (-1, 0.6, 1) on the 30 degree diagonal normal: 0.6 * cos 30.
    assert_tier(
        &solved[3],
        SolveStrategy::DependencyOrder,
        0.6 * 30.0_f64.to_radians().cos(),
        "constructive vertex incidence (file-order pipeline, rank-1 prior [named fallback: refs \
         not yet settled at release]), then level 0 of 2 after 1 refinement sweep(s) (converged) \
         [released from dependency waiting] [named tiers: resolved [5], available [], enforced \
         [], waiting [5], unknown []; final corner [5]]",
    );
}

/// The box, an unnamed wall at the half index 0.5, and a facet picked through that wall, the
/// table and the girdle's `+z` facet: `x = 1.2 * sqrt(2) - 1`, `y = 0.6`, `z = 1`.
fn picked_design() -> Vec<MeetTierInput> {
    let mut tiers = boxed(fixed(90.0, &[0.5], 1.2, ""));
    let planes = [(3, 0.5), (1, 0.0), (0, 1.0)];
    tiers.push(MeetTierInput {
        pick: Some(MeetPick {
            planes: planes.map(|(tier, index)| MeetPickPlane { tier, index }),
        }),
        ..tier(45.0, &[0.5], MeetConstraint::MeetExisting, "")
    });
    tiers
}

const PICKED: &str = "picked corner (tier 4@0.5, table, girdle@1)";

/// A picked corner lists its facets with a fractional, an integral and no index, and
/// an unnamed tier by its one-based number. Fails when 0.5 is truncated or `tier 3` shown.
#[test]
fn a_picked_tier_formats_every_kind_of_facet_reference() {
    let mast = 0.6_f64.mul_add(std::f64::consts::SQRT_2, C);
    let mut tiers = picked_design();
    let (solved, facts) = solve(&tiers);
    assert_tier(&solved[4], SolveStrategy::DependencyOrder, mast, PICKED);
    assert_eq!(
        facts[4].constructive.picked_planes,
        Some([(3, 0), (1, 0), (0, 1)])
    );

    tiers[1].names.clear();
    let (solved, _) = solve(&tiers);
    assert_eq!(
        solved[4].detail,
        "picked corner (tier 4@0.5, tier 2, girdle@1)"
    );
}

/// A pick warning left in the result is not printed for a tier that stands on its pick,
/// and is for one that does not. Fails when a stale warning is shown.
#[test]
fn a_pick_warning_shows_only_for_a_tier_off_its_pick() {
    let tiers = picked_design();
    let context = SolveContext::new(4, &tiers);
    let mut run = context
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("uncancelled");
    run.pick_cause[4] = Some("stale");
    assert_eq!(context.to_solved(&run)[4].detail, PICKED);

    run.origin[4] = Origin::ConstructiveRank1;
    run.last_pick[4] = None;
    assert_eq!(
        context.to_solved(&run)[4].detail,
        "constructive vertex incidence (file-order pipeline, rank-1 prior), then no vertex pick \
         after 1 refinement sweep(s) (converged) (picked corner not usable: stale)"
    );
    run.converged = false;
    run.pick_cause[4] = None;
    assert!(
        context.to_solved(&run)[4]
            .detail
            .ends_with("after 1 refinement sweep(s) (sweep cap)")
    );
    run.origin[2] = Origin::ConstructivePicked;
    assert_eq!(context.to_solved(&run)[2].detail, "picked corner");
}

const ESTIMATE: &str =
    "no usable candidate vertex; mast is the per-block a*cos(theta)+b*sin(theta) estimate";

/// A table and one anchored pavilion facet: the box is open sideways, so a second pavilion
/// facet sees only the bounding blank in the constructive pass.
fn open_pavilion() -> Vec<MeetTierInput> {
    vec![
        fixed(0.0, &[], 0.6, "table"),
        fixed(-45.0, &[0.0], 0.8, "P"),
    ]
}

/// The refinement snaps the `-x` facet onto the apex of the estimated `+-z` facets,
/// which keep their estimate. Fails when joint and fit-only labels are swapped.
///
/// Without the `-x` facet the planes are the table `y = 0.6`, P and the two `z` estimates
/// `+-z - y = 0.8 sqrt 2`. Their corners are the apex `(0, -0.8 sqrt 2, 0)`, at level 0.8 on
/// the `-x` facet, and two table corners with a negative level, so there is one level.
#[test]
fn a_refined_tier_and_a_fit_only_tier_report_apart() {
    let mut tiers = open_pavilion();
    tiers.push(tier(-45.0, &[2.0], MeetConstraint::MeetExisting, ""));
    tiers.push(tier(-45.0, &[1.0, 3.0], MeetConstraint::MeetExisting, ""));
    let (solved, _) = solve(&tiers);
    assert_tier(
        &solved[2],
        SolveStrategy::JointGroup,
        0.8,
        "mutually-dependent remainder settled by nearest-level refinement (file-order \
         pipeline): level 0 of 1 after 1 sweep(s) (converged)",
    );
    assert_tier(
        &solved[3],
        SolveStrategy::LeastSquaresFallback,
        0.8,
        ESTIMATE,
    );
}

/// With one member the block fit is `mast * sin(theta) / sin(theta_member)`.
/// Fails when the fit-only tier takes another mast or claims a vertex.
#[test]
fn a_fit_only_tier_takes_the_block_estimate() {
    let mut tiers = open_pavilion();
    tiers.push(tier(-30.0, &[2.0], MeetConstraint::MeetExisting, ""));
    let (solved, _) = solve(&tiers);
    let mast = 0.8 * 0.5 / FRAC_1_SQRT_2;
    assert_tier(
        &solved[2],
        SolveStrategy::LeastSquaresFallback,
        mast,
        ESTIMATE,
    );
}

/// A pavilion facet without any pavilion member fails with a zero placeholder, and a
/// mast that cannot be scaled back fails with its own reason.
#[test]
fn a_failed_tier_says_which_way_it_failed() {
    let tiers = vec![
        fixed(0.0, &[], 0.6, "table"),
        tier(-45.0, &[2.0], MeetConstraint::MeetExisting, ""),
    ];
    let (solved, _) = solve(&tiers);
    assert_tier(
        &solved[1],
        SolveStrategy::Failed,
        0.0,
        "no usable vertex or supported mast estimate",
    );

    let smallest = f64::from_bits(1);
    let mut tiers = boxed(tier(60.0, &[0.5], MeetConstraint::MeetExisting, ""));
    for anchor in &mut tiers[..3] {
        anchor.constraint = MeetConstraint::ScaleReference(smallest);
    }
    let (solved, _) = solve(&tiers);
    assert_tier(
        &solved[3],
        SolveStrategy::Failed,
        0.0,
        "mast is outside the representable scale of this design",
    );
}
