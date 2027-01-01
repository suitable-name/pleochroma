//! Tests for the Snap to Teeth fix: rounding index positions onto the gear teeth as ONE undo
//! step, with its question when positions merge, facets are cut away or a tier loses its
//! meet point.

use super::{
    brilliant, closed, design_with,
    fixes::{apply, session_of},
    fractional, tier,
};
use crate::verdict::{FixAction, evaluate, plan_fix};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Edit, manufacturability::check_gear_quantization};

#[test]
fn snapping_wraps_past_the_last_tooth_and_merges_with_tooth_zero() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 48.0, 95.6],
    )]);
    let mut inputs = closed();
    inputs.warnings = check_gear_quantization(&design);
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.reasons.len(), 1);
    let finding = &verdict.reasons[0];
    assert!(
        finding.text.contains("the nearest tooth is 0)"),
        "{}",
        finding.text
    );
    assert_eq!(finding.fix, Some(FixAction::SnapToTeeth { tier: 0 }));

    let plan = plan_fix(&design, finding.fix.as_ref().expect("snap offered"), 1.62).expect("plans");
    assert_eq!(
        plan.edit,
        Edit::SetIndices {
            index: 0,
            indices: vec![0.0, 48.0],
            detached: vec![],
        }
    );
    let question = plan.confirm.expect("one facet merges");
    assert!(
        question.contains("0 and 95.6 land on tooth 0,"),
        "{question}"
    );
    assert!(question.contains("P1 loses 1 facet."), "{question}");
}

#[test]
fn a_detached_position_is_counted_once() {
    let mut design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 24.4],
    )]);
    design.tiers[0].detached = vec![24.4];
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect("plans");
    assert_eq!(
        plan.message,
        "Snapped 1 index position of P1 to the nearest gear tooth."
    );
    assert_eq!(
        plan.edit,
        Edit::SetIndices {
            index: 0,
            indices: vec![0.0, 24.0],
            detached: vec![24.0],
        }
    );
    let mut session = session_of(design.clone());
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers[0].detached, vec![24.0]);
    assert_eq!(session.history.len_undo(), 1);
    session.undo().expect("undoes");
    assert_eq!(session.design.tiers, design.tiers);
    assert!(!session.history.can_undo());
}

#[test]
fn a_position_that_is_not_a_number_is_refused_with_its_own_sentence() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, f64::NAN],
    )]);
    let refusal =
        plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect_err("no tooth for NaN");
    assert_eq!(
        refusal,
        "P1 has an index position that is not a number. Type it again in the tier form."
    );
    let mut inputs = closed();
    inputs.warnings = vec![fractional(0, "P1", f64::NAN)];
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.reasons.len(), 1);
    assert_eq!(
        verdict.reasons[0].text,
        "P1: an index position is not a number. Type it again in the tier form."
    );
    assert_eq!(verdict.reasons[0].fix, None);
}

#[test]
fn invalid_indices_block_the_whole_snap_but_only_on_their_own_tier() {
    let design = design_with(vec![
        tier(
            "P1",
            -41.0,
            MeetConstraint::ScaleReference(0.5),
            &[24.4, f64::INFINITY, f64::NEG_INFINITY, 47.6],
        ),
        tier("P2", -42.0, MeetConstraint::ScaleReference(0.4), &[12.2]),
    ]);
    let refusal = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62)
        .expect_err("cannot partially snap P1");
    assert!(refusal.contains("not a number"), "{refusal}");
    let mut inputs = closed();
    inputs.warnings = check_gear_quantization(&design);
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.reasons.len(), 2);
    assert_eq!(
        verdict.reasons[0].text,
        "P1: 2 index positions are not a number. Type them again in the tier form."
    );
    assert_eq!(verdict.reasons[0].fix, None);
    assert!(verdict.reasons[1].text.contains("nearest tooth is 12)"));
    assert_eq!(
        verdict.reasons[1].fix,
        Some(FixAction::SnapToTeeth { tier: 1 })
    );
}

#[test]
fn snapping_without_a_gear_is_refused() {
    let mut design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 24.4],
    )]);
    design.meta.gear_teeth = 0;
    assert_eq!(
        check_gear_quantization(&design),
        [] as [pleochroma_cut_core::ManufacturabilityWarning; 0]
    );
    let refusal =
        plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect_err("no wheel");
    assert_eq!(
        refusal,
        "The design states no gear, so there are no teeth to snap to."
    );
}

