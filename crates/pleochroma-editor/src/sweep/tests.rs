//! Tests for the angle sweep: the plan, the run (rows, order, cancel, workers), the
//! relations, the undo step, the CSV, the chart and the form helpers.

use super::{
    test_support::{
        self, CROWN_MAIN, CULET, GIRDLE, LOWER_GIRDLE, PAVILION_MAIN, TABLE, UPPER_GIRDLE, near,
        options, range, rbc, session_of,
    },
    *,
};
use crate::solve_policy::SolveCostEstimate;
use pleochroma::{
    color::metrics::{canonical_environment, evaluate_gem_optical_metrics},
    optics::materials::GemMaterial,
};
use std::sync::{Mutex, atomic::Ordering};

fn run(design: &Design, plan: &SweepPlan, workers: usize, tilt_average: bool) -> SweepOutcome {
    let material = test_support::diamond();
    sweep_tier_angle(
        design,
        plan,
        &material,
        &options(workers, tilt_average),
        &AtomicBool::new(false),
        &|_, _| {},
    )
}

fn pavilion_plan(design: &Design, from_deg: f64, to_deg: f64, step_deg: f64) -> SweepPlan {
    plan_sweep(design, PAVILION_MAIN, range(from_deg, to_deg, step_deg)).expect("a valid plan")
}

// --- the plan ------------------------------------------------------------------------

#[test]
fn the_plan_lists_the_grid_flattest_first_whichever_end_comes_first() {
    let design = rbc();
    // The pavilion tier stores -41; the grid runs 39, 40, ... 43 degrees from flat and
    // each angle carries the tier's own (negative) side.
    let plan = pavilion_plan(&design, 43.0, 39.0, 1.0);
    assert_eq!(plan.angles, vec![-39.0, -40.0, -41.0, -42.0, -43.0]);
    assert_eq!(plan.tier, PAVILION_MAIN);
    assert_eq!(plan.tier_name, "Pavilion Main");
    assert!(near(plan.current_deg, -41.0));
    assert_eq!(plan.current_row, 2);
    // The ends in the other order, or typed with their stored sign, give the same plan.
    assert_eq!(pavilion_plan(&design, 39.0, 43.0, 1.0), plan);
    assert_eq!(pavilion_plan(&design, -39.0, -43.0, 1.0), plan);
    assert_eq!(pavilion_plan(&design, -43.0, 39.0, 1.0), plan);
}

#[test]
fn a_signed_and_an_unsigned_range_give_the_same_plan_on_either_side_of_the_girdle() {
    let design = rbc();
    let crown = |from: f64, to: f64| {
        plan_sweep(&design, CROWN_MAIN, range(from, to, 0.5)).expect("a valid plan")
    };
    assert_eq!(crown(33.5, 35.5), crown(-33.5, -35.5));
    assert_eq!(crown(33.5, 35.5).angles, vec![33.5, 34.0, 34.5, 35.0, 35.5]);
    let pavilion = |from: f64, to: f64| pavilion_plan(&design, from, to, 0.5);
    assert_eq!(pavilion(40.0, 42.0), pavilion(-40.0, -42.0));
    assert_eq!(
        pavilion(40.0, 42.0).angles,
        vec![-40.0, -40.5, -41.0, -41.5, -42.0]
    );
}

#[test]
fn an_off_grid_current_angle_is_added_as_a_row() {
    let design = rbc();
    let plan = pavilion_plan(&design, 43.0, 40.0, 1.5);
    assert_eq!(plan.angles, vec![-40.0, -41.0, -41.5, -43.0]);
    assert_eq!(plan.current_row, 1);
    // A range that misses the current angle altogether still holds it.
    let far = pavilion_plan(&design, 46.0, 44.0, 1.0);
    assert_eq!(far.angles, vec![-41.0, -44.0, -45.0, -46.0]);
    assert_eq!(far.current_row, 0);
}

#[test]
fn a_grid_angle_next_to_the_current_one_becomes_the_current_row() {
    let mut design = rbc();
    design.tiers[PAVILION_MAIN].angle_deg = -41.000_01;
    let plan = pavilion_plan(&design, -43.0, -39.0, 1.0);
    assert_eq!(plan.angles.len(), 5);
    assert_eq!(plan.angles[2].to_bits(), (-41.000_01_f64).to_bits());
    assert_eq!(plan.current_row, 2);
}

