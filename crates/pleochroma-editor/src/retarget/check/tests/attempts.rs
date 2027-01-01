//! Tests of the attempts: the refit, the girdle ladder, the floor passes and the attempts
//! whose tiers follow a relation.
//!
//! The check holds the pavilion floor for the facets that follow a relation too.

use super::*;
use crate::retarget::{
    check::attempts::{FLOOR_PASSES, ask_for_floor, choose, ladder_applies, thickening_can_cure},
    plan::{build_shift_plan_from, pavilion_floor_deg, source_index},
    test_fixtures::{brilliant_with_a_follower, follow, selection_at},
};
use pleochroma_cut_core::{design::RelationError, meet_preservation::PreservationViolation};
use std::cell::Cell;

#[test]
fn checks_distinguish_the_plane_limit_an_invalid_tier_and_an_uncapturable_original() {
    use pleochroma::geometry::meet_solver::{NonFiniteField, SolveError};

    let design = brilliant();
    let target = resolved(&selection_named("Sapphire"));
    let check = |live: &Design| {
        let plan = plan_for(live, &target, CrownShift::default(), &[]);
        let inputs = CheckInputs {
            design: live,
            plan: &plan,
            current_gem: None,
            girdle: None,
            metrics: MetricsRequest::Skip,
        };
        run_check(&inputs, None, &|| false).expect("a completed check")
    };
    let (analysis, accepted) = check(&design);
    assert!(analysis.is_ok());
    assert_eq!(accepted.validity.status, ValidityStatus::Valid);
    assert_eq!(accepted.validity.reasons, [] as [InvalidReason; 0]);
    assert!(accepted.allows_apply());
    let refused = |live: &Design, reason: InvalidReason, sentence: &str| {
        let (analysis, result) = check(live);
        assert_eq!(analysis.as_ref().as_ref().unwrap_err(), &reason);
        assert_eq!(result.validity.status, ValidityStatus::Unchecked);
        assert_eq!(result.validity.reasons, [reason]);
        assert_eq!(
            result.validity.headline(),
            format!("Could not check this change. The current design has a problem: {sentence}")
        );
        assert!(!result.allows_apply());
        assert!(result.candidate.is_none());
        assert!(result.baseline.is_none());
    };

    // Six blank faces plus 1, 401, 8, 16, 16, 8, 16 and 1 instances.
    let mut over = design.clone();
    over.tiers[1].indices = (0..401).map(f64::from).collect();
    refused(
        &over,
        InvalidReason::Solve(SolveError::TooManyPlanes {
            planes: 473,
            max: 400,
        }),
        "The design exceeds the solver's plane limit. Reduce symmetry or split the design.",
    );
    let mut bad = design.clone();
    bad.tiers[6].indices[0] = f64::NAN;
    refused(
        &bad,
        InvalidReason::Solve(SolveError::NonFiniteInput {
            tier: 6,
            field: NonFiniteField::Index,
        }),
        "Enter a finite index for tier 7 and check again.",
    );

    // The pinned cuts still solve. The shifted rough and the cuts have no common volume.
    let mut empty = design;
    empty.preform_y_offset = 12.0;
    assert_eq!(
        analyze(&empty, false).unwrap_err(),
        InvalidReason::NotClosed
    );
    refused(
        &empty,
        InvalidReason::BaselineUnavailable(PreservationViolation::InvalidBaseline(
            "the stone is not closed".into(),
        )),
        "Cannot establish the original meets: the stone is not closed.",
    );
}

