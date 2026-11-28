//! Dense two-phase simplex solver with Bland's rule for scaling stones into halfspace regions.
//!
//! Solves:
//! ```text
//! maximize   k
//! subject to n_j · t + k * h_j <= m_j   for j = 1..J
//!            k >= 0,  t in R^3 free
//! ```
//! where `t` is the stone's position, `k` its scale, and `h_j >= 0` the support of the
//! stone in direction `n_j` at unit scale.
//!
//! The module is private to `rough_plan`: [`ScaleRow`], [`LpScratch`] and the solvers are
//! reachable only inside it.
//!
//! # The dual solver
//!
//! The LP has four unknowns (`t` and `k`) and one constraint per row, so the tableau solver
//! pivots a `(J + 1) x (J + 8 + artificials)` tableau. Its dual has four constraints and
//! `J` unknowns:
//! ```text
//! minimize   m . y
//! subject to sum_j y_j n_j = 0,  sum_j y_j h_j - s = 1,  y >= 0,  s >= 0
//! ```
//! [`max_scale_dual_with_scratch`] (in `lp_dual.rs`, re-exported here) solves it with a
//! two-phase simplex (Bland's rule) on a tableau of five rows and `J + 6` columns: the `y`
//! columns, the surplus `s`, four artificial columns that start as the identity, and the
//! right-hand side. A pivot costs about `5 (J + 6)` operations instead of `(J + 1)(J + 8)`.
//!
//! Both solvers share the pivot, the leaving-row rule and the tolerances of the drive-out
//! pivot and of the phase-1 test. The `Option` entry points return `None` for every failure;
//! the `_checked` ones return an [`LpFailure`] that tells a solver that gave up from an
//! empty region.
//!
//! The four artificial columns of a tableau always hold the inverse of its basis, so the
//! multipliers `c_B B^-1` of the final basis are the optimal solution of the primal
//! (the dual of the dual): `t` is the first three, `k` the fourth.
//!
//! The optimum value of an LP is unique, the optimal point is not. The piece table needs
//! only the scale, so it takes it from the dual solver. Every caller that uses the stone
//! position keeps the tableau solver, so its positions stay the ones that solver picks.

/// One constraint `normal · t + scale * support <= offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleRow {
    /// Outward unit normal of the halfspace constraint.
    pub normal: [f64; 3],
    /// Support of the stone in direction `normal` at unit scale (`h_j >= 0`).
    pub support: f64,
    /// Offset of the halfspace plane (`m_j`).
    pub offset: f64,
}

/// Why a solver returned no scale.
///
/// The `Option`-returning entry points report every failure as `None`; the `_checked` entry
/// points keep the reason, so a solver that gave up is not mistaken for an empty region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LpFailure {
    /// No rows, a row that is not finite (normal, support or offset), or a negative support.
    InvalidInput,
    /// The LP has no finite optimum: the region is empty even at `k = 0`, or nothing limits `k`
    /// (also: no pivot row within tolerance for the entering column of phase 2).
    NoOptimum,
    /// The solver stopped without an answer: the iteration cap was hit, a phase-1 entering
    /// column had no pivot row within tolerance, or the final point was not finite or broke a
    /// row it could not absorb.
    GaveUp,
}

/// Tableau and basis storage of the LP solver, reused so repeated solves do not reallocate.
#[derive(Default, Debug)]
pub struct LpScratch {
    pub(crate) tableau: Vec<f64>,
    pub(crate) basic_vars: Vec<usize>,
}