#[test]
fn grid_angles_carry_no_float_noise() {
    let design = rbc();
    let plan = pavilion_plan(&design, 41.3, 40.9, 0.1);
    assert_eq!(plan.angles, vec![-40.9, -41.0, -41.1, -41.2, -41.3]);
}

#[test]
fn a_range_of_one_angle_is_that_angle_alone() {
    let design = rbc();
    let plan = pavilion_plan(&design, -41.0, -41.0, 1.0);
    assert_eq!(plan.angles, vec![-41.0]);
    assert_eq!(plan.current_row, 0);
}

#[test]
fn a_crown_tier_sweeps_on_the_positive_side() {
    let design = rbc();
    let plan = plan_sweep(&design, CROWN_MAIN, range(33.5, 35.5, 0.5)).expect("a valid plan");
    assert_eq!(plan.angles, vec![33.5, 34.0, 34.5, 35.0, 35.5]);
    assert_eq!(plan.current_row, 2);
}

#[test]
fn a_tier_that_cannot_be_swept_is_refused_in_plain_words() {
    let design = rbc();
    let whole = range(-43.0, -39.0, 1.0);
    assert!(matches!(
        plan_sweep(&design, 99, whole),
        Err(SweepError::NoSuchTier {
            tier: 99,
            tier_count: 8
        })
    ));
    assert!(matches!(
        plan_sweep(&design, TABLE, whole),
        Err(SweepError::Flat { .. })
    ));
    assert!(matches!(
        plan_sweep(&design, CULET, whole),
        Err(SweepError::Flat { .. })
    ));
    assert!(matches!(
        plan_sweep(&design, GIRDLE, whole),
        Err(SweepError::Vertical { .. })
    ));
    let message = plan_sweep(&design, TABLE, whole).unwrap_err().to_string();
    assert!(message.starts_with("Table is flat"), "{message}");
}

#[test]
fn a_tier_that_follows_a_relation_cannot_be_swept() {
    let mut session = session_of(rbc());
    session
        .set_tier_relation(UPPER_GIRDLE, "[Crown Main] + 6.5")
        .expect("a relation");
    let error = plan_sweep(&session.design, UPPER_GIRDLE, range(38.0, 42.0, 1.0)).unwrap_err();
    assert!(matches!(error, SweepError::Driven { .. }));
    let message = error.to_string();
    assert!(
        message.starts_with("Upper Girdle follows a relation ("),
        "{message}"
    );
    // The tier it reads is free.
    assert!(plan_sweep(&session.design, CROWN_MAIN, range(33.5, 35.5, 1.0)).is_ok());
}

#[test]
fn the_sweepable_tiers_are_the_free_slanted_ones() {
    let design = rbc();
    // Not the table, the girdle or the culet.
    assert_eq!(
        sweepable_tiers(&design),
        vec![1, CROWN_MAIN, UPPER_GIRDLE, PAVILION_MAIN, LOWER_GIRDLE]
    );
    let mut session = session_of(design);
    session
        .set_tier_relation(UPPER_GIRDLE, "[Crown Main] + 6.5")
        .expect("a relation");
    let tiers = sweepable_tiers(&session.design);
    assert!(!tiers.contains(&UPPER_GIRDLE), "a driven tier is left out");
    assert!(tiers.contains(&CROWN_MAIN), "the tier it reads stays");
    for tier in tiers {
        let (from, to) = default_range(session.design.tiers[tier].angle_deg);
        assert!(
            plan_sweep(&session.design, tier, range(from, to, 1.0)).is_ok(),
            "tier {tier} is listed, so it must not be refused for what it is"
        );
    }
}

#[test]
fn a_range_out_of_bounds_is_refused_and_a_sign_is_not_a_side() {
    let design = rbc();
    // The side of the girdle comes from the tier, so no sign puts an end on the wrong side.
    assert!(plan_sweep(&design, PAVILION_MAIN, range(39.0, 43.0, 1.0)).is_ok());
    assert!(plan_sweep(&design, CROWN_MAIN, range(-35.0, -33.0, 1.0)).is_ok());
    for bad in [0.0, 0.05, -0.05, 95.0, -95.0, -89.95, f64::NAN] {
        assert!(
            matches!(
                plan_sweep(&design, PAVILION_MAIN, range(bad, 41.0, 1.0)),
                Err(SweepError::OutOfBounds { .. })
            ),
            "{bad}"
        );
    }
    let message = plan_sweep(&design, PAVILION_MAIN, range(95.0, 41.0, 1.0))
        .unwrap_err()
        .to_string();
    assert!(
        message.starts_with("An angle of 95.00 degrees"),
        "{message}"
    );
}

