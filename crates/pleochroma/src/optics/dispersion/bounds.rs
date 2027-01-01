//! Bounds the supported principal indices over continuous wavelength intervals.

use super::{DispersionModel, UV_MIN_NM, VISIBLE_MAX_NM, VISIBLE_MIN_NM};
use crate::cast::f64_to_f32;

/// Keep each intermediate away from the renderer's binary32 overflow boundary.
const INTERMEDIATE_MARGIN: f64 = 8.0 * f32::EPSILON as f64;
/// The largest intermediate value allowed, derived from the margin above.
const INTERMEDIATE_MAX: f64 = f32::MAX as f64 * (1.0 - INTERMEDIATE_MARGIN);

fn sellmeier_bounds(x: f64, y: f64, b: &[f32], c: &[f32]) -> Option<(f64, f64)> {
    let (mut lower, mut upper) = (1.0, 1.0);
    for (&b, &c) in b.iter().zip(c) {
        let (b, c) = (f64::from(b), f64::from(c));
        let near = x.max(y).max(c.abs()) * 4.0 * f64::from(f32::EPSILON);
        if (x - near..=y + near).contains(&c) || b.abs() * y > INTERMEDIATE_MAX {
            return None;
        }
        let (left, right) = (b * x / (x - c), b * y / (y - c));
        if left.abs().max(right.abs()) > INTERMEDIATE_MAX {
            return None;
        }
        lower += left.min(right);
        upper += left.max(right);
        if lower.abs().max(upper.abs()) > INTERMEDIATE_MAX {
            return None;
        }
    }
    Some((lower.sqrt(), upper.sqrt()))
}

type Principal<'a> = (&'a DispersionModel, f64);

/// Check raw index ranges and ordering by interval subdivision. Closely spaced curves
/// need smaller steps than well-separated curves; a crossing cannot hide between sample bins.
fn interval_valid(indices: &[Principal<'_>], lo: f64, hi: f64, depth: u8) -> bool {
    let limits = |&(curve, offset): &Principal<'_>| {
        let (low, high) = curve.index_bounds(lo, hi)?;
        Some((low + offset, high + offset))
    };
    let physical =
        |index| limits(index).is_some_and(|(low, high)| low >= 1.0 && high <= f64::from(f32::MAX));
    let ordered = |pair: &[Principal<'_>]| {
        let [(first, first_offset), (last, last_offset)] = pair else {
            return true;
        };
        if first == last {
            return first_offset <= last_offset;
        }
        // Both Cauchy models have the same wavelength floor, so their difference is another
        // Cauchy polynomial, whose minimum includes any stationary point in the interval.
        if let (DispersionModel::Cauchy { a, b, c }, DispersionModel::Cauchy { a: d, b: e, c: f }) =
            (first, last)
        {
            let square = |nm: f64| (nm.max(f64::from(first.min_valid_nm())) * 1e-3).powi(2);
            return cauchy_bounds(
                square(lo),
                square(hi),
                f64::from(*d) - f64::from(*a) + (last_offset - first_offset),
                f64::from(*e) - f64::from(*b),
                f64::from(*f) - f64::from(*c),
            )
            .0 >= 0.0;
        }
        limits(&pair[0])
            .zip(limits(&pair[1]))
            .is_some_and(|((_, first_max), (last_min, _))| first_max <= last_min)
    };
    if indices.iter().all(physical) && indices.windows(2).all(ordered) {
        return true;
    }
    let valid_point = |wavelength| {
        let mut previous = 1.0;
        for &(curve, offset) in indices {
            let Some((index, _)) = curve.index_bounds(wavelength, wavelength) else {
                return false;
            };
            let index = index + offset;
            if !(previous..=f64::from(f32::MAX)).contains(&index) {
                return false;
            }
            previous = index;
        }
        true
    };
    let mid = f64::midpoint(lo, hi);
    depth > 0
        && valid_point(lo)
        && valid_point(mid)
        && valid_point(hi)
        && interval_valid(indices, lo, mid, depth - 1)
        && interval_valid(indices, mid, hi, depth - 1)
}

fn cauchy_bounds(
    lo_squared: f64,
    hi_squared: f64,
    coeff_a: f64,
    coeff_b: f64,
    coeff_c: f64,
) -> (f64, f64) {
    let index_at = |inverse: f64| coeff_c.mul_add(inverse, coeff_b).mul_add(inverse, coeff_a);
    let (start, end) = (index_at(1.0 / lo_squared), index_at(1.0 / hi_squared));
    let vertex = -coeff_b / (2.0 * coeff_c);
    let at_vertex = if (1.0 / hi_squared..=1.0 / lo_squared).contains(&vertex) {
        index_at(vertex)
    } else {
        start
    };
    (start.min(end).min(at_vertex), start.max(end).max(at_vertex))
}

impl DispersionModel {
    pub(crate) fn physical_indices(indices: &[Principal<'_>]) -> bool {
        interval_valid(indices, f64::from(UV_MIN_NM), f64::from(VISIBLE_MAX_NM), 18)
    }

    /// Whether the index plus `offset` stays above 1, at tracer precision, from 380 to 780 nm.
    pub(crate) fn stays_above_one(&self, offset: f64) -> bool {
        self.index_bounds(f64::from(VISIBLE_MIN_NM), f64::from(VISIBLE_MAX_NM))
            .is_some_and(|(low, _)| f64_to_f32(low + offset) > 1.0)
    }

    /// Bounds the raw index everywhere in a wavelength interval, using the renderer's
    /// short-wavelength limit. Each Sellmeier term is monotone away from its pole.
    fn index_bounds(&self, lo_nm: f64, hi_nm: f64) -> Option<(f64, f64)> {
        let floor = f64::from(self.min_valid_nm());
        let lo_squared = (lo_nm.max(floor) * 1e-3).powi(2);
        let hi_squared = (hi_nm.max(floor) * 1e-3).powi(2);
        let bounds = match *self {
            Self::Cauchy { a, b, c } => {
                let [coeff_a, coeff_b, coeff_c] = [a, b, c].map(f64::from);
                if coeff_a.abs()
                    + coeff_b.abs() / lo_squared
                    + coeff_c.abs() / (lo_squared * lo_squared)
                    > INTERMEDIATE_MAX
                {
                    return None;
                }
                cauchy_bounds(lo_squared, hi_squared, coeff_a, coeff_b, coeff_c)
            }
            Self::Sellmeier1 { b1, c1 } => sellmeier_bounds(lo_squared, hi_squared, &[b1], &[c1])?,
            Self::Sellmeier3 { b, c } => sellmeier_bounds(lo_squared, hi_squared, &b, &c)?,
        };
        (self.coefficients_are_finite() && bounds.0.is_finite() && bounds.1.is_finite())
            .then_some(bounds)
    }
}
