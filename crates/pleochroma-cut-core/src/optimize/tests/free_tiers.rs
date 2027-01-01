//! Tests for [`super::super::free_tier_indices`] and
//! [`super::super::candidate::candidate_angle_is_safe`] -- which tiers/angles the
//! search is ever allowed to propose.

use super::{
    super::{OptimizeOptions, candidate, free_tier_indices, free_tier_indices_with},
    fixtures::{imported_rbc, rbc_445},
    stand_ins::{imported, meet_derived, on_each},
};
use crate::design::Design;
use glam::DVec3;
use pleochroma::geometry::meet_solver::MeetConstraint;

// --- free_tier_indices ---

#[test]
fn free_tier_indices_excludes_scale_reference_horizontal_and_vertical_tiers() {
    on_each(meet_derived(), rbc_445(), check_free_split);
}

fn check_free_split(design: &Design) {
    let free = free_tier_indices(design);
    // The G-instructions on two tiers ("G TCP"/"G PCP") classify as MeetNamed/MeetExisting,
    // so the only ScaleReference tiers are the ones the fixture's bootstrap loop adds, one
    // per populated block. The two girdle facets at -90.0 are never free (no candidate angle
    // passes `candidate_angle_is_safe`), and the table at +0.0 ("E") has no angle to optimize.
    for (i, tier) in design.tiers.iter().enumerate() {
        let pinned = matches!(tier.constraint, MeetConstraint::ScaleReference(_));
        let vertical = tier.angle_deg.abs() >= candidate::MAX_SAFE_CANDIDATE_ANGLE_DEG;
        let horizontal = tier.angle_deg.abs() < candidate::MIN_VARIABLE_ANGLE_DEG;
        assert_eq!(
            free.contains(&i),
            !pinned && !vertical && !horizontal,
            "tier {i} ({} degrees, pinned {pinned}, vertical {vertical}, horizontal \
             {horizontal}) is on the wrong side of the free/not-free split",
            tier.angle_deg
        );
    }
    assert!(
        !free.is_empty(),
        "the fixture must leave something for the optimizer to move"
    );
    assert!(
        design
            .tiers
            .iter()
            .any(|tier| tier.angle_deg == 0.0 && !tier.angle_deg.is_sign_negative()),
        "the fixture must carry a +0.0 table for this test to mean anything"
    );
}

#[test]
fn a_table_or_a_culet_is_never_free_even_when_it_meets_something() {
    // A meet-derived +0.0 table and an ordinary meet-derived tier. The free-tier rule reads
    // the tiers alone, so the stand-in's table only needs its constraint changed.
    let mut meeting_table = meet_derived();
    meeting_table.tiers[0].constraint = MeetConstraint::MeetExisting;
    on_each(
        (meeting_table, 0, 1),
        rbc_445().map(|design| (design, 11, 1)),
        check_table_and_culet,
    );
}

/// `table` is the +0.0 table, meet-derived; `other` is free until it is turned into a culet by
/// giving it the sign-negative zero that marks one.
fn check_table_and_culet((start, table, other): &(Design, usize, usize)) {
    let (table, other) = (*table, *other);
    let mut design = start.clone();
    assert_eq!(design.tiers[table].angle_deg.to_bits(), 0.0f64.to_bits());
    assert!(!matches!(
        design.tiers[table].constraint,
        MeetConstraint::ScaleReference(_)
    ));
    assert!(free_tier_indices(&design).contains(&other));
    design.tiers[other].angle_deg = -0.0;
    let free = free_tier_indices(&design);
    assert!(!free.contains(&table), "the table must not be free");
    assert!(!free.contains(&other), "the culet must not be free");
}

#[test]
fn a_tier_at_exactly_the_vertical_bound_is_not_free_and_just_inside_it_is() {
    // A meet-derived crown tier: the stand-in's star, RBC-445's tier 8 ("B").
    on_each(
        (meet_derived(), 1),
        rbc_445().map(|design| (design, 8)),
        |(start, tier)| {
            let tier = *tier;
            let mut design = start.clone();
            assert!(free_tier_indices(&design).contains(&tier));
            design.tiers[tier].angle_deg = candidate::MAX_SAFE_CANDIDATE_ANGLE_DEG;
            assert!(!free_tier_indices(&design).contains(&tier));
            design.tiers[tier].angle_deg = 89.4;
            assert!(free_tier_indices(&design).contains(&tier));
        },
    );
}

#[test]
fn a_freshly_imported_design_has_no_free_tiers() {
    on_each(imported(), imported_rbc(), |design| {
        assert!(
            design
                .tiers
                .iter()
                .any(|tier| candidate::angle_is_variable(tier.angle_deg)),
            "the design has angles that pinning alone keeps out"
        );
        assert_eq!(free_tier_indices(design), Vec::<usize>::new());
    });
}

