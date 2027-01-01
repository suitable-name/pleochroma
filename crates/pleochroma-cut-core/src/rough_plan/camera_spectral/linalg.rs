//! Small dense linear algebra for the calibration: Cholesky, non-negative least squares on the
//! normal equations (Lawson-Hanson active set), and a condition estimate.
//!
//! Matrices are row-major flat slices; every routine is deterministic.
//!
//! `colour_fit::solve::linalg` holds a second Cholesky factorization, for the color fit. It
//! differs on purpose: this file uses fused multiply-add (`mul_add`) in every sum and checks only
//! the pivots, while that one rounds every product before the sum (no fused multiply-add) and
//! also refuses a non-finite off-diagonal entry. They are kept apart because merging them would
//! move the last bits of the results of one of the two callers.

/// Cholesky factor (lower, row-major `n x n`) of a symmetric positive definite matrix, or
/// `None` if a pivot is not positive.
pub(super) fn cholesky(matrix: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut factor = vec![0.0_f64; n * n];
    for row in 0..n {
        for col in 0..=row {
            let mut sum = matrix[row * n + col];
            for inner in 0..col {
                sum = factor[row * n + inner].mul_add(-factor[col * n + inner], sum);
            }
            if row == col {
                if sum <= 0.0 || !sum.is_finite() {
                    return None;
                }
                factor[row * n + row] = sum.sqrt();
            } else {
                factor[row * n + col] = sum / factor[col * n + col];
            }
        }
    }
    Some(factor)
}

/// Solve `L L^T x = rhs` for the Cholesky factor `factor`.
pub(super) fn cholesky_solve(factor: &[f64], n: usize, rhs: &[f64]) -> Vec<f64> {
    let mut forward = vec![0.0; n];
    for row in 0..n {
        let mut sum = rhs[row];
        for inner in 0..row {
            sum = factor[row * n + inner].mul_add(-forward[inner], sum);
        }
        forward[row] = sum / factor[row * n + row];
    }
    let mut solution = vec![0.0; n];
    for row in (0..n).rev() {
        let mut sum = forward[row];
        for inner in (row + 1)..n {
            sum = factor[inner * n + row].mul_add(-solution[inner], sum);
        }
        solution[row] = sum / factor[row * n + row];
    }
    solution
}

/// `A x` for a row-major `n x n` matrix.
pub(super) fn mat_vec(matrix: &[f64], n: usize, vector: &[f64]) -> Vec<f64> {
    (0..n)
        .map(|row| {
            let mut sum = 0.0;
            for col in 0..n {
                sum = matrix[row * n + col].mul_add(vector[col], sum);
            }
            sum
        })
        .collect()
}

/// The sub-system of the passive set `passive_idx`: the rows and columns of `normal` (`n x n`)
/// and the entries of `linear` at those indices.
fn passive_system(
    normal: &[f64],
    linear: &[f64],
    n: usize,
    passive_idx: &[usize],
) -> (Vec<f64>, Vec<f64>) {
    let size = passive_idx.len();
    let mut sub = vec![0.0; size * size];
    let mut rhs = vec![0.0; size];
    for (row, &i) in passive_idx.iter().enumerate() {
        rhs[row] = linear[i];
        for (col, &j) in passive_idx.iter().enumerate() {
            sub[row * size + col] = normal[i * n + j];
        }
    }
    (sub, rhs)
}

