//! Boundary-matching linear algebra.
//!
//! The 2x2 complex systems every entry/internal solve reduces to once the isotropic-side
//! amplitudes are eliminated, solved by Cramer's rule. The tests also keep the pivoted
//! Gauss-Jordan elimination of the full 4x4 systems as a reference.

use super::complex::Cplx;

/// Solves `a11 x + a12 y = b1`, `a21 x + a22 y = b2` by Cramer's rule with one reciprocal.
/// The reciprocal floors the squared magnitude of the determinant at `1e-20`
/// ([`Cplx::div`]), so a singular system gives a finite result.
///
/// Near the optic axis the two crystal modes coincide: the total transmitted power is
/// meaningful, the split between `t_o` and `t_e` depends on the mode basis.
pub(super) fn solve2(a: [[Cplx; 2]; 2], b: [Cplx; 2]) -> [Cplx; 2] {
    let det = a[0][0].mul(a[1][1]).sub(a[0][1].mul(a[1][0]));
    let inv = Cplx::re(1.0).div(det);
    [
        b[0].mul(a[1][1]).sub(a[0][1].mul(b[1])).mul(inv),
        a[0][0].mul(b[1]).sub(b[0].mul(a[1][0])).mul(inv),
    ]
}

/// [`solve2`] for two right-hand sides against the same matrix: one determinant, one
/// reciprocal. Each solution equals the single [`solve2`] call on the same right-hand side.
///
/// Near the optic axis the two crystal modes coincide: the total transmitted power is
/// meaningful, the split between `t_o` and `t_e` depends on the mode basis.
#[cfg(any(test, feature = "gpu-self-test"))]
pub(super) fn solve2_two_rhs(
    a: [[Cplx; 2]; 2],
    b1: [Cplx; 2],
    b2: [Cplx; 2],
) -> ([Cplx; 2], [Cplx; 2]) {
    let det = a[0][0].mul(a[1][1]).sub(a[0][1].mul(a[1][0]));
    let inv = Cplx::re(1.0).div(det);
    (
        [
            b1[0].mul(a[1][1]).sub(a[0][1].mul(b1[1])).mul(inv),
            a[0][0].mul(b1[1]).sub(b1[0].mul(a[1][0])).mul(inv),
        ],
        [
            b2[0].mul(a[1][1]).sub(a[0][1].mul(b2[1])).mul(inv),
            a[0][0].mul(b2[1]).sub(b2[0].mul(a[1][0])).mul(inv),
        ],
    )
}

/// Solves a 4x4 complex linear system `A x = b` by Gauss-Jordan elimination with partial
/// pivoting. The tests use it as the reference for the 2x2 form of the boundary solves.
#[cfg(test)]
pub(super) fn solve4(mut a: [[Cplx; 4]; 4], mut b: [Cplx; 4]) -> [Cplx; 4] {
    for col in 0..4 {
        let mut piv = col;
        let mut piv_mag = a[col][col].norm_sqr();
        for (row, row_data) in a.iter().enumerate().skip(col + 1) {
            let mag = row_data[col].norm_sqr();
            if mag > piv_mag {
                piv = row;
                piv_mag = mag;
            }
        }
        a.swap(col, piv);
        b.swap(col, piv);
        let pivot = a[col][col];
        let inv = Cplx::re(1.0).div(pivot);
        for x in &mut a[col][col..] {
            *x = x.mul(inv);
        }
        b[col] = b[col].mul(inv);
        for row in 0..4 {
            if row == col {
                continue;
            }
            let factor = a[row][col];
            if factor.norm_sqr() == 0.0 {
                continue;
            }
            for j in col..4 {
                a[row][j] = a[row][j].sub(factor.mul(a[col][j]));
            }
            b[row] = b[row].sub(factor.mul(b[col]));
        }
    }
    b
}

/// [`solve4`] for two right-hand sides against the same matrix `a`, with one elimination.
/// Bit-identical to two separate [`solve4`] calls: the elimination on `a` does not depend
/// on `b`, so both right-hand sides follow the same operations in the same order.
#[cfg(test)]
pub(super) fn solve4_two_rhs(
    mut a: [[Cplx; 4]; 4],
    mut b1: [Cplx; 4],
    mut b2: [Cplx; 4],
) -> ([Cplx; 4], [Cplx; 4]) {
    for col in 0..4 {
        let mut piv = col;
        let mut piv_mag = a[col][col].norm_sqr();
        for (row, row_data) in a.iter().enumerate().skip(col + 1) {
            let mag = row_data[col].norm_sqr();
            if mag > piv_mag {
                piv = row;
                piv_mag = mag;
            }
        }
        a.swap(col, piv);
        b1.swap(col, piv);
        b2.swap(col, piv);
        let pivot = a[col][col];
        let inv = Cplx::re(1.0).div(pivot);
        for x in &mut a[col][col..] {
            *x = x.mul(inv);
        }
        b1[col] = b1[col].mul(inv);
        b2[col] = b2[col].mul(inv);
        for row in 0..4 {
            if row == col {
                continue;
            }
            let factor = a[row][col];
            if factor.norm_sqr() == 0.0 {
                continue;
            }
            for j in col..4 {
                a[row][j] = a[row][j].sub(factor.mul(a[col][j]));
            }
            b1[row] = b1[row].sub(factor.mul(b1[col]));
            b2[row] = b2[row].sub(factor.mul(b2[col]));
        }
    }
    (b1, b2)
}

#[cfg(test)]
mod division_count_tests {
    use super::{super::complex::division_count, *};

    /// A boundary solve takes one complex division (one reciprocal of the determinant),
    /// also for two right-hand sides, not one division per matrix element.
    #[test]
    fn a_two_by_two_boundary_solve_takes_one_complex_division() {
        let c = |re: f32, im: f32| Cplx { re, im };
        let a = [[c(3.0, 0.5), c(0.2, -0.1)], [c(-0.4, 0.3), c(2.5, -0.2)]];
        let (b1, b2) = ([c(1.0, 0.0), c(0.5, 0.5)], [c(-0.3, 0.2), c(0.7, -0.9)]);

        let before = division_count();
        let _ = solve2(a, b1);
        assert_eq!(division_count() - before, 1, "solve2");

        let before = division_count();
        let _ = solve2_two_rhs(a, b1, b2);
        assert_eq!(division_count() - before, 1, "solve2_two_rhs");
    }
}
