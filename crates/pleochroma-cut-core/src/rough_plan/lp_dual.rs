//! The dual solver of the scale LP.
//!
//! See the module documentation of `lp.rs` for the problem, the dual and the reading of the
//! final basis. The tableau helpers, the tolerances and the failure type are shared with the
//! tableau solver there.

use super::lp::{
    LpFailure, LpScratch, ScaleRow, checked_artificial_count, drive_out_column, find_entering_col,
    find_leaving_row, iteration_cap, logged_if_gave_up, phase1_infeasible, pivot,
    post_check_feasibility,
};

/// Constraint rows of the dual tableau; its reduced-cost row follows them.
const DUAL_ROWS: usize = 4;

/// Solves for the maximum scale `k` through the dual LP, using the provided reusable workspace.
///
/// The contract is that of [`super::lp::max_scale_with_scratch`]: `None` for no rows, for a row
/// that is not finite or has a negative support, for an empty region, for an unbounded scale and
/// when the iteration cap is hit. The scale is the optimum of the same LP and so equals the
/// tableau solver's up to rounding; the position is a vertex of the optimal face that need
/// not be the tableau solver's. Callers that use the position use
/// [`super::lp::max_scale_with_scratch`]. A solver that gave up is logged at debug level, as
/// there.
pub fn max_scale_dual_with_scratch(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
) -> Option<(f64, [f64; 3])> {
    logged_if_gave_up(max_scale_dual_checked_with_scratch(rows, scratch), "dual")
}

/// [`max_scale_dual_with_scratch`] that tells a failure from an empty region.
///
/// # Errors
///
/// As [`super::lp::max_scale_checked_with_scratch`]. The dual finds no feasible basis both for
/// an empty region without support and for an unbounded scale; both are
/// [`LpFailure::NoOptimum`].
pub fn max_scale_dual_checked_with_scratch(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
) -> Result<(f64, [f64; 3]), LpFailure> {
    solve_dual(rows, scratch, iteration_cap(rows.len()))
}

/// [`max_scale_dual_checked_with_scratch`] with an explicit simplex iteration cap.
pub(super) fn solve_dual(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
    max_iterations: usize,
) -> Result<(f64, [f64; 3]), LpFailure> {
    if rows.is_empty() {
        return Err(LpFailure::InvalidInput);
    }
    checked_artificial_count(rows)?;

    let j_count = rows.len();
    let num_cols = j_count + 6;
    scratch.tableau.clear();
    scratch.tableau.resize((DUAL_ROWS + 1) * num_cols, 0.0);
    scratch.basic_vars.clear();
    scratch.basic_vars.resize(DUAL_ROWS, 0);

    setup_dual_tableau(rows, scratch, num_cols);

    let mut iterations = 0;
    dual_phase1(rows, scratch, num_cols, max_iterations, &mut iterations)?;
    dual_phase2(rows, scratch, num_cols, max_iterations, &mut iterations)?;

    let costs = dual_basic_costs(rows, &scratch.basic_vars);
    let (k, t) = dual_solution(&scratch.tableau, &costs, j_count, num_cols);
    post_check_feasibility(rows, t, k)
}

/// Fills the dual tableau: column `j` is `(n_j, h_j)`, column `J` the surplus `(0, 0, 0, -1)`,
/// columns `J + 1 ..= J + 4` the artificial identity (the first basis), the last column the
/// right-hand side `(0, 0, 0, 1)`.
fn setup_dual_tableau(rows: &[ScaleRow], scratch: &mut LpScratch, num_cols: usize) {
    let j_count = rows.len();
    for (j, row) in rows.iter().enumerate() {
        scratch.tableau[j] = row.normal[0];
        scratch.tableau[num_cols + j] = row.normal[1];
        scratch.tableau[2 * num_cols + j] = row.normal[2];
        scratch.tableau[3 * num_cols + j] = row.support;
    }
    scratch.tableau[3 * num_cols + j_count] = -1.0;
    for i in 0..DUAL_ROWS {
        scratch.tableau[i * num_cols + j_count + 1 + i] = 1.0;
        scratch.basic_vars[i] = j_count + 1 + i;
    }
    scratch.tableau[4 * num_cols - 1] = 1.0;
}

/// The cost of every basic variable in the dual's objective `m . y`: the offset of a `y`
/// column, zero for the surplus and the artificials.
fn dual_basic_costs(rows: &[ScaleRow], basic_vars: &[usize]) -> [f64; DUAL_ROWS] {
    let mut costs = [0.0; DUAL_ROWS];
    for (cost, &col) in costs.iter_mut().zip(basic_vars) {
        *cost = rows.get(col).map_or(0.0, |row| row.offset);
    }
    costs
}

