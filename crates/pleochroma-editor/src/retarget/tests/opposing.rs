//! Joint pavilion floors for a driver and two followers.

use super::*;

const SOURCE: f64 = 1.72;
const TARGET: f64 = 1.544;

fn critical(index: f64) -> f64 {
    (1.0 / index).asin().to_degrees()
}

fn floor() -> f64 {
    critical(TARGET) + 2.0
}

fn turn() -> f64 {
    critical(TARGET) - critical(SOURCE)
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-11, "{actual} vs {expected}");
}

pub(in crate::retarget) fn pavilion(third: f64, relation: &str) -> Design {
    let tiers = [("P1", 41.0), ("P2", 40.0), ("P3", third)]
        .into_iter()
        .map(|(name, magnitude)| ConstraintTier {
            angle_deg: -magnitude,
            name: name.to_owned(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        })
        .collect();
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            refractive_index: SOURCE,
            ..ScheduleMeta::default()
        },
        tiers,
    );
    follow(&mut design, 1, "[P1] - 1");
    follow(&mut design, 2, relation);
    crate::session::check_delivered_relations(&design).expect("the source follows both relations");
    design
}

/// Set only the driver, then materialize both followers with the editor's evaluator.
pub(in crate::retarget) fn delivered(design: &Design, driver: f64) -> Design {
    let mut stone = design.clone();
    stone.tiers[0].angle_deg = -driver;
    let updates = crate::session::checked_relations(&stone).expect("valid follower angles");
    assert_eq!(updates.len(), 2);
    for (index, angle) in updates {
        stone.tiers[index].angle_deg = angle;
    }
    stone
}

fn assert_safe(plan: &RetargetPlan, expected: [f64; 3]) {
    assert_eq!(plan.relation_error, None);
    assert_eq!(plan.floor_error, None);
    assert_eq!(plan.rows.len(), 3);
    for (index, magnitude) in expected.into_iter().enumerate() {
        let row = &plan.rows[index];
        assert_eq!(row.tier_index, index);
        assert_eq!(row.block, Block::Pavilion);
        assert_eq!(row.moves, index == 0);
        assert_eq!(row.follows.is_some(), index != 0);
        close(row.new_angle, -magnitude);
        close(
            row.margin_deg.expect("a margin"),
            magnitude - critical(TARGET),
        );
        assert!(row.new_angle.abs() >= floor(), "{row:?}");
        assert_eq!(row.risk, Some(Risk::Safe), "{row:?}");
    }
}

/// P2 sets the lower bound. Include the Shift's documented billionth of a degree of slack.
fn assert_first_safe(design: &Design, third: impl FnOnce(f64) -> f64) {
    let driver = floor() + 1.0 + 1e-9;
    let expected = [driver, driver - 1.0, third(driver)];
    let plan = shift_for(design, &target_at(TARGET), CrownShift::default(), &[]);
    assert!(plan.holds_floor);
    close(plan.n_from, SOURCE);
    close(plan.n_to, TARGET);
    close(plan.part, (driver - 41.0) / turn());
    assert_safe(&plan, expected);

    let stone = delivered(design, -plan.rows[0].new_angle);
    assert_eq!(
        check::floor_shortfalls(&plan, &stone),
        [] as [(usize, f64); 0]
    );
    assert_safe(&plan.with_checked(design, &stone), expected);
}

#[test]
fn opposing_followers_choose_the_first_safe_interior_turn() {
    let design = pavilion(45.0, "86 - [P1]");
    let target = target_at(TARGET);
    // Both endpoints fail. The whole turn takes P3 down to about 40.18270545 degrees.
    assert!(40.0 < floor());
    let whole = plan_for(&design, &target, CrownShift::default(), &[]);
    let last = 86.0 - (41.0 + turn());
    assert!(last < critical(TARGET));
    close(whole.rows[2].new_angle, -last);
    assert_eq!(whole.rows[2].risk, Some(Risk::Windows));

    let witness = plan::build_plan_at(
        &design,
        SOURCE,
        &target,
        CrownShift::default(),
        (43.4 - 41.0) / turn(),
    )
    .expect("valid source index");
    assert_safe(&witness, [43.4, 42.4, 42.6]);
    assert_first_safe(&design, |driver| 86.0 - driver);
}

#[test]
fn opposing_followers_find_a_safe_interval_only_ten_billionths_of_a_degree_wide() {
    // P2 >= floor implies P1 >= floor + 1, P3 >= floor implies P1 <= floor + 1 + width.
    let width = 1e-8;
    let sum = floor().mul_add(2.0, 1.0 + width);
    let design = pavilion(sum - 41.0, &format!("{sum} - [P1]"));
    assert_first_safe(&design, |driver| sum - driver);
}

