//! Tests of the failure reasons of the two LP solvers and of the tolerances they share. Every
//! problem is a handful of rows, so the file runs in well under a second.

use super::{
    lp::{
        LpFailure, LpScratch, ScaleRow, drive_out_column, max_scale_checked_with_scratch,
        max_scale_dual_checked_with_scratch, phase1_infeasible, post_check_feasibility, solve,
    },
    lp_dual::solve_dual,
    tests_lp::box_rows,
};

/// `x <= 0` and `x >= 1`: empty even for a stone of no size.
fn empty_region() -> [ScaleRow; 2] {
    [
        ScaleRow {
            normal: [1.0, 0.0, 0.0],
            support: 0.0,
            offset: 0.0,
        },
        ScaleRow {
            normal: [-1.0, 0.0, 0.0],
            support: 0.0,
            offset: -1.0,
        },
    ]
}

/// `x <= 1` for a stone of no support: nothing limits the scale.
fn unbounded_scale() -> [ScaleRow; 1] {
    [ScaleRow {
        normal: [1.0, 0.0, 0.0],
        support: 0.0,
        offset: 1.0,
    }]
}

#[test]
fn an_unusable_row_is_an_invalid_input_in_both_solvers() {
    let mut scratch = LpScratch::new();
    assert_eq!(
        max_scale_checked_with_scratch(&[], &mut scratch),
        Err(LpFailure::InvalidInput),
        "tableau, no rows"
    );
    assert_eq!(
        max_scale_dual_checked_with_scratch(&[], &mut scratch),
        Err(LpFailure::InvalidInput),
        "dual, no rows"
    );

    let mut not_finite = box_rows([10.0; 3], [0.5; 3], 0.2);
    not_finite[2].normal[1] = f64::NAN;
    assert_eq!(
        max_scale_checked_with_scratch(&not_finite, &mut scratch),
        Err(LpFailure::InvalidInput),
        "tableau, NaN normal"
    );
    assert_eq!(
        max_scale_dual_checked_with_scratch(&not_finite, &mut scratch),
        Err(LpFailure::InvalidInput),
        "dual, NaN normal"
    );

    let mut negative = box_rows([10.0; 3], [0.5; 3], 0.2);
    negative[4].support = -0.5;
    assert_eq!(
        max_scale_checked_with_scratch(&negative, &mut scratch),
        Err(LpFailure::InvalidInput),
        "tableau, negative support"
    );
    assert_eq!(
        max_scale_dual_checked_with_scratch(&negative, &mut scratch),
        Err(LpFailure::InvalidInput),
        "dual, negative support"
    );
}

#[test]
fn an_empty_region_and_an_unbounded_scale_are_no_optimum_in_both_solvers() {
    let mut scratch = LpScratch::new();
    for (name, rows) in [
        ("empty region", empty_region().to_vec()),
        ("unbounded scale", unbounded_scale().to_vec()),
    ] {
        assert_eq!(
            max_scale_checked_with_scratch(&rows, &mut scratch),
            Err(LpFailure::NoOptimum),
            "tableau, {name}"
        );
        assert_eq!(
            max_scale_dual_checked_with_scratch(&rows, &mut scratch),
            Err(LpFailure::NoOptimum),
            "dual, {name}"
        );
    }
}

#[test]
fn a_solver_that_hits_its_iteration_cap_has_given_up_not_found_an_empty_region() {
    // The unit cube has a finite optimum, so a failure on it can only be the cap: a cap of 0
    // stops before the first pivot of either solver.
    let rows = box_rows([1.0; 3], [0.5; 3], 0.0);
    let mut scratch = LpScratch::new();
    assert_eq!(
        solve(&rows, &mut scratch, 0),
        Err(LpFailure::GaveUp),
        "tableau"
    );
    assert_eq!(
        solve_dual(&rows, &mut scratch, 0),
        Err(LpFailure::GaveUp),
        "dual"
    );

    // With the production cap the same rows solve.
    assert!(max_scale_checked_with_scratch(&rows, &mut scratch).is_ok());
    assert!(max_scale_dual_checked_with_scratch(&rows, &mut scratch).is_ok());
}

#[test]
fn the_final_check_refuses_a_non_finite_point_and_names_the_reason_of_every_refusal() {
    let cube = box_rows([1.0; 3], [0.5; 3], 0.0);
    let centre = [0.5; 3];
    // A good point passes unchanged.
    assert_eq!(
        post_check_feasibility(&cube, centre, 1.0),
        Ok((1.0, centre))
    );
    // A NaN fails every comparison of the check, so only the finiteness test refuses it.
    assert_eq!(
        post_check_feasibility(&cube, centre, f64::NAN),
        Err(LpFailure::GaveUp)
    );
    assert_eq!(
        post_check_feasibility(&cube, [f64::NAN, 0.5, 0.5], 1.0),
        Err(LpFailure::GaveUp)
    );
    // A row broken by a stone without support cannot be absorbed by a smaller scale.
    let wall = [ScaleRow {
        normal: [1.0, 0.0, 0.0],
        support: 0.0,
        offset: 0.0,
    }];
    assert_eq!(
        post_check_feasibility(&wall, [1.0, 0.0, 0.0], 0.0),
        Err(LpFailure::GaveUp)
    );
    // A scale below zero beyond rounding means there is no stone at all.
    assert_eq!(
        post_check_feasibility(&cube, centre, -1.0),
        Err(LpFailure::NoOptimum)
    );
}

#[test]
fn the_drive_out_pivot_needs_an_entry_above_the_shared_tolerance() {
    // An entry of 1e-11 is below 1e-9 of a row scale of at least 1: the artificial stays.
    assert_eq!(drive_out_column(&[0.0, 1e-11, 0.0]), None);
    assert_eq!(drive_out_column(&[0.0, 0.0, 0.0]), None);
    // An entry of 2e-9 passes, and the largest magnitude wins whatever its sign.
    assert_eq!(drive_out_column(&[0.0, 2e-9, 1e-9]), Some(1));
    assert_eq!(drive_out_column(&[0.5, -2.0, 1.0]), Some(1));
    // A tie goes to the lowest index.
    assert_eq!(drive_out_column(&[0.5, -0.5, 0.25]), Some(0));
}

#[test]
fn the_phase_one_residual_is_judged_relative_to_the_scale() {
    // The tolerance is 1e-9 times a scale of at least 1.
    assert!(!phase1_infeasible(5e-10, 1.0));
    assert!(phase1_infeasible(2e-9, 1.0));
    assert!(!phase1_infeasible(5e-8, 100.0));
    assert!(phase1_infeasible(2e-7, 100.0));
}
