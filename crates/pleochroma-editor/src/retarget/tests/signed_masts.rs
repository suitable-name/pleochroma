//! An authored mast carries a sign, while its plane uses the distance from the origin.

use super::{CrownShift, Design, History, brilliant_at, plan_for, target_at, tier_named};
use crate::retarget::{
    AnchorChange, RetargetProposal,
    anchors::{anchored_candidate_for, anchored_candidate_split, angle_differences},
    apply_with_anchors,
    check::{CheckInputs, MetricsRequest, RetargetCheck, check_retarget},
    refit::refit_flats,
    validity::{RetargetStrategy, analyze},
};
use pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference;
use pleochroma_cut_core::{
    TierTarget, design::girdle_band::corner_resolution, meet_preservation::PreservationViolation,
};

fn reported(changes: &[AnchorChange], after: &Design, tier: usize, old: f64) -> f64 {
    let mut matching = changes.iter().filter(|change| change.tier_index == tier);
    let change = matching.next().expect("missing mast change");
    assert!(matching.next().is_none(), "duplicate change for {tier}");
    assert_eq!(change.old_mast.to_bits(), old.to_bits());
    assert_eq!(
        after.tiers[tier].constraint,
        ScaleReference(change.new_mast),
        "the report must reproduce the authored value"
    );
    assert_eq!(change.new_mast.is_sign_negative(), old.is_sign_negative());
    assert!(change.new_mast.is_finite() && change.new_mast != 0.0);
    assert_ne!(change.new_mast.abs(), old.abs());
    change.new_mast
}

#[test]
fn split_adds_half_the_band_to_the_magnitude_and_reports_the_signed_table() {
    let split_table = |old: f64, expected: f64| {
        let mut design = brilliant_at(1.72);
        let table = tier_named(&design, "Table");
        design.tiers[table].constraint = ScaleReference(old);
        let original = analyze(&design, true).expect("the table is live");
        let split = original.split_at_girdle(0.10);
        let (candidate, changes) = anchored_candidate_split(&design, &[], &split, 0.05).unwrap();
        let new = reported(&changes, &candidate, table, old);
        assert!((new - expected).abs() <= f64::EPSILON, "got {new}");
        let after = analyze(&candidate, false).expect("split stone closes");
        let ring = after
            .flats
            .iter()
            .find(|flat| flat.tier_index == table)
            .unwrap();
        // The plane builder stores offsets at f32 precision.
        assert!((ring.height - 0.45).abs() <= f64::from(f32::EPSILON));
        after.planes
    };
    assert_eq!(split_table(-0.40, -0.45), split_table(0.40, 0.45));
}

#[test]
fn a_negative_break_facet_carries_its_neighbour_on_the_same_plane_as_a_positive_one() {
    let turn = |sign: f64| {
        let mut design = brilliant_at(1.72);
        let lower = tier_named(&design, "Lower Girdle");
        let main = tier_named(&design, "Pavilion Main");
        design.tiers[lower].constraint = ScaleReference(sign * 0.68);
        design.tiers[main].constraint = ScaleReference(sign * 0.67);
        let original = analyze(&design, true).unwrap();
        let (candidate, changes) =
            anchored_candidate_for(&design, &[(lower, -43.5)], &original).unwrap();
        assert_eq!(candidate.tiers[lower].angle_deg, -43.5);
        assert_eq!(candidate.tiers[main].angle_deg, -41.0);
        reported(&changes, &candidate, lower, sign * 0.68);
        reported(&changes, &candidate, main, sign * 0.67);
        let after = analyze(&candidate, false).expect("turned stone closes");
        let pivot = original.hinges[&lower].point;
        assert!(after.ranges[lower].clone().any(|i| {
            let (normal, offset) = after.planes[i];
            (normal.dot(pivot) - offset).abs() <= corner_resolution(&after.planes)
        }));
        after.planes
    };
    assert_eq!(turn(-1.0), turn(1.0));
}

#[test]
fn refit_recovers_the_negative_table_height_from_its_area() {
    let mut design = brilliant_at(1.72);
    let table = tier_named(&design, "Table");
    design.tiers[table].constraint = ScaleReference(-0.40);
    let original = analyze(&design, true).unwrap();
    // Only the table changes, so exactly the old height gives the old area.
    design.tiers[table].constraint = ScaleReference(-0.20);
    let lowered = analyze(&design, false).unwrap();
    let refits = refit_flats(&design, &lowered, &original, &|| false);
    let new = refits
        .iter()
        .find(|fit| fit.tier_index == table)
        .unwrap()
        .new_mast;
    assert!((new + 0.40).abs() <= f64::from(f32::EPSILON), "got {new}");
}