#[test]
fn a_follower_the_check_turned_under_its_floor_is_reported() {
    let mut design = brilliant_at(1.72);
    let lower = tier_named(&design, "Lower Girdle");
    follow(&mut design, lower, "[Pavilion Main] - 3");
    let target = resolved(&selection_at(1.544));
    let plan = crate::retarget::build_shift_plan(&design, &target, CrownShift::default(), &[])
        .expect("valid source index");
    assert!(plan.holds_floor);
    let follower = plan
        .rows
        .iter()
        .find(|row| row.follows.is_some())
        .expect("the follower is listed");
    assert_eq!(follower.tier_index, lower);
    let floor = pleochroma_cut_core::critical_angle_deg(1.544) + 2.0;
    assert!(
        follower.new_angle.abs() >= floor - 1e-9,
        "the plan puts the follower on its floor: {} against {floor}",
        follower.new_angle.abs()
    );

    let mut checked = design.clone();
    for row in plan.rows.iter().filter(|row| row.moves) {
        checked.tiers[row.tier_index].angle_deg = row.new_angle;
    }
    let under = follower.new_angle.abs() - 0.01;
    checked.tiers[lower].angle_deg = -under;
    let short = super::super::floor_shortfalls(&plan, &checked);
    let (reported, shortfall) = short
        .iter()
        .copied()
        .find(|&(index, _)| index == lower)
        .unwrap_or_else(|| panic!("the follower is reported under its floor: {short:?}"));
    assert_eq!(reported, lower);
    assert!(
        (shortfall - 0.01).abs() < 1e-6,
        "0.01 degrees under, not {shortfall}"
    );
}

#[test]
fn a_short_decreasing_follower_asks_for_a_shallower_driver() {
    use crate::retarget::tests::opposing::{delivered, pavilion};

    let mut live = pavilion(45.0, "86 - [P1]");
    live.tiers.push(ConstraintTier {
        name: "P4".to_owned(),
        angle_deg: -47.0,
        ..live.tiers[0].clone()
    });
    live.ensure_tier_ids();
    let plan = build_shift_plan_from(&live, 1.72, &target_at(1.544), CrownShift::fixed())
        .expect("valid source index");
    assert_eq!(plan.floor_error, None);
    let moves = plan.moving_angles();
    let &[(0, driver), (3, unrelated)] = moves.as_slice() else {
        panic!("only P1 and P4 move independently: {moves:?}");
    };

    // The retry loop reads the delivered angles and verdict only. Supply the analysis
    // payload from a closed stone and model a projection that always steepens P1 by
    // the same amount, taking the first delivery to 43.7 and hence P3 to 42.3.
    let analysis = analyze(&brilliant(), false).expect("the brilliant solves and closes");
    let offset = 43.7 - driver.abs();
    let project = |request: f64| {
        let mut stone = delivered(&live, offset - request);
        stone.tiers[3].angle_deg = unrelated;
        Attempt::unchanged(&stone, &analysis)
    };
    let first = project(driver);
    let floor = (1.0 / 1.544_f64).asin().to_degrees() + 2.0;
    let short = floor_shortfalls(&plan, &first.design);
    assert_eq!(short.len(), 1);
    assert_eq!(short[0].0, 2);
    assert!((short[0].1 - (floor - 42.3)).abs() < 1e-11);

    let mut requests = Vec::new();
    let mut retry = |asked: &[(usize, f64)]| -> Result<Option<Attempt>, RelationError> {
        let &[(0, angle), (3, other)] = asked else {
            panic!("a retry changes neither the drivers nor their order: {asked:?}");
        };
        assert_eq!(other.to_bits(), unrelated.to_bits());
        assert!(angle < 0.0, "the driver stays on the pavilion side");
        requests.push(angle);
        Ok(Some(project(angle)))
    };
    let result = ask_for_floor(&live, &plan, first, moves, &mut retry)
        .expect("the retry runs to completion");
    assert_ne!(requests, [] as [f64; 0]);
    assert!(requests[0] > driver, "a steeper P1 only lowers P3");
    let stone = &result.design;
    let magnitude = -stone.tiers[0].angle_deg;
    assert!(
        (floor + 1.0..=86.0 - floor).contains(&magnitude),
        "{magnitude}"
    );
    assert!((stone.tiers[1].angle_deg + (magnitude - 1.0)).abs() < 1e-11);
    assert!((stone.tiers[2].angle_deg + (86.0 - magnitude)).abs() < 1e-11);
    assert_eq!(floor_shortfalls(&plan, stone), [] as [(usize, f64); 0]);
}

/// A Shift plan to Quartz for `design`, which holds the pavilion floor.
fn quartz_shift_plan(design: &Design) -> RetargetPlan {
    let n_from = source_index(design, &[]).expect("Diamond has a catalog index");
    let target = resolved(&selection_named("Quartz"));
    build_shift_plan_from(design, n_from, &target, CrownShift::default())
        .expect("valid source index")
}