/// Minimise `0.5 s^T H s - g^T s` over `s >= 0` for symmetric positive definite `H`
/// (Lawson-Hanson active set on the normal equations). Deterministic; iteration-capped.
pub(super) fn nnls_normal(normal: &[f64], linear: &[f64], n: usize) -> Vec<f64> {
    let g_max = linear.iter().fold(0.0_f64, |max, v| max.max(v.abs()));
    let tolerance = 1e-12 * g_max.max(f64::MIN_POSITIVE);
    let mut current = vec![0.0; n];
    let mut passive = vec![false; n];
    for _ in 0..(10 * n + 10) {
        let normal_current = mat_vec(normal, n, &current);
        let mut best: Option<usize> = None;
        let mut best_gradient = tolerance;
        for j in 0..n {
            if passive[j] {
                continue;
            }
            let gradient = linear[j] - normal_current[j];
            if gradient > best_gradient {
                best_gradient = gradient;
                best = Some(j);
            }
        }
        let Some(entering) = best else { break };
        passive[entering] = true;
        for _ in 0..(n + 5) {
            let idx: Vec<usize> = (0..n).filter(|&i| passive[i]).collect();
            let (sub, rhs) = passive_system(normal, linear, n, &idx);
            let Some(factor) = cholesky(&sub, idx.len()) else {
                return current;
            };
            let solved = cholesky_solve(&factor, idx.len(), &rhs);
            let mut trial = vec![0.0; n];
            for (slot, &i) in idx.iter().enumerate() {
                trial[i] = solved[slot];
            }
            if idx.iter().all(|&i| trial[i] > 0.0) {
                current = trial;
                break;
            }
            // Some index has trial <= 0 here (the `all` above failed), so `blocking` is set.
            let mut alpha = f64::INFINITY;
            let mut blocking = idx[0];
            for &i in &idx {
                if trial[i] <= 0.0 {
                    let distance = current[i] - trial[i];
                    let step = if distance > 0.0 {
                        current[i] / distance
                    } else {
                        0.0
                    };
                    if step < alpha {
                        alpha = step;
                        blocking = i;
                    }
                }
            }
            for i in 0..n {
                current[i] = f64::mul_add(alpha, trial[i] - current[i], current[i]);
            }
            current[blocking] = 0.0;
            for &i in &idx {
                if current[i] <= 1e-14 {
                    current[i] = 0.0;
                    passive[i] = false;
                }
            }
        }
    }
    current
}

/// Estimate `lambda_max / lambda_min` of a symmetric positive definite matrix by power
/// iteration and inverse iteration (200 steps each, fixed start vector). Underestimates when the
/// start vector is nearly orthogonal to an extreme eigenvector; fine as a report number.
pub(super) fn condition_estimate(matrix: &[f64], n: usize) -> f64 {
    let start = |i: usize| 0.37f64.mul_add((i * 7 % 11) as f64, 1.0);
    let mut vector: Vec<f64> = (0..n).map(start).collect();
    let mut lambda_max = 0.0;
    for _ in 0..200 {
        let product = mat_vec(matrix, n, &vector);
        let norm = product.iter().map(|x| x * x).sum::<f64>().sqrt();
        if norm == 0.0 {
            return f64::INFINITY;
        }
        lambda_max = norm / vector.iter().map(|x| x * x).sum::<f64>().sqrt();
        vector = product.iter().map(|x| x / norm).collect();
    }
    let Some(factor) = cholesky(matrix, n) else {
        return f64::INFINITY;
    };
    let mut vector: Vec<f64> = (0..n).map(start).collect();
    let mut inverse_norm = 0.0;
    for _ in 0..200 {
        let solved = cholesky_solve(&factor, n, &vector);
        let norm = solved.iter().map(|x| x * x).sum::<f64>().sqrt();
        if norm == 0.0 || !norm.is_finite() {
            return f64::INFINITY;
        }
        inverse_norm = norm / vector.iter().map(|x| x * x).sum::<f64>().sqrt();
        vector = solved.iter().map(|x| x / norm).collect();
    }
    lambda_max * inverse_norm
}

#[cfg(test)]
mod tests {
    use super::cholesky;

    /// The Cholesky form of this file is the fused multiply-add one its module docs state
    /// (the twin test in `colour_fit::solve::linalg` shows that the other form differs in a
    /// bit). The production factor equals the fused reference bit for bit: a guard that passes
    /// on the code as it is.
    #[test]
    fn the_two_cholesky_forms_are_what_their_docs_say() {
        let n = 6;
        let mut a = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..n {
                a[i * n + j] = 1.0 / (i + j + 1) as f64 + if i == j { 0.25 } else { 0.0 };
            }
        }
        let mut l = vec![0.0_f64; n * n];
        for i in 0..n {
            for j in 0..=i {
                let mut sum = a[i * n + j];
                for k in 0..j {
                    sum = l[i * n + k].mul_add(-l[j * n + k], sum);
                }
                l[i * n + j] = if i == j {
                    sum.sqrt()
                } else {
                    sum / l[j * n + j]
                };
            }
        }
        let production = cholesky(&a, n).expect("the matrix is positive definite");
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&production), bits(&l));
    }
}
