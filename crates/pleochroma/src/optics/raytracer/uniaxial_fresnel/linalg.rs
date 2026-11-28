//! Boundary-matching linear algebra.
//!
//! The 2x2 complex systems every entry/internal solve reduces to once the isotropic-side
//! amplitudes are eliminated, solved by Cramer's rule. The tests also keep the pivoted
//! Gauss-Jordan elimination of the full 4x4 systems as a reference.

use super::complex::Cplx;

/// Solves `a11 x + a12 y = b1`, `a21 x + a22 y = b2` by Cramer's rule with one reciprocal.
/// The reciprocal floors the squared magnitude of the determinant at `1e-20`
/// ([`Cplx::div`]), so a singular system gives a finite result.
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
            #[allow(
                clippy::needless_range_loop,
                reason = "row `row` is updated from row `col` of the same matrix; an iterator would need a split borrow"
            )]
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
            #[allow(
                clippy::needless_range_loop,
                reason = "row `row` is updated from row `col` of the same matrix; an iterator would need a split borrow"
            )]
            for j in col..4 {
                a[row][j] = a[row][j].sub(factor.mul(a[col][j]));
            }
            b1[row] = b1[row].sub(factor.mul(b1[col]));
            b2[row] = b2[row].sub(factor.mul(b2[col]));
        }
    }
    (b1, b2)
}