#[test]
fn opposing_followers_can_meet_at_just_one_angle_without_slack() {
    // P2 + P3 is exactly twice the floor. Neither can take even one extra bit.
    let sum = floor().mul_add(2.0, 1.0);
    let design = pavilion(sum - 41.0, &format!("{sum} - [P1]"));
    let plan = shift_for(&design, &target_at(TARGET), CrownShift::default(), &[]);
    let driver = floor() + 1.0;
    close(plan.part, (driver - 41.0) / turn());
    assert_safe(&plan, [driver, floor(), floor()]);
    assert_eq!(plan.rows[1].new_angle.to_bits(), (-floor()).to_bits());
    assert_eq!(plan.rows[2].new_angle.to_bits(), (-floor()).to_bits());
    let stone = delivered(&design, -plan.rows[0].new_angle);
    assert_eq!(
        check::floor_shortfalls(&plan, &stone),
        [] as [(usize, f64); 0]
    );
}

#[test]
fn a_decreasing_follower_can_read_an_increasing_follower() {
    // P3 = 85 - P2 = 86 - P1. Reading P2's original value would keep P3 at 45.
    let design = pavilion(45.0, "85 - [P2]");
    assert_first_safe(&design, |driver| 86.0 - driver);
}

#[test]
fn increasing_followers_keep_the_same_lower_bound() {
    let design = pavilion(45.0, "[P1] + 4");
    assert_first_safe(&design, |driver| driver + 4.0);
}

#[test]
fn an_out_of_range_trial_does_not_hide_a_later_safe_turn() {
    let design = pavilion(45.0, "45 + ([P1] - 41) / ([P1] - 42.36)");
    // The first trial that clears the driver alone makes P3 exceed 90 degrees.
    let mut trial = design.clone();
    trial.tiers[0].angle_deg = -(floor() + 1e-9);
    assert!(matches!(
        trial.evaluate_relations(),
        Err(pleochroma_cut_core::design::RelationError::OutOfRange { value, .. }) if value > 90.0
    ));
    assert_first_safe(&design, |driver| 45.0 + (driver - 41.0) / (driver - 42.36));
}

#[test]
fn an_unevaluable_shift_is_refused_even_when_the_source_is_valid() {
    // P3 exceeds 90 for every P1 above 42.125, before even P1 can clear the floor.
    let design = pavilion(45.0, "45 + 40 * ([P1] - 41)");
    assert!(floor() > 42.125);
    let shift = plan::shift_part_of(&design, SOURCE, TARGET, CrownShift::default());
    assert!(shift.floor_error.is_some(), "{shift:?}");
    let plan = shift_for(&design, &target_at(TARGET), CrownShift::default(), &[]);
    assert!(plan.floor_error.is_some(), "{plan:?}");
    assert!(plan.relation_error.is_some(), "{plan:?}");
    assert_eq!(plan.proposal().rows, [] as [RetargetRow; 0]);
    assert_eq!(plan.rows.len(), 3);
    assert_eq!(plan.rows[0].risk, Some(Risk::Safe));
    for follower in &plan.rows[1..] {
        assert!(follower.follows.is_some());
        assert_eq!(follower.margin_deg, None);
        assert_eq!(follower.risk, None, "a stale angle cannot certify safety");
    }
}

#[test]
fn an_infeasible_pair_reports_the_shortfall_even_when_it_was_planned() {
    // P2 + P3 is always 84, less than the sum of the two required floors.
    let design = pavilion(44.0, "85 - [P1]");
    assert!(2.0 * floor() > 84.0);
    let plan = shift_for(&design, &target_at(TARGET), CrownShift::default(), &[]);
    assert_eq!(plan.relation_error, None);
    let error = plan.floor_error.as_ref().expect("the Shift must refuse");
    assert_ne!(error.trim(), "");
    assert!(plan.notes.contains(error), "{:?}", plan.notes);
    assert_eq!(plan.moving_count(), 1, "P1 is still in the preview");
    let proposal = plan.proposal();
    assert!(proposal.rows.is_empty(), "{:?}", proposal.rows);
    assert!(proposal.notes.contains(error));
    close(plan.part, 1.0);
    let driver = 41.0 + turn();
    close(plan.rows[2].new_angle, -(85.0 - driver));
    assert_eq!(plan.rows[2].risk, Some(Risk::Windows));
    let preview = delivered(&design, driver);
    let short = check::floor_shortfalls(&plan, &preview);
    assert_eq!(short.len(), 1, "{short:?}");
    assert_eq!(short[0].0, 2);
    let deficit = floor() - (85.0 - driver);
    close(short[0].1, deficit);
    assert!(
        error.contains(&format!("P3 is {deficit:.6}° below its pavilion floor")),
        "{error}"
    );

    // A different delivered angle still misses the floor. Report its own deficit.
    let checked = plan.with_checked(&design, &delivered(&design, 43.5));
    let expected = format!(
        "In the checked stone, P3 is {:.6}° below its pavilion floor.",
        floor() - 41.5
    );
    assert!(checked.notes.contains(&expected), "{:?}", checked.notes);
    assert_eq!(checked.proposal().rows, [] as [RetargetRow; 0]);
}

