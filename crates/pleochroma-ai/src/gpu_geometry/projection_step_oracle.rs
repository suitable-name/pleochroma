//! Independent exhaustive box oracle for small systems. Double-double normal
//! equations with pivoted elimination have a different error path from the QR.
use super::{CorrectionFailure, bounded_qr_correction};

#[derive(Clone, Copy, Default)]
struct Extended(f64, f64);

impl Extended {
    fn sum(a: f64, b: f64) -> Self {
        let rounded = a + b;
        let part = rounded - a;
        Self(rounded, (a - (rounded - part)) + (b - part))
    }

    fn add(self, rhs: Self) -> Self {
        let Self(high, low) = Self::sum(self.0, rhs.0);
        Self::sum(high, low + self.1 + rhs.1)
    }

    fn neg(self) -> Self {
        Self(-self.0, -self.1)
    }

    fn mul(self, rhs: Self) -> Self {
        let high = self.0 * rhs.0;
        let product = self.0.mul_add(rhs.0, -high);
        let cross = self.1 * rhs.0;
        let off_diagonal = self.0 * rhs.1;
        let low = (product + cross) + off_diagonal;
        Self::sum(high, low)
    }

    fn div(self, rhs: Self) -> Self {
        let estimate = Self::from(self.0 / rhs.0);
        let remainder = self.add(rhs.mul(estimate).neg());
        estimate.add(Self::from(remainder.0 / rhs.0))
    }

    fn get(self) -> f64 {
        self.0 + self.1
    }
}

impl From<f64> for Extended {
    fn from(value: f64) -> Self {
        Self(value, 0.0)
    }
}

fn dot(x: &[f64], y: &[f64]) -> Extended {
    x.iter().zip(y).fold(Extended::default(), |sum, (&a, &b)| {
        sum.add(Extended::from(a).mul(Extended::from(b)))
    })
}

fn eliminate(mut matrix: Vec<Vec<Extended>>) -> Vec<Extended> {
    let n = matrix.len();
    for i in 0..n {
        let pivot = (i..n)
            .max_by(|&a, &b| {
                matrix[a][i]
                    .get()
                    .abs()
                    .total_cmp(&matrix[b][i].get().abs())
            })
            .unwrap();
        matrix.swap(i, pivot);
        let divisor = matrix[i][i];
        let pivot_row: Vec<_> = matrix[i][i..]
            .iter()
            .map(|value| value.div(divisor))
            .collect();
        for (row_index, row) in matrix.iter_mut().enumerate() {
            if row_index == i {
                row[i..].copy_from_slice(&pivot_row);
            } else {
                let factor = row[i];
                for (value, &component) in row[i..].iter_mut().zip(&pivot_row) {
                    *value = value.add(factor.mul(component).neg());
                }
            }
        }
    }
    matrix.into_iter().map(|row| row[n]).collect()
}

fn damped_hessian(columns: &[Vec<f64>], limits: &[f64]) -> Vec<Vec<Extended>> {
    columns
        .iter()
        .enumerate()
        .map(|(i, a)| {
            columns
                .iter()
                .enumerate()
                .map(|(j, b)| {
                    let value = dot(a, b);
                    if i == j {
                        let scale = Extended::from(limits[i]);
                        value.add(Extended::from(1e-8).div(scale.mul(scale)))
                    } else {
                        value
                    }
                })
                .collect()
        })
        .collect()
}

fn objective(columns: &[Vec<f64>], residual: &[f64], limits: &[f64], x: &[f64]) -> f64 {
    let mut value = Extended::default();
    for (row, &r) in residual.iter().enumerate() {
        let shifted = columns
            .iter()
            .zip(x)
            .fold(Extended::from(r), |sum, (column, &dx)| {
                sum.add(Extended::from(column[row]).mul(Extended::from(dx)))
            });
        value = value.add(shifted.mul(shifted));
    }
    for (&dx, &scale) in x.iter().zip(limits) {
        let scaled = Extended::from(dx).div(Extended::from(scale));
        value = value.add(Extended::from(1e-8).mul(scaled.mul(scaled)));
    }
    value.get()
}

fn enumerate_box(
    columns: &[Vec<f64>],
    residual: &[f64],
    limits: &[f64],
    bounds: &[(f64, f64)],
) -> (f64, Vec<f64>) {
    let hessian = damped_hessian(columns, limits);
    let intercept: Vec<_> = columns.iter().map(|column| dot(column, residual)).collect();
    let mut best = (f64::INFINITY, Vec::new());
    for mut pattern in 0..3_usize.pow(columns.len() as u32) {
        let mut x = Vec::new();
        let mut free = Vec::new();
        for (index, &(lo, hi)) in bounds.iter().enumerate() {
            x.push(match pattern % 3 {
                0 => lo,
                1 => {
                    free.push(index);
                    0.0
                }
                _ => hi,
            });
            pattern /= 3;
        }
        let matrix = free
            .iter()
            .map(|&i| {
                let mut row: Vec<_> = free.iter().map(|&j| hessian[i][j]).collect();
                let rhs = hessian[i]
                    .iter()
                    .zip(&x)
                    .fold(intercept[i], |sum, (&coefficient, &dx)| {
                        sum.add(coefficient.mul(Extended::from(dx)))
                    });
                row.push(rhs.neg());
                row
            })
            .collect();
        for (index, value) in free.into_iter().zip(eliminate(matrix)) {
            x[index] = value.get();
        }
        if x.iter()
            .zip(bounds)
            .all(|(&dx, &(lo, hi))| (lo..=hi).contains(&dx))
        {
            let value = objective(columns, residual, limits, &x);
            if value < best.0 {
                best = (value, x);
            }
        }
    }
    best
}

