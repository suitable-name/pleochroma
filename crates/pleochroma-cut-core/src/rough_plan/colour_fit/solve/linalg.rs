//! Small dense linear algebra for the normal equations: row-major `n x n` matrices stored in
//! flat slices.
//!
//! The sizes are at most a few dozen, so nothing here is blocked or vectorised, and
//! every loop has a fixed order (the results are bitwise reproducible). A product that is added
//! or subtracted is bound to a name first, so it is rounded before the sum exactly as written (no
//! fused multiply-add).
//!
//! `camera_spectral::linalg` holds a second Cholesky factorization, for the camera calibration.
//! It differs on purpose: it uses fused multiply-add (`mul_add`) and does not refuse a non-finite
//! off-diagonal entry, while this one rounds every product first and refuses it. The two are
//! kept apart because merging them would move the last bits of the results of one of the two
//! callers.

/// The lower Cholesky factor `L` (`a = L L^T`) of the symmetric positive definite `a`, or `None`
/// when `a` is not positive definite or holds a non-finite value.
pub(super) fn cholesky(matrix: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut factor = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let mut sum = matrix[i * n + j];
            for k in 0..j {
                let product = factor[i * n + k] * factor[j * n + k];
                sum -= product;
            }
            if i == j {
                if sum.is_nan() || sum <= 0.0 || !sum.is_finite() {
                    return None;
                }
                factor[i * n + i] = sum.sqrt();
            } else {
                let value = sum / factor[j * n + j];
                if !value.is_finite() {
                    return None;
                }
                factor[i * n + j] = value;
            }
        }
    }
    Some(factor)
}

/// Solves `L L^T x = b` for the factor of [`cholesky`].
pub(super) fn cholesky_solve(factor: &[f64], n: usize, rhs: &[f64]) -> Vec<f64> {
    let mut forward = vec![0.0; n];
    for i in 0..n {
        let mut sum = rhs[i];
        for k in 0..i {
            let product = factor[i * n + k] * forward[k];
            sum -= product;
        }
        forward[i] = sum / factor[i * n + i];
    }
    let mut solution = vec![0.0; n];
    for i in (0..n).rev() {
        let mut sum = forward[i];
        for k in (i + 1)..n {
            let product = factor[k * n + i] * solution[k];
            sum -= product;
        }
        solution[i] = sum / factor[i * n + i];
    }
    solution
}

/// Solves `a x = b` for the symmetric positive definite `a`.
pub(super) fn solve_spd(matrix: &[f64], n: usize, rhs: &[f64]) -> Option<Vec<f64>> {
    let factor = cholesky(matrix, n)?;
    let solution = cholesky_solve(&factor, n, rhs);
    solution.iter().all(|v| v.is_finite()).then_some(solution)
}

/// The inverse of the symmetric positive definite `a`.
pub(super) fn inverse_spd(matrix: &[f64], n: usize) -> Option<Vec<f64>> {
    let factor = cholesky(matrix, n)?;
    let mut inverse = vec![0.0; n * n];
    let mut unit = vec![0.0; n];
    for col in 0..n {
        unit.fill(0.0);
        unit[col] = 1.0;
        let column = cholesky_solve(&factor, n, &unit);
        for row in 0..n {
            inverse[row * n + col] = column[row];
        }
    }
    // Symmetrise: the two triangles differ by rounding only.
    for i in 0..n {
        for j in (i + 1)..n {
            let mean = f64::midpoint(inverse[i * n + j], inverse[j * n + i]);
            inverse[i * n + j] = mean;
            inverse[j * n + i] = mean;
        }
    }
    inverse.iter().all(|v| v.is_finite()).then_some(inverse)
}