#[test]
fn the_default_options_ask_for_the_same_free_tiers_as_free_tier_indices() {
    on_each(meet_derived(), rbc_445(), |design| {
        let free = free_tier_indices(design);
        assert!(!free.is_empty(), "the fixture has free tiers to agree on");
        assert_eq!(
            free_tier_indices_with(design, &OptimizeOptions::default()),
            free
        );
    });
}

// --- anchored tiers join only on request ---

#[test]
fn an_anchored_tier_joins_the_free_set_only_with_vary_anchored_and_a_hinge() {
    // A pavilion main: tier 5 of the stand-in, tier 0 of RBC-445.
    on_each(
        (imported(), 5),
        imported_rbc().map(|design| (design, 0)),
        check_anchored_opt_in,
    );
}

fn check_anchored_opt_in((design, tier): &(Design, usize)) {
    let tier = *tier;
    let hinge = DVec3::new(0.5, -0.3, 0.2);
    let mut options = OptimizeOptions::default();
    options.anchor_hinges.insert(tier, hinge);

    // A hinge alone does nothing: the request has to opt in.
    assert_eq!(free_tier_indices_with(design, &options).len(), 0);

    options.vary_anchored = true;
    assert_eq!(free_tier_indices_with(design, &options), vec![tier]);

    // Opting in without a hinge for a tier leaves that tier pinned.
    options.anchor_hinges.clear();
    assert_eq!(free_tier_indices_with(design, &options).len(), 0);
}

#[test]
fn a_hinge_never_frees_a_horizontal_or_vertical_tier_or_a_non_finite_hinge() {
    // A girdle facet, the +0.0 table and a pavilion main.
    on_each(
        (imported(), [4, 0, 5]),
        imported_rbc().map(|design| (design, [2, 11, 0])),
        check_hinges_that_free_nothing,
    );
}

fn check_hinges_that_free_nothing((design, [girdle, table, main]): &(Design, [usize; 3])) {
    assert!(!candidate::angle_is_variable(
        design.tiers[*girdle].angle_deg
    ));
    assert!(!candidate::angle_is_variable(
        design.tiers[*table].angle_deg
    ));
    assert!(candidate::angle_is_variable(design.tiers[*main].angle_deg));
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    let hinge = DVec3::new(0.5, -0.3, 0.2);
    options.anchor_hinges.insert(*girdle, hinge);
    options.anchor_hinges.insert(*table, hinge);
    options
        .anchor_hinges
        .insert(*main, DVec3::new(f64::NAN, 0.0, 0.0));
    assert_eq!(free_tier_indices_with(design, &options).len(), 0);
}

#[test]
fn a_target_tier_is_a_free_angle_but_never_a_free_mast() {
    use super::super::{
        constrained::movable_masts,
        project_preserved_design,
        space::{SearchSpace, free_tiers_with_anchors},
    };
    use crate::{ConstraintTier, Design, PreformSpec, ScheduleMeta, TierTarget};

    // Only the mains place the pavilion. Their center point determines a new
    // mast after each turn, independently of any old hinge supplied by a caller.
    let main = 5;
    let mut tiers = ConstraintTier::standard_round_brilliant();
    tiers.truncate(main + 1);
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    design.ensure_tier_ids();
    design.tiers[main].constraint = MeetConstraint::ScaleReference(0.0);
    design
        .tier_targets
        .insert(design.tier_ids[main], TierTarget::CenterPoint);
    let solved = design.solve().expect("pointed brilliant");
    let planes = design.planes_from_solved(&solved);
    let turn = design.tiers[main].angle_deg - 0.1;
    let mut options = super::anchored::anchored_options(&design);
    assert!(options.anchor_hinges.contains_key(&main));
    options.only_tiers = Some([main].into());
    for with_hinge in [true, false] {
        if !with_hinge {
            options.anchor_hinges.clear();
        }
        options.vary_anchored = false;
        assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
        options.vary_anchored = true;
        assert_eq!(free_tier_indices_with(&design, &options), [main]);
        assert_eq!(movable_masts(&design, &options), [] as [usize; 0]);
        assert_eq!(options.anchored_hinge(&design, main), None);
        let (free, anchors) = free_tiers_with_anchors(&design, &options, &solved, &planes);
        assert_eq!(free, [main]);
        assert_eq!(anchors, std::collections::BTreeMap::new());
        let space = SearchSpace::new(&options, anchors);
        let mut proposed = design.clone();
        assert!(space.write_angle(&mut proposed, main, turn));
        assert_eq!(
            proposed.tiers[main].constraint,
            MeetConstraint::ScaleReference(0.0)
        );
        let next = proposed.solve().expect("turned target resolves");
        assert!((next[main].mast - turn.abs().to_radians().sin()).abs() < 1e-9);
        assert_ne!(next[main].mast.to_bits(), solved[main].mast.to_bits());
    }

    // One representable step preserves the original junctions. The projector
    // must keep the requested angle without any change to the authoring.
    let mut proposed = design.clone();
    proposed.tiers[main].angle_deg = design.tiers[main].angle_deg.next_down();
    let projected = project_preserved_design(&design, &proposed, &options, None)
        .expect("one step preserves the stone");
    assert_eq!(projected, proposed);
    options.only_tiers = Some([2].into());
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
}