fn assert_matches_oracle(
    columns: &[Vec<f64>],
    residual: &[f64],
    limits: &[f64],
    bounds: &[(f64, f64)],
) {
    let current = vec![0.0; limits.len()];
    let actual = match bounded_qr_correction(columns, residual, &current, &current, limits, bounds)
    {
        Ok(step) => step,
        Err(CorrectionFailure::Stationary) => current,
        other => panic!("unexpected correction outcome {other:?}"),
    };
    let (value, oracle) = enumerate_box(columns, residual, limits, bounds);
    let hessian = damped_hessian(columns, limits);
    assert!((objective(columns, residual, limits, &actual) - value).abs() <= 1e-12 * (1.0 + value));
    for (i, ((&coordinate, &expected), &(lo, hi))) in
        actual.iter().zip(&oracle).zip(bounds).enumerate()
    {
        assert!((lo..=hi).contains(&coordinate));
        assert!((coordinate - expected).abs() <= 2e-6 * limits[i]);
        let gradient = hessian[i]
            .iter()
            .zip(&actual)
            .fold(dot(&columns[i], residual), |sum, (&h, &dx)| {
                sum.add(h.mul(Extended::from(dx)))
            })
            .get()
            * limits[i];
        let column_norm = dot(&columns[i], &columns[i]).get();
        let damping_term = column_norm * limits[i].powi(2);
        let tolerance = 2e-11 * (1.0 + damping_term);
        if lo != hi {
            if coordinate <= lo.next_up() {
                assert!(gradient >= -tolerance);
            } else if coordinate >= hi.next_down() {
                assert!(gradient <= tolerance);
            } else {
                assert!(gradient.abs() <= tolerance);
            }
        }
    }
}

#[test]
fn outward_unconstrained_minimum_keeps_a_feasible_descent_after_release() {
    for reflected in [false, true] {
        for swap in [false, true] {
            let sign = if reflected { -1.0 } else { 1.0 };
            let bound = if reflected { (-1.0, 0.0) } else { (0.0, 1.0) };
            let mut columns = [vec![sign, 0.0], vec![-2.0 * sign, sign]];
            if swap {
                columns.swap(0, 1);
            }
            assert_matches_oracle(&columns, &[-1.0, 1.0], &[1.0; 2], &[bound; 2]);
            let step = bounded_qr_correction(
                &columns,
                &[-1.0, 1.0],
                &[0.0; 2],
                &[0.0; 2],
                &[1.0; 2],
                &[bound; 2],
            )
            .unwrap();
            assert!((step[usize::from(swap)] - sign).abs() < 2e-8);
            assert_eq!(step[usize::from(!swap)], 0.0);
        }
    }
}

#[test]
fn enumerated_oracle_covers_active_cascades_and_simultaneous_blockers() {
    assert_matches_oracle(
        &[
            vec![1.0, 0.0, 1.0],
            vec![0.0, 1.0, 1.0],
            vec![0.1, -0.5, 1.0],
        ],
        &[-4.0, -4.0, -5.0],
        &[2.0, 2.0, 0.2],
        &[(0.0, 0.3), (0.0, 0.3), (-0.1, 0.2)],
    );
    assert_matches_oracle(
        &[vec![1.0, 0.0], vec![0.0, 1.0]],
        &[-1.0, -1.0],
        &[1.0, 1.0],
        &[(-0.2, 0.1); 2],
    );
}

#[test]
fn enumerated_oracle_covers_degenerate_near_dependent_columns_and_fixed_parameters() {
    assert_matches_oracle(
        &[
            vec![1.0, 1.0],
            vec![1.0, 1.000_000_01],
            vec![0.0, 0.0],
            vec![1.0, 1.0],
        ],
        &[-0.2, -0.200_01],
        &[3.0, 0.13, 1.0, 1.0],
        &[(-3.0, 0.1), (0.0, 0.13), (-1.0, 1.0), (0.0, 0.0)],
    );
}

#[test]
fn displacement_coordinates_preserve_tiny_motion_at_nonzero_angles() {
    let current = [45.0_f64, 40.0];
    let limits = [5.0, 5.0];
    let legal = [(45.0, 45.0_f64.next_up()), (35.0, 45.0)];
    let actual = bounded_qr_correction(
        &[vec![1.0, 0.0], vec![0.0, 1.0]],
        &[-0.2, -1e-8],
        &current,
        &current,
        &limits,
        &legal,
    )
    .unwrap();
    assert_eq!(current[0] + actual[0], legal[0].1);
    assert!((actual[1] - 1e-8).abs() < 1e-16);
}

#[test]
fn unrepresentable_update_is_nonconvergence_and_zero_width_is_stationary() {
    let current = [45.0_f64];
    let residual = [-1e-16];
    let limits = [1.0];
    let columns = [vec![1.0]];
    assert_eq!(
        bounded_qr_correction(
            &columns,
            &residual,
            &current,
            &current,
            &limits,
            &[(45.0, 45.0_f64.next_up())],
        ),
        Err(CorrectionFailure::Nonconvergent),
    );
    assert_eq!(
        bounded_qr_correction(
            &columns,
            &residual,
            &current,
            &current,
            &limits,
            &[(45.0, 45.0)],
        ),
        Err(CorrectionFailure::Stationary),
    );
}