/// The standard brilliant with its Pavilion Main angle `under` degrees below the floor the
/// plan sets for it.
fn pavilion_main_under_its_floor(plan: &RetargetPlan, under: f64) -> Design {
    let mut design = brilliant();
    let main = tier_named(&design, "Pavilion Main");
    let row = plan
        .rows
        .iter()
        .find(|row| row.name == "Pavilion Main")
        .expect("the brilliant has a pavilion main");
    assert!(row.moves, "the pavilion main moves in the shift");
    let floor = pavilion_floor_deg(row.old_angle, plan.n_from, plan.n_to);
    design.tiers[main].angle_deg = -(floor - under);
    design
}

#[test]
fn a_facet_that_does_not_answer_the_ask_is_asked_once() {
    let live = brilliant();
    let original = analyze(&live, false).expect("the brilliant solves and closes");
    let plan = quartz_shift_plan(&live);
    assert!(plan.holds_floor);
    let stone = pavilion_main_under_its_floor(&plan, 0.01);
    let first = Attempt::unchanged(&stone, &original);
    let calls = Cell::new(0usize);
    let mut retry = |_moves: &[(usize, f64)]| -> Result<Option<Attempt>, RelationError> {
        calls.set(calls.get() + 1);
        Ok(Some(Attempt::unchanged(&stone, &original)))
    };
    let result = ask_for_floor(&live, &plan, first, plan.moving_angles(), &mut retry)
        .expect("a stone comes back");
    assert_eq!(
        calls.get(),
        1,
        "a stone that does not answer the ask is not asked again"
    );
    assert_eq!(result.design, stone);
}

#[test]
fn of_two_equally_short_stones_the_first_stands() {
    let live = brilliant();
    let original = analyze(&live, false).expect("the brilliant solves and closes");
    let plan = quartz_shift_plan(&live);
    let stone = pavilion_main_under_its_floor(&plan, 0.01);
    let mut later = stone.clone();
    let crown = tier_named(&later, "Crown Main");
    later.tiers[crown].angle_deg += 0.5;
    assert_ne!(later, stone, "the later stone is a different design");
    let first = Attempt::unchanged(&stone, &original);
    let calls = Cell::new(0usize);
    let mut retry = |_moves: &[(usize, f64)]| -> Result<Option<Attempt>, RelationError> {
        calls.set(calls.get() + 1);
        Ok(Some(Attempt::unchanged(&later, &original)))
    };
    let result = ask_for_floor(&live, &plan, first, plan.moving_angles(), &mut retry)
        .expect("a stone comes back");
    assert_eq!(calls.get(), 1);
    assert_eq!(
        result.design, stone,
        "the earlier of two equal stones stands"
    );
}

#[test]
fn a_refused_retry_ends_the_asking_with_the_last_valid_stone() {
    let live = brilliant();
    let original = analyze(&live, false).expect("the brilliant solves and closes");
    let plan = quartz_shift_plan(&live);
    let stone = pavilion_main_under_its_floor(&plan, 0.01);
    let first = Attempt::unchanged(&stone, &original);
    let calls = Cell::new(0usize);
    let mut retry = |_moves: &[(usize, f64)]| -> Result<Option<Attempt>, RelationError> {
        calls.set(calls.get() + 1);
        let mut refused = Attempt::unchanged(&stone, &original);
        refused.reasons.push(InvalidReason::GirdleGone);
        Ok(Some(refused))
    };
    let result = ask_for_floor(&live, &plan, first, plan.moving_angles(), &mut retry)
        .expect("a stone comes back");
    assert_eq!(calls.get(), 1);
    assert_eq!(result.design, stone);
}