#[test]
fn the_step_must_be_more_than_zero() {
    let design = rbc();
    for step in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            plan_sweep(&design, PAVILION_MAIN, range(-43.0, -39.0, step)),
            Err(SweepError::StepNotPositive),
            "{step}"
        );
    }
}

#[test]
fn a_sweep_takes_at_most_two_hundred_angles() {
    let design = rbc();
    let at_the_limit = pavilion_plan(&design, -50.9, -31.0, 0.1);
    assert_eq!(at_the_limit.angles.len(), MAX_SWEEP_STEPS);
    assert!(at_the_limit.angles.contains(&-41.0));
    assert_eq!(
        plan_sweep(&design, PAVILION_MAIN, range(-51.0, -31.0, 0.1)),
        Err(SweepError::TooManySteps {
            steps: 201,
            max: MAX_SWEEP_STEPS
        })
    );
    // The smallest step over a wide range is refused before anything is allocated.
    assert!(matches!(
        plan_sweep(
            &design,
            PAVILION_MAIN,
            range(-80.0, -1.0, MIN_SWEEP_STEP_DEG)
        ),
        Err(SweepError::TooManySteps { .. })
    ));
    // The current angle, added to a grid of 200, is the 201st.
    let mut shifted = rbc();
    shifted.tiers[PAVILION_MAIN].angle_deg = -41.05;
    assert!(matches!(
        plan_sweep(&shifted, PAVILION_MAIN, range(-50.9, -31.0, 0.1)),
        Err(SweepError::TooManySteps { steps: 201, .. })
    ));
}

#[test]
fn a_step_below_a_hundredth_of_a_degree_is_refused() {
    let design = rbc();
    let refusal = plan_sweep(&design, PAVILION_MAIN, range(41.0, 41.04, 0.004)).unwrap_err();
    assert_eq!(refusal, SweepError::StepTooSmall { min: 0.01 });
    assert_eq!(
        refusal.to_string(),
        "The step must be at least 0.01 degrees."
    );
    let plan = pavilion_plan(&design, 41.0, 41.04, MIN_SWEEP_STEP_DEG);
    let shown: Vec<String> = plan
        .angles
        .iter()
        .map(|angle| format!("{:.2}", angle.abs()))
        .collect();
    assert_eq!(shown.len(), 5);
    assert!(
        shown.windows(2).all(|pair| pair[0] != pair[1]),
        "every angle reads differently: {shown:?}"
    );
}

#[test]
fn the_current_angle_matches_the_nearest_grid_angle() {
    // More than 0.0001 off the grid: inserted at its sorted place.
    let mut design = rbc();
    design.tiers[PAVILION_MAIN].angle_deg = -41.0045;
    let inserted = plan_sweep(&design, PAVILION_MAIN, range(41.00, 41.03, 0.01)).expect("a plan");
    assert_eq!(inserted.angles.len(), 5);
    assert_eq!(inserted.current_row, 1);
    assert_eq!(inserted.angles[1], -41.0045);
    let magnitudes: Vec<f64> = inserted.angles.iter().map(|angle| angle.abs()).collect();
    assert!(
        magnitudes.windows(2).all(|pair| pair[0] < pair[1]),
        "{magnitudes:?}"
    );
    // Within 0.0001 of a grid angle: that grid angle is the current row.
    design.tiers[PAVILION_MAIN].angle_deg = -41.010_05;
    let matched = plan_sweep(&design, PAVILION_MAIN, range(41.00, 41.03, 0.01)).expect("a plan");
    assert_eq!(matched.angles.len(), 4);
    assert_eq!(matched.current_row, 1);
    assert_eq!(matched.angles[1], -41.010_05);
    let magnitudes: Vec<f64> = matched.angles.iter().map(|angle| angle.abs()).collect();
    assert!(
        magnitudes.windows(2).all(|pair| pair[0] < pair[1]),
        "{magnitudes:?}"
    );
}