/// The inverse of `a`, adding a growing ridge to the diagonal when `a` is singular (a parameter
/// the data and the priors do not determine). Returns the inverse and the ridge used (0 when
/// none was needed).
pub(super) fn inverse_spd_ridged(matrix: &[f64], n: usize) -> (Vec<f64>, f64) {
    if let Some(inverse) = inverse_spd(matrix, n) {
        return (inverse, 0.0);
    }
    let scale = (0..n).map(|i| matrix[i * n + i].abs()).sum::<f64>() / n.max(1) as f64;
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let mut ridge = 1e-12 * scale;
    for _ in 0..24 {
        let mut shifted = matrix.to_vec();
        for i in 0..n {
            shifted[i * n + i] += ridge;
        }
        if let Some(inverse) = inverse_spd(&shifted, n) {
            return (inverse, ridge);
        }
        ridge *= 10.0;
    }
    // Last resort: a diagonal inverse (never reached for a matrix with a positive diagonal).
    let mut inverse = vec![0.0; n * n];
    for i in 0..n {
        let diagonal = matrix[i * n + i];
        inverse[i * n + i] = if diagonal.is_finite() && diagonal > 0.0 {
            1.0 / diagonal
        } else {
            0.0
        };
    }
    (inverse, f64::INFINITY)
}

