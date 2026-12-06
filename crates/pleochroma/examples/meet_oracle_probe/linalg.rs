//! Numeric helpers for `analyze_one`: total arrangement degeneracy at a given mast
//! vector, Gaussian-elimination rank of a 4-column row set, and least squares via
//! regularized normal equations.

use glam::DVec3;

use crate::{
    candidates::enumerate_candidates,
    types::{BLANK, EPS_INCIDENT, MAX_PLANES, Plane},
};

/// Total degeneracy of the arrangement at the given masts: enumerate feasible
/// vertices (violated-set empty), dedup by position, and sum `incident - 3` over
/// vertices, where `incident` counts planes within EPS_INCIDENT.
pub fn total_degeneracy(normals: &[Vec<DVec3>], masts: &[f64]) -> f64 {
    let mut planes: Vec<Plane> = [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .into_iter()
    .map(|n| Plane {
        n,
        m: BLANK,
        owner: usize::MAX,
    })
    .collect();
    for (i, ns) in normals.iter().enumerate() {
        for &n in ns {
            planes.push(Plane {
                n,
                m: masts[i],
                owner: i,
            });
        }
    }
    if planes.len() > MAX_PLANES {
        return f64::NAN;
    }
    let cands = enumerate_candidates(&planes, 6);
    let mut verts: Vec<DVec3> = Vec::new();
    for c in &cands {
        if c.violated.is_some() {
            continue;
        }
        if !verts.iter().any(|v| (*v - c.v).abs().max_element() < 1e-6) {
            verts.push(c.v);
        }
    }
    let mut d = 0.0;
    for v in &verts {
        let mut inc = 0usize;
        for (t, ns) in normals.iter().enumerate() {
            for &n in ns {
                if (n.dot(*v) - masts[t]).abs() < EPS_INCIDENT {
                    inc += 1;
                }
            }
        }
        if inc > 3 {
            d += (inc - 3) as f64;
        }
    }
    d
}

/// Numeric rank (pivot threshold 1e-9) of a set of 4-column rows, via Gaussian
/// elimination with partial pivoting. Mutates `rows` in place.
pub fn rank4(rows: &mut [[f64; 4]]) -> usize {
    let mut rank = 0usize;
    for col in 0..4 {
        let Some(pivot) =
            (rank..rows.len()).max_by(|&a, &b| rows[a][col].abs().total_cmp(&rows[b][col].abs()))
        else {
            break;
        };
        if rows[pivot][col].abs() < 1e-9 {
            continue;
        }
        rows.swap(rank, pivot);
        let head = rows[rank];
        for r in rows.iter_mut().skip(rank + 1) {
            let f = r[col] / head[col];
            for c in col..4 {
                r[c] -= f * head[c];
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
    let mut ata = vec![vec![0.0f64; k]; k];
    let mut atb = vec![0.0f64; k];
    for (row, &b) in rows.iter().zip(rhs) {
        for i in 0..k {
            if row[i] == 0.0 {
                continue;
            }
            atb[i] += row[i] * b;
            for j in 0..k {
                ata[i][j] += row[i] * row[j];
            }
        }
    }
    let scale = (0..k).map(|i| ata[i][i]).fold(1e-12, f64::max);
    let reg = 1e-10 * scale;
    for (i, row) in ata.iter_mut().enumerate() {
        row[i] += reg;
    }
    // Gaussian elimination with partial pivoting.
    let mut a = ata;
    let mut b = atb;
    for col in 0..k {
        let pivot = (col..k).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[pivot][col].abs() < 1e-14 * scale.max(1.0) {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for r in (col + 1)..k {
            let f = a[r][col] / a[col][col];
            if f == 0.0 {
                continue;
            }
            for c in col..k {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = vec![0.0f64; k];
    for i in (0..k).rev() {
        let mut s = b[i];
        for j in (i + 1)..k {
            s -= a[i][j] * x[j];
        }
        x[i] = s / a[i][i];
    }
    Some(x)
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

    #[test]
    fn normal_equations_of_no_rows_are_none() {
        assert_eq!(solve_normal_equations(&[], &[], 2), None);
    }
}
