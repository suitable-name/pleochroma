//! Refining a two-tier grid: the finer step comes from the plan's grid step, and a grid
//! already at the smallest step is refused.

use super::{
    super::{
        MIN_SWEEP_STEP_DEG, Sweep2dError, refine_around,
        test_support::{CROWN_MAIN, near, range, rbc},
    },
    *,
};

#[test]
fn refining_takes_the_grid_step_not_the_gap_to_the_current_angle() {
    let mut design = rbc();
    design.tiers[CROWN_MAIN].angle_deg = 34.62;
    let plan = plan_of(&design, range(33.5, 35.5, 0.5), range(39.0, 43.0, 1.0));
    assert_eq!(plan.angles_a.len(), 6);
    assert!(near(plan.step_a_deg, 0.5));
    assert!(near(plan.step_b_deg, 1.0));
    let column = plan
        .angles_a
        .iter()
        .position(|angle| near(*angle, 34.5))
        .expect("the 34.5 column");
    assert_eq!(column, 2);
    let finer = refine_around(&plan, &design, (column, 2), 2.0).expect("a refined grid");
    assert!(
        near(finer.step_a_deg, 0.25),
        "the grid step 0.5 halved, not the 0.12 gap to 34.62: {}",
        finer.step_a_deg
    );
    let grid: Vec<f64> = finer
        .angles_a
        .iter()
        .copied()
        .filter(|angle| !near(*angle, 34.62))
        .collect();
    assert_eq!(grid.len(), 6);
    assert!(
        grid.windows(2).all(|pair| near(pair[1] - pair[0], 0.25)),
        "{grid:?}"
    );
}

#[test]
fn refining_at_the_finest_step_is_refused() {
    let design = rbc();
    let finest = plan_of(&design, range(34.4, 34.6, 0.01), range(40.8, 41.2, 0.01));
    assert_eq!((finest.columns(), finest.rows()), (21, 41));
    let refusal = refine_around(&finest, &design, (10, 20), 2.0).expect_err("at the finest step");
    assert_eq!(refusal, Sweep2dError::AtFinestStep);
    assert_eq!(
        refusal.to_string(),
        "The grid is already at the finest step a sweep takes (0.01 degrees)."
    );
    // Just above the smallest step the refinement clamps to it instead of halving below it.
    let slightly_finer = plan_of(
        &design,
        range(34.35, 34.65, 0.015),
        range(40.85, 41.15, 0.015),
    );
    assert_eq!((slightly_finer.columns(), slightly_finer.rows()), (21, 21));
    let clamped = refine_around(&slightly_finer, &design, (10, 10), 2.0)
        .expect("clamped to the smallest step");
    assert!(near(clamped.step_a_deg, MIN_SWEEP_STEP_DEG));
    assert!(near(clamped.step_b_deg, MIN_SWEEP_STEP_DEG));
    assert!(
        clamped
            .angles_a
            .windows(2)
            .all(|pair| near(pair[1] - pair[0], MIN_SWEEP_STEP_DEG)),
        "{:?}",
        clamped.angles_a
    );
}
