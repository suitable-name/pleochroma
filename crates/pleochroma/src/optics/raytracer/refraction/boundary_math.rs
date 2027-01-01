//! Wide complex arithmetic and pivoted tangential-field solve for a lossless interface.

use glam::{DVec2, DVec3};
use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Complex(pub(super) DVec2);

impl Complex {
    pub(super) const ZERO: Self = Self(DVec2::ZERO);

    pub(super) const fn real(x: f64) -> Self {
        Self(DVec2::new(x, 0.0))
    }

    pub(super) const fn imag(y: f64) -> Self {
        Self(DVec2::new(0.0, y))
    }

    pub(super) fn abs_sq(self) -> f64 {
        self.0.length_squared()
    }

    pub(super) const fn conj(self) -> Self {
        Self(DVec2::new(self.0.x, -self.0.y))
    }

    pub(super) fn signed_sqrt(x: f64) -> Self {
        if x >= 0.0 {
            Self::real(x.sqrt())
        } else {
            Self::imag((-x).sqrt())
        }
    }
}

impl Add for Complex {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Complex {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Neg for Complex {
    type Output = Self;

    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl Mul for Complex {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let (a, b) = (self.0, rhs.0);
        // The WGSL twin `cplx_mul` rounds every product and sum separately (no `fma`).
        let (re_product, im_product) = (a.x * b.x, a.x * b.y);
        let (re_cross, im_cross) = (a.y * b.y, a.y * b.x);
        Self(DVec2::new(re_product - re_cross, im_product + im_cross))
    }
}

impl Mul<f64> for Complex {
    type Output = Self;

    fn mul(self, rhs: f64) -> Self {
        Self(self.0 * rhs)
    }
}

impl Div for Complex {
    type Output = Self;

    fn div(self, rhs: Self) -> Self {
        let numerator = self * rhs.conj();
        Self(numerator.0 / rhs.abs_sq())
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Field {
    pub(super) re: DVec3,
    pub(super) im: DVec3,
}

impl Field {
    pub(super) const fn real(v: DVec3) -> Self {
        Self {
            re: v,
            im: DVec3::ZERO,
        }
    }

    pub(super) const fn from_wave(tangent: DVec2, normal: Complex) -> Self {
        Self {
            re: DVec3::new(tangent.x, tangent.y, normal.0.x),
            im: DVec3::new(0.0, 0.0, normal.0.y),
        }
    }

    pub(super) fn component(self, i: usize) -> Complex {
        Complex(DVec2::new(self.re[i], self.im[i]))
    }

    pub(super) fn cross(self, rhs: Self) -> Self {
        Self {
            re: self.re.cross(rhs.re) - self.im.cross(rhs.im),
            im: self.re.cross(rhs.im) + self.im.cross(rhs.re),
        }
    }

    pub(super) fn norm_sq(self) -> f64 {
        self.re.length_squared() + self.im.length_squared()
    }

    pub(super) fn unit(self) -> Option<Self> {
        let length = self.norm_sq().sqrt();
        (length > 0.0 && length.is_finite()).then(|| Self {
            re: self.re / length,
            im: self.im / length,
        })
    }

    pub(super) fn normal_power(e: Self, h: Self) -> f64 {
        // The common 1/2 is omitted from both numerator and denominator of every flux ratio.
        (e.re.cross(h.re) + e.im.cross(h.im)).z
    }
}

/// Each column is a signed outgoing field. The two right sides share the same pivoting.
pub(super) fn match_fields(
    columns: [[Complex; 4]; 4],
    incident: [[Complex; 4]; 2],
) -> Option<[[Complex; 2]; 4]> {
    let amplitudes = eliminate(columns, incident)?;
    if residual_is_small(columns, incident, amplitudes) {
        return Some(amplitudes);
    }
    let refined = refine(columns, incident, amplitudes)?;
    residual_is_small(columns, incident, refined).then_some(refined)
}

/// Gauss-Jordan elimination with partial pivoting; `None` for a zero or non-finite pivot.
fn eliminate(columns: [[Complex; 4]; 4], incident: [[Complex; 4]; 2]) -> Option<[[Complex; 2]; 4]> {
    let mut system: [[Complex; 6]; 4] = std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            if c < 4 {
                columns[c][r]
            } else {
                -incident[c - 4][r]
            }
        })
    });
    for c in 0..4 {
        let mut pivot = c;
        for r in c + 1..4 {
            if system[r][c].abs_sq() > system[pivot][c].abs_sq() {
                pivot = r;
            }
        }
        system.swap(c, pivot);
        let diagonal = system[c][c];
        let magnitude = diagonal.abs_sq();
        if magnitude <= 0.0 || !magnitude.is_finite() {
            return None;
        }
        for value in &mut system[c][c..] {
            *value = *value / diagonal;
        }
        let pivot_row = system[c];
        for (r, row) in system.iter_mut().enumerate() {
            if r != c {
                let scale = row[c];
                for j in c + 1..6 {
                    row[j] = row[j] - scale * pivot_row[j];
                }
            }
        }
    }
    Some(system.map(|row| [row[4], row[5]]))
}

/// What one equation of one right side leaves over, and the size of its terms.
fn residual(
    columns: [[Complex; 4]; 4],
    incident: Complex,
    amplitudes: [[Complex; 2]; 4],
    (row, rhs): (usize, usize),
) -> (Complex, f64) {
    let mut left = incident;
    let mut scale = left.abs_sq().sqrt();
    for col in 0..4 {
        let term = columns[col][row] * amplitudes[col][rhs];
        left = left + term;
        scale += term.abs_sq().sqrt();
    }
    (left, scale)
}

fn residual_is_small(
    columns: [[Complex; 4]; 4],
    incident: [[Complex; 4]; 2],
    amplitudes: [[Complex; 2]; 4],
) -> bool {
    (0..4).all(|row| {
        (0..2).all(|rhs| {
            let (left, scale) = residual(columns, incident[rhs][row], amplitudes, (row, rhs));
            left.abs_sq().sqrt() <= 128.0 * f64::EPSILON * scale
        })
    })
}

/// One step of iterative refinement on the original columns (twin of the WGSL
/// `crystal_linear_solve`).
fn refine(
    columns: [[Complex; 4]; 4],
    incident: [[Complex; 4]; 2],
    amplitudes: [[Complex; 2]; 4],
) -> Option<[[Complex; 2]; 4]> {
    let left = std::array::from_fn(|rhs| {
        std::array::from_fn(|row| residual(columns, incident[rhs][row], amplitudes, (row, rhs)).0)
    });
    let step = eliminate(columns, left)?;
    Some(std::array::from_fn(|col| {
        std::array::from_fn(|rhs| amplitudes[col][rhs] + step[col][rhs])
    }))
}

/// A solution that is off by more than the bound is brought back within it by one step.
#[cfg(test)]
#[test]
fn one_refinement_step_brings_a_disturbed_solution_within_the_bound() {
    let columns: [[Complex; 4]; 4] = std::array::from_fn(|c| {
        std::array::from_fn(|r| {
            let diagonal = if r == c { 3.0 } else { 0.25 };
            Complex(DVec2::new(diagonal, f64::from(u8::from(r > c)) * 0.5))
        })
    });
    let incident = [[Complex::real(1.0); 4], [Complex::imag(1.0); 4]];
    let mut disturbed = eliminate(columns, incident).expect("a regular system");
    disturbed[2][0] = disturbed[2][0] + Complex::real(1e-6);
    assert!(!residual_is_small(columns, incident, disturbed));
    let refined = refine(columns, incident, disturbed).expect("a regular system");
    assert!(residual_is_small(columns, incident, refined));
}
