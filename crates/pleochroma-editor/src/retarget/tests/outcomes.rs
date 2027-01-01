//! Retarget outcomes as checked and displayed, compared with the delivered tiers.

use super::{
    CrownShift, Design, MeetConstraint, RetargetPlan, apply_and_gate::pointed_brilliant_shift,
    brilliant_at, brilliant_with_a_follower, plan_for, shift_for, target_at, tier_named,
};
use crate::retarget::{
    AnchorChange,
    check::{CheckInputs, MetricsRequest, RetargetCheck, check_retarget},
    validity::{InvalidReason, RetargetStrategy, RetargetValidity, ValidityStatus, analyze},
    view::{CheckState, CheckView},
};

fn checked(design: &Design, plan: &RetargetPlan) -> RetargetCheck {
    check_retarget(&CheckInputs {
        design,
        plan,
        current_gem: None,
        girdle: None,
        metrics: MetricsRequest::Skip,
    })
}

fn assert_caption(
    check: &RetargetCheck,
    strategy: RetargetStrategy,
    caption: &str,
    state: CheckState,
) {
    assert_eq!(check.validity.strategy, strategy);
    assert_eq!(check.validity.strategy.label(), caption);
    let view = CheckView::from_check(check);
    assert_eq!(view.strategy, caption);
    assert_eq!(view.state, state);
    assert_eq!(view.state.allows_apply(), check.allows_apply());
}

#[test]
fn a_shift_with_no_geometry_change_says_the_angles_and_pins_are_unchanged() {
    let design = brilliant_at(1.72);
    // Both an identical material and a different material with more margin leave the
    // listed pavilion tiers where they are.
    for index in [1.72, 1.7681] {
        let plan = shift_for(&design, &target_at(index), CrownShift::default(), &[]);
        assert!(plan.moving_count() > 0);
        let check = checked(&design, &plan);
        assert!(check.allows_apply(), "{}", check.validity.headline());
        let candidate = check.candidate.as_ref().expect("an unchanged candidate");
        assert_eq!(candidate, &design);
        assert!(candidate.tier_ids_eq(&design));
        for (old, new) in design.tiers.iter().zip(&candidate.tiers) {
            assert_eq!(old.angle_deg.to_bits(), new.angle_deg.to_bits());
            assert_eq!(pin_bits(&old.constraint), pin_bits(&new.constraint));
        }
        assert_eq!(check.anchors, [] as [AnchorChange; 0]);
        assert_caption(
            &check,
            RetargetStrategy::Unchanged,
            "The angles and pinned depths are unchanged.",
            CheckState::Valid,
        );
    }
}

fn assert_unavailable(design: &Design, check: &RetargetCheck, state: CheckState) {
    assert!(check.candidate.is_none());
    assert_eq!(check.anchors, [] as [AnchorChange; 0]);
    assert!(!check.allows_apply());
    assert!(check.validated_edit(design).is_err());
    assert_caption(
        check,
        RetargetStrategy::Failed,
        "No retargeted design is available to apply.",
        state,
    );
}

#[test]
fn a_valid_verdict_without_its_candidate_cannot_enable_apply() {
    let design = brilliant_at(1.72);
    let plan = shift_for(&design, &target_at(1.72), CrownShift::default(), &[]);
    let mut check = checked(&design, &plan);
    assert_eq!(check.validity.status, ValidityStatus::Valid);
    assert!(check.allows_apply());
    assert_eq!(check.candidate.take().as_ref(), Some(&design));

    assert!(!check.allows_apply());
    assert!(check.validated_edit(&design).is_err());
    let view = CheckView::from_check(&check);
    assert_eq!(view.state, CheckState::Unchecked);
    assert!(!view.state.allows_apply());
    assert_eq!(view.headline, "The check returned no candidate.");
    assert_eq!(view.strategy, "No retargeted design is available to apply.");
}

#[test]
fn a_refused_relation_reports_no_design_to_apply() {
    let (design, main, _) = brilliant_with_a_follower();
    // The lower girdle must follow the main by another 1.5 degrees, beyond vertical.
    let plan = plan_for(&design, &target_at(1.7681), CrownShift::fixed(), &[])
        .with_angles(&design, &[(main, -89.0)]);
    let check = checked(&design, &plan);
    assert_eq!(check.validity.status, ValidityStatus::Invalid);
    assert!(matches!(
        check.validity.reasons.as_slice(),
        [InvalidReason::RelationFails(_)]
    ));
    assert_unavailable(&design, &check, CheckState::Invalid);
}

#[test]
fn an_unchecked_source_reports_no_design_to_apply() {
    let mut design = brilliant_at(1.72);
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let plan = plan_for(&design, &target_at(1.7681), CrownShift::default(), &[]);
    let check = checked(&design, &plan);
    assert_eq!(check.validity.status, ValidityStatus::Unchecked);
    assert_unavailable(&design, &check, CheckState::Unchecked);
}

