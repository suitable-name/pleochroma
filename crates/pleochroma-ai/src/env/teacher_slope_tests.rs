//! Analytic checks for converting slopes to bounded actions.

use super::{super::*, close};

#[test]
fn the_constants_are_the_contract() {
    assert_eq!(N_COMPONENTS, 7);
    assert_eq!(
        [
            COMPONENT_WINDOWING,
            COMPONENT_EXTINCTION,
            COMPONENT_BRILLIANCE_LOSS,
            COMPONENT_YIELD_LOSS,
            COMPONENT_LIGHTER_TONE_LOSS,
            COMPONENT_DEEPER_TONE_LOSS,
            COMPONENT_SHAPE_DISTANCE
        ],
        [0, 1, 2, 3, 4, 5, 6]
    );
    assert_eq!(DEFAULT_LINE_SEARCH, [1.0, 0.5, 0.25]);
    assert_eq!(SLOPE_NORM_FLOOR, 0.05);
    // 95 % of the step for the steepest tier.
    assert!(
        close(MEAN_BOUND.tanh(), 0.95, 1e-6),
        "{}",
        MEAN_BOUND.tanh()
    );
}

#[test]
fn the_steepest_tier_gets_the_mean_bound_against_its_slope() {
    let direction = direction_from_slopes(&[
        Some(2.0),
        Some(-4.0),
        Some(1.0),
        Some(4.0),
        None,
        None,
        None,
    ]);
    assert_eq!(direction.len(), 7);
    // Both |4| tiers are steepest: the bound, opposite to the sign of the slope.
    assert!(close(direction[1], MEAN_BOUND, 1e-5), "{direction:?}");
    assert!(close(direction[3], -MEAN_BOUND, 1e-5), "{direction:?}");
    // The others are proportional to their slope.
    assert!(
        close(direction[0], -MEAN_BOUND * 0.5, 1e-5),
        "{direction:?}"
    );
    assert!(
        close(direction[2], -MEAN_BOUND * 0.25, 1e-5),
        "{direction:?}"
    );
    assert!(direction.iter().all(|entry| entry.abs() <= MEAN_BOUND));
}

#[test]
fn a_missing_or_non_finite_slope_is_no_slope() {
    let direction = direction_from_slopes(&[
        None,
        Some(f32::NAN),
        Some(f32::INFINITY),
        Some(f32::NEG_INFINITY),
        Some(-1.0),
        Some(0.5),
        None,
    ]);
    // The four non-slopes are zero and do not take part in the maximum.
    assert_eq!(direction[..4], [0.0; 4]);
    assert!(close(direction[4], MEAN_BOUND, 1e-5), "{direction:?}");
    assert!(
        close(direction[5], -MEAN_BOUND * 0.5, 1e-5),
        "{direction:?}"
    );
    assert!(direction.iter().all(|entry| entry.is_finite()));
}

#[test]
fn without_any_slope_every_entry_is_zero() {
    assert_eq!(direction_from_slopes(&[None, None, None]), [0.0; 3]);
    assert_eq!(
        direction_from_slopes(&[Some(f32::NAN), None, Some(f32::INFINITY)]),
        [0.0; 3]
    );
    assert_eq!(direction_from_slopes(&[]), [] as [f32; 0]);
    // Slopes that are all exactly zero stay at zero (and are not NaN).
    let flat = direction_from_slopes(&[Some(0.0), Some(0.0)]);
    assert!(flat.iter().all(|entry| *entry == 0.0));
}

#[test]
fn noise_level_slopes_are_not_blown_up_to_the_full_step() {
    // The epsilon dominates a design whose slopes are all numerical noise.
    let tiny = direction_from_slopes(&[Some(1e-9), Some(-1e-9)]);
    assert!(tiny.iter().all(|entry| entry.abs() < 1e-2), "{tiny:?}");
    // Huge but finite slopes still give the bound, never NaN.
    let huge = direction_from_slopes(&[Some(1e30), Some(-1e30), Some(5e29)]);
    assert!(close(huge[0], -MEAN_BOUND, 1e-4) && close(huge[1], MEAN_BOUND, 1e-4));
    assert!(huge.iter().all(|entry| entry.is_finite()));
}

#[test]
fn the_action_is_tanh_of_the_direction_times_the_step() {
    let direction = [0.0, MEAN_BOUND, -MEAN_BOUND, 10.0, -0.5];
    let action = action_from_direction(&direction, 0.5);
    assert_eq!(action.deltas_deg.len(), direction.len());
    assert_eq!(action.deltas_deg[0], 0.0);
    // The steepest tier moves 95 % of the step limit, in the direction's sign.
    assert!((action.deltas_deg[1] - 0.475).abs() < 1e-5, "{action:?}");
    assert!((action.deltas_deg[2] + 0.475).abs() < 1e-5, "{action:?}");
    // The squash saturates at the step limit.
    assert!((action.deltas_deg[3] - 0.5).abs() < 1e-6, "{action:?}");
    let expected = f64::from((-0.5_f32).tanh()) * 0.5;
    assert_eq!(action.deltas_deg[4], expected);
    assert_eq!(action_from_direction(&[], 0.5).deltas_deg, [] as [f64; 0]);
}
