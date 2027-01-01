//! Tests of re-anchoring: the pivot a moved facet follows, the masts that move, and the edit
//! that applies the checked angles and masts as one undo step.

use super::*;
use crate::retarget::{
    CrownShift, PlanRow, build_shift_plan,
    check::{
        CheckInputs, MetricsRequest, RetargetCheck, check_retarget, retarget_projection_options,
    },
    test_fixtures::{brilliant, brilliant_at, selection_named, target_at, tier_named},
    tests::{plan_for, resolved},
    validity::analyze,
};
use pleochroma_cut_core::{
    History,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy, PreservationViolation},
};

pub(super) fn quartz() -> crate::material_lookup::StoneMaterial {
    resolved(&selection_named("Quartz"))
}

#[test]
fn a_crown_pivot_on_a_pavilion_neighbour_is_bounded_from_below() {
    use FacetSide::{Crown, Pavilion};
    // A crown neighbour bounds the pivot from above (ceiling) and a pavilion neighbour from
    // below (floor): a crown hinge takes the ceiling when it has one and the floor otherwise.
    assert_eq!(
        followed_height(Crown, &[(Crown, 1.0), (Pavilion, 0.4)]),
        Some(1.0)
    );
    assert_eq!(followed_height(Crown, &[(Pavilion, 0.4)]), Some(0.4));
    assert_eq!(
        followed_height(Crown, &[(Crown, 0.3), (Pavilion, 0.4)]),
        None
    );
    // The mirror cases: a pavilion hinge takes the floor when it has one and the ceiling
    // otherwise.
    assert_eq!(
        followed_height(Pavilion, &[(Pavilion, -1.0), (Crown, -0.4)]),
        Some(-1.0)
    );
    assert_eq!(followed_height(Pavilion, &[(Crown, -0.4)]), Some(-0.4));
    assert_eq!(
        followed_height(Pavilion, &[(Pavilion, -0.3), (Crown, -0.4)]),
        None
    );
    // No neighbour leaves the pivot where it is; a plane equal to the other bound is not a
    // contradiction.
    assert_eq!(followed_height(Crown, &[]), None);
    assert_eq!(followed_height(Pavilion, &[]), None);
    assert_eq!(
        followed_height(Crown, &[(Crown, 0.4), (Pavilion, 0.4)]),
        Some(0.4)
    );
    assert_eq!(
        followed_height(Pavilion, &[(Pavilion, -0.4), (Crown, -0.4)]),
        Some(-0.4)
    );
}

#[test]
fn anchored_candidate_moves_angles_and_masts_of_scale_reference_tiers_only() {
    let mut design = brilliant();
    let star = tier_named(&design, "Star");
    design.tiers[star].constraint = MeetConstraint::MeetExisting;
    let original = analyze(&design, true).expect("the brilliant solves and closes");
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let (candidate, anchors) = anchored_candidate(&design, &plan, &original).unwrap();

    // Every moving tier carries its planned angle in the candidate.
    let moving: Vec<&PlanRow> = plan.rows.iter().filter(|r| r.moves).collect();
    assert_ne!(moving, Vec::<&PlanRow>::new());
    for row in &moving {
        assert!(
            (candidate.tiers[row.tier_index].angle_deg - row.new_angle).abs() < 1e-12,
            "{}",
            row.name
        );
    }
    // A tier that meets an existing tier has no mast to anchor: its angle is the planned one,
    // its constraint is unchanged and no anchor names it.
    let star_row = plan
        .rows
        .iter()
        .find(|row| row.tier_index == star && row.moves)
        .expect("the Star tier moves in this shift");
    assert!(
        (candidate.tiers[star].angle_deg - star_row.new_angle).abs() < 1e-12,
        "Star angle {} against planned {}",
        candidate.tiers[star].angle_deg,
        star_row.new_angle
    );
    assert_eq!(
        candidate.tiers[star].constraint,
        MeetConstraint::MeetExisting
    );
    assert!(anchors.iter().all(|a| a.tier_index != star));
    // Table, culet and girdle are untouched.
    for name in ["Table", "Culet", "Girdle"] {
        let index = tier_named(&design, name);
        assert_eq!(candidate.tiers[index], design.tiers[index], "{name}");
        assert!(anchors.iter().all(|a| a.tier_index != index), "{name}");
    }
    // Every anchor is a real change to a ScaleReference mast.
    for anchor in &anchors {
        assert_eq!(
            scale_reference_mast(&candidate, anchor.tier_index),
            Some(anchor.new_mast)
        );
        assert_eq!(
            scale_reference_mast(&design, anchor.tier_index),
            Some(anchor.old_mast)
        );
    }
}

