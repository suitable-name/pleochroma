//! Tests of the gate: the whole gate on the base against itself, and every step
//! on hand-made designs where the outcome does not depend on a number the solver decides.

use super::{GIRDLE, PAVILION_MAIN, brilliant_base, diamond, new_pavilion_tier};
use crate::{
    design::{Design, TierId},
    edit::Edit,
    explore::{
        base::{BaseAnalysis, outline_equal, outline_of, planes_hash},
        gate::{
            angle_failure, check, check_stone, check_with, facet_failure, name_failure,
            orbit_failure, order_failure, relations_failure, root_guard,
        },
        types::{GateFailureKind, GateRules, GirdleState, MoveFamily},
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
    let other = BaseAnalysis::build(&steeper, &diamond(), None).expect("the steeper design solves");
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
        BaseAnalysis::build(&gapped, &diamond(), None).expect("the gapped design still solves");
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

/// The design with its whole crown moved down and its whole pavilion moved up by `shift` along
/// the stone's axis. Each side moves as one piece (a tier at `angle_deg` comes `shift` times the
/// cosine of its angle nearer the centre), so the band gets thinner by the same amount at every
/// corner and a level girdle stays level; the girdle walls, and with them the outline, stay put.
/// Scaling only some of the tiers moves the girdle corners by different amounts, and on the
/// brilliant (a girdle a quarter of a percent of its width thick) that leaves it unlevel.
fn squeezed(design: &Design, shift: f64) -> Design {
    let mut moved = design.clone();
    for (index, tier) in moved.tiers.iter_mut().enumerate() {
        if index == GIRDLE {
            continue;
        }
        if let MeetConstraint::ScaleReference(mast) = tier.constraint {
            let nearer = shift * tier.angle_deg.to_radians().cos();
            tier.constraint = MeetConstraint::ScaleReference(mast - nearer);
        }
    }
    moved
}

/// A design whose girdle band keeps `ratio` of `parent`'s thinnest point, found by bisection over
/// the shift of [`squeezed`] (a shift past the band leaves no band, which reads as zero).
///
/// The squeeze takes the same height off every corner, so the thinnest point loses the largest
/// share: on the brilliant the corners are 0.005 thick and the whole band (the scallops between
/// them included) 0.028, so a squeeze that keeps 0.85 of the corners keeps 0.97 of the band.
fn thinned(parent: &BaseAnalysis, ratio: f64) -> Design {
    let start = parent
        .girdle_band
        .expect("the brilliant has a girdle band")
        .min_thickness;
    let (mut low, mut high) = (0.0, 0.05);
    for _ in 0..40 {
        let mid = f64::midpoint(low, high);
        let now = BaseAnalysis::build(&squeezed(&parent.design, mid), &diamond(), None)
            .and_then(|built| built.girdle_band)
            .map_or(0.0, |band| band.min_thickness);
        if now < ratio * start {
            high = mid;
        } else {
            low = mid;
        }
    }
    squeezed(&parent.design, low)
}

/// The root guard passes a stone that was gated against the root itself.
#[test]
fn the_root_guard_passes_a_stone_gated_against_the_root() {
    let base = brilliant_base();
    let stone = check_stone(&base, &base.design, MoveFamily::Pair, GateRules::default())
        .expect("the base passes its own gate");
    assert_eq!(
        root_guard(&base, &stone, GateRules::default(), false),
        Ok(())
    );
}

/// Step 3 of the root guard: more floating tiers than the root fail with the rule on only. The
/// pinned brilliant already floats six of its tiers, so the stone floats those and one more.
#[test]
fn the_root_guard_counts_floating_tiers_against_the_root() {
    let base = brilliant_base();
    let mut stone = check_stone(&base, &base.design, MoveFamily::Pair, GateRules::default())
        .expect("the base passes its own gate");
    let mut more = base.floating.clone();
    more.push(PAVILION_MAIN);
    stone.gated.floating.clone_from(&more);
    let failure = root_guard(&base, &stone, GateRules::default(), false)
        .expect_err("one more floating tier than the root");
    assert_eq!(failure.kind, GateFailureKind::MoreFloatingTiers);
    assert_eq!(failure.tiers, more);
    let relaxed = GateRules {
        keep_meet_points: false,
    };
    assert_eq!(root_guard(&base, &stone, relaxed, false), Ok(()));
}

/// Step 4 of the root guard: a stone that is not level fails against a level root.
#[test]
fn the_root_guard_wants_a_level_girdle_when_the_root_has_one() {
    let base = brilliant_base();
    assert_eq!(base.girdle_state(), GirdleState::Level);
    let mut stone = check_stone(&base, &base.design, MoveFamily::Pair, GateRules::default())
        .expect("the base passes its own gate");
    stone.gated.girdle = GirdleState::NotLevel;
    let failure =
        root_guard(&base, &stone, GateRules::default(), false).expect_err("the stone is not level");
    assert_eq!(failure.kind, GateFailureKind::GirdleNotLevel);
}

/// Step 5 of the root guard: two steps that each keep 0.85 of the band's thinnest point drift
/// under 0.8 of the root's, while each step alone passes against its own parent.
#[test]
fn the_root_guard_catches_a_girdle_thinned_in_two_steps() {
    let root = brilliant_base();
    let first = thinned(&root, 0.85);
    let first_base = BaseAnalysis::build(&first, &diamond(), None).expect("the first step solves");
    let second = thinned(&first_base, 0.85);
    let one = check_stone(&root, &first, MoveFamily::Pair, GateRules::default())
        .expect("the first step passes against the root");
    assert_eq!(root_guard(&root, &one, GateRules::default(), false), Ok(()));
    let two = check_stone(&first_base, &second, MoveFamily::Pair, GateRules::default())
        .expect("the second step passes against its parent");
    let failure = root_guard(&root, &two, GateRules::default(), false)
        .expect_err("0.85 of 0.85 is under 0.8 of the root");
    assert_eq!(failure.kind, GateFailureKind::GirdleThinnestPoint);
}

/// Step 5 of the root guard: an outline change passes only when the chain holds a girdle move.
/// The girdle moves in, which thickens the band: moved out by as little as a thousandth, the
/// brilliant's thin girdle loses more than a fifth at its thinnest point first.
#[test]
fn the_root_guard_allows_an_outline_change_only_with_a_girdle_move() {
    let root = brilliant_base();
    let mut narrower = root.design.clone();
    narrower.tiers[GIRDLE].constraint = MeetConstraint::ScaleReference(0.999);
    let own_base =
        BaseAnalysis::build(&narrower, &diamond(), None).expect("the narrower design solves");
    let stone = check_stone(
        &own_base,
        &narrower,
        MoveFamily::Girdle,
        GateRules::default(),
    )
    .expect("the narrower design passes its own gate");
    assert_eq!(stone.gated.girdle, root.girdle_state());
    let failure = root_guard(&root, &stone, GateRules::default(), false)
        .expect_err("the outline changed without a girdle move");
    assert_eq!(failure.kind, GateFailureKind::OutlineChanged);
    assert_eq!(
        root_guard(&root, &stone, GateRules::default(), true),
        Ok(())
    );
}

/// The kinds of failure are numbered by the step of the gate they belong to.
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
