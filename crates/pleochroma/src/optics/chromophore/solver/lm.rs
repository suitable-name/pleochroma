//! Levenberg-Marquardt in log space.

use super::{
    MAX_DEEP_SUBSET,
    model::{Resid, dot},
};

/// The most free items of a candidate: the size the Levenberg-Marquardt arrays are made for.
pub(super) const LM_DIM: usize = MAX_DEEP_SUBSET;

/// Solves the symmetric `dim x dim` system `lhs solution = rhs` (`dim <= LM_DIM`: the leading
/// block of the arrays) by Gaussian elimination with partial pivoting; `None` when singular.
pub(super) fn solve_small(
    dim: usize,
    matrix: &[[f64; LM_DIM]; LM_DIM],
    mut rhs: [f64; LM_DIM],
) -> Option<[f64; LM_DIM]> {
    let mut lhs = *matrix;
    for col in 0..dim {
        let piv = (col..dim)
            .max_by(|&first, &second| lhs[first][col].abs().total_cmp(&lhs[second][col].abs()))?;
        if lhs[piv][col].abs() < 1e-300 {
            return None;
        }
        lhs.swap(col, piv);
        rhs.swap(col, piv);
        for row in (col + 1)..dim {
            let factor = lhs[row][col] / lhs[col][col];
            for inner in col..dim {
                let prod = factor * lhs[col][inner];
                lhs[row][inner] -= prod;
            }
            let prod_rhs = factor * rhs[col];
            rhs[row] -= prod_rhs;
        }
    }
    let mut solution = [0.0; LM_DIM];
    for row in (0..dim).rev() {
        let mut sum = rhs[row];
        for inner in (row + 1)..dim {
            let prod = lhs[row][inner] * solution[inner];
            sum -= prod;
        }
        solution[row] = sum / lhs[row][row];
    }
    solution
        .iter()
        .all(|value| value.is_finite())
        .then_some(solution)
}

/// Projected Levenberg-Marquardt on `params` (log amounts) with box bounds, a finite-difference
/// Jacobian and Marquardt scaling; at most `iters` iterations. Returns the best point and its
/// squared residual and its residual vector (the one `residual_fn` returned at that point, so a
/// caller need not evaluate the best point again).
pub(super) fn lm_log<F, E>(
    mut params: Vec<f64>,
    lo: &[f64],
    hi: &[f64],
    iters: usize,
    project: &dyn Fn(&mut [f64]),
    residual_fn: &mut F,
) -> Result<(Vec<f64>, f64, Resid), E>
where
    F: FnMut(&[f64]) -> Result<Resid, E>,
{
    const FD_STEP: f64 = 1e-3;
    const MAX_STEP: f64 = 2.0;
    let count = params.len();
    let mut residual = residual_fn(&params)?;
    let mut cost = dot(&residual);
    let mut lambda = 1e-2;
    for _ in 0..iters {
        if cost < 1e-10 {
            break;
        }
        let mut jac = [[0.0; 6]; LM_DIM];
        for j in 0..count {
            let mut shifted = params.clone();
            let step = if params[j] + FD_STEP > hi[j] {
                -FD_STEP
            } else {
                FD_STEP
            };
            shifted[j] += step;
            let shifted_residual = residual_fn(&shifted)?;
            for k in 0..6 {
                jac[j][k] = (shifted_residual[k] - residual[k]) / step;
            }
        }
        let mut jtj = [[0.0; LM_DIM]; LM_DIM];
        let mut jtr = [0.0; LM_DIM];
        for i in 0..count {
            for j in 0..count {
                jtj[i][j] = (0..6).map(|k| jac[i][k] * jac[j][k]).sum();
            }
            jtr[i] = (0..6).map(|k| jac[i][k] * residual[k]).sum();
        }
        let mut accepted = false;
        let mut step_norm = 0.0;
        let mut gain = 0.0;
        for _ in 0..4 {
            let mut normal = jtj;
            for i in 0..count {
                let damping = lambda * jtj[i][i].max(1e-9);
                normal[i][i] += damping;
            }
            let rhs = jtr.map(|value| -value);
            if let Some(delta) = solve_small(count, &normal, rhs) {
                let mut next = params.clone();
                for j in 0..count {
                    next[j] = (params[j] + delta[j].clamp(-MAX_STEP, MAX_STEP)).clamp(lo[j], hi[j]);
                }
                project(&mut next);
                for j in 0..count {
                    next[j] = next[j].clamp(lo[j], hi[j]);
                }
                let next_residual = residual_fn(&next)?;
                let next_cost = dot(&next_residual);
                if next_cost < cost {
                    step_norm = (0..count)
                        .map(|j| (next[j] - params[j]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    gain = cost - next_cost;
                    params = next;
                    residual = next_residual;
                    cost = next_cost;
                    lambda = (lambda / 3.0).max(1e-7);
                    accepted = true;
                    break;
                }
            }
            lambda *= 5.0;
        }
        if !accepted || step_norm < 1e-6 || gain < 1e-9 * cost.max(1e-12) {
            break;
        }
    }
    Ok((params, cost, residual))
}