#[test]
fn a_refused_refit_without_a_stone_does_not_hide_the_girdle_reason() {
    let live = brilliant();
    let stone = analyze(&live, false).expect("the brilliant solves and closes");
    let girdle_reason = InvalidReason::GirdleThinAtCorners {
        was_percent: 4.0,
        now_percent: 0.0,
    };
    let projection_reason = InvalidReason::ProjectionFailed(PreservationViolation::Unrepresentable);
    let plain = Attempt {
        design: live.clone(),
        requested: live.clone(),
        anchors: Vec::new(),
        strategy: RetargetStrategy::Anchored,
        analysis: Ok(stone),
        reasons: vec![girdle_reason.clone()],
        girdle_step: None,
        meets_kept: true,
    };
    let refit = Attempt {
        design: live.clone(),
        requested: live,
        anchors: Vec::new(),
        strategy: RetargetStrategy::AnchoredRefit,
        analysis: Err(projection_reason.clone()),
        reasons: vec![projection_reason.clone()],
        girdle_step: None,
        meets_kept: true,
    };
    let rung = choose(plain, refit);
    assert!(
        rung.attempt.analysis.is_ok(),
        "the refused attempt with a stone is kept"
    );
    assert_eq!(rung.attempt.reasons, vec![girdle_reason]);
    assert_eq!(rung.also_refused_for, vec![projection_reason]);
    assert!(ladder_applies(
        &rung.attempt.reasons,
        &rung.also_refused_for,
        GirdleAllowance::standard()
    ));
}

#[test]
fn thickening_can_cure_only_what_the_largest_rung_can_lift() {
    let allowance = GirdleAllowance::standard();
    let thin = |was_percent: f64, now_percent: f64| InvalidReason::GirdleTooThin {
        was_percent,
        now_percent,
    };
    // Lost over 60 % of a 4 % band: 1.5 + 0.4 stays under half of 4.0.
    assert!(!thickening_can_cure(&thin(4.0, 1.5), allowance));
    // Close enough (1.7 + 0.4 = 2.1 >= 2.0): the +10 % rung can lift it over.
    assert!(thickening_can_cure(&thin(4.0, 1.7), allowance));
    // The corner and gone cases always keep the ladder.
    assert!(thickening_can_cure(
        &InvalidReason::GirdleThinAtCorners {
            was_percent: 4.0,
            now_percent: 0.0,
        },
        allowance
    ));
    assert!(thickening_can_cure(&InvalidReason::GirdleGone, allowance));
    // A reason a thicker girdle has nothing to do with.
    assert!(!thickening_can_cure(&InvalidReason::NotClosed, allowance));
}

#[test]
fn moves_that_change_no_angle_give_the_design_itself() {
    let live = brilliant();
    let original = analyze(&live, false).expect("the brilliant solves and closes");
    let moves: Vec<(usize, f64)> = live
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| (index, tier.angle_deg))
        .collect();
    assert!(!moves.is_empty(), "the design has tiers");
    let attempt = best_attempt(&live, &moves, &original, None, &|| false)
        .expect("the relations can be satisfied")
        .expect("the attempt is not stopped");
    assert_eq!(
        attempt.design, live,
        "a move that changes no angle leaves the design untouched"
    );
    assert!(attempt.anchors.is_empty(), "nothing is re-anchored");
}

#[test]
fn an_unchanged_attempt_with_a_stale_follower_is_refused_before_search() {
    let (mut design, main, lower) = brilliant_with_a_follower();
    let moves = [(main, design.tiers[main].angle_deg)];
    let unchanged = |live: &Design| {
        let original = analyze(live, false).expect("the brilliant solves and closes");
        best_attempt(live, &moves, &original, None, &|| false)
            .expect("the relation can be evaluated")
            .expect("the attempt is not stopped")
    };
    let expected = -(design.tiers[main].angle_deg.abs() + 1.5);
    assert_eq!(design.tiers[lower].angle_deg.to_bits(), expected.to_bits());
    let control = unchanged(&design);
    assert_eq!(control.design, design);
    assert!(control.reasons.is_empty(), "{:?}", control.reasons);

    // Moving the follower by one ULP leaves the relation evaluable and the driver unmoved.
    // Search receives the attempt itself before any later Apply validation.
    design.tiers[lower].angle_deg = expected.next_up();
    let updates = crate::session::checked_relations(&design).expect("the formula still works");
    assert_eq!(updates, vec![(lower, expected)]);
    let refused = unchanged(&design);
    assert_eq!(
        refused.design, design,
        "the preview must not repair the angle"
    );
    assert!(
        matches!(
            refused.reasons.as_slice(),
            [InvalidReason::RelationFails(message)] if !message.is_empty()
        ),
        "{:?}",
        refused.reasons
    );
}

#[test]
fn a_girdle_reason_among_others_still_climbs_the_ladder() {
    let reasons = [
        InvalidReason::GirdleGone,
        InvalidReason::TierLost {
            tier_index: 1,
            tier_id: None,
            name: "Star".to_string(),
        },
    ];
    assert!(ladder_applies(&reasons, &[], GirdleAllowance::standard()));
}

