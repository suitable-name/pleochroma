//! Error bounds and work limits shared by the convex arrangement consumers.

use std::{cell::Cell, cmp::Ordering};

use glam::DVec3;

pub(super) const ENUMERATION_LIMIT: usize = 2_000_000_000;
pub(super) const CANDIDATE_BYTE_LIMIT: usize = 64 * 1024 * 1024;

/// Counts conservative operation charges in the numeric kernel. SIMD
/// feasibility scans charge their full width, including any early-outs.
pub(super) struct WorkBudget {
    used: Cell<usize>,
    limit: usize,
}

impl WorkBudget {
    pub(super) const fn new(limit: usize) -> Self {
        Self {
            used: Cell::new(0),
            limit,
        }
    }

    pub(super) fn charge(&self, cost: usize) -> Option<()> {
        let next = self.used.get().checked_add(cost)?;
        if next > self.limit {
            return None;
        }
        self.used.set(next);
        Some(())
    }

    pub(super) const fn used(&self) -> usize {
        self.used.get()
    }
}

/// A refined intersection and componentwise uncertainty in its coordinates.
#[derive(Clone, Copy, Debug)]
pub(super) struct BoundedPoint {
    pub(super) value: DVec3,
    pub(super) error: DVec3,
}

impl BoundedPoint {
    pub(super) fn from_triple(
        planes: &[(DVec3, f64)],
        triple: [usize; 3],
        det: f64,
        initial: DVec3,
    ) -> Self {
        let equation = triple.map(|i| planes[i]);
        if let Some(value) = certified_axis_meet(equation, initial) {
            return Self {
                value,
                error: DVec3::ZERO,
            };
        }
        let [(a, _), (b, _), (c, _)] = equation;
        let cofactors = [b.cross(c), c.cross(a), a.cross(b)];
        let correction = equation
            .into_iter()
            .zip(cofactors)
            .fold(DVec3::ZERO, |sum, (plane, v)| {
                sum + v * residual(plane, initial).0
            })
            / det;
        let value = initial - correction;
        let absolute = equation
            .into_iter()
            .zip(cofactors)
            .fold(DVec3::ZERO, |sum, (plane, v)| {
                let (r, roundoff) = residual(plane, value);
                // Power-of-two plane normalization gives component magnitudes < 2.
                // Two products (each < 4) and one subtraction (magnitude < 8)
                // contribute under 16 eps of absolute error, with spare margin.
                sum + (v.abs() + DVec3::splat(16.0 * f64::EPSILON)) * (r.abs() + roundoff)
            });
        // A determinant sums three cofactor products. Each term is bounded
        // by 16 and inherits at most 32 eps of cofactor error. Allow 512 eps
        // in total for both that propagation and the determinant arithmetic.
        let det_slack = 512.0 * f64::EPSILON;
        let min_det = (det.abs() - det_slack).max(f64::MIN_POSITIVE);
        let error = absolute / min_det;
        Self { value, error }
    }

    /// Evaluate only residuals with proven signs; ambiguous residuals use the
    /// exact determinant of the defining rows and the questioned constraint.
    pub(super) fn side(
        self,
        plane: (DVec3, f64),
        defining: [(DVec3, f64); 3],
        det: f64,
    ) -> Ordering {
        if self.is_exact_axis() {
            let axis = self
                .value
                .to_array()
                .iter()
                .position(|&x| x != 0.0)
                .unwrap_or(0);
            let coord = self.value[axis];
            let r = plane.0[axis].mul_add(coord, -plane.1);
            if r != 0.0 || coord.abs() == 1.0 {
                return sign(r);
            }
        }
        let placement = 2.0 * self.error.dot(plane.0.abs());
        let dot = plane.0.dot(self.value);
        // Separate roundings, as the certified bound was written: product, then sums.
        let evaluation_slack =
            8.0 * f64::EPSILON * (plane.0.abs().dot(self.value.abs()) + plane.1.abs());
        let fast_bound = placement + evaluation_slack + f64::MIN_POSITIVE;
        let fast = dot - plane.1;
        if fast.abs() > fast_bound {
            return sign(fast);
        }

        let (r, evaluation) = residual(plane, self.value);
        if r.abs() > placement + evaluation {
            return sign(r);
        }
        let rows = [defining[0], defining[1], defining[2], plane].map(|(n, m)| [n.x, n.y, n.z, m]);
        let orientation = super::exact_plane::determinant_sign(rows);
        if det > 0.0 {
            orientation.reverse()
        } else {
            orientation
        }
    }

    pub(super) fn is_exact_axis(self) -> bool {
        self.error == DVec3::ZERO
    }
}

fn sign(value: f64) -> Ordering {
    value.partial_cmp(&0.0).unwrap_or(Ordering::Equal)
}

fn certified_axis_meet(equations: [(DVec3, f64); 3], v: DVec3) -> Option<DVec3> {
    let v = v.abs();
    let axis = if v.y >= v.x && v.y >= v.z {
        1
    } else {
        usize::from(v.z > v.x) * 2
    };
    let (n, m) = equations[0];
    let coordinate = m / n[axis];
    // Require normal-scale products so a zero fused residual certifies equality
    // without the underflow ambiguity of a subnormal residual.
    if !coordinate.is_finite() || coordinate.abs() < f64::MIN_POSITIVE.sqrt() {
        return None;
    }
    let meets = equations.into_iter().all(|(normal, offset)| {
        if coordinate.abs() == 1.0 {
            normal[axis] * coordinate == offset
        } else {
            offset.abs() >= f64::MIN_POSITIVE.sqrt()
                && normal[axis].mul_add(coordinate, -offset) == 0.0
        }
    });
    let mut witness = DVec3::ZERO;
    witness[axis] = coordinate;
    meets.then_some(witness)
}

fn two_sum(left: f64, right: f64) -> (f64, f64) {
    let sum = left + right;
    let back = sum - left;
    (sum, (left - (sum - back)) + (right - back))
}

/// Error-free products via FMA, plus a compensated sum. Roundoff in the
/// correction is second order in the magnitude of the original terms.
fn residual((normal, offset): (DVec3, f64), point: DVec3) -> (f64, f64) {
    let [nx, ny, nz] = normal.to_array();
    let [px, py, pz] = point.to_array();
    let (term_x, term_y, term_z) = (nx * px, ny * py, nz * pz);
    let (sum, err_x) = two_sum(term_x, term_y);
    let (sum, err_y) = two_sum(sum, term_z);
    let (sum, err_offset) = two_sum(sum, -offset);
    let low = err_x
        + err_y
        + err_offset
        + nx.mul_add(px, -term_x)
        + ny.mul_add(py, -term_y)
        + nz.mul_add(pz, -term_z);
    let value = sum + low;
    let magnitude = term_x.abs() + term_y.abs() + term_z.abs() + offset.abs();
    // Separate roundings: each product is rounded before the sums, as the bound was certified.
    let magnitude_term = 32.0 * f64::EPSILON * f64::EPSILON * magnitude;
    let value_term = f64::EPSILON * value.abs();
    let roundoff = magnitude_term + value_term + f64::MIN_POSITIVE;
    (value, roundoff)
}
