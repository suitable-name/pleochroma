//! Numeric helpers for `analyze_one`.
//!
//! Total arrangement degeneracy at a given mast vector, Gaussian-elimination rank of a
//! 4-column row set, and least squares via regularized normal equations.

use glam::DVec3;

use crate::{
    candidates::{arrangement_planes, enumerate_candidates},
    types::{EPS_INCIDENT, MAX_PLANES},
};

/// Total degeneracy of the arrangement at the given masts.
///
/// Enumerates the feasible vertices (violated-set empty), deduplicates them by position, and
/// sums `incident - 3` over the vertices, where `incident` counts the planes within
/// `EPS_INCIDENT`.
pub fn total_degeneracy(normals: &[Vec<DVec3>], masts: &[f64]) -> f64 {
    let planes = arrangement_planes(normals, masts);
    if planes.len() > MAX_PLANES {
        return f64::NAN;
    }
    let cands = enumerate_candidates(&planes, 6);
    let mut verts: Vec<DVec3> = Vec::new();
    for cand in cands.iter().filter(|cand| cand.violated.is_none()) {
        if !verts
            .iter()
            .any(|vert| (*vert - cand.v).abs().max_element() < 1e-6)
        {
            verts.push(cand.v);
        }
    }
    let mut total = 0.0;
    for vert in &verts {
        let incident: usize = normals
            .iter()
            .zip(masts)
            .map(|(tier_normals, &mast)| {
                tier_normals
                    .iter()
                    .filter(|&&normal| (normal.dot(*vert) - mast).abs() < EPS_INCIDENT)
                    .count()
            })
            .sum();
        if incident > 3 {
            total += (incident - 3) as f64;
        }
    }
    total
}

/// Numeric rank (pivot threshold 1e-9) of a set of 4-column rows.
///
/// Gaussian elimination with partial pivoting. Mutates `rows` in place.
pub fn rank4(rows: &mut [[f64; 4]]) -> usize {
    let mut rank = 0usize;
    for col in 0..4 {
        let Some(pivot) = (rank..rows.len())
            .max_by(|&first, &second| rows[first][col].abs().total_cmp(&rows[second][col].abs()))
        else {
            break;
        };
        if rows[pivot][col].abs() < 1e-9 {
            continue;
        }
        rows.swap(rank, pivot);
        let head = rows[rank];
        for row in rows.iter_mut().skip(rank + 1) {
            let factor = row[col] / head[col];
            for (cell, &head_value) in row.iter_mut().zip(&head).skip(col) {
                let scaled = factor * head_value;
                *cell -= scaled;
            }
        }
        rank += 1;
        if rank == rows.len() {
            break;
        }
    }
    rank
}

/// Least squares via regularized normal equations; returns `None` for an empty system.
///
/// The diagonal regularisation is `1e-10 * scale`, where `scale` is the largest diagonal entry of
/// the normal matrix (at least `1e-12`). The pivot test rejects a pivot below
/// `1e-14 * max(scale, 1)`. For `scale > 1e-4` the regularisation exceeds that bound, so a
/// rank-deficient system still solves, to its minimum-norm solution, and shows up as error in the
/// result rather than as `None`. For a smaller `scale` the bound is the absolute `1e-14` and a
/// rank-deficient system can return `None`.
pub fn solve_normal_equations(rows: &[Vec<f64>], rhs: &[f64], k: usize) -> Option<Vec<f64>> {
    if rows.is_empty() || k == 0 {
        return None;
    }
    let mut matrix = vec![vec![0.0f64; k]; k];
    let mut vector = vec![0.0f64; k];
    for (row, &target) in rows.iter().zip(rhs) {
        for (index, matrix_row) in matrix.iter_mut().enumerate() {
            if row[index] == 0.0 {
                continue;
            }
            let target_term = row[index] * target;
            vector[index] += target_term;
            for (cell, &other) in matrix_row.iter_mut().zip(row) {
                let product = row[index] * other;
                *cell += product;
            }
        }
    }
    let scale = matrix
        .iter()
        .enumerate()
        .map(|(index, matrix_row)| matrix_row[index])
        .fold(1e-12, f64::max);
    let reg = 1e-10 * scale;
    for (index, matrix_row) in matrix.iter_mut().enumerate() {
        matrix_row[index] += reg;
    }
    // Gaussian elimination with partial pivoting.
    for col in 0..k {
        let pivot = (col..k).max_by(|&first, &second| {
            matrix[first][col]
                .abs()
                .total_cmp(&matrix[second][col].abs())
        })?;
        if matrix[pivot][col].abs() < 1e-14 * scale.max(1.0) {
            return None;
        }
        matrix.swap(col, pivot);
        vector.swap(col, pivot);
        let (done, rest) = matrix.split_at_mut(col + 1);
        let pivot_row = &done[col];
        let pivot_target = vector[col];
        for (offset, row) in rest.iter_mut().enumerate() {
            let factor = row[col] / pivot_row[col];
            if factor == 0.0 {
                continue;
            }
            for (cell, &pivot_value) in row.iter_mut().zip(pivot_row).skip(col) {
                let scaled = factor * pivot_value;
                *cell -= scaled;
            }
            let target_term = factor * pivot_target;
            vector[col + 1 + offset] -= target_term;
        }
    }
    let mut solution = vec![0.0f64; k];
    for row in (0..k).rev() {
        let mut acc = vector[row];
        for (&coef, &known) in matrix[row][row + 1..].iter().zip(&solution[row + 1..]) {
            let product = coef * known;
            acc -= product;
        }
        solution[row] = acc / matrix[row][row];
    }
    Some(solution)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank4_of_identity_rows_is_four() {
        let mut rows = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert_eq!(rank4(&mut rows), 4);
    }

    #[test]
    fn rank4_of_two_equal_rows_and_one_other_is_two() {
        let mut rows = [
            [1.0, 2.0, 3.0, 4.0],
            [1.0, 2.0, 3.0, 4.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        assert_eq!(rank4(&mut rows), 2);
    }

    #[test]
    fn normal_equations_recover_an_exact_2x2_system() {
        // 2x + y = 5, x + 3y = 10: x = 1, y = 3. The 1e-10 regularisation moves the answer by
        // about 2e-9, so the bound is 1e-8.
        let rows = vec![vec![2.0, 1.0], vec![1.0, 3.0]];
        let x = solve_normal_equations(&rows, &[5.0, 10.0], 2).expect("the system is solvable");
        assert!((x[0] - 1.0).abs() < 1e-8, "x = {x:?}");
        assert!((x[1] - 3.0).abs() < 1e-8, "x = {x:?}");
    }

    /// As the doc says, a rank-deficient system of ordinary scale still solves (the
    /// regularisation exceeds the pivot bound), to the minimum-norm solution, and is not `None`.
    #[test]
    fn a_rank_deficient_system_solves_to_the_minimum_norm_solution() {
        // x + y = 2 twice: every (x, y) with x + y = 2 fits; the minimum norm is (1, 1).
        let rows = vec![vec![1.0, 1.0], vec![1.0, 1.0]];
        let x = solve_normal_equations(&rows, &[2.0, 2.0], 2).expect("regularised, so solvable");
        assert!((x[0] - 1.0).abs() < 1e-6, "x = {x:?}");
        assert!((x[1] - 1.0).abs() < 1e-6, "x = {x:?}");
    }

    #[test]
    fn normal_equations_of_no_rows_are_none() {
        assert_eq!(solve_normal_equations(&[], &[], 2), None);
    }
}