const fn pin_bits(constraint: &MeetConstraint) -> u64 {
    let MeetConstraint::ScaleReference(mast) = constraint else {
        panic!("expected a pinned tier");
    };
    mast.to_bits()
}

#[test]
fn an_angle_only_shift_turns_the_targeted_main_and_leaves_every_pin_in_place() {
    let (design, plan) = pointed_brilliant_shift();
    let check = checked(&design, &plan);
    assert!(check.allows_apply(), "{}", check.validity.headline());
    let candidate = check.candidate.as_ref().expect("a pointed brilliant");
    let main = tier_named(&design, "Pavilion Main");
    assert!(candidate.tiers[main].angle_deg < design.tiers[main].angle_deg);
    assert_eq!(candidate.tier_targets, design.tier_targets);
    assert_eq!(candidate.tiers.len(), design.tiers.len());
    for (old, new) in design.tiers.iter().zip(&candidate.tiers) {
        assert_eq!(pin_bits(&old.constraint), pin_bits(&new.constraint));
    }
    assert_eq!(check.anchors, [] as [AnchorChange; 0]);
    assert_caption(
        &check,
        RetargetStrategy::AnglesOnly,
        "Only the angles change. Pinned depths stay the same.",
        CheckState::Valid,
    );
}

#[test]
fn a_refit_turns_the_pavilion_and_changes_both_a_break_pin_and_the_table_pin() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), CrownShift::default(), &[]);
    let check = checked(&design, &plan);
    assert!(check.allows_apply(), "{}", check.validity.headline());
    let candidate = check.candidate.as_ref().expect("a refitted brilliant");
    let lower = tier_named(&design, "Lower Girdle");
    let table = tier_named(&design, "Table");
    assert_ne!(
        candidate.tiers[lower].angle_deg,
        design.tiers[lower].angle_deg
    );
    assert_eq!(
        candidate.tiers[table].angle_deg,
        design.tiers[table].angle_deg
    );
    for tier in [lower, table] {
        assert_ne!(
            pin_bits(&design.tiers[tier].constraint),
            pin_bits(&candidate.tiers[tier].constraint)
        );
        assert!(check.anchors.iter().any(|change| change.tier_index == tier));
    }
    assert_caption(
        &check,
        RetargetStrategy::AnchoredRefit,
        "The retarget adjusts pinned depths and refits the table or culet.",
        CheckState::Valid,
    );
}

#[test]
fn the_verdict_describes_the_delivered_pins_even_when_the_attempt_suggests_otherwise() {
    let mut design = brilliant_at(1.72);
    let original = analyze(&design, true).expect("the brilliant closes");
    let same = Ok(original.clone());
    for attempted in [RetargetStrategy::Anchored, RetargetStrategy::Optimized] {
        let unchanged = RetargetValidity::judged(&original, &same, Vec::new(), attempted);
        assert!(unchanged.allows_apply());
        assert_eq!(unchanged.strategy, RetargetStrategy::Unchanged);
    }

    // Change just the table pin. An angle-only seed cannot describe this result.
    let table = tier_named(&design, "Table");
    let lowered = MeetConstraint::ScaleReference(0.20);
    assert_ne!(design.tiers[table].constraint, lowered);
    design.tiers[table].constraint = lowered;
    let candidate = analyze(&design, false).expect("the lowered table closes");
    let adjusted = RetargetValidity::judged(
        &original,
        &Ok(candidate),
        Vec::new(),
        RetargetStrategy::AnglesOnly,
    );
    assert_eq!(adjusted.strategy, RetargetStrategy::Anchored);
}

#[test]
fn a_candidate_with_fewer_tiers_cannot_pass_as_unchanged() {
    let mut design = brilliant_at(1.72);
    let original = analyze(&design, true).expect("the brilliant closes");
    // A comparison of the common prefix alone would overlook the removal of
    // the lower girdle and culet because every surviving tier matches exactly.
    let end = tier_named(&design, "Pavilion Main") + 1;
    assert!(end < design.tiers.len());
    design.tiers.truncate(end);
    design.tier_ids.truncate(end);
    let pointed = analyze(&design, false).expect("the pavilion mains close at a point");
    let verdict = RetargetValidity::judged(
        &original,
        &Ok(pointed),
        Vec::new(),
        RetargetStrategy::Unchanged,
    );
    assert_eq!(verdict.status, ValidityStatus::Invalid);
    assert_eq!(verdict.strategy, RetargetStrategy::Failed);
    assert!(!verdict.allows_apply());
    assert!(matches!(
        verdict.reasons.as_slice(),
        [InvalidReason::IncomparableDesigns]
    ));
}