/// A projection that refuses its seed (the authoring changed since the original meets were
/// captured) keeps the anchored seed as the candidate and blocks Apply.
#[test]
fn a_refused_projection_keeps_the_anchored_seed_and_blocks_apply() {
    let live = brilliant();
    let original = analyze(&live, true).expect("the original stone closes");
    let mut proposal = live.clone();
    proposal.tiers[0].name = "Table Renamed".to_string();
    let main = tier_named(&proposal, "Pavilion Main");
    let MeetConstraint::ScaleReference(mast) = &mut proposal.tiers[main].constraint else {
        panic!("the standard brilliant's pavilion main is pinned");
    };
    *mast += 0.01;
    // The gate and the projection see the same stale authoring and display the
    // same text. Only their typed reasons distinguish which operation failed.
    let direct = judge(&live, &original, &analyze(&proposal, false));
    assert_eq!(
        direct.first(),
        Some(&InvalidReason::Preservation(
            PreservationViolation::StaleCandidate
        ))
    );
    assert_eq!(
        direct[0].message(),
        "The design changed since the original meets were captured."
    );
    let attempt = Attempt::new(
        &live,
        &original,
        Proposal {
            design: proposal.clone(),
            anchors: Vec::new(),
            strategy: RetargetStrategy::Anchored,
            requested: proposal.clone(),
        },
        &[],
        &|| false,
    )
    .expect("the projection returned a verdict");
    assert_eq!(
        attempt.design, proposal,
        "the anchored seed is kept as it came"
    );
    assert_eq!(
        attempt.reasons,
        vec![InvalidReason::ProjectionFailed(
            PreservationViolation::StaleCandidate
        )]
    );
    let validity = RetargetValidity::judged(
        &original,
        &attempt.analysis,
        attempt.reasons.clone(),
        attempt.strategy,
    );
    let check = RetargetCheck {
        candidate: Some(attempt.design.clone()),
        baseline: original.preservation,
        validity,
        anchors: attempt.anchors,
        metrics: RetargetMetrics::default(),
    };
    let refusal = check
        .validated_edit(&live)
        .expect_err("a refused projection cannot be applied");
    assert_eq!(
        refusal,
        "Not valid: The design changed since the original meets were captured."
    );
}

// --- Tiers that follow a relation in an attempt ---

#[test]
fn shift_keeps_the_relation_and_stays_valid() {
    let (design, main, lower) = brilliant_with_a_follower();
    let crown = CrownShift {
        fraction: 0.33,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target_at(1.7681), crown, &[]);
    let original = analyze(&design, true).expect("the design solves and closes");
    let attempt = best_attempt(&design, &plan.moving_angles(), &original, None, &|| false)
        .expect("the relation can be followed")
        .expect("not stopped");

    assert_eq!(
        attempt.reasons,
        Vec::new(),
        "the Shift change must be valid"
    );
    let main_angle = attempt.design.tiers[main].angle_deg;
    let lower_angle = attempt.design.tiers[lower].angle_deg;
    assert!(
        (lower_angle.abs() - (main_angle.abs() + 1.5)).abs() < 1e-9,
        "{lower_angle} against {main_angle}"
    );
    assert!(
        attempt
            .anchors
            .iter()
            .any(|anchor| anchor.tier_index == lower),
        "the follower is re-anchored like any other facet that turns"
    );
}

#[test]
fn an_attempt_whose_relation_cannot_be_followed_is_an_error_not_a_result() {
    let (design, main, _) = brilliant_with_a_follower();
    let original = analyze(&design, true).expect("the design solves and closes");
    // 89 degrees plus 1.5 is past the 90 degree limit.
    let outcome = best_attempt(&design, &[(main, -89.0)], &original, None, &|| false);
    assert!(outcome.is_err());
}