/// Phase 1 of the dual: finds a feasible basis, or [`LpFailure::NoOptimum`] when the dual is
/// infeasible (nothing bounds the scale, or the region is empty).
///
/// The cost is 1 on the artificials and 0 elsewhere. Artificials left in the basis at zero
/// are then pivoted out where a real column allows it.
fn dual_phase1(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
    num_cols: usize,
    max_iterations: usize,
    iterations: &mut usize,
) -> Result<(), LpFailure> {
    let j_count = rows.len();
    let rhs_col = num_cols - 1;
    let obj_offset = DUAL_ROWS * num_cols;
    for c in 0..=j_count {
        let sum: f64 = (0..DUAL_ROWS)
            .map(|r| scratch.tableau[r * num_cols + c])
            .sum();
        scratch.tableau[obj_offset + c] = -sum;
    }

    // The phase-1 objective is bounded, so an improving column always has a pivot row.
    dual_pivot_loop(
        scratch,
        j_count,
        num_cols,
        max_iterations,
        iterations,
        LpFailure::GaveUp,
    )?;

    let residual: f64 = scratch
        .basic_vars
        .iter()
        .enumerate()
        .filter(|&(_, &basic)| basic > j_count)
        .map(|(r, _)| scratch.tableau[r * num_cols + rhs_col])
        .sum();
    // The entries of the tableau are unit normals and the supports.
    let scale = rows.iter().fold(1.0_f64, |m, row| m.max(row.support));
    if phase1_infeasible(residual, scale) {
        return Err(LpFailure::NoOptimum);
    }

    dual_drive_out(scratch, j_count, num_cols);
    Ok(())
}

/// Pivots every artificial still basic after phase 1 out of the basis, on the real column
/// of its row chosen by `drive_out_column`. Its basic value is zero, so no value moves
/// whatever the entry's sign. A row without such an entry is redundant: its artificial stays
/// basic at zero.
fn dual_drive_out(scratch: &mut LpScratch, j_count: usize, num_cols: usize) {
    for r in 0..DUAL_ROWS {
        if scratch.basic_vars[r] <= j_count {
            continue;
        }
        let row = &scratch.tableau[(r * num_cols)..=(r * num_cols + j_count)];
        if let Some(best_col) = drive_out_column(row) {
            pivot(
                &mut scratch.tableau,
                num_cols,
                DUAL_ROWS + 1,
                &mut scratch.basic_vars,
                r,
                best_col,
            );
        }
    }
}

/// Phase 2 of the dual: minimises `m . y` from the feasible basis of phase 1.
///
/// The reduced costs are rebuilt from the basis: `d_c = cost_c - sum_r cost_basic(r) T[r][c]`.
/// [`LpFailure::NoOptimum`] when the dual is unbounded (the primal region is empty),
/// [`LpFailure::GaveUp`] when the iteration cap is hit.
fn dual_phase2(
    rows: &[ScaleRow],
    scratch: &mut LpScratch,
    num_cols: usize,
    max_iterations: usize,
    iterations: &mut usize,
) -> Result<(), LpFailure> {
    let costs = dual_basic_costs(rows, &scratch.basic_vars);
    let obj_offset = DUAL_ROWS * num_cols;
    for c in 0..num_cols {
        let mut reduced = rows.get(c).map_or(0.0, |row| row.offset);
        for (r, &cost) in costs.iter().enumerate() {
            reduced = cost.mul_add(-scratch.tableau[r * num_cols + c], reduced);
        }
        scratch.tableau[obj_offset + c] = reduced;
    }

    dual_pivot_loop(
        scratch,
        rows.len(),
        num_cols,
        max_iterations,
        iterations,
        LpFailure::NoOptimum,
    )
}

/// Bland's rule on the dual tableau until no real column (`y` or surplus) has a negative
/// reduced cost. An entering column without a pivot row gives `no_pivot_row`; a hit iteration
/// cap gives [`LpFailure::GaveUp`].
fn dual_pivot_loop(
    scratch: &mut LpScratch,
    j_count: usize,
    num_cols: usize,
    max_iterations: usize,
    iterations: &mut usize,
    no_pivot_row: LpFailure,
) -> Result<(), LpFailure> {
    loop {
        *iterations += 1;
        if *iterations > max_iterations {
            return Err(LpFailure::GaveUp);
        }

        // An artificial never enters.
        let Some(enter_col) = find_entering_col(&scratch.tableau, num_cols, DUAL_ROWS, j_count + 1)
        else {
            break;
        };

        let leave_row = find_leaving_row(
            &scratch.tableau,
            num_cols,
            DUAL_ROWS,
            &scratch.basic_vars,
            enter_col,
        )
        .ok_or(no_pivot_row)?;

        pivot(
            &mut scratch.tableau,
            num_cols,
            DUAL_ROWS + 1,
            &mut scratch.basic_vars,
            leave_row,
            enter_col,
        );
    }
    Ok(())
}

/// The primal solution `(k, t)` from the final basis: the multipliers
/// `pi_i = sum_r cost_basic(r) T[r][J + 1 + i]` of the four artificial columns, which hold
/// the inverse basis. `t` is `(pi_0, pi_1, pi_2)`, `k` is `pi_3`.
fn dual_solution(
    tableau: &[f64],
    costs: &[f64; DUAL_ROWS],
    j_count: usize,
    num_cols: usize,
) -> (f64, [f64; 3]) {
    let mut pi = [0.0; DUAL_ROWS];
    for (i, multiplier) in pi.iter_mut().enumerate() {
        let col = j_count + 1 + i;
        for (r, &cost) in costs.iter().enumerate() {
            *multiplier = cost.mul_add(tableau[r * num_cols + col], *multiplier);
        }
    }
    (pi[3], [pi[0], pi[1], pi[2]])
}
