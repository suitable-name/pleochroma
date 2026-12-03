//! Tests of the gate (blueprint 3.3): the whole gate on the base against itself, and every step
//! on hand-made designs where the outcome does not depend on a number the solver decides.

use super::{GIRDLE, PAVILION_MAIN, brilliant_base, diamond, new_pavilion_tier};
use crate::{
    design::{Design, TierId},
    edit::Edit,
    explore::{
        base::{BaseAnalysis, outline_equal, outline_of, planes_hash},
        gate::{
            angle_failure, check, check_stone, check_with, facet_failure, name_failure,
            orbit_failure, order_failure, relations_failure,
        },
        types::{GateFailureKind, GateRules, MoveFamily},
    },
    manufacturability::ManufacturabilityWarning,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// The base design with one tier added at the end, applied through the edit so it has its own id.
fn with_added_tier(base: &BaseAnalysis, name: &str, angle_deg: f64) -> Design {
    let mut design = base.design.clone();
    let index = design.tiers.len();
    design
        .apply_edit(Edit::AddTier {
            index,
            tier: new_pavilion_tier(name, angle_deg),
        })
        .expect("a tier can be added at the end");
    design
}

/// The id of the tier at `index`.
fn id_of(design: &Design, index: usize) -> TierId {
    design.tier_id_at(index).expect("the tier has an id")
}

/// The base design passes every step against itself and the facts are the base's own.
#[test]
fn a_design_passes_the_gate_against_itself() {
    let base = brilliant_base();
    let stone = check_stone(
        &base,
        &base.design,
        MoveFamily::Pavilion,
        GateRules::default(),
    )
    .expect("the base passes its own gate");
    let gated = &stone.gated;
    assert_eq!(gated.meets, base.cut_meets);
    assert_eq!(gated.floating, base.floating);
    assert_eq!(gated.girdle, base.girdle_state());
    assert_eq!(gated.planes_hash, base.planes_hash);
    assert_eq!(gated.shape.facet_count, base.shape.facet_count);
    assert_eq!(gated.shape.tier_count, base.tier_count());
    assert_eq!(gated.snapped, [] as [crate::SnapMove; 0]);
    assert!(!gated.outline_changed);
    assert_eq!(stone.design, base.design);
    assert_eq!(stone.solved.len(), base.design.tiers.len());
}

/// `check` and `check_with` give the facts of `check_stone`.
#[test]
fn the_three_entry_points_agree() {
    let base = brilliant_base();
    let plain = check(&base, &base.design, MoveFamily::Crown).expect("passes");
    let with =
        check_with(&base, &base.design, MoveFamily::Crown, GateRules::default()).expect("passes");
    let stone =
        check_stone(&base, &base.design, MoveFamily::Crown, GateRules::default()).expect("passes");
    assert_eq!(plain, with);
    assert_eq!(plain, stone.gated);
}

/// The facts of a gated candidate equal a fresh meet walk of the design the gate returns.
#[test]
fn the_gated_meets_equal_a_fresh_meet_walk() {
    let base = brilliant_base();
    let stone =
        check_stone(&base, &base.design, MoveFamily::Pair, GateRules::default()).expect("passes");
    let fresh = stone
        .design
        .cut_meets(&stone.solved)
        .expect("the stone closes");
    assert_eq!(stone.gated.meets, fresh);
    let floating: Vec<usize> = fresh
        .floating(&stone.design)
        .into_iter()
        .map(|(tier, _)| tier)
        .collect();
    assert_eq!(stone.gated.floating, floating);
}

/// A design that does not solve fails step 1.
#[test]
fn a_design_that_does_not_solve_fails_step_one() {
    let base = brilliant_base();
    let mut design = base.design.clone();
    design.tiers[PAVILION_MAIN].angle_deg = f64::NAN;
    let failure = check(&base, &design, MoveFamily::Pavilion).expect_err("NaN does not solve");
    assert_eq!(failure.kind, GateFailureKind::Solve);
    assert_eq!(failure.kind.step(), 1);
}

/// The hash of the planes follows the stone.
#[test]
fn the_planes_hash_follows_the_stone() {
    let base = brilliant_base();
    assert_eq!(
        base.planes_hash,
        planes_hash(&base.design.planes_from_solved(&base.solved))
    );
    let mut steeper = base.design.clone();
    steeper.tiers[PAVILION_MAIN].angle_deg = -42.0;
    let other = BaseAnalysis::build(&steeper, &diamond()).expect("the steeper design solves");
    assert_ne!(other.planes_hash, base.planes_hash);
}

/// The outline of a design is its girdle walls and their depths.
#[test]
fn the_outline_changes_with_the_girdle_depth() {
    let base = brilliant_base();
    assert_eq!(base.outline.len(), 1);
    let mut wider = base.design.clone();
    wider.tiers[GIRDLE].constraint = MeetConstraint::ScaleReference(1.1);
    let solved = wider.solve().expect("the wider design solves");
    assert!(!outline_equal(&base.outline, &outline_of(&wider, &solved)));
    let same = outline_of(&base.design, &base.solved);
    assert!(outline_equal(&base.outline, &same));
}

/// Step 7: a pavilion tier steeper than before is fine, a flipped sign is not, a shallow one is not.
#[test]
fn angles_are_judged_against_the_base_and_the_critical_angle() {
    let base = brilliant_base();
    assert_eq!(angle_failure(&base, &base.design), None);

    let mut steeper = base.design.clone();
    steeper.tiers[PAVILION_MAIN].angle_deg = -45.0;
    assert_eq!(angle_failure(&base, &steeper), None);

    let mut flipped = base.design.clone();
    flipped.tiers[PAVILION_MAIN].angle_deg = 41.0;
    let failure = angle_failure(&base, &flipped).expect("a flipped sign is unsafe");
    assert_eq!(failure.kind, GateFailureKind::UnsafeAngle);
    assert_eq!(failure.tiers, vec![PAVILION_MAIN]);

    let mut shallow = base.design.clone();
    shallow.tiers[PAVILION_MAIN].angle_deg = -20.0;
    let failure = angle_failure(&base, &shallow).expect("20 degrees is under the critical angle");
    assert_eq!(failure.kind, GateFailureKind::BelowCriticalAngle);
    assert_eq!(failure.tiers, vec![PAVILION_MAIN]);
}

/// Step 7: a new pavilion tier must be at least the safety margin above the critical angle.
#[test]
fn a_new_pavilion_tier_keeps_the_safety_margin() {
    let base = brilliant_base();
    let new_tier = base.design.tiers.len();
    let shallow = with_added_tier(&base, "P9", -25.0);
    let failure = angle_failure(&base, &shallow).expect("25 degrees is inside the margin");
    assert_eq!(failure.kind, GateFailureKind::BelowCriticalAngle);
    assert_eq!(failure.tiers, vec![new_tier]);

    let safe = with_added_tier(&base, "P9", -30.0);
    assert_eq!(angle_failure(&base, &safe), None);
}

/// Step 6: a missing member of an orbit fails, unless the base had the same gap.
#[test]
fn an_incomplete_orbit_fails_unless_the_base_had_it_too() {
    let base = brilliant_base();
    assert_eq!(orbit_failure(&base, &base.design), None);

    let mut gapped = base.design.clone();
    let mut indices = gapped.tiers[PAVILION_MAIN].indices.clone();
    indices.pop();
    let detached = gapped.tiers[PAVILION_MAIN].detached.clone();
    gapped
        .apply_edit(Edit::SetIndices {
            index: PAVILION_MAIN,
            indices,
            detached,
        })
        .expect("the indices can be set");
    let failure = orbit_failure(&base, &gapped).expect("seven of eight is not an orbit");
    assert_eq!(failure.kind, GateFailureKind::IncompleteOrbit);
    assert_eq!(failure.tiers, vec![PAVILION_MAIN]);

    let gapped_base =
        BaseAnalysis::build(&gapped, &diamond()).expect("the gapped design still solves");
    assert_eq!(orbit_failure(&gapped_base, &gapped), None);
}

/// Step 6: a warning the base did not have on the same tier fails; the base's own do not.
#[test]
fn new_facet_warnings_fail_and_the_bases_own_do_not() {
    let base = brilliant_base();
    assert_eq!(facet_failure(&base, &base.design, &base.warnings), None);

    let tier_id = id_of(&base.design, PAVILION_MAIN);
    let mut warnings = base.warnings.clone();
    warnings.push(ManufacturabilityWarning::VanishingFacet {
        tier_index: PAVILION_MAIN,
        tier_id,
        tier_name: "Pavilion Main".to_string(),
        vanished: 1,
        total: 8,
    });
    let failure = facet_failure(&base, &base.design, &warnings).expect("one more vanished facet");
    assert_eq!(failure.kind, GateFailureKind::VanishedFacet);
    assert_eq!(failure.tiers, vec![PAVILION_MAIN]);

    let mut warnings = base.warnings.clone();
    warnings.push(ManufacturabilityWarning::UndersizedFacet {
        tier_index: PAVILION_MAIN,
        tier_id,
        tier_name: "Pavilion Main".to_string(),
        facet_plane_index: 0,
        area: 0.0,
        threshold: 1.0,
        width_axis: 1.0,
    });
    let failure = facet_failure(&base, &base.design, &warnings).expect("one more small facet");
    assert_eq!(failure.kind, GateFailureKind::UndersizedFacet);

    let mut warnings = base.warnings.clone();
    warnings.push(ManufacturabilityWarning::FractionalIndex {
        tier_index: PAVILION_MAIN,
        tier_id,
        tier_name: "Pavilion Main".to_string(),
        requested: 0.5,
        achievable: 1.0,
        azimuth_error_deg: 1.0,
    });
    let failure = facet_failure(&base, &base.design, &warnings).expect("one more off-gear index");
    assert_eq!(failure.kind, GateFailureKind::OffGear);
}

/// Step 8: a meet that names a tier cut later fails.
#[test]
fn a_new_out_of_order_meet_fails() {
    let base = brilliant_base();
    assert_eq!(order_failure(&base, &base.design, &base.warnings), None);
    let mut warnings = base.warnings.clone();
    warnings.push(ManufacturabilityWarning::OutOfOrderMeet {
        tier_index: PAVILION_MAIN,
        tier_id: id_of(&base.design, PAVILION_MAIN),
        tier_name: "Pavilion Main".to_string(),
        target_tier_index: PAVILION_MAIN + 1,
        target_tier_name: "Lower Girdle".to_string(),
    });
    let failure = order_failure(&base, &base.design, &warnings).expect("an out-of-order meet");
    assert_eq!(failure.kind, GateFailureKind::OutOfOrder);
    assert_eq!(failure.tiers, vec![PAVILION_MAIN]);
}

/// Step 9: a design without relations settles.
#[test]
fn a_design_without_relations_settles() {
    let base = brilliant_base();
    assert_eq!(relations_failure(&base.design), None);
}

/// Step 10: a new tier may not take the name of another tier; a fresh name is fine.
#[test]
fn a_new_tier_needs_a_name_of_its_own() {
    let base = brilliant_base();
    assert_eq!(name_failure(&base, &base.design), None);

    let new_tier = base.design.tiers.len();
    let clash = with_added_tier(&base, "pavilion main", -30.0);
    let failure = name_failure(&base, &clash).expect("the name is taken, ignoring case");
    assert_eq!(failure.kind, GateFailureKind::DuplicateName);
    assert_eq!(failure.tiers, vec![new_tier]);

    let fresh = with_added_tier(&base, "P9", -30.0);
    assert_eq!(name_failure(&base, &fresh), None);
}

/// The kinds of failure are numbered by the step of the blueprint they belong to.
#[test]
fn a_failure_kind_names_its_step() {
    assert_eq!(GateFailureKind::MoreFloatingTiers.step(), 3);
    assert_eq!(GateFailureKind::GirdleNotLevel.step(), 4);
    assert_eq!(GateFailureKind::OutlineChanged.step(), 5);
    assert_eq!(GateFailureKind::IncompleteOrbit.step(), 6);
    assert_eq!(GateFailureKind::BelowCriticalAngle.step(), 7);
    assert_eq!(GateFailureKind::OutOfOrder.step(), 8);
    assert_eq!(GateFailureKind::Relations.step(), 9);
    assert_eq!(GateFailureKind::DuplicateName.step(), 10);
}