/// Read the authored constraint directly. An unpinned tier must fail the fixture's premise.
fn pinned_bits(design: &Design, index: usize) -> (u64, u64) {
    let tier = &design.tiers[index];
    let MeetConstraint::ScaleReference(mast) = &tier.constraint else {
        panic!("{} should be pinned", tier.name);
    };
    (tier.angle_deg.to_bits(), mast.to_bits())
}

#[test]
fn unchanged_angles_leave_the_design_intact_and_emit_no_anchors() {
    let design = brilliant();
    let original = analyze(&design, true).expect("the brilliant closes");
    let same = resolved(&selection_named("Diamond"));
    let plan = plan_for(&design, &same, CrownShift::default(), &[]);
    assert_eq!(plan.moving_angles(), [] as [(usize, f64); 0]);

    // Also bypass the plan's filtering. A caller can explicitly list every old angle.
    let unchanged: Vec<_> = design
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| (index, tier.angle_deg))
        .collect();
    for (candidate, anchors) in [
        anchored_candidate(&design, &plan, &original).unwrap(),
        anchored_candidate_for(&design, &unchanged, &original).unwrap(),
    ] {
        assert!(anchors.is_empty(), "{anchors:?}");
        assert_eq!(candidate, design);
        for index in 0..design.tiers.len() {
            assert_eq!(pinned_bits(&candidate, index), pinned_bits(&design, index));
        }
    }
}

// These are the pinned crown tiers in the standard brilliant, including its flat.
// The oracle must not depend on which rows the plan flags as moving.
const CROWN: [&str; 4] = ["Table", "Star", "Crown Main", "Upper Girdle"];

#[test]
fn a_fixed_crown_shift_frees_only_the_two_pavilion_slopes_that_turn() {
    let design = brilliant();
    let plan = build_shift_plan(&design, &quartz(), CrownShift::fixed(), &[]).unwrap();
    let main = tier_named(&design, "Pavilion Main");
    let lower = tier_named(&design, "Lower Girdle");
    for moves in [
        plan.moving_angles(),
        plan.moving_angles_at(0.5),
        plan.moving_angles_at(1.0),
    ] {
        assert_eq!(moves.len(), 2, "{moves:?}");
        for index in [main, lower] {
            let old = design.tiers[index].angle_deg;
            assert!(
                moves.iter().any(|&(i, a)| i == index && a < old),
                "{moves:?}"
            );
        }
    }
    // Even a positive fraction can round both requested angles back to the original bits.
    assert_eq!(plan.moving_angles_at(0.0), [] as [(usize, f64); 0]);
    assert_eq!(plan.moving_angles_at(f64::EPSILON), [] as [(usize, f64); 0]);
}

#[test]
fn explicit_unchanged_crown_entries_neither_reanchor_nor_unlock_the_crown() {
    let design = brilliant();
    let original = analyze(&design, true).expect("the brilliant closes");
    let main = tier_named(&design, "Pavilion Main");
    let mut moves = vec![(main, design.tiers[main].angle_deg - 1.0)];
    for name in CROWN {
        let i = tier_named(&design, name);
        moves.push((i, design.tiers[i].angle_deg));
    }
    let (candidate, anchors) = anchored_candidate_for(&design, &moves, &original).unwrap();
    let options = retarget_projection_options(&design, &original, &candidate, &moves);
    assert!(anchors.iter().any(|a| a.tier_index == main));
    assert!(!options.angle_bounds.contains_key(&main));
    let free = options
        .only_tiers
        .expect("projection restricts its free tiers");
    assert!(free.contains(&main));
    for name in CROWN {
        let i = tier_named(&design, name);
        assert_eq!(
            pinned_bits(&candidate, i),
            pinned_bits(&design, i),
            "{name}"
        );
        assert!(anchors.iter().all(|a| a.tier_index != i), "{name}");
        assert!(!free.contains(&i), "{name}");
        let (lo, hi) = options.angle_bounds[&i];
        let angle = design.tiers[i].angle_deg.to_bits();
        assert_eq!((lo.to_bits(), hi.to_bits()), (angle, angle), "{name}");
    }
}

