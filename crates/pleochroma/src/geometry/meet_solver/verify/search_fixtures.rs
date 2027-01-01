//! Small solids and hand-computed figures for the repair-search tests.
//!
//! The box is `[-1, 1] x [-culet, table] x [-1, 1]` at gear 4. Its height over width is
//! `(table + culet) / 2` and its length over width is 1.

use std::cell::Cell;

use super::*;
use crate::geometry::meet_solver::{SolvePhase, SolveProgress};

/// An anchor tier with the given mast.
pub(super) fn anchor(angle_deg: f64, indices: Vec<f64>, mast: f64) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        names: vec![],
        pick: None,
    }
}

/// A tier solved by meets.
pub(super) fn derived(angle_deg: f64, index: f64) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: vec![index],
        constraint: MeetConstraint::MeetExisting,
        names: vec![],
        pick: None,
    }
}

/// Tiers `[girdle, table, culet]` of the box.
pub(super) fn box_tiers(table: f64, culet: f64) -> Vec<MeetTierInput> {
    vec![
        anchor(90.0, vec![0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(0.0, vec![], table),
        anchor(-0.0, vec![], culet),
    ]
}

/// The box plus tier 3, a 45 degree facet on one top corner. Its first-touch level is
/// `1 + table / sqrt 2`, the rank-1 one `1 - culet / sqrt 2`, the next `table / sqrt 2`.
pub(super) fn corner_box(table: f64, culet: f64) -> Vec<MeetTierInput> {
    let mut tiers = box_tiers(table, culet);
    tiers.push(derived(45.0, 0.5));
    tiers
}

/// Printed height over width, with an optional printed length over width.
pub(super) fn targets(hw: f64, lw: Option<f64>) -> ExternalProportions {
    ExternalProportions {
        hw: Some(hw),
        lw,
        ..Default::default()
    }
}

/// The relative deviation of a measured figure from a printed one.
pub(super) fn off(measured: f64, printed: f64) -> f64 {
    (measured - printed).abs() / printed
}

/// `actual` equals a hand-computed value within 1e-9.
pub(super) fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1.0e-9,
        "{actual} vs expected {expected}"
    );
}

/// Runs `operation` under a control that counts the pipeline runs that started: every run
/// reports the least-squares phase exactly once.
pub(super) fn counting_runs<T>(operation: impl FnOnce(&SolveControl<'_>) -> T) -> (T, usize) {
    let runs = Cell::new(0_usize);
    let report = |progress: SolveProgress| {
        if progress.phase == SolvePhase::LeastSquares {
            runs.set(runs.get() + 1);
        }
    };
    let control = SolveControl::with_progress(&report);
    let result = operation(&control);
    (result, runs.get())
}

/// The public verified solve, with the number of pipeline runs observed to start.
pub(super) fn solve_counted(
    gear: u32,
    tiers: &[MeetTierInput],
    printed: &ExternalProportions,
    adjustable: &[usize],
) -> (Vec<SolvedTier>, VerifiedSolveReport, usize) {
    let (result, runs) = counting_runs(|control| {
        solve_meet_points_verified_with(gear, tiers, printed, adjustable, control)
    });
    let (solved, report) = result.expect("a progress control never cancels");
    (solved, report, runs)
}
