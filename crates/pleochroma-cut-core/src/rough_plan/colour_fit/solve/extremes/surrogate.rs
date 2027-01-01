//! The quadratic surrogate of the constraint and the two small solvers that work on it: the
//! pull onto its surface and the projected Newton method of the dual subproblem.
//!
//! Every product is rounded before it is summed (no fused multiply-add), so the results are bit
//! for bit those of the plain formulas.

use super::BOX_QP_ITERATIONS;

/// The quadratic surrogate `T` of the constraint around `centre`.
pub(super) struct Surrogate {
    pub(super) centre: Vec<f64>,
    /// The true `C(centre) - C(x_data)`.
    pub(super) excess: f64,
    /// Gradient of the cost at the centre.
    pub(super) g: Vec<f64>,
    /// Gauss-Newton matrix of the cost (row-major `n x n`).
    pub(super) h: Vec<f64>,
}

impl Surrogate {
    pub(super) fn value(&self, y: &[f64]) -> f64 {
        let unknowns = y.len();
        let offset: Vec<f64> = (0..unknowns).map(|i| y[i] - self.centre[i]).collect();
        let (mut linear, mut quadratic) = (0.0, 0.0);
        for i in 0..unknowns {
            let linear_term = self.g[i] * offset[i];
            linear += linear_term;
            let mut row = 0.0;
            for j in 0..unknowns {
                let row_term = self.h[i * unknowns + j] * offset[j];
                row += row_term;
            }
            let quadratic_term = offset[i] * row;
            quadratic += quadratic_term;
        }
        let doubled_linear = 2.0 * linear;
        self.excess + doubled_linear + quadratic
    }

    /// The gradient of `T / 2` at `y`: `g + H (y - centre)`.
    pub(super) fn half_gradient(&self, y: &[f64]) -> Vec<f64> {
        let unknowns = y.len();
        (0..unknowns)
            .map(|i| {
                let mut row = self.g[i];
                for j in 0..unknowns {
                    let row_term = self.h[i * unknowns + j] * (y[j] - self.centre[j]);
                    row += row_term;
                }
                row
            })
            .collect()
    }
}

/// The point `centre + t (start - centre)` with the largest `t` in `[0, 1]` that satisfies
/// `T <= limit` (the root of the quadratic along the ray).
pub(super) fn pull_into(surrogate: &Surrogate, start: &[f64], limit: f64) -> Vec<f64> {
    let unknowns = start.len();
    let offset: Vec<f64> = (0..unknowns)
        .map(|i| start[i] - surrogate.centre[i])
        .collect();
    // The quadratic `curvature t^2 + slope t + constant` along the ray.
    let (mut curvature, mut slope) = (0.0, 0.0);
    for i in 0..unknowns {
        let slope_term = 2.0 * surrogate.g[i] * offset[i];
        slope += slope_term;
        let mut row = 0.0;
        for j in 0..unknowns {
            let row_term = surrogate.h[i * unknowns + j] * offset[j];
            row += row_term;
        }
        let curvature_term = offset[i] * row;
        curvature += curvature_term;
    }
    let constant = surrogate.excess - limit;
    let root = if curvature <= 1e-300 {
        if slope > 0.0 { -constant / slope } else { 1.0 }
    } else {
        let slope_square = slope * slope;
        let four_ac = 4.0 * curvature * constant;
        let discriminant = (slope_square - four_ac).max(0.0);
        (-slope + discriminant.sqrt()) / (2.0 * curvature)
    };
    let fraction = if root.is_finite() {
        root.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (0..unknowns)
        .map(|i| {
            let advance = fraction * offset[i];
            surrogate.centre[i] + advance
        })
        .collect()
}

/// Minimises `1/2 x^T A x + b^T x` over the box `l <= x <= u` (with `l <= 0 <= u`) by projected
/// Newton steps from `x = 0`: the variables held at a bound by the gradient are fixed, the rest
/// take a (slightly ridged) Newton step that is clamped to the box and halved until the
/// objective falls.
pub(super) fn box_qp(quadratic: &[f64], linear: &[f64], lower: &[f64], upper: &[f64]) -> Vec<f64> {
    let size = linear.len();
    let objective = |point: &[f64]| -> f64 {
        let mut value = 0.0;
        for i in 0..size {
            let mut row = 0.0;
            for j in 0..size {
                let row_term = quadratic[i * size + j] * point[j];
                row += row_term;
            }
            let half_row = 0.5 * row;
            let value_term = point[i] * (half_row + linear[i]);
            value += value_term;
        }
        value
    };
    let scale = (0..size)
        .map(|i| quadratic[i * size + i])
        .fold(1e-12_f64, f64::max);
    let mut point = vec![0.0; size];
    for _ in 0..BOX_QP_ITERATIONS {
        let gradient: Vec<f64> = (0..size)
            .map(|i| {
                let mut row = linear[i];
                for j in 0..size {
                    let row_term = quadratic[i * size + j] * point[j];
                    row += row_term;
                }
                row
            })
            .collect();
        let free: Vec<usize> = (0..size)
            .filter(|&i| {
                !((point[i] <= lower[i] && gradient[i] > 0.0)
                    || (point[i] >= upper[i] && gradient[i] < 0.0))
            })
            .collect();
        if free.is_empty() {
            break;
        }
        let free_count = free.len();
        let mut step = None;
        let mut ridge = 1e-10 * scale;
        for _ in 0..5 {
            let mut matrix = vec![0.0; free_count * free_count];
            let mut rhs = vec![0.0; free_count];
            for (ri, &i) in free.iter().enumerate() {
                rhs[ri] = -gradient[i];
                for (ci, &j) in free.iter().enumerate() {
                    matrix[ri * free_count + ci] = quadratic[i * size + j];
                }
                matrix[ri * free_count + ri] += ridge;
            }
            if let Some(solved) = super::super::linalg::solve_spd(&matrix, free_count, &rhs) {
                step = Some(solved);
                break;
            }
            ridge *= 100.0;
        }
        let Some(step) = step else { break };
        let current = objective(&point);
        let mut fraction = 1.0;
        let mut improved = false;
        for _ in 0..30 {
            let mut trial = point.clone();
            for (ri, &i) in free.iter().enumerate() {
                let advance = fraction * step[ri];
                trial[i] = (point[i] + advance).clamp(lower[i], upper[i]);
            }
            if objective(&trial) < current {
                point = trial;
                improved = true;
                break;
            }
            fraction *= 0.5;
        }
        if !improved {
            break;
        }
    }
    point
}