#[test]
fn a_target_cannot_bypass_angle_safety_or_a_relation() {
    let mut design = super::fixtures::brilliant();
    design.ensure_tier_ids();
    let lower = 6;
    let id = design.tier_ids[lower];
    // Even a legacy meet entry is subordinate to the target.
    design.tiers[lower].constraint = MeetConstraint::MeetExisting;
    design
        .tier_targets
        .insert(id, crate::TierTarget::DepthMm(2.2));
    let mut options = OptimizeOptions::default();
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
    options.vary_anchored = true;
    assert_eq!(free_tier_indices_with(&design, &options), [lower]);
    for angle in [-0.0, -89.5, -90.0, f64::NAN] {
        design.tiers[lower].angle_deg = angle;
        assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
    }
    design.tiers[lower].angle_deg = -42.5;
    let relation = design
        .parse_relation("[Pavilion Main] + 1.5")
        .expect("valid relation");
    design.tier_relations.insert(id, relation);
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
}

#[test]
fn a_tier_with_a_zero_width_range_is_not_a_free_angle() {
    use super::super::constrained::movable_masts;

    let design = super::fixtures::brilliant();
    let mut options = super::anchored::anchored_options(&design);
    let main = 5;
    options.only_tiers = Some([main].into());
    assert_eq!(free_tier_indices_with(&design, &options), [main]);
    let angle = design.tiers[main].angle_deg;
    options.angle_bounds.insert(main, (angle, angle));
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
    assert_eq!(movable_masts(&design, &options), [main]);
    options.angle_bounds.insert(main, (-0.0, 0.0));
    let fixed = options.sanitised_for(&design);
    assert_eq!(free_tier_indices_with(&design, &fixed), [] as [usize; 0]);
    options
        .angle_bounds
        .insert(main, (angle, angle.next_down()));
    assert_eq!(free_tier_indices_with(&design, &options), [main]);
}

// --- candidate_angle_is_safe ---

#[test]
fn crossing_zero_from_a_nonzero_angle_is_unsafe() {
    assert!(!candidate::candidate_angle_is_safe(-43.0, 0.5));
    assert!(!candidate::candidate_angle_is_safe(30.0, -0.5));
}

#[test]
fn staying_on_the_same_side_of_zero_is_safe() {
    assert!(candidate::candidate_angle_is_safe(-43.0, -44.0));
    assert!(candidate::candidate_angle_is_safe(30.0, 32.0));
}

/// A tier authored at `+0.0` (a table) keeps the crown side, like every other tier.
#[test]
fn a_tier_authored_at_positive_zero_stays_on_the_crown_side() {
    assert!(candidate::candidate_angle_is_safe(0.0, 5.0));
    assert!(!candidate::candidate_angle_is_safe(0.0, -5.0));
    assert!(!candidate::candidate_angle_is_safe(0.0, 0.0));
}

/// `-0.0` is the crate's own pavilion-culet marker (see
/// `ConstraintTier::standard_round_brilliant`'s culet), distinct from the side-less
/// `+0.0` a table facet starts at. A `-0.0` origin must stay pinned to the negative
/// side like any other negative angle.
#[test]
fn a_tier_authored_at_negative_zero_stays_pinned_to_the_negative_side() {
    assert!(candidate::candidate_angle_is_safe(-0.0, -2.0));
    assert!(!candidate::candidate_angle_is_safe(-0.0, 2.0));
}

/// A candidate must never land exactly on the girdle plane, from either side: a step to
/// zero (either sign) is always rejected.
#[test]
fn a_candidate_landing_exactly_on_zero_is_never_safe() {
    assert!(!candidate::candidate_angle_is_safe(5.0, 0.0));
    assert!(!candidate::candidate_angle_is_safe(-5.0, -0.0));
}

#[test]
fn a_non_finite_candidate_is_never_safe() {
    assert!(!candidate::candidate_angle_is_safe(10.0, f64::NAN));
    assert!(!candidate::candidate_angle_is_safe(10.0, f64::INFINITY));
    assert!(!candidate::candidate_angle_is_safe(
        -10.0,
        f64::NEG_INFINITY
    ));
}

#[test]
fn a_candidate_past_the_vertical_bound_is_unsafe_even_on_the_same_side() {
    // Same sign as the original in both cases -- only the magnitude bound (the
    // near-girdle vertical boundary, not the zero-crossing) should reject these.
    assert!(!candidate::candidate_angle_is_safe(85.0, 89.9));
    assert!(!candidate::candidate_angle_is_safe(-85.0, -89.9));
}

#[test]
fn a_candidate_just_inside_the_vertical_bound_is_safe() {
    assert!(candidate::candidate_angle_is_safe(85.0, 89.0));
    assert!(candidate::candidate_angle_is_safe(-85.0, -89.0));
}