#[test]
fn snapping_on_a_reversed_wheel_tracks_only_marks_of_authored_positions() {
    let mut design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[40.0, -0.6, 79.2, 0.4, 80.0, 20.4],
    )]);
    design.meta.gear_teeth = -80;
    // 20.3 rounds to 20 but is not a mark on 20.4. The last mark has no surviving tooth.
    design.tiers[0].detached = vec![79.2, -0.6, 80.0, 20.3, 10.7];
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect("plans");
    assert_eq!(
        plan.edit,
        Edit::SetIndices {
            index: 0,
            indices: vec![40.0, 79.0, 0.0, 20.0],
            detached: vec![79.0, 0.0],
        }
    );
    let question = plan.confirm.expect("both mergers need approval");
    assert!(
        question.starts_with("Snap 4 index positions of P1"),
        "{question}"
    );
    assert!(
        question.contains("-0.6 and 79.2 land on tooth 79,"),
        "{question}"
    );
    assert!(
        question.contains("0.4 and 80 land on tooth 0,"),
        "{question}"
    );
}

#[test]
fn a_detached_mark_follows_the_retained_position_within_tooth_tolerance() {
    let near = 96.0 + 5e-10;
    let mut design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[near, 48.0, 0.4],
    )]);
    design.tiers[0].detached = vec![0.4 + 5e-10];
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect("plans");
    assert_eq!(
        plan.edit,
        Edit::SetIndices {
            index: 0,
            indices: vec![near, 48.0],
            detached: vec![near],
        }
    );
    let question = plan.confirm.expect("the first position is retained");
    assert!(
        question.starts_with("Snap 1 index position of P1"),
        "{question}"
    );
    assert!(question.contains("land on tooth 0,"), "{question}");
}

#[test]
fn snapping_moves_each_off_gear_position_to_its_tooth_as_one_undo_step() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 24.4, 47.6, 72.0],
    )]);
    let original = design.clone();
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect("plans");
    assert_eq!(
        plan.edit,
        Edit::SetIndices {
            index: 0,
            indices: vec![0.0, 24.0, 48.0, 72.0],
            detached: Vec::new(),
        }
    );
    assert!(
        plan.message.contains("Snapped 2 index positions of P1"),
        "{}",
        plan.message
    );
    // One tier, nothing merges and nothing is lost: there is nothing to ask.
    assert_eq!(plan.confirm, None);

    let mut session = session_of(design);
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers[0].indices, vec![0.0, 24.0, 48.0, 72.0]);
    assert_eq!(session.history.len_undo(), 1, "one undo step");
    session.undo().expect("undoes");
    assert_eq!(session.design.tiers, original.tiers);
    assert!(!session.history.can_undo());
}

#[test]
fn snapping_leaves_the_order_and_merges_positions_that_land_on_one_tooth() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[48.0, 24.2, 24.4, 0.0],
    )]);
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect("plans");
    let Edit::SetIndices { indices, .. } = plan.edit else {
        panic!("a snap is one SetIndices");
    };
    assert_eq!(indices, vec![48.0, 24.0, 0.0]);
}

#[test]
fn snap_to_teeth_moves_a_halfway_position_up() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 12.5],
    )]);
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect("plans");
    let Edit::SetIndices { indices, .. } = plan.edit else {
        panic!("a snap is one SetIndices");
    };
    assert_eq!(
        indices,
        vec![0.0, 13.0],
        "a position exactly halfway between teeth goes up to the next tooth"
    );
}

#[test]
fn snapping_refuses_when_every_position_is_on_a_tooth() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0, 24.0],
    )]);
    let refusal =
        plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect_err("nothing to snap");
    assert!(refusal.contains("already on a gear tooth"), "{refusal}");
    // A tier that is gone is a stale verdict, not a panic.
    assert!(plan_fix(&design, &FixAction::SnapToTeeth { tier: 9 }, 1.62).is_err());
}

#[test]
fn snapping_two_positions_onto_one_tooth_asks_and_names_the_lost_facet() {
    let design = design_with(vec![tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[48.0, 24.2, 24.4, 0.0],
    )]);
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: 0 }, 1.62).expect("plans");
    let question = plan
        .confirm
        .expect("a merged position is asked about first");
    assert!(
        question.starts_with("Snap 2 index positions of P1 to the nearest gear tooth?"),
        "{question}"
    );
    assert!(
        question.contains("24.2 and 24.4 land on tooth 24"),
        "{question}"
    );
    assert!(question.contains("loses 1 facet"), "{question}");
}

#[test]
fn snapping_a_tier_on_half_teeth_never_goes_through_unasked() {
    let mut design = brilliant();
    let lower_girdle = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Lower Girdle")
        .expect("the template has a Lower Girdle tier");
    for index in &mut design.tiers[lower_girdle].indices {
        *index += 0.5;
    }
    match plan_fix(
        &design,
        &FixAction::SnapToTeeth { tier: lower_girdle },
        1.54,
    ) {
        Err(refusal) => assert!(refusal.contains("would break the stone"), "{refusal}"),
        Ok(plan) => {
            let question = plan
                .confirm
                .expect("snapping the half-tooth tier asks before it goes through");
            assert!(
                design
                    .tiers
                    .iter()
                    .any(|tier| question.contains(tier.name.as_str())),
                "the question names a tier: {question}"
            );
        }
    }
}
