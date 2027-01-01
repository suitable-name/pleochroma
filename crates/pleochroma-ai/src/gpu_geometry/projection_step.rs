//! Adapted from cut-core `optimize/projection_step.rs`: bounded QR correction, CPU reference.
//!
//! Redundant contacts and production-plane rounding make a finite-difference
//! Jacobian inconsistent away from the solution. Solve its least-squares problem
//! instead of rejecting such a linearization as an impossible authored design.

const DAMPING: f64 = 1e-8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CorrectionFailure {
    InvalidInput,
    Stationary,
    Nonconvergent,
    IterationLimit,
}

/// Damped QR in trust-region units, using the augmented residual of the
/// accumulated correction. Each column has its own orthogonal damping row.
fn solve_free(
    columns: &[Vec<f64>],
    residual: &[f64],
    scales: &[f64],
    displacement: &[f64],
    free: &[usize],
) -> Option<Vec<f64>> {
    let n = free.len();
    let m = residual.len();
    let damping = DAMPING.sqrt();
    let mut basis: Vec<Vec<f64>> = Vec::with_capacity(n);
    let mut triangular = vec![vec![0.0; n]; n];
    let mut rhs = Vec::with_capacity(n);
    for (j, &index) in free.iter().enumerate() {
        let scale = scales[index];
        let mut q = vec![0.0; m + n];
        for (dst, value) in q.iter_mut().zip(&columns[index]) {
            *dst = value * scale;
        }
        q[m + j] = damping;
        for _ in 0..2 {
            for (i, previous) in basis.iter().enumerate() {
                let dot: f64 = q.iter().zip(previous).map(|(a, b)| a * b).sum();
                triangular[i][j] += dot;
                for (value, component) in q.iter_mut().zip(previous) {
                    *value -= dot * component;
                }
            }
        }
        let norm = q.iter().fold(0.0_f64, |norm, &value| norm.hypot(value));
        if !norm.is_finite() || norm <= 0.0 {
            return None;
        }
        triangular[j][j] = norm;
        for value in &mut q {
            *value /= norm;
        }
        let damping_dot: f64 = q[m..]
            .iter()
            .zip(free)
            .map(|(value, &i)| value * damping * (displacement[i] / scales[i]))
            .sum();
        rhs.push(-q.iter().zip(residual).map(|(a, b)| a * b).sum::<f64>() - damping_dot);
        basis.push(q);
    }
    let mut step = vec![0.0; n];
    for i in (0..n).rev() {
        let later: f64 = ((i + 1)..n).map(|j| triangular[i][j] * step[j]).sum();
        step[i] = (rhs[i] - later) / triangular[i][i];
    }
    for (value, &index) in step.iter_mut().zip(free) {
        *value *= scales[index];
    }
    step.iter().all(|v| v.is_finite()).then_some(step)
}