// --- the run -------------------------------------------------------------------------

#[test]
fn a_sweep_returns_a_row_per_angle_flattest_first() {
    let design = rbc();
    let plan = pavilion_plan(&design, -42.0, -40.0, 1.0);
    let outcome = run(&design, &plan, 1, false);

    assert!(!outcome.cancelled);
    assert_eq!(outcome.requested, 3);
    assert_eq!(outcome.tier, PAVILION_MAIN);
    assert_eq!(outcome.tier_name, "Pavilion Main");
    let angles: Vec<f64> = outcome.rows.iter().map(|r| r.angle_deg).collect();
    assert_eq!(angles, plan.angles);

    let current = outcome.current_row().expect("the current row finished");
    assert!(near(current.angle_deg, -41.0));
    assert!(current.is_valid(), "{:?}", current.notes);
    let scored = current.metrics.expect("scored");
    for percent in [
        scored.brilliance_pct,
        scored.windowing_pct,
        scored.extinction_pct,
        scored.scintillation_pct,
    ] {
        assert!((0.0..=100.0).contains(&percent), "{percent}");
    }
    assert!(scored.fire_index >= 0.0);
    assert!(scored.has_girdle);
    assert!(scored.tilt.is_none());
    let yield_pct = scored.yield_pct.expect("the rough has a volume");
    assert!(yield_pct > 0.0 && yield_pct < 100.0, "{yield_pct}");
    assert_eq!(outcome.rows.iter().filter(|r| r.is_current).count(), 1);
    assert!(outcome.valid_count() >= 1);
}

#[test]
fn the_current_row_matches_a_direct_score_of_the_design() {
    let design = rbc();
    let plan = pavilion_plan(&design, -41.0, -41.0, 1.0);
    let outcome = run(&design, &plan, 1, false);
    let swept = outcome
        .current_row()
        .expect("current")
        .metrics
        .expect("scored");

    let material = GemMaterial::diamond();
    let solved = design.solve().expect("the template solves");
    let planes = crate::solve_policy::design_to_gpu_planes_from_solved(&design, &solved);
    let direct = evaluate_gem_optical_metrics(
        &planes,
        &material,
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );
    assert!(direct.measured && direct.fire_and_scintillation_measured);
    assert_eq!(swept.aset, direct.aset);
    assert_eq!(swept.fire_index.to_bits(), direct.fire_index.to_bits());
    assert_eq!(
        swept.scintillation_pct.to_bits(),
        direct.scintillation_pct.to_bits()
    );
    assert_eq!(
        swept.brilliance_pct.to_bits(),
        direct.brilliance_pct.to_bits()
    );
    assert_eq!(
        swept.windowing_pct.to_bits(),
        direct.windowing_pct.to_bits()
    );
    assert_eq!(
        swept.extinction_pct.to_bits(),
        direct.extinction_pct.to_bits()
    );
}

#[test]
fn the_number_of_workers_does_not_change_the_rows() {
    let design = rbc();
    let plan = pavilion_plan(&design, -43.0, -39.0, 0.5);
    let alone = run(&design, &plan, 1, false);
    let together = run(&design, &plan, 3, false);
    assert_eq!(alone.rows, together.rows);
    assert_eq!(alone, together);
    // More workers than angles is fine too.
    let many = run(&design, &plan, 64, false);
    assert_eq!(alone.rows, many.rows);
}

#[test]
fn a_sweep_does_not_touch_the_design_it_was_given() {
    let design = rbc();
    let before = design.clone();
    let plan = pavilion_plan(&design, -43.0, -39.0, 1.0);
    let _ = run(&design, &plan, 2, false);
    assert_eq!(design, before);
}

