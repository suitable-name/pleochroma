//! The damped correction and its bound, against systems solved by hand.
use super::{bound_correction, correction};

/// The damping of the trust-region units the correction solves in.
const LAMBDA: f64 = 1e-8;

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().copied().map(f64::to_bits).collect()
}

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
    assert_eq!(step[0].abs().to_bits(), 0.0_f64.to_bits());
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

/// One variable, scale 10: `a = 1e-3`, `z = -a r / (a^2 + 1e-8) = 10 / 101`, so the step
/// is `100 / 101`. Fails for a step left in trust units (`10 / 101`), without damping (`1`) or
/// with the residual's sign reversed.
#[test]
fn a_scalar_system_gives_the_hand_derived_damped_step() {
    let step = correction(&[vec![1e-4]], &[-1e-4], &[10.0]).expect("a correction");
    let is_damped = |value: f64| (value - 100.0 / 101.0).abs() < 1e-12;
    assert!(is_damped(step[0]), "{step:?}");
    let remaining = 1e-4_f64.mul_add(step[0], -1e-4);
    assert!(remaining.abs() < 1e-4, "the residual is reduced");
    // Removing the regularization gives 1; it reduces the residual too.
    let undamped = step[0] * (101.0 / 100.0);
    assert!(
        !is_damped(undamped),
        "the derived damped step rejects an undamped result"
    );
}

/// A coupled system satisfies the optimality condition of the damped problem,
/// `column_j . (J d + r) + 1e-8 d_j / s_j^2 = 0`. Fails for a dropped scale, sign or damping.
#[test]
fn a_coupled_system_meets_the_regularized_optimality_condition() {
    let columns = [vec![1.0, 2.0, 0.0], vec![0.0, 1.0, 3.0]];
    let residual = [1.0, -2.0, 0.5];
    let scales = [5.0, 0.1];
    let step = correction(&columns, &residual, &scales).expect("a correction");
    let after: Vec<f64> = (0..3)
        .map(|row| columns[0][row].mul_add(step[0], columns[1][row] * step[1]) + residual[row])
        .collect();
    let mut damped = 0.0_f64;
    for j in 0..2 {
        let damping = LAMBDA * step[j] / (scales[j] * scales[j]);
        damped = damped.max(damping.abs());
        let gradient = dot(&columns[j], &after) + damping;
        assert!(gradient.abs() < 1e-12, "variable {j}: {gradient:e}");
    }
    assert!(damped > 1e-9, "premise: the damping term is visible");
    assert!(dot(&after, &after) < dot(&residual, &residual));
}

/// Two equal columns share the step, `t = 2 / (4 + 1e-8)` each; a zero column beside a
/// useful one stays exactly zero. Fails when dependence or a locked direction is refused.
#[test]
fn dependent_and_locked_directions_share_and_stay_still() {
    let step = correction(
        &[vec![1.0, 1.0], vec![1.0, 1.0]],
        &[-1.0, -1.0],
        &[1.0, 1.0],
    )
    .expect("dependent columns");
    let shared = 2.0 / (4.0 + LAMBDA);
    assert!((step[0] - shared).abs() < 1e-6 && (step[1] - shared).abs() < 1e-6);

    let step = correction(&[vec![1.0, 0.0], vec![0.0, 0.0]], &[-1.0, 0.0], &[1.0, 7.0])
        .expect("a locked column");
    assert!((step[0] - 1.0 / (1.0 + LAMBDA)).abs() < 1e-12);
    assert_eq!(step[1].abs().to_bits(), 0.0_f64.to_bits());
}

/// Each invalid input, one at a time from a valid system, gives no step. Fails when a
/// guard is dropped or a non-finite step is returned.
#[test]
fn every_invalid_input_is_refused_on_its_own() {
    let columns = vec![vec![1.0, 0.0], vec![0.0, 1.0]];
    let residual = [-1.0, -2.0];
    let scales = [1.0, 1.0];
    assert!(
        correction(&columns, &residual, &scales).is_some(),
        "control"
    );

    assert_eq!(correction(&[], &residual, &[]), None, "no columns");
    assert_eq!(correction(&columns, &residual, &[1.0]), None, "few scales");
    assert_eq!(
        correction(&columns, &residual, &[1.0; 3]),
        None,
        "many scales"
    );
    for column in [vec![1.0], vec![1.0, 0.0, 0.0]] {
        let wrong = [column, vec![0.0, 1.0]];
        assert_eq!(correction(&wrong, &residual, &scales), None, "column size");
    }
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            correction(&columns, &[-1.0, bad], &scales),
            None,
            "residual"
        );
        let wrong = [columns[0].clone(), vec![0.0, bad]];
        assert_eq!(correction(&wrong, &residual, &scales), None, "column");
    }
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(correction(&columns, &residual, &[1.0, bad]), None, "scale");
    }
    // Finite inputs whose norm overflows, by the column alone and by column times scale.
    assert_eq!(correction(&[vec![1e200]], &[-1.0], &[1.0]), None);
    assert_eq!(correction(&[vec![1e308]], &[-1.0], &[10.0]), None);
    // A finite norm whose step overflows: a r / (a^2 + 1e-8) = 5e308.
    assert_eq!(correction(&[vec![1e-4]], &[-1e305], &[1.0]), None);
}