#[test]
fn a_girdle_failure_climbs_the_ladder_and_other_stones_do_not() {
    // Scaling the crown by the critical-angle ratio to a much higher index shallows the crown
    // and the pavilion relationship keeps the corners, so the overall girdle band drops from
    // 5.96 % to 2.83 % while its thinnest point stays at 0.25 %: rung 0 fails GirdleTooThin
    // and the first allowance rung (+5 % of the band) lifts it back over half.
    let design = brilliant_at(1.72);
    let original = analyze(&design, true).expect("the design solves and closes");
    let crown = CrownShift {
        fraction: 0.0,
        scale_by_ratio: true,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target_at(3.4), crown, &[]);
    let moves = plan.moving_angles();
    let unallowed = best_attempt(&design, &moves, &original, None, &|| false)
        .expect("relations hold")
        .expect("not stopped");
    assert!(
        unallowed.reasons.iter().any(|reason| matches!(
            reason,
            InvalidReason::GirdleThinAtCorners { .. }
                | InvalidReason::GirdleTooThin { .. }
                | InvalidReason::GirdleGone
        )),
        "the Shift must fail for the girdle: {:?}",
        unallowed.reasons
    );
    assert_eq!(unallowed.girdle_step, None, "no allowance, no rung");
    let allowed = best_attempt(
        &design,
        &moves,
        &original,
        Some(GirdleAllowance::standard()),
        &|| false,
    )
    .expect("relations hold")
    .expect("not stopped");
    assert!(
        matches!(allowed.girdle_step, Some(step)
            if (step - 0.05).abs() < 1e-9 || (step - 0.10).abs() < 1e-9),
        "a rung of the allowance cures the girdle: {:?}",
        allowed.girdle_step
    );
    assert!(allowed.reasons.is_empty(), "{:?}", allowed.reasons);

    // A plan that moves nothing is valid at rung 0 and never thickens.
    let still = best_attempt(
        &design,
        &[],
        &original,
        Some(GirdleAllowance::standard()),
        &|| false,
    )
    .expect("relations hold")
    .expect("not stopped");
    assert_eq!(still.girdle_step, None);
}

/// The check asks again at most [`FLOOR_PASSES`] times: a stone that answers every ask and
/// still ends a little under its floor is asked exactly eight times, and the stone with the
/// least shortfall comes back.
#[test]
fn the_floor_is_asked_at_most_eight_times() {
    assert_eq!(FLOOR_PASSES, 8);
    let live = brilliant();
    let original = analyze(&live, false).expect("the brilliant solves and closes");
    let plan = quartz_shift_plan(&live);
    let main = tier_named(&live, "Pavilion Main");
    let row = plan
        .rows
        .iter()
        .find(|row| row.name == "Pavilion Main")
        .expect("the brilliant has a pavilion main");
    let floor = pavilion_floor_deg(row.old_angle, plan.n_from, plan.n_to);
    let under = |step: u32| -(2e-6_f64.mul_add(f64::from(step), floor - 0.01));
    let first = pavilion_main_under_its_floor(&plan, 0.01);
    assert_eq!(first.tiers[main].angle_deg, under(0));
    let calls = Cell::new(0usize);
    let mut retry = |_moves: &[(usize, f64)]| -> Result<Option<Attempt>, RelationError> {
        calls.set(calls.get() + 1);
        let step = u32::try_from(calls.get()).expect("the calls fit in u32");
        let mut stone = brilliant();
        stone.tiers[main].angle_deg = under(step);
        Ok(Some(Attempt::unchanged(&stone, &original)))
    };
    let result = ask_for_floor(
        &live,
        &plan,
        Attempt::unchanged(&first, &original),
        plan.moving_angles(),
        &mut retry,
    )
    .expect("a stone comes back");
    assert_eq!(calls.get(), FLOOR_PASSES);
    let kept = u32::try_from(FLOOR_PASSES).expect("the passes fit in u32");
    assert_eq!(result.design.tiers[main].angle_deg, under(kept));
}

/// A plan on the design's own material asks for no angle to change: the check passes it as
/// valid with no anchors and the design itself as the candidate.
#[test]
fn a_plan_on_the_same_material_is_checked_valid_without_any_change() {
    let design = brilliant();
    let same = resolved(&design.material);
    let plan = plan_for(&design, &same, CrownShift::default(), &[]);
    let result = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    assert_eq!(
        result.validity.status,
        ValidityStatus::Valid,
        "{}",
        result.validity.headline()
    );
    assert!(result.anchors.is_empty(), "{:?}", result.anchors);
    assert_eq!(result.candidate.as_ref(), Some(&design));
}