#[test]
fn shifting_to_quartz_keeps_the_fixed_crown_bitwise_through_check_and_apply() {
    let design = brilliant();
    let plan = build_shift_plan(&design, &quartz(), CrownShift::fixed(), &[]).unwrap();
    let check = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    assert!(check.allows_apply(), "{}", check.validity.headline());
    let checked = check.candidate.as_ref().expect("a checked stone");
    let mut applied = design.clone();
    let edit = check.validated_edit(&design).expect("a preserved Shift");
    History::new().apply(&mut applied, edit).expect("Apply");

    let main = tier_named(&design, "Pavilion Main");
    for stone in [checked, &applied] {
        assert!(stone.tiers[main].angle_deg < design.tiers[main].angle_deg - 1.0);
        for name in CROWN {
            let i = tier_named(&design, name);
            assert_eq!(pinned_bits(stone, i), pinned_bits(&design, i), "{name}");
        }
    }
    for name in CROWN {
        let i = tier_named(&design, name);
        assert!(check.anchors.iter().all(|a| a.tier_index != i), "{name}");
    }
    assert_eq!(checked, &applied);
}

#[test]
fn a_tier_with_a_target_has_no_scale_reference_mast() {
    let mut design = brilliant();
    design.ensure_tier_ids();
    let index = tier_named(&design, "Lower Girdle");
    design.tiers[index].constraint = MeetConstraint::ScaleReference(0.0);
    assert_eq!(scale_reference_mast(&design, index), Some(0.0));

    let id = design.tier_ids[index];
    design
        .tier_targets
        .insert(id, pleochroma_cut_core::TierTarget::DepthMm(1.0));
    assert_eq!(scale_reference_mast(&design, index), None);
}

#[test]
fn a_pavilion_that_gets_steeper_keeps_the_girdle_edge_of_its_break_facet() {
    let design = brilliant();
    let original = analyze(&design, true).expect("every tier is pinned");
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let (candidate, _) = anchored_candidate(&design, &plan, &original).unwrap();
    let lower = tier_named(&design, "Lower Girdle");
    let hinge = original.hinges[&lower];

    // The pivot of the lower-girdle facet still lies on its new plane.
    let new_angle = candidate.tiers[lower].angle_deg;
    assert!(
        new_angle < design.tiers[lower].angle_deg,
        "steeper pavilion"
    );
    let mast = scale_reference_mast(&candidate, lower).unwrap();
    let through = mast_through(new_angle, hinge.azimuth_rad, hinge.side, hinge.point);
    assert!((mast - through).abs() < 1e-9, "{mast} vs {through}");
}

/// The plane of `tier` in `analysis` that passes nearest `point`.
fn plane_nearest(analysis: &StoneAnalysis, tier: usize, point: DVec3) -> (DVec3, f64) {
    let miss =
        |(normal, offset): &(DVec3, f64)| (normal.dot(point) - offset).abs() / normal.length();
    analysis.ranges[tier]
        .clone()
        .map(|index| analysis.planes[index])
        .min_by(|a, b| miss(a).total_cmp(&miss(b)))
        .expect("the tier has planes")
}

#[test]
fn a_main_facet_follows_the_new_plane_of_the_break_facet_it_meets() {
    let design = brilliant();
    let original = analyze(&design, true).expect("every tier is pinned");
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let (candidate, _) = anchored_candidate(&design, &plan, &original).unwrap();
    let main = tier_named(&design, "Pavilion Main");
    let lower = tier_named(&design, "Lower Girdle");
    let hinge = original.hinges[&main];
    let resolution = corner_resolution(&original.planes);

    // The main facet's pivot is on the lower girdle facet's ORIGINAL plane...
    let on_original = original.ranges[lower].clone().any(|index| {
        let (normal, offset) = original.planes[index];
        (normal.dot(hinge.point) - offset).abs() <= resolution
    });
    assert!(on_original, "the pivot should lie on the break facet");

    // ...so on the solved candidate the two facets still share the outline point: their new
    // planes cross the vertical line through that point at one height.
    let solved = analyze(&candidate, false).expect("the anchored candidate solves and closes");
    let (x, z) = (hinge.point.x, hinge.point.z);
    let height_above =
        |(normal, offset): (DVec3, f64)| (offset - normal.x.mul_add(x, normal.z * z)) / normal.y;
    let main_height = height_above(plane_nearest(&solved, main, hinge.point));
    let lower_height = height_above(plane_nearest(&solved, lower, hinge.point));
    let allowed = corner_resolution(&solved.planes);
    assert!(
        (main_height - lower_height).abs() <= allowed,
        "above ({x}, {z}) the main plane is at {main_height} and the break plane at \
         {lower_height}, {allowed} allowed"
    );
}