#[cfg(test)]
fn correction(columns: &[Vec<f64>], residual: &[f64], limits: &[f64]) -> Option<Vec<f64>> {
    if columns.len() != limits.len()
        || limits
            .iter()
            .any(|&limit| !limit.is_finite() || limit <= 0.0)
        || columns.iter().any(|column| {
            column.len() != residual.len() || column.iter().any(|value| !value.is_finite())
        })
        || residual.iter().any(|value| !value.is_finite())
    {
        return None;
    }
    let free: Vec<_> = (0..columns.len()).collect();
    solve_free(columns, residual, limits, &vec![0.0; columns.len()], &free)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Activity {
    Free,
    Lower,
    Upper,
    Fixed,
}

fn feasible_box(
    current: &[f64],
    origin: &[f64],
    limits: &[f64],
    bounds: &[(f64, f64)],
) -> Option<Vec<(f64, f64)>> {
    current
        .iter()
        .zip(origin)
        .zip(limits)
        .zip(bounds)
        .map(|(((&value, &start), &limit), &(lo, hi))| {
            let lower = (start - limit).max(lo);
            let upper = (start + limit).min(hi);
            (value.is_finite()
                && start.is_finite()
                && limit.is_finite()
                && limit > 0.0
                && !lo.is_nan()
                && !hi.is_nan()
                && lower.is_finite()
                && upper.is_finite()
                && lower <= value
                && value <= upper
                && (lower - value).is_finite()
                && (upper - value).is_finite())
            .then_some((lower, upper))
        })
        .collect()
}

fn shifted_residual(columns: &[Vec<f64>], residual: &[f64], step: &[f64]) -> Vec<f64> {
    let mut shifted = residual.to_vec();
    for (column, &movement) in columns.iter().zip(step) {
        for (row, &derivative) in shifted.iter_mut().zip(column) {
            *row = derivative.mul_add(movement, *row);
        }
    }
    shifted
}

/// Follow the coupled free direction to the first blocking bound. A subsequent
/// solve can change that direction as more variables enter or leave the active set.
fn advance(
    values: &mut [f64],
    activity: &mut [Activity],
    bounds: &[(f64, f64)],
    free: &[usize],
    direction: &[f64],
) -> bool {
    let mut fraction = 1.0;
    let mut blocker = None;
    for (&index, &delta) in free.iter().zip(direction) {
        let (lo, hi) = bounds[index];
        let (endpoint, side) = if delta > 0.0 {
            (hi, Activity::Upper)
        } else if delta < 0.0 {
            (lo, Activity::Lower)
        } else {
            continue;
        };
        let room = (endpoint - values[index]) / delta;
        if room < fraction {
            fraction = room;
            blocker = Some((index, endpoint, side));
        }
    }
    for (&index, &delta) in free.iter().zip(direction) {
        let (lo, hi) = bounds[index];
        let movement = fraction * delta;
        values[index] = (values[index] + movement).clamp(lo, hi);
    }
    if let Some((index, endpoint, side)) = blocker {
        values[index] = endpoint;
        activity[index] = side;
        return true;
    }
    false
}

fn release_index(
    columns: &[Vec<f64>],
    residual: &[f64],
    shifted: &[f64],
    displacement: &[f64],
    scales: &[f64],
    activity: &[Activity],
) -> Result<Option<usize>, CorrectionFailure> {
    // Use A^T(r + A z) + lambda z from the original scaled columns, including
    // fixed contributions. Scale its roundoff tolerance by the dot-product
    // magnitudes, also accounting for cancellation in the shifted residual.
    let mut uncertainty: Vec<_> = residual.iter().map(|value| value.abs()).collect();
    for (column, &delta) in columns.iter().zip(displacement) {
        for (magnitude, &derivative) in uncertainty.iter_mut().zip(column) {
            *magnitude += (derivative * delta).abs();
        }
    }
    let mut best = None;
    let mut best_violation = 0.0;
    for (index, side) in activity.iter().enumerate() {
        if *side == Activity::Fixed {
            continue;
        }
        let damping = DAMPING * (displacement[index] / scales[index]);
        let mut gradient = damping;
        let mut magnitude = damping.abs();
        for ((&derivative, &value), &error) in columns[index].iter().zip(shifted).zip(&uncertainty)
        {
            let scaled = derivative * scales[index];
            gradient = scaled.mul_add(value, gradient);
            magnitude = scaled.abs().mul_add(error, magnitude);
        }
        if !gradient.is_finite() || !magnitude.is_finite() {
            return Err(CorrectionFailure::InvalidInput);
        }
        let tolerance = 64.0 * f64::EPSILON * magnitude;
        let violation = match side {
            Activity::Lower => -gradient,
            Activity::Upper => gradient,
            Activity::Free => {
                if gradient.abs() > tolerance {
                    return Err(CorrectionFailure::Nonconvergent);
                }
                continue;
            }
            Activity::Fixed => unreachable!(),
        };
        if violation > tolerance && violation > best_violation {
            best_violation = violation;
            best = Some(index);
        }
    }
    Ok(best)
}

/// Minimize ||r + J dx||² + lambda ||dx / limits||² over the authored/trust box.
/// A stationary result describes the local linear model only.
pub(super) fn bounded_qr_correction(
    columns: &[Vec<f64>],
    residual: &[f64],
    current: &[f64],
    origin: &[f64],
    limits: &[f64],
    bounds: &[(f64, f64)],
) -> Result<Vec<f64>, CorrectionFailure> {
    let n = columns.len();
    if n == 0
        || [current.len(), origin.len(), limits.len(), bounds.len()]
            .into_iter()
            .any(|len| len != n)
        || columns.iter().any(|column| {
            column.len() != residual.len() || column.iter().any(|value| !value.is_finite())
        })
        || residual.iter().any(|value| !value.is_finite())
    {
        return Err(CorrectionFailure::InvalidInput);
    }
    let legal =
        feasible_box(current, origin, limits, bounds).ok_or(CorrectionFailure::InvalidInput)?;
    let step_bounds: Vec<_> = legal
        .iter()
        .zip(current)
        .map(|(&(lo, hi), &old)| (lo - old, hi - old))
        .collect();
    let mut step = vec![0.0; n];
    let mut activity: Vec<_> = step_bounds
        .iter()
        .map(|&(lo, hi)| {
            if lo == hi {
                Activity::Fixed
            } else if lo == 0.0 {
                Activity::Lower
            } else if hi == 0.0 {
                Activity::Upper
            } else {
                Activity::Free
            }
        })
        .collect();
    for _ in 0..n.saturating_mul(16).saturating_add(32) {
        let shifted = shifted_residual(columns, residual, &step);
        let free: Vec<_> = (0..n).filter(|&i| activity[i] == Activity::Free).collect();
        let direction = solve_free(columns, &shifted, limits, &step, &free)
            .ok_or(CorrectionFailure::InvalidInput)?;
        if advance(&mut step, &mut activity, &step_bounds, &free, &direction) {
            continue;
        }
        let shifted = shifted_residual(columns, residual, &step);
        if let Some(index) = release_index(columns, residual, &shifted, &step, limits, &activity)? {
            activity[index] = Activity::Free;
        } else {
            return feasible_representation(step, current, &legal);
        }
    }
    Err(CorrectionFailure::IterationLimit)
}

fn feasible_representation(
    mut step: Vec<f64>,
    current: &[f64],
    legal: &[(f64, f64)],
) -> Result<Vec<f64>, CorrectionFailure> {
    let model_moves = step.iter().any(|&value| value != 0.0);
    for ((dx, &old), &(lo, hi)) in step.iter_mut().zip(current).zip(legal) {
        let next = old + *dx;
        if next < lo {
            *dx = (lo - old).next_up();
        } else if next > hi {
            *dx = (hi - old).next_down();
        }
        if !(lo..=hi).contains(&(old + *dx)) {
            return Err(CorrectionFailure::Nonconvergent);
        }
    }
    if step.iter().zip(current).any(|(&dx, &old)| old + dx != old) {
        Ok(step)
    } else if model_moves {
        Err(CorrectionFailure::Nonconvergent)
    } else {
        Err(CorrectionFailure::Stationary)
    }
}

/// A one-sided finite difference inside the *actual* legal interval.
///
/// Use the represented f64 displacement as the divisor, including at narrow boundaries.
/// Keep the usual production-plane-sized step whenever the interval permits it;
/// clipping is preferable to silently turning a movable variable into a zero column.
pub(super) fn difference_step(value: f64, nominal: f64, bounds: (f64, f64)) -> Option<f64> {
    let (lo, hi) = bounds;
    if !value.is_finite()
        || !nominal.is_finite()
        || nominal == 0.0
        || lo.is_nan()
        || hi.is_nan()
        || value < lo
        || value > hi
        || lo > hi
    {
        return None;
    }
    let mut next = (value + nominal).clamp(lo, hi);
    if next == value {
        next = if nominal > 0.0 {
            value.next_up()
        } else {
            value.next_down()
        };
    }
    let delta = next - value;
    (next.is_finite()
        && next >= lo
        && next <= hi
        && delta.is_finite()
        && delta != 0.0
        && delta.is_sign_positive() == nominal.is_sign_positive())
    .then_some(delta)
}

/// Ordered dyadic backtracking factors (1, 1/2, 1/4, ...), tried in blocks of four.
///
/// The bounded count and the represented-state checks keep the search from going below
/// production-plane/f64 resolution.
pub(super) const BACKTRACK_STEPS: usize = 24;

pub(super) fn backtrack_factor(index: usize) -> f64 {
    2.0_f64.powi(-(index as i32))
}

#[cfg(test)]
mod tests {
    use super::{
        BACKTRACK_STEPS, CorrectionFailure, backtrack_factor, bounded_qr_correction, correction,
        difference_step,
    };

    #[test]
    fn dependent_contacts_with_rounding_disagreement_still_have_a_correction() {
        let step = correction(
            &[vec![1.0, 1.0], vec![1.0, 1.0]],
            &[-1.0, -1.00001],
            &[1.0, 1.0],
        )
        .expect("an inconsistent linearization is not an infeasibility verdict");
        assert!((step[0] - 0.500_002_5).abs() < 1e-5);
        assert!((step[1] - 0.500_002_5).abs() < 1e-5);
        let remaining: f64 = [-1.0, -1.00001]
            .iter()
            .map(|r| (r + step[0] + step[1]).powi(2))
            .sum();
        assert!(remaining < 1e-9);
    }

    #[test]
    fn locked_columns_stay_zero_and_parameter_units_do_not_lose_rank() {
        let step = correction(
            &[vec![0.0, 0.0], vec![0.1, 0.0], vec![0.0, 10.0]],
            &[-0.2, -0.5],
            &[5.0, 5.0, 0.1],
        )
        .expect("a locked variable does not prevent other variables moving");
        assert_eq!(step[0], 0.0);
        assert!((step[1] - 2.0).abs() < 1e-5);
        assert!((step[2] - 0.05).abs() < 1e-6);
    }

    #[test]
    fn rounding_only_direction_does_not_overwhelm_a_useful_correction() {
        let step = correction(
            &[vec![1e-9, 0.0], vec![0.0, 1.0]],
            &[-1e-6, -0.02],
            &[5.0, 0.1],
        )
        .unwrap();
        assert!(
            step[0].abs() < 1e-3,
            "rounding noise must not request a huge angle move"
        );
        assert!((step[1] - 0.02).abs() < 1e-6);
    }

    #[test]
    fn differences_use_available_room_and_represented_changes() {
        let value = 45.0_f64;
        let high = value + 0.0001;
        let delta = difference_step(value, 0.002, (value, high)).unwrap();
        assert_eq!(delta.to_bits(), (high - value).to_bits());
        assert_eq!(value + delta, high);
        assert!(difference_step(high, 0.002, (value, high)).is_none());
        assert!(difference_step(high, -0.002, (value, high)).is_some());
        assert!(difference_step(value, 0.002, (value, value)).is_none());
        let adjacent = value.next_up();
        assert_eq!(
            difference_step(value, 1e-30, (value, adjacent)),
            Some(adjacent - value)
        );
    }

    #[test]
    fn backtracking_includes_sub_eighth_steps_in_deterministic_order() {
        let factors: Vec<_> = (0..BACKTRACK_STEPS).map(backtrack_factor).collect();
        assert_eq!(&factors[..5], &[1.0, 0.5, 0.25, 0.125, 0.0625]);
        assert!(
            factors
                .windows(2)
                .all(|pair| pair[0] > pair[1] && pair[1] > 0.0)
        );
    }

    #[test]
    fn bounded_qr_correction_pins_active_bound_and_descends_on_free_variable() {
        let columns = [vec![1.0, 0.0], vec![0.0, 1.0]];
        let residual = [-1.0, 1.0];
        let current = [1.0, 0.0];
        let origin = [0.0, 0.0];
        let limits = [5.0, 5.0];
        let bounds = [(0.0, 1.0), (-5.0, 5.0)];
        let step = bounded_qr_correction(&columns, &residual, &current, &origin, &limits, &bounds)
            .expect("feasible direction on unpinned coordinate");
        assert_eq!(step[0], 0.0);
        assert!(step[1] < 0.0);
    }

    #[test]
    fn bounded_correction_preserves_descent_with_many_blocked_coordinates() {
        let n = 9;
        let columns: Vec<Vec<f64>> = (0..n)
            .map(|i| {
                let mut column = vec![0.0; n];
                column[i] = 1.0;
                column
            })
            .collect();
        let residual = vec![-1.0; n];
        let current = vec![0.0; n];
        let limits = vec![1.0; n];
        let mut bounds = vec![(-1.0, 0.0); n];
        bounds[n - 1] = (-1.0, 1.0);
        let step = bounded_qr_correction(&columns, &residual, &current, &current, &limits, &bounds)
            .unwrap();
        assert!(step[..n - 1].iter().all(|&value| value == 0.0));
        assert!(step[n - 1] > 0.0);
        bounds[n - 1] = (-1.0, 0.0);
        assert_eq!(
            bounded_qr_correction(&columns, &residual, &current, &current, &limits, &bounds),
            Err(CorrectionFailure::Stationary)
        );
    }

    #[test]
    fn bounded_correction_resolves_more_than_six_sequential_bounds() {
        // A^T A = I + 11^T. Pinning a negative component shifts every free
        // component down by the same amount. Place each successive component
        // between the previous and next shift, so only one crosses zero at a
        // time. The final coordinate remains free and has to be re-solved.
        let n = 9;
        let mut target = vec![0.0; n];
        target[0] = -1.0;
        let mut pinned_sum = 1.0;
        let mut previous_shift = 0.0;
        let mut shift = 1.0 / n as f64;
        for (i, value) in target.iter_mut().enumerate().take(n - 1).skip(1) {
            *value = f64::midpoint(previous_shift, shift);
            pinned_sum -= *value;
            previous_shift = shift;
            shift = pinned_sum / (n - i) as f64;
        }
        target[n - 1] = 1.0;
        let columns: Vec<_> = (0..n)
            .map(|i| {
                let mut column = vec![0.0; n + 1];
                column[i] = 1.0;
                column[n] = 1.0;
                column
            })
            .collect();
        let mut residual: Vec<_> = target.iter().map(|value| -value).collect();
        residual.push(-target.iter().sum::<f64>());
        let limits = vec![10_000.0; n];
        let mut active = columns.clone();
        for pin in 0..n - 1 {
            let step = correction(&active, &residual, &limits).unwrap();
            let outward: Vec<_> = (0..n - 1)
                .filter(|&i| !active[i].iter().all(|&value| value == 0.0) && step[i] < 0.0)
                .collect();
            assert_eq!(outward, vec![pin], "pinning pass {pin}");
            active[pin].fill(0.0);
        }
        let free_solution = correction(&active, &residual, &limits).unwrap();
        let current = vec![0.0; n];
        let mut bounds = vec![(0.0, 10_000.0); n];
        bounds[n - 1] = (-10_000.0, 10_000.0);
        let actual =
            bounded_qr_correction(&columns, &residual, &current, &current, &limits, &bounds)
                .unwrap();
        assert!(actual[..n - 1].iter().all(|&value| value == 0.0));
        assert!((actual[n - 1] - free_solution[n - 1]).abs() < 1e-10);
        assert!(actual[n - 1] > 0.0);
    }
}
#[cfg(test)]
#[path = "projection_step_oracle.rs"]
mod oracle_tests;