#[test]
fn a_stopped_sweep_keeps_the_current_row() {
    let design = rbc();
    // The current angle (-41, row 2) is scored first; the flattest angle follows.
    let plan = pavilion_plan(&design, -43.0, -39.0, 1.0);
    let material = test_support::diamond();
    let cancel = AtomicBool::new(false);
    let progress = |done: usize, _total: usize| {
        if done >= 2 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let outcome = sweep_tier_angle(
        &design,
        &plan,
        &material,
        &options(1, false),
        &cancel,
        &progress,
    );
    assert!(outcome.cancelled);
    assert_eq!(outcome.requested, 5);
    assert_eq!(outcome.rows.len(), 2);
    let angles: Vec<f64> = outcome.rows.iter().map(|r| r.angle_deg).collect();
    assert_eq!(
        angles,
        vec![-39.0, -41.0],
        "the finished rows in plan order, the current one among them"
    );
    assert!(outcome.current_row().is_some());
}

#[test]
fn a_sweep_cancelled_before_it_starts_returns_no_rows() {
    let design = rbc();
    let plan = pavilion_plan(&design, -43.0, -39.0, 1.0);
    let material = test_support::diamond();
    let outcome = sweep_tier_angle(
        &design,
        &plan,
        &material,
        &options(2, false),
        &AtomicBool::new(true),
        &|_, _| {},
    );
    assert!(outcome.cancelled);
    assert_eq!(outcome.rows, Vec::<SweepRow>::new());
}

#[test]
fn progress_counts_each_finished_row() {
    let design = rbc();
    let plan = pavilion_plan(&design, -42.0, -40.0, 1.0);
    let material = test_support::diamond();
    let seen = Mutex::new(Vec::new());
    let progress = |done: usize, total: usize| seen.lock().expect("lock").push((done, total));
    let _ = sweep_tier_angle(
        &design,
        &plan,
        &material,
        &options(1, false),
        &AtomicBool::new(false),
        &progress,
    );
    assert_eq!(*seen.lock().expect("lock"), vec![(1, 3), (2, 3), (3, 3)]);
}

#[test]
fn a_relation_that_cannot_be_satisfied_makes_an_invalid_row_with_the_reason() {
    let mut session = session_of(rbc());
    session
        .set_tier_relation(UPPER_GIRDLE, "[Crown Main] + 6.5")
        .expect("a relation");
    let design = session.design.clone();
    // At 84 to 86 degrees the Upper Girdle would have to be steeper than 90.
    let plan = plan_sweep(&design, CROWN_MAIN, range(84.0, 86.0, 1.0)).expect("a plan");
    assert_eq!(plan.angles, vec![34.5, 84.0, 85.0, 86.0]);
    let outcome = run(&design, &plan, 2, false);

    assert_eq!(outcome.rows.len(), 4);
    let current = &outcome.rows[0];
    assert!(
        current.is_current && current.is_valid(),
        "{:?}",
        current.notes
    );
    for refused in &outcome.rows[1..] {
        assert!(!refused.is_valid());
        assert!(refused.metrics.is_none());
        assert!(
            refused.notes_text().contains("Upper Girdle"),
            "{:?}",
            refused.notes
        );
    }
}

#[test]
fn the_sweep_row_and_editor_both_refuse_a_follower_at_90() {
    use crate::session::tests::saved::session_state;
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + 1.5")
        .unwrap();
    let before = session_state(&session);
    let plan = pavilion_plan(&session.design, 88.0, 88.5, 0.5);
    let outcome = run(&session.design, &plan, 1, false);
    let refused = outcome.rows.last().unwrap();
    assert!(refused.metrics.is_none());
    let error = apply_sweep_angle(&mut session, PAVILION_MAIN, -88.5).unwrap_err();
    assert!(error.to_string().contains("90.00°"));
    assert_eq!(refused.notes, [error.to_string()]);
    let mut trial = session.design.clone();
    assert_eq!(
        rows::set_angles(&mut trial, &[(PAVILION_MAIN, -88.5)]),
        Err(error.to_string())
    );
    assert_eq!(trial, session.design);
    assert_eq!(session_state(&session), before);
}

#[test]
fn a_driven_tier_follows_the_swept_one_on_every_row() {
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + 1.5")
        .expect("a relation");
    let design = session.design.clone();
    let plan = pavilion_plan(&design, -42.0, -40.0, 1.0);
    let with_relation = run(&design, &plan, 1, false);

    // The same sweep with the Lower Girdle fixed at -42.5 differs from the one where it
    // moves with the Pavilion Main, except at the current angle where both agree.
    let free = run(&rbc(), &plan, 1, false);
    assert_eq!(with_relation.rows.len(), free.rows.len());
    assert_eq!(
        with_relation.rows[1], free.rows[1],
        "at the current angle both designs are the same stone"
    );
    assert_ne!(
        with_relation.rows[0], free.rows[0],
        "away from it the relation moves the Lower Girdle"
    );
}

#[test]
fn tilt_averages_are_computed_when_asked_for() {
    let design = rbc();
    let plan = pavilion_plan(&design, -41.0, -41.0, 1.0);
    let outcome = run(&design, &plan, 1, true);
    assert!(outcome.tilt_average);
    let tilt = outcome.rows[0]
        .metrics
        .expect("scored")
        .tilt
        .expect("tilt averages");
    for percent in [tilt.brilliance_pct, tilt.windowing_pct, tilt.extinction_pct] {
        assert!((0.0..=100.0).contains(&percent), "{percent}");
    }
}

#[test]
fn tilt_rows_are_the_same_for_one_and_three_workers() {
    let design = rbc();
    let plan = pavilion_plan(&design, -42.0, -40.0, 1.0);
    let alone = run(&design, &plan, 1, true);
    let together = run(&design, &plan, 3, true);
    assert_eq!(alone.rows.len(), 3);
    let current = alone.current_row().expect("the current row finished");
    assert!(
        current.metrics.expect("scored").tilt.is_some(),
        "the current row carries its tilt average"
    );
    assert_eq!(alone, together);
}

// --- using an angle ------------------------------------------------------------------

#[test]
fn using_an_angle_is_one_undo_step_that_carries_the_followers() {
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + 1.5")
        .expect("a relation");
    let before = session.design.clone();

    let change = apply_sweep_angle(&mut session, PAVILION_MAIN, -40.5).expect("applied");
    assert!(change.is_some());
    assert!(near(session.design.tiers[PAVILION_MAIN].angle_deg, -40.5));
    assert!(near(session.design.tiers[LOWER_GIRDLE].angle_deg, -42.0));

    assert!(session.undo().expect("undo").is_some());
    assert_eq!(session.design, before);
}

#[test]
fn using_the_angle_a_tier_already_has_changes_nothing() {
    let mut session = session_of(rbc());
    let generation = session.current_generation();
    assert!(matches!(
        apply_sweep_angle(&mut session, PAVILION_MAIN, -41.0),
        Ok(None)
    ));
    assert_eq!(session.current_generation(), generation);
}

#[test]
fn using_an_angle_on_a_tier_that_now_follows_a_relation_is_refused() {
    let mut session = session_of(rbc());
    session
        .set_tier_relation(LOWER_GIRDLE, "[Pavilion Main] + 1.5")
        .expect("a relation");
    assert!(matches!(
        apply_sweep_angle(&mut session, LOWER_GIRDLE, -40.0),
        Err(SessionEditError::Driven(_))
    ));
    assert!(matches!(
        apply_sweep_angle(&mut session, 99, -40.0),
        Err(SessionEditError::Edit(_))
    ));
}

mod display;

// --- the form ------------------------------------------------------------------------

#[test]
fn the_default_range_is_five_degrees_either_side_as_magnitudes() {
    // A pavilion tier at -41 and a crown tier at 41 start with the same fields.
    assert_eq!(default_range(-41.0), (36.0, 46.0));
    assert_eq!(default_range(41.0), (36.0, 46.0));
    assert_eq!(default_range(34.5), (29.5, 39.5));
    assert_eq!(default_range(88.0), (83.0, 89.5));
    assert_eq!(default_range(2.0), (0.5, 7.0));
    assert_eq!(default_range(-2.0), (0.5, 7.0));
    // Whatever it returns is a range the plan takes.
    let design = rbc();
    let (from, to) = default_range(-41.0);
    assert!(
        plan_sweep(
            &design,
            PAVILION_MAIN,
            range(from, to, DEFAULT_SWEEP_STEP_DEG)
        )
        .is_ok()
    );
}

#[test]
fn angles_become_field_text_as_magnitudes_without_trailing_zeros() {
    assert_eq!(format_angle_input(-41.0), "41");
    assert_eq!(format_angle_input(34.5), "34.5");
    assert_eq!(format_angle_input(-41.099_999_999_999_994), "41.1");
}

#[test]
fn the_fields_take_arithmetic_and_leave_the_sign_to_the_plan() {
    let read = parse_sweep_range("46", "36 + 1", "0.25 * 2").expect("fields");
    assert_eq!(read, range(46.0, 37.0, 0.5));
    // A signed entry is read as typed; the plan reads its magnitude, so a signed and an
    // unsigned entry make the same plan for either side of the girdle.
    let signed = parse_sweep_range("-46", "-36 + 1", "0.5").expect("fields");
    assert_eq!(signed, range(-46.0, -35.0, 0.5));
    let design = rbc();
    let unsigned_plan = pavilion_plan(&design, 40.0, 42.0, 0.5);
    let typed = parse_sweep_range("-40", "-42", "0.5").expect("fields");
    assert_eq!(
        plan_sweep(&design, PAVILION_MAIN, typed).expect("a plan"),
        unsigned_plan
    );
    let typed = parse_sweep_range("40", "42", "0.5").expect("fields");
    assert_eq!(
        plan_sweep(&design, PAVILION_MAIN, typed).expect("a plan"),
        unsigned_plan
    );
}

#[test]
fn a_field_that_is_not_a_number_is_named_in_the_message() {
    assert_eq!(
        parse_sweep_range("x", "1", "1"),
        Err(SweepError::BadNumber(
            "From 'x' is not a number.".to_owned()
        ))
    );
    assert_eq!(
        parse_sweep_range("1", "", "1"),
        Err(SweepError::BadNumber("To '' is not a number.".to_owned()))
    );
    let Err(SweepError::BadNumber(message)) = parse_sweep_range("1", "1", "1 / 0") else {
        panic!("a division by zero is not a number");
    };
    assert!(
        message.starts_with("Step '1 / 0' cannot be calculated"),
        "{message}"
    );
}

#[test]
fn the_estimate_grows_with_rows_and_tilt_and_shrinks_with_workers() {
    let cost = SolveCostEstimate {
        planes: 100,
        meet_derived_tiers: 0,
        has_tier_targets: false,
    };
    let plain = estimate_seconds(20, false, 1, cost);
    assert!(plain > 0.0 && plain < 10.0, "{plain}");
    assert!(estimate_seconds(40, false, 1, cost) > plain);
    let tilt = estimate_seconds(20, true, 1, cost);
    assert!(tilt > plain + 20.0, "{tilt}");
    let together = estimate_seconds(20, false, 4, cost);
    if cfg!(target_arch = "wasm32") {
        assert!(near(together, plain), "{together} vs {plain}");
    } else {
        assert!(together < plain / 2.0, "{together} vs {plain}");
    }
    // A worker count of 0 is the same as 1, and tier targets cost more.
    assert!(near(estimate_seconds(20, false, 0, cost), plain));
    let targeted = SolveCostEstimate {
        has_tier_targets: true,
        ..cost
    };
    assert!(estimate_seconds(20, false, 1, targeted) > plain);
}

#[test]
fn durations_read_as_a_rough_phrase() {
    assert_eq!(format_duration_estimate(0.4), "under a second");
    assert_eq!(format_duration_estimate(1.0), "about 1 second");
    assert_eq!(format_duration_estimate(1.2), "about 1 second");
    assert_eq!(format_duration_estimate(4.4), "about 4 seconds");
    assert_eq!(format_duration_estimate(12.0), "about 10 seconds");
    assert_eq!(format_duration_estimate(33.0), "about 35 seconds");
    assert_eq!(format_duration_estimate(44.0), "about 45 seconds");
    assert_eq!(format_duration_estimate(95.0), "about 2 minutes");
    assert_eq!(format_duration_estimate(200.0), "about 3 minutes");
    assert_eq!(format_duration_estimate(400.0), "about 7 minutes");
}

#[test]
fn the_summary_names_the_count_and_the_range() {
    let design = rbc();
    let plan = pavilion_plan(&design, -43.0, -39.0, 1.0);
    assert_eq!(
        plan_summary(&plan, "about 3 seconds"),
        "5 angles from 39.00 to 43.00 degrees. This takes about 3 seconds."
    );
}

#[test]
fn the_default_worker_count_is_at_least_one() {
    let workers = default_worker_count();
    assert!(workers >= 1);
    assert!(SweepOptions::default().workers >= 1);
    assert!(!SweepOptions::default().tilt_average);
}