#[test]
fn an_unchanged_pavilion_main_tracks_the_pivot_moved_by_its_break_facet() {
    let design = brilliant();
    let original = analyze(&design, true).expect("the brilliant closes");
    let main = tier_named(&design, "Pavilion Main");
    let lower = tier_named(&design, "Lower Girdle");
    let angle = design.tiers[main].angle_deg;
    let turn = (lower, design.tiers[lower].angle_deg - 1.0);
    let (candidate, anchors) = anchored_candidate_for(&design, &[turn], &original).unwrap();
    // A caller listing the unchanged main explicitly must get the same shifted pivot.
    let (explicit, listed) =
        anchored_candidate_for(&design, &[(main, angle), turn], &original).unwrap();
    assert_eq!(explicit, candidate);
    assert_eq!(listed, anchors);
    assert_eq!(pinned_bits(&explicit, main), pinned_bits(&candidate, main));

    let (before_angle, before_mast) = pinned_bits(&design, main);
    let (after_angle, after_mast) = pinned_bits(&candidate, main);
    assert_eq!(after_angle, before_angle);
    assert_ne!(after_mast, before_mast);
    let anchor = anchors.iter().find(|a| a.tier_index == main).unwrap();
    assert_eq!(anchor.old_mast.to_bits(), before_mast);
    assert_eq!(anchor.new_mast.to_bits(), after_mast);

    // Read the two solved planes independently of how the anchoring pass placed them.
    let solved = analyze(&candidate, false).expect("the candidate closes");
    let pivot = original.hinges[&main].point;
    let height = |index| {
        let (normal, offset) = plane_nearest(&solved, index, pivot);
        (offset - normal.x.mul_add(pivot.x, normal.z * pivot.z)) / normal.y
    };
    let resolution = corner_resolution(&solved.planes);
    assert!((height(lower) - pivot.y).abs() > resolution);
    assert!((height(main) - height(lower)).abs() <= resolution);
}

#[test]
fn a_deliberate_girdle_split_moves_a_pinned_crown_at_its_original_angle() {
    let design = brilliant();
    let original = analyze(&design, true).expect("the brilliant closes");
    let upper = tier_named(&design, "Upper Girdle");
    let angle = design.tiers[upper].angle_deg;
    let half = 0.005;
    let split = original.split_at_girdle(2.0 * half);
    let (candidate, anchors) =
        anchored_candidate_split(&design, &[(upper, angle)], &split, half).unwrap();
    let (new_angle, new_mast) = pinned_bits(&candidate, upper);
    assert_eq!(new_angle, angle.to_bits());
    let anchor = anchors.iter().find(|a| a.tier_index == upper).unwrap();
    assert_eq!(anchor.old_mast.to_bits(), pinned_bits(&design, upper).1);
    assert_eq!(anchor.new_mast.to_bits(), new_mast);
    // Translating a plane vertically changes its offset by dy times the vertical normal.
    let rise = anchor.new_mast - anchor.old_mast;
    assert!(rise > 0.0);
    let error = half.mul_add(-angle.to_radians().cos(), rise);
    assert!(error.abs() <= corner_resolution(&split.planes));
}

/// The standard brilliant as a 1.72 stone (every tier pinned, like an imported design),
/// its plan to 1.7681 with a third of the shift on the crown, and the check of that plan:
/// the case the check's own tests pin as valid by Shift alone.
fn checked_sapphire_case() -> (Design, RetargetPlan, RetargetCheck) {
    let design = brilliant_at(1.72);
    let target = target_at(1.7681);
    let crown = CrownShift {
        fraction: 0.33,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target, crown, &[]);
    let check = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Measure,
    });
    (design, plan, check)
}