fn checked(design: &Design, crown: CrownShift) -> (RetargetCheck, RetargetProposal) {
    let plan = plan_for(design, &target_at(1.7681), crown, &[]);
    let check = check_retarget(&CheckInputs {
        girdle: None,
        design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    assert!(check.allows_apply(), "{}", check.validity.headline());
    let candidate = check.candidate.as_ref().unwrap();
    let proposal = plan
        .with_angles(design, &angle_differences(design, candidate))
        .proposal();
    (check, proposal)
}

fn apply_and_undo(design: &Design, check: &RetargetCheck, proposal: &RetargetProposal) {
    let candidate = check.candidate.as_ref().unwrap();
    for edit in [
        check.validated_edit(design).expect("checked candidate"),
        apply_with_anchors(design, proposal, &check.anchors).expect("transported anchors"),
    ] {
        let mut applied = design.clone();
        let mut history = History::new();
        history.apply(&mut applied, edit).unwrap();
        assert_eq!(&applied, candidate);
        assert!(history.undo(&mut applied).unwrap());
        assert_eq!(&applied, design);
        assert!(!history.can_undo());
    }
}

#[test]
fn checked_refit_preserves_negative_masts_through_projection_apply_and_undo() {
    let mut design = brilliant_at(1.72);
    let table = tier_named(&design, "Table");
    let lower = tier_named(&design, "Lower Girdle");
    let (positive, _) = checked(&design, CrownShift::default());
    design.tiers[table].constraint = ScaleReference(-0.32);
    design.tiers[lower].constraint = ScaleReference(-0.68);
    let (check, proposal) = checked(&design, CrownShift::default());
    assert_eq!(check.validity.strategy, RetargetStrategy::AnchoredRefit);
    let candidate = check.candidate.as_ref().unwrap();
    let new = reported(&check.anchors, candidate, table, -0.32);
    assert!(new > -0.32, "the table follows the shallower crown");
    reported(&check.anchors, candidate, lower, -0.68);
    let sibling = positive.candidate.as_ref().unwrap();
    assert_eq!(
        analyze(candidate, false).unwrap().planes,
        analyze(sibling, false).unwrap().planes
    );
    apply_and_undo(&design, &check, &proposal);

    // Keep the sign-flipped candidate geometrically identical to isolate preflight.
    for bad in [-new, 0.0, -0.0, f64::NEG_INFINITY, f64::NAN] {
        let mut forged = check.clone();
        forged.candidate.as_mut().unwrap().tiers[table].constraint = ScaleReference(bad);
        let change = forged
            .anchors
            .iter_mut()
            .find(|a| a.tier_index == table)
            .unwrap();
        change.new_mast = bad;
        assert!(forged.validated_edit(&design).is_err());
        assert!(matches!(
            apply_with_anchors(&design, &proposal, &forged.anchors),
            Err(PreservationViolation::StaleCandidate)
        ));
    }
    let mut stale = check.anchors;
    stale
        .iter_mut()
        .find(|a| a.tier_index == table)
        .unwrap()
        .old_mast = 0.32;
    assert!(matches!(
        apply_with_anchors(&design, &proposal, &stale),
        Err(PreservationViolation::StaleCandidate)
    ));
}

#[test]
fn a_negative_pavilion_turn_leaves_a_depth_target_and_its_storage_untouched() {
    let mut design = brilliant_at(1.72);
    let table = tier_named(&design, "Table");
    let lower = tier_named(&design, "Lower Girdle");
    design.tiers[lower].constraint = ScaleReference(-0.68);
    design.girdle_diameter_mm = Some(6.5);
    // An older target can have a nonzero seed. Both seed and replacement are
    // valid positive pins in isolation, so only target ownership forbids the edit.
    design.tiers[table].constraint = ScaleReference(0.33);
    let target = TierTarget::DepthMm(0.32 * 6.5 / 2.0);
    design.tier_targets.insert(design.tier_ids[table], target);
    let (mut check, proposal) = checked(&design, CrownShift::fixed());
    let candidate = check.candidate.as_ref().unwrap();
    reported(&check.anchors, candidate, lower, -0.68);
    assert_eq!(candidate.tier_target(table), Some(target));
    assert_eq!(candidate.tiers[table], design.tiers[table]);
    assert!(
        check
            .anchors
            .iter()
            .all(|change| change.tier_index != table)
    );
    apply_and_undo(&design, &check, &proposal);

    // Even writing the resolved depth into the placeholder changes authorship.
    check.candidate.as_mut().unwrap().tiers[table].constraint = ScaleReference(0.32);
    assert!(check.validated_edit(&design).is_err());
    check.anchors.push(AnchorChange {
        tier_index: table,
        old_mast: 0.33,
        new_mast: 0.32,
    });
    assert!(matches!(
        apply_with_anchors(&design, &proposal, &check.anchors),
        Err(PreservationViolation::StaleCandidate)
    ));
}