impl LpScratch {
    /// Creates a new empty scratch workspace.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Solves for the maximum scale `k` and stone position `t` with a fresh workspace.
///
/// Returns `None` when the region is infeasible even at `k = 0`, or the iteration cap is hit.
/// Only tests solve one-off problems; production callers reuse a scratch through
/// [`max_scale_with_scratch`].
#[cfg(test)]
#[must_use]
pub fn max_scale(rows: &[ScaleRow]) -> Option<(f64, [f64; 3])> {
    let mut scratch = LpScratch::new();
    max_scale_with_scratch(rows, &mut scratch)
}

/// Simplex iterations allowed for `j_count` rows (phase 1 and phase 2 together).
pub(super) const fn iteration_cap(j_count: usize) -> usize {
    50 * (j_count + 8)
}

/// Solves for the maximum scale `k` and stone position `t` using the provided reusable workspace.
///
/// Returns `None` if the region is empty / infeasible even at `k = 0`, if `k` is unbounded,
/// if a row is not finite (normal, support or offset) or has a negative support, or if the
/// iteration cap is hit.
///
/// A solver that gave up (see [`LpFailure::GaveUp`]) is logged at debug level, so it is not
/// mistaken for an empty region; the result is `None` as for every other failure.
pub fn max_scale_with_scratch(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
) -> Option<(f64, [f64; 3])> {
    logged_if_gave_up(max_scale_checked_with_scratch(rows, scratch), "tableau")
}

/// `result` as an `Option`, after a debug line when the solver `solver` gave up.
pub(super) fn logged_if_gave_up(
    result: Result<(f64, [f64; 3]), LpFailure>,
    solver: &str,
) -> Option<(f64, [f64; 3])> {
    if matches!(result, Err(LpFailure::GaveUp)) {
        tracing::debug!(
            "Rough planner: the {solver} LP solver gave up on a stone; the stone counts as not fitting"
        );
    }
    result.ok()
}

/// [`max_scale_with_scratch`] that tells a failure from an empty region.
///
/// # Errors
///
/// [`LpFailure::InvalidInput`] for a row the solver refuses, [`LpFailure::NoOptimum`] for an
/// empty region or an unbounded scale, [`LpFailure::GaveUp`] when the solver stopped without
/// an answer.
pub fn max_scale_checked_with_scratch(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
) -> Result<(f64, [f64; 3]), LpFailure> {
    solve(rows, scratch, iteration_cap(rows.len()))
}

/// [`max_scale_checked_with_scratch`] with an explicit simplex iteration cap.
pub(super) fn solve(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
    max_iterations: usize,
) -> Result<(f64, [f64; 3]), LpFailure> {
    if rows.is_empty() {
        return Err(LpFailure::InvalidInput);
    }

    let j_count = rows.len();
    let artificial_count = checked_artificial_count(rows)?;

    let rhs_col = 7 + j_count + artificial_count;
    let num_cols = rhs_col + 1;
    let num_rows = j_count + 1;
    let total_cells = num_rows * num_cols;

    // `clear` then `resize` zero-fills every cell (a bare `resize` keeps the previous solve's
    // pivoted values) and keeps the allocation.
    scratch.tableau.clear();
    scratch.tableau.resize(total_cells, 0.0);
    scratch.basic_vars.clear();
    scratch.basic_vars.resize(j_count, 0);

    setup_tableau(rows, scratch, num_cols, rhs_col);

    let mut iterations = 0;

    if artificial_count > 0 {
        run_phase1(
            rows,
            scratch,
            num_cols,
            artificial_count,
            max_iterations,
            &mut iterations,
        )?;
    }

    run_phase2(scratch, j_count, num_cols, max_iterations, &mut iterations)?;

    let (k, t) = extract_solution(scratch, j_count, num_cols, rhs_col);
    post_check_feasibility(rows, t, k)
}

/// The number of rows with a negative offset (each needs an artificial variable in the
/// tableau solver), or [`LpFailure::InvalidInput`] when a row is not finite (normal, support
/// or offset) or has a negative support.
pub(super) fn checked_artificial_count(rows: &[ScaleRow]) -> Result<usize, LpFailure> {
    let mut artificial_count = 0;
    for row in rows {
        if !row.normal.iter().all(|c| c.is_finite())
            || !row.offset.is_finite()
            || !row.support.is_finite()
            || row.support < 0.0
        {
            return Err(LpFailure::InvalidInput);
        }
        if row.offset < 0.0 {
            artificial_count += 1;
        }
    }
    Ok(artificial_count)
}

fn setup_tableau(rows: &[ScaleRow], scratch: &mut LpScratch, num_cols: usize, rhs_col: usize) {
    let j_count = rows.len();
    let mut next_art = 0;
    for (j, row) in rows.iter().enumerate() {
        let r_offset = j * num_cols;
        if row.offset >= 0.0 {
            scratch.tableau[r_offset] = row.normal[0];
            scratch.tableau[r_offset + 1] = row.normal[1];
            scratch.tableau[r_offset + 2] = row.normal[2];
            scratch.tableau[r_offset + 3] = -row.normal[0];
            scratch.tableau[r_offset + 4] = -row.normal[1];
            scratch.tableau[r_offset + 5] = -row.normal[2];
            scratch.tableau[r_offset + 6] = row.support;
            scratch.tableau[r_offset + 7 + j] = 1.0;
            scratch.tableau[r_offset + rhs_col] = row.offset;
            scratch.basic_vars[j] = 7 + j;
        } else {
            scratch.tableau[r_offset] = -row.normal[0];
            scratch.tableau[r_offset + 1] = -row.normal[1];
            scratch.tableau[r_offset + 2] = -row.normal[2];
            scratch.tableau[r_offset + 3] = row.normal[0];
            scratch.tableau[r_offset + 4] = row.normal[1];
            scratch.tableau[r_offset + 5] = row.normal[2];
            scratch.tableau[r_offset + 6] = -row.support;
            scratch.tableau[r_offset + 7 + j] = -1.0;
            let art_col = 7 + j_count + next_art;
            scratch.tableau[r_offset + art_col] = 1.0;
            scratch.tableau[r_offset + rhs_col] = -row.offset;
            scratch.basic_vars[j] = art_col;
            next_art += 1;
        }
    }
}

fn run_phase1(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
    num_cols: usize,
    artificial_count: usize,
    max_iterations: usize,
    iterations: &mut usize,
) -> Result<(), LpFailure> {
    let j_count = rows.len();
    let num_rows = j_count + 1;
    let obj_row = j_count;
    let obj_offset = obj_row * num_cols;
    // Maximise `-sum(artificials)`: the objective row starts with `+1` on every artificial
    // column, and each artificial's constraint row is then subtracted so the basic
    // artificial columns end at a reduced cost of exactly zero.
    for a in 0..artificial_count {
        scratch.tableau[obj_offset + 7 + j_count + a] = 1.0;
    }
    for (j, row) in rows.iter().enumerate() {
        if row.offset < 0.0 {
            let r_offset = j * num_cols;
            for c in 0..num_cols {
                scratch.tableau[obj_offset + c] -= scratch.tableau[r_offset + c];
            }
        }
    }

    loop {
        *iterations += 1;
        if *iterations > max_iterations {
            return Err(LpFailure::GaveUp);
        }

        // A nonbasic artificial never re-enters: its constraint row is already satisfied
        // with the artificial at zero, so the restricted problem is exact.
        let Some(enter_col) = find_entering_col(&scratch.tableau, num_cols, obj_row, 7 + j_count)
        else {
            break;
        };

        // The phase-1 objective is bounded, so an improving column always has a pivot row.
        let leave_row = find_leaving_row(
            &scratch.tableau,
            num_cols,
            j_count,
            &scratch.basic_vars,
            enter_col,
        )
        .ok_or(LpFailure::GaveUp)?;

        pivot(
            &mut scratch.tableau,
            num_cols,
            num_rows,
            &mut scratch.basic_vars,
            leave_row,
            enter_col,
        );
    }

    let rhs_col = 7 + j_count + artificial_count;
    // The objective's right-hand side is minus the sum of the artificials left.
    let residual = -scratch.tableau[obj_row * num_cols + rhs_col];
    // The rounding error left in the phase-1 objective grows with the size of the offsets, so
    // the infeasibility tolerance scales with the largest one (never below 1).
    let offset_scale = rows.iter().fold(1.0_f64, |m, row| m.max(row.offset.abs()));
    if phase1_infeasible(residual, offset_scale) {
        return Err(LpFailure::NoOptimum);
    }

    drive_out_artificials(scratch, j_count, num_cols);
    Ok(())
}

/// Pivots every artificial variable still basic after phase 1 out of the basis, on the real
/// column (structural or slack) with the largest `|entry|` of its row. A row whose real
/// entries are all negligible is redundant: its artificial stays basic at zero.
fn drive_out_artificials(scratch: &mut LpScratch, j_count: usize, num_cols: usize) {
    let real_cols = 7 + j_count;
    let num_rows = j_count + 1;
    for r in 0..j_count {
        if scratch.basic_vars[r] < real_cols {
            continue;
        }
        let r_offset = r * num_cols;
        if let Some(best_col) = drive_out_column(&scratch.tableau[r_offset..r_offset + real_cols]) {
            pivot(
                &mut scratch.tableau,
                num_cols,
                num_rows,
                &mut scratch.basic_vars,
                r,
                best_col,
            );
        }
    }
}

/// The column a basic artificial is pivoted out on: the entry of `row` with the largest
/// magnitude (the lowest index on a tie), when it passes [`DRIVE_OUT_TOL`] relative to the
/// largest entry of the row (at least 1); `None` for a row of negligible entries.
///
/// Both solvers drive their artificials out with this rule.
pub(super) fn drive_out_column(row: &[f64]) -> Option<usize> {
    let max_abs = row.iter().fold(1.0_f64, |m, &x| m.max(x.abs()));
    let (best_col, best_abs) = row
        .iter()
        .enumerate()
        .fold((0, 0.0_f64), |(col, abs), (c, &x)| {
            if x.abs() > abs {
                (c, x.abs())
            } else {
                (col, abs)
            }
        });
    (best_abs > DRIVE_OUT_TOL * max_abs).then_some(best_col)
}

/// Whether a phase-1 residual (the sum of the artificials left, never negative up to
/// rounding) shows an infeasible problem: it exceeds [`PHASE1_TOL`] times `scale`.
///
/// `scale` is the largest magnitude the tableau carries, at least 1. Both solvers test their
/// phase 1 with this rule.
pub(super) const fn phase1_infeasible(residual: f64, scale: f64) -> bool {
    residual > PHASE1_TOL * scale
}

fn run_phase2(
    scratch: &mut LpScratch,
    j_count: usize,
    num_cols: usize,
    max_iterations: usize,
    iterations: &mut usize,
) -> Result<(), LpFailure> {
    let num_rows = j_count + 1;
    let obj_row = j_count;
    let obj_offset = obj_row * num_cols;
    scratch.tableau[obj_offset..obj_offset + num_cols].fill(0.0);
    scratch.tableau[obj_offset + 6] = -1.0;

    for r in 0..j_count {
        if scratch.basic_vars[r] == 6 {
            let r_offset = r * num_cols;
            for c in 0..num_cols {
                scratch.tableau[obj_offset + c] += scratch.tableau[r_offset + c];
            }
            break;
        }
    }

    loop {
        *iterations += 1;
        if *iterations > max_iterations {
            return Err(LpFailure::GaveUp);
        }

        let Some(enter_col) = find_entering_col(&scratch.tableau, num_cols, obj_row, 7 + j_count)
        else {
            break;
        };

        // No row bounds the entering column: the scale is unbounded.
        let leave_row = find_leaving_row(
            &scratch.tableau,
            num_cols,
            j_count,
            &scratch.basic_vars,
            enter_col,
        )
        .ok_or(LpFailure::NoOptimum)?;

        pivot(
            &mut scratch.tableau,
            num_cols,
            num_rows,
            &mut scratch.basic_vars,
            leave_row,
            enter_col,
        );
    }

    Ok(())
}

fn extract_solution(
    scratch: &LpScratch,
    j_count: usize,
    num_cols: usize,
    rhs_col: usize,
) -> (f64, [f64; 3]) {
    let mut t_pos = [0.0; 3];
    let mut t_neg = [0.0; 3];
    let mut k = 0.0;

    for j in 0..j_count {
        let b = scratch.basic_vars[j];
        let val = scratch.tableau[j * num_cols + rhs_col];
        if b == 6 {
            k = val;
        } else if b < 3 {
            t_pos[b] = val;
        } else if (3..6).contains(&b) {
            t_neg[b - 3] = val;
        }
    }

    let t = [
        t_pos[0] - t_neg[0],
        t_pos[1] - t_neg[1],
        t_pos[2] - t_neg[2],
    ];

    (k, t)
}

/// The solution `(k, t)` checked against every row, or the failure: [`LpFailure::GaveUp`] for
/// a non-finite value (every comparison below is false for a NaN, so it would pass) or a row
/// violated beyond its tolerance by a stone without support, [`LpFailure::NoOptimum`] for a
/// scale below zero beyond rounding. A violation the support can absorb shrinks the scale.
pub(super) fn post_check_feasibility(
    rows: &[ScaleRow],
    t: [f64; 3],
    mut k: f64,
) -> Result<(f64, [f64; 3]), LpFailure> {
    if !k.is_finite() || !t.iter().all(|c| c.is_finite()) {
        return Err(LpFailure::GaveUp);
    }
    let mut max_shrink: f64 = 0.0;
    for row in rows {
        let dot_t = row.normal[2].mul_add(t[2], row.normal[0].mul_add(t[0], row.normal[1] * t[1]));
        let lhs = k.mul_add(row.support, dot_t);
        let violation = lhs - row.offset;
        let tol = 1e-9 * (1.0 + row.offset.abs());
        if violation > tol {
            if row.support > 1e-12 {
                let shrink = violation / row.support;
                if shrink > max_shrink {
                    max_shrink = shrink;
                }
            } else {
                return Err(LpFailure::GaveUp);
            }
        }
    }

    if max_shrink > 0.0 {
        k -= max_shrink;
    }
    if k < 0.0 {
        if k >= -1e-9 {
            k = 0.0;
        } else {
            return Err(LpFailure::NoOptimum);
        }
    }

    Ok((k, t))
}

pub(super) fn find_entering_col(
    tableau: &[f64],
    num_cols: usize,
    obj_row: usize,
    candidate_cols: usize,
) -> Option<usize> {
    let obj_offset = obj_row * num_cols;
    let max_abs = tableau[obj_offset..obj_offset + candidate_cols]
        .iter()
        .fold(1.0_f64, |m, &x| m.max(x.abs()));
    let tol = 1e-12 * max_abs;

    (0..candidate_cols).find(|&c| tableau[obj_offset + c] < -tol)
}

/// The row of the minimum ratio `value / entry` over the constraint rows whose entry in
/// `enter_col` passes the pivot tolerance of [`pivot_threshold`], the row with the lowest basic
/// variable on a tie; `None` when no row qualifies.
pub(super) fn find_leaving_row(
    tableau: &[f64],
    num_cols: usize,
    j_count: usize,
    basic_vars: &[usize],
    enter_col: usize,
) -> Option<usize> {
    let rhs_col = num_cols - 1;
    let threshold = pivot_threshold(tableau, num_cols, j_count, enter_col);
    // The best row so far as `(row, ratio, basic variable)`.
    let mut best: Option<(usize, f64, usize)> = None;

    for (r, &basic_var) in basic_vars.iter().enumerate().take(j_count) {
        let r_offset = r * num_cols;
        let coeff = tableau[r_offset + enter_col];
        if coeff.is_nan() || coeff <= threshold {
            continue;
        }
        let ratio = (tableau[r_offset + rhs_col] / coeff).max(0.0);
        let better = match best {
            None => true,
            Some((_, min_ratio, best_basic_var)) => {
                let tol = PIVOT_TOL * (1.0 + min_ratio.abs());
                ratio < min_ratio - tol
                    || ((ratio - min_ratio).abs() <= tol && basic_var < best_basic_var)
            }
        };
        if better {
            best = Some((r, ratio, basic_var));
        }
    }
    best.map(|(row, _, _)| row)
}

/// The smallest entry of `enter_col` that may serve as a pivot: [`PIVOT_TOL`] times the largest
/// magnitude in that column over the first `rows` rows (at least 1). A column-relative bound
/// costs `rows` reads per pivot, where one relative to each row would read every entry.
///
/// Both solvers choose their leaving row with this bound.
fn pivot_threshold(tableau: &[f64], num_cols: usize, rows: usize, enter_col: usize) -> f64 {
    let col_max = (0..rows).fold(1.0_f64, |m, r| {
        m.max(tableau[r * num_cols + enter_col].abs())
    });
    PIVOT_TOL * col_max
}

pub(super) fn pivot(
    tableau: &mut [f64],
    num_cols: usize,
    num_rows: usize,
    basic_vars: &mut [usize],
    pivot_row: usize,
    enter_col: usize,
) {
    let p_offset = pivot_row * num_cols;
    let pivot_val = tableau[p_offset + enter_col];
    let inv_pivot = 1.0 / pivot_val;

    for c in 0..num_cols {
        tableau[p_offset + c] *= inv_pivot;
    }
    tableau[p_offset + enter_col] = 1.0;

    for r in 0..num_rows {
        if r != pivot_row {
            let r_offset = r * num_cols;
            let factor = tableau[r_offset + enter_col];
            if factor.abs() > 1e-15 {
                for c in 0..num_cols {
                    // Plain `a - f * b`: a target without hardware FMA (wasm32, x86-64 built
                    // without `+fma`) would make `mul_add` a library call per tableau cell
                    // that also stops the loop from vectorising. rustc never fuses the two
                    // operations by itself, so the result is the same on every target.
                    #[expect(
                        clippy::suboptimal_flops,
                        reason = "mul_add is a library call per cell without hardware FMA"
                    )]
                    let updated = tableau[r_offset + c] - factor * tableau[p_offset + c];
                    tableau[r_offset + c] = updated;
                }
                tableau[r_offset + enter_col] = 0.0;
            }
        }
    }
    basic_vars[pivot_row] = enter_col;
}

/// Tolerance of both solvers for a pivot entry in the choice of the leaving row and for a tie
/// of two ratios, relative to a scale of at least 1.
const PIVOT_TOL: f64 = 1e-12;

/// Tolerance of both solvers for the pivot that drives an artificial out of the basis, relative
/// to the largest entry of its row (at least 1). Stricter than [`PIVOT_TOL`], because a pivot
/// on a tiny entry divides the artificial's rounding residue by it.
const DRIVE_OUT_TOL: f64 = 1e-9;

/// Tolerance of both solvers for the residual of phase 1, relative to the scale of the problem
/// (at least 1).
const PHASE1_TOL: f64 = 1e-9;

#[cfg(test)]
pub use super::lp_dual::max_scale_dual_checked_with_scratch;
pub use super::lp_dual::max_scale_dual_with_scratch;