#[test]
fn correction_uses_remaining_trust_room_without_changing_its_direction() {
    let mut step = [20.0, -0.2];
    bound_correction(&mut step, &[3.0, 0.0], &[0.0, 0.0], &[5.0, 0.1]).unwrap();
    assert!((step[0] - 2.0).abs() < 1e-12);
    assert!((step[1] + 0.02).abs() < 1e-12);
}

/// The room of the tightest coordinate (`0.5 / 2`) scales the whole step, also mirrored.
/// Fails for components clamped on their own (`(0.5, -1)`) or room read from the origin
/// (`(1, -0.5)`).
#[test]
fn one_factor_from_the_remaining_room_scales_every_coordinate() {
    for sign in [1.0, -1.0] {
        let mut step = [2.0 * sign, -sign];
        bound_correction(&mut step, &[0.5 * sign, 0.0], &[0.0, 0.0], &[1.0, 1.0])
            .expect("room is left");
        assert_eq!(bits(&step), bits(&[0.5 * sign, -0.25 * sign]), "{sign}");
    }
}

/// Zero components take no room, a step inward from a bound and a step that fits stay
/// as they are, and no room gives nothing and changes nothing.
#[test]
fn zero_inward_fitting_and_blocked_steps() {
    let origin = [0.0, 0.0];
    let limits = [1.0, 1.0];
    let mut step = [0.0, 2.0];
    bound_correction(&mut step, &[1.0, 0.0], &origin, &limits).expect("the zero takes no room");
    assert_eq!(bits(&step), bits(&[0.0, 1.0]));

    let mut inward = [-0.5, 0.0];
    bound_correction(&mut inward, &[1.0, 0.0], &origin, &limits).expect("inward");
    assert_eq!(bits(&inward), bits(&[-0.5, 0.0]));

    let mut fits = [0.25, -0.5];
    bound_correction(&mut fits, &origin, &origin, &limits).expect("fits");
    assert_eq!(bits(&fits), bits(&[0.25, -0.5]));

    for current in [[1.0, 0.0], [1.5, 0.0]] {
        let mut blocked = [1.0, 1.0];
        assert_eq!(
            bound_correction(&mut blocked, &current, &origin, &limits),
            None
        );
        assert_eq!(bits(&blocked), bits(&[1.0, 1.0]), "no partial scaling");
    }
}

/// Each length, finiteness and limit guard on its own refuses, and the first coordinate,
/// which would need clipping, is left unscaled.
#[test]
fn every_guard_refuses_without_partial_scaling() {
    /// Step, current point, origin and limits.
    type Case = ([f64; 2], [f64; 2], [f64; 2], [f64; 2]);
    let good: Case = ([3.0, 0.25], [0.0, 0.0], [0.0, 0.0], [1.0, 1.0]);
    let run = |(mut step, current, origin, limits): Case| {
        let before = bits(&step);
        let result = bound_correction(&mut step, &current, &origin, &limits);
        if result.is_none() {
            assert_eq!(bits(&step), before, "no partial scaling");
        }
        result
    };
    assert_eq!(run(good), Some(()), "control");

    let mut step = good.0;
    let short = [0.0];
    assert_eq!(bound_correction(&mut step, &short, &good.2, &good.3), None);
    assert_eq!(bound_correction(&mut step, &good.1, &short, &good.3), None);
    assert_eq!(bound_correction(&mut step, &good.1, &good.2, &short), None);
    assert_eq!(bits(&step), bits(&good.0));

    for bad in [f64::NAN, f64::INFINITY] {
        let mut case = good;
        case.0[1] = bad;
        assert_eq!(run(case), None, "step {bad}");
        let mut case = good;
        case.1[1] = bad;
        assert_eq!(run(case), None, "current {bad}");
        let mut case = good;
        case.2[1] = bad;
        assert_eq!(run(case), None, "origin {bad}");
    }
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        let mut case = good;
        case.3[1] = bad;
        assert_eq!(run(case), None, "limit {bad}");
    }
}