/// The edit a front end that transports the check's angles and masts commits.
fn transported_edit(
    design: &Design,
    plan: &RetargetPlan,
    check: &RetargetCheck,
) -> Result<Edit, PreservationViolation> {
    let candidate = check
        .candidate
        .as_ref()
        .expect("a valid check carries its candidate");
    let proposal = plan
        .with_angles(design, &angle_differences(design, candidate))
        .proposal();
    apply_with_anchors(design, &proposal, &check.anchors)
}

#[test]
fn apply_with_anchors_is_one_undo_step_and_undoes_exactly() {
    let (mut design, plan, check) = checked_sapphire_case();
    assert!(check.allows_apply(), "{}", check.validity.headline());
    let original_design = design.clone();
    let anchors = check.anchors.clone();
    assert_ne!(anchors, Vec::new());

    let edit = transported_edit(&design, &plan, &check).expect("preserved retarget");
    assert!(matches!(edit, Edit::Batch(_)));

    let mut history = History::new();
    history.apply(&mut design, edit).expect("the batch applies");
    assert_ne!(design, original_design);
    for anchor in &anchors {
        assert_eq!(
            scale_reference_mast(&design, anchor.tier_index),
            Some(anchor.new_mast)
        );
    }

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design, original_design,
        "one undo restores angles and masts"
    );
    assert!(!history.can_undo(), "the retarget was one undo step");
}

#[test]
fn a_retarget_batch_reads_as_a_retarget_in_the_undo_list() {
    // The label of an anchored retarget batch comes from `describe_anchored_retarget`
    // (pleochroma-cut-core, edit/edit_type/retarget_labels.rs). This test is separate so
    // the undo-step test says only what its name states.
    let (design, plan, check) = checked_sapphire_case();
    let edit = transported_edit(&design, &plan, &check).expect("preserved retarget");
    assert_eq!(edit.describe(&design), "Retarget angles");
}

#[test]
fn apply_with_anchors_reproduces_the_checked_candidate_and_keeps_the_original_meets() {
    let (design, plan, check) = checked_sapphire_case();
    assert!(check.allows_apply(), "{}", check.validity.headline());
    assert_ne!(
        check.anchors,
        Vec::new(),
        "a pinned design needs its masts moved"
    );
    let candidate = check
        .candidate
        .as_ref()
        .expect("a valid check carries its candidate");

    // The check's own edit.
    let mut direct = design.clone();
    let checked = check.validated_edit(&design).expect("preserved retarget");
    History::new()
        .apply(&mut direct, checked)
        .expect("the batch applies");

    // The same state rebuilt from what a front end transports: the candidate's angles
    // as a proposal, plus the masts.
    let mut transported = design.clone();
    let edit = transported_edit(&design, &plan, &check)
        .expect("the transported angles and masts are preserved");
    History::new()
        .apply(&mut transported, edit)
        .expect("the batch applies");

    assert_eq!(transported, direct, "both routes give one state");
    assert_eq!(&transported, candidate, "and it is the checked candidate");
    MeetPreservationBaseline::capture(&design)
        .expect("the original captures")
        .validate(&transported, PreservationPolicy::RETARGET)
        .expect("the original meets survive");
}

#[test]
fn an_angle_only_proposal_on_a_pinned_design_is_refused() {
    // Turning pinned facets and leaving their masts alone splits the meets they take part
    // in (`the_hinge_keeps_the_girdle_where_the_plain_shift_destroys_it` pins the stone
    // damage); the edit must not be produced, and the refusal says the geometry broke rather
    // than that the design is stale or a relation failed.
    let design = brilliant();
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let violation = match apply_with_anchors(&design, &plan.proposal(), &[]) {
        Err(PreservationViolation::AtSurfaces { inner, .. }) => *inner,
        Err(other) => other,
        Ok(_) => panic!("an angle-only proposal on a pinned design is refused"),
    };
    assert!(
        !matches!(
            violation,
            PreservationViolation::StaleCandidate | PreservationViolation::Relation(_)
        ),
        "the refusal must be a geometry refusal, not {violation:?}"
    );
}

#[test]
fn an_anchor_for_a_missing_tier_is_stale() {
    let design = brilliant();
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let proposal = plan.proposal();
    let stale = [AnchorChange {
        tier_index: 99,
        old_mast: 1.0,
        new_mast: 1.1,
    }];
    let result = apply_with_anchors(&design, &proposal, &stale);
    assert!(
        matches!(result, Err(PreservationViolation::StaleCandidate)),
        "{result:?}"
    );
}