/// The eigen decomposition of the symmetric `a` by the cyclic Jacobi method (fixed sweep order,
/// so the result is bitwise reproducible). Returns the eigenvalues in ascending order (ties by
/// original index) and the matching unit eigenvectors, row `k` (`n` entries at `k * n`) being the
/// vector of eigenvalue `k`.
pub(super) fn symmetric_eigen(matrix: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut work = matrix.to_vec();
    // Symmetrise: the caller's matrix differs from its transpose by rounding only.
    for i in 0..n {
        for j in (i + 1)..n {
            let mean = f64::midpoint(work[i * n + j], work[j * n + i]);
            work[i * n + j] = mean;
            work[j * n + i] = mean;
        }
    }
    let mut basis = vec![0.0; n * n];
    for i in 0..n {
        basis[i * n + i] = 1.0;
    }
    for _sweep in 0..64 {
        let mut off = 0.0;
        let mut diag = 0.0;
        for i in 0..n {
            let diagonal_square = work[i * n + i] * work[i * n + i];
            diag += diagonal_square;
            for j in (i + 1)..n {
                let off_square = work[i * n + j] * work[i * n + j];
                off += off_square;
            }
        }
        if off <= 1e-28 * diag.max(1e-300) {
            break;
        }
        for first in 0..n {
            for second in (first + 1)..n {
                rotate(&mut work, &mut basis, n, first, second);
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&x, &y| work[x * n + x].total_cmp(&work[y * n + y]).then(x.cmp(&y)));
    let values: Vec<f64> = order.iter().map(|&i| work[i * n + i]).collect();
    let mut vectors = vec![0.0; n * n];
    for (row, &col) in order.iter().enumerate() {
        for k in 0..n {
            vectors[row * n + k] = basis[k * n + col];
        }
    }
    (values, vectors)
}

/// One Jacobi rotation of `work` in the plane (`first`, `second`), accumulated into `basis`.
/// Nothing happens when the off-diagonal entry is zero.
fn rotate(work: &mut [f64], basis: &mut [f64], n: usize, first: usize, second: usize) {
    let off = work[first * n + second];
    if off == 0.0 {
        return;
    }
    let theta = (work[second * n + second] - work[first * n + first]) / (2.0 * off);
    let tangent = theta.signum() / (theta.abs() + theta.mul_add(theta, 1.0).sqrt());
    let tangent = if theta == 0.0 { 1.0 } else { tangent };
    let cosine = 1.0 / tangent.mul_add(tangent, 1.0).sqrt();
    let sine = tangent * cosine;
    for k in 0..n {
        let (at_first, at_second) = (work[k * n + first], work[k * n + second]);
        let (cos_first, sin_second) = (cosine * at_first, sine * at_second);
        let (sin_first, cos_second) = (sine * at_first, cosine * at_second);
        work[k * n + first] = cos_first - sin_second;
        work[k * n + second] = sin_first + cos_second;
    }
    for k in 0..n {
        let (at_first, at_second) = (work[first * n + k], work[second * n + k]);
        let (cos_first, sin_second) = (cosine * at_first, sine * at_second);
        let (sin_first, cos_second) = (sine * at_first, cosine * at_second);
        work[first * n + k] = cos_first - sin_second;
        work[second * n + k] = sin_first + cos_second;
    }
    for k in 0..n {
        let (at_first, at_second) = (basis[k * n + first], basis[k * n + second]);
        let (cos_first, sin_second) = (cosine * at_first, sine * at_second);
        let (sin_first, cos_second) = (sine * at_first, cosine * at_second);
        basis[k * n + first] = cos_first - sin_second;
        basis[k * n + second] = sin_first + cos_second;
    }
}

/// `trace(a b)` of two `n x n` matrices.
pub(super) fn trace_product(left: &[f64], right: &[f64], n: usize) -> f64 {
    let mut sum = 0.0;
    for i in 0..n {
        for k in 0..n {
            let term = left[i * n + k] * right[k * n + i];
            sum += term;
        }
    }
    sum
}

/// `j c j^T` for the three outputs, where `j[p]` holds the derivatives of the outputs with
/// respect to parameter `p`. `c` is read as the leading `n x n` block of a matrix with row
/// stride `stride`.
pub(super) fn sandwich3(
    derivatives: &[[f64; 3]],
    covariance: &[f64],
    n: usize,
    stride: usize,
) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for p in 0..n {
        for q in 0..n {
            let entry = covariance[p * stride + q];
            if entry == 0.0 {
                continue;
            }
            for (row, out_row) in out.iter_mut().enumerate() {
                for (col, out_entry) in out_row.iter_mut().enumerate() {
                    let term = derivatives[p][row] * entry * derivatives[q][col];
                    *out_entry += term;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::cholesky;

    /// The Hilbert matrix plus a quarter of the identity: symmetric positive definite, with
    /// entries that are not exact in binary, so the rounding of every product shows.
    fn matrix(n: usize) -> Vec<f64> {
        let mut a = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..n {
                a[i * n + j] = 1.0 / (i + j + 1) as f64 + if i == j { 0.25 } else { 0.0 };
            }
        }
        a
    }

    /// The factorization of this file as its docs state it: every product is bound to a name
    /// (rounded) before it is subtracted.
    fn reference_named_products(a: &[f64], n: usize) -> Vec<f64> {
        let mut l = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..=i {
                let mut sum = a[i * n + j];
                for k in 0..j {
                    let product = l[i * n + k] * l[j * n + k];
                    sum -= product;
                }
                l[i * n + j] = if i == j {
                    sum.sqrt()
                } else {
                    sum / l[j * n + j]
                };
            }
        }
        l
    }

    /// The factorization of `camera_spectral::linalg` as its docs state it: a fused
    /// multiply-add in every sum.
    fn reference_fused(a: &[f64], n: usize) -> Vec<f64> {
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
        l
    }

    fn bits(v: &[f64]) -> Vec<u64> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    /// The two Cholesky forms of the photo pipeline are what their module docs say. This
    /// file rounds every product before the sum, `camera_spectral::linalg` fuses it, and the two
    /// differ in at least one bit on a fixed matrix, which is why they are not merged. The
    /// production factor of this file equals its own reference bit for bit (a guard: it passes on
    /// the code as it is; the twin in `camera_spectral::linalg` pins the other form).
    #[test]
    fn the_two_cholesky_forms_are_what_their_docs_say() {
        let n = 6;
        let a = matrix(n);
        let named = reference_named_products(&a, n);
        let fused = reference_fused(&a, n);
        assert_ne!(
            bits(&named),
            bits(&fused),
            "the two forms must differ in a bit on this matrix, or the test pins nothing"
        );
        let production = cholesky(&a, n).expect("the matrix is positive definite");
        assert_eq!(bits(&production), bits(&named));
        // The refusal this form adds: a non-finite entry gives no factor.
        let mut broken = a;
        broken[n] = f64::INFINITY;
        assert!(cholesky(&broken, n).is_none());
    }
}