#[test]
fn the_delivered_driver_can_leave_either_follower_short() {
    let design = pavilion(45.0, "86 - [P1]");
    let plan = shift_for(&design, &target_at(TARGET), CrownShift::default(), &[]);
    for (driver, index) in [(floor() + 1.0 - 0.02, 1), (86.0 - floor() + 0.02, 2)] {
        let stone = delivered(&design, driver);
        let short = check::floor_shortfalls(&plan, &stone);
        assert_eq!(short.len(), 1, "{short:?}");
        assert_eq!(short[0].0, index);
        close(short[0].1, 0.02);
        let shown = plan.with_checked(&design, &stone);
        assert_eq!(shown.relation_error, None);
        let error = shown
            .floor_error
            .as_ref()
            .expect("a short follower is refused");
        assert!(error.contains(&design.tiers[index].name), "{error}");
        assert_eq!(shown.proposal().rows, [] as [RetargetRow; 0]);
        let row = &shown.rows[index];
        close(row.new_angle, -(floor() - 0.02));
        close(row.margin_deg.expect("a pavilion margin"), 1.98);
        assert_eq!(row.risk, Some(Risk::Marginal));
    }
}

/// Both pavilion angles come from relations with no independent driver to raise.
fn fixed_brilliant() -> (Design, usize) {
    let (mut design, main, _) = brilliant_with_a_follower();
    follow(&mut design, main, "41");
    crate::session::check_delivered_relations(&design).expect("the source follows both relations");
    (design, main)
}

#[test]
fn the_legacy_proposal_refuses_an_infeasible_shift_even_if_geometry_is_unchanged() {
    let (design, _) = fixed_brilliant();
    let proposal = |index| {
        build_proposal(
            &design,
            &target_at(index),
            CrownShift::fixed(),
            RetargetMode::Shift,
            &[],
        )
    };
    let control = proposal(SOURCE).expect("the original material keeps its floors");
    assert_ne!(control.rows, [] as [RetargetRow; 0]);
    for row in control.rows {
        assert_eq!(row.new_angle.to_bits(), row.old_angle.to_bits());
    }
    let Err(RetargetError::Optics(reason)) = proposal(TARGET) else {
        panic!("the Shift must refuse the unchanged angles for optical reasons");
    };
    assert!(reason.contains("floor"), "{reason}");
}

#[test]
fn the_check_refuses_an_unchanged_stone_that_misses_the_new_floor() {
    // The stone closes and its geometry is identical in each check.
    let (design, main) = fixed_brilliant();
    let check_plan = |plan: &RetargetPlan| {
        check::check_retarget(&check::CheckInputs {
            girdle: None,
            design: &design,
            plan,
            current_gem: None,
            metrics: check::MetricsRequest::Skip,
        })
    };
    let control = shift_for(&design, &target_at(SOURCE), CrownShift::fixed(), &[]);
    assert_eq!(control.floor_error, None);
    assert_eq!(control.relation_error, None);
    let unchanged = check_plan(&control);
    assert_eq!(unchanged.candidate.as_ref(), Some(&design));
    assert!(unchanged.allows_apply(), "{:?}", unchanged.validity.reasons);

    let refused = shift_for(&design, &target_at(TARGET), CrownShift::fixed(), &[]);
    assert!(refused.floor_error.is_some());
    // Simulate a preview that claimed success before the check turned the facet back.
    // The final verdict must measure the delivered angle even without a planning error.
    let mut optimistic = refused.clone();
    optimistic.floor_error = None;
    let row = optimistic
        .rows
        .iter_mut()
        .find(|row| row.tier_index == main)
        .expect("the pavilion main is listed");
    row.new_angle = -43.0;
    row.margin_deg = Some(43.0 - critical(TARGET));
    row.risk = Some(Risk::Safe);
    for plan in [&refused, &optimistic] {
        let checked = check_plan(plan);
        let stone = checked.candidate.as_ref().expect("a preview remains");
        assert_eq!(stone, &design);
        let short = check::floor_shortfalls(plan, stone);
        assert_eq!(short.len(), 1, "{short:?}");
        assert_eq!(short[0].0, main);
        close(short[0].1, floor() - 41.0);
        assert!(
            checked.validity.reasons.iter().any(|reason| matches!(
                reason,
                validity::InvalidReason::Optics(message) if message.contains("floor")
            )),
            "{:?}",
            checked.validity.reasons
        );
        assert!(!checked.allows_apply());
        assert!(checked.validated_edit(&design).is_err());
    }
}
