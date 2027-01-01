//! Tests for [`super::super::objective`]'s [`ObjectiveWeights::score`] and
//! [`ObjectiveWeights::score_with_yield`].

use super::super::{
    ObjectiveComponents, ObjectiveFidelity, ObjectiveWeights,
    candidate::yield_loss_pct_with_preform,
    display_score, evaluate_objective,
    objective::tilt_mean::{components_from_profiles, tilt_weight},
};
use pleochroma::{
    color::metrics::{
        AxisProfile, TILT_ANGLES_DEG, TiltWindow, tilt_window_means, tilt_window_means_within,
    },
    geometry::stone_metrics::SolidMetrics,
    optics::materials::GemMaterial,
};

// --- evaluate_objective ---

/// With no planes there is no stone: the tracer's stand-in figures (a poor,
/// unmeasured stone) are not offered as a measurement at either fidelity.
#[test]
fn a_stone_with_no_planes_has_no_objective_figures() {
    let material = GemMaterial::diamond();
    for fidelity in [ObjectiveFidelity::Fast, ObjectiveFidelity::Full] {
        assert_eq!(evaluate_objective(&[], &material, fidelity), None);
    }
}

// --- ObjectiveWeights::score ---

#[test]
fn score_is_the_normalized_weighted_sum_with_tilt_brilliance_flipped_to_a_loss() {
    let weights = ObjectiveWeights {
        windowing: 1.0,
        extinction: 1.0,
        tilt_brilliance: 1.0,
        yield_weight: 0.0,
        ..ObjectiveWeights::default()
    };
    let components = ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 20.0,
        tilt_brilliance_pct: 70.0, // loss = 30.0
    };
    let score = weights.score(&components);
    assert!((score - 20.0).abs() < 1e-4, "got {score}");
}

#[test]
fn score_falls_back_to_equal_weights_when_all_weights_are_non_positive() {
    let weights = ObjectiveWeights {
        windowing: 0.0,
        extinction: 0.0,
        tilt_brilliance: 0.0,
        yield_weight: 0.0,
        ..ObjectiveWeights::default()
    };
    let components = ObjectiveComponents {
        windowing_pct: 30.0,
        extinction_pct: 30.0,
        tilt_brilliance_pct: 70.0,
    };
    let score = weights.score(&components);
    assert!((score - 30.0).abs() < 1e-4, "got {score}");
}

#[test]
fn score_only_depends_on_weight_ratios_not_absolute_scale() {
    let components = ObjectiveComponents {
        windowing_pct: 12.0,
        extinction_pct: 8.0,
        tilt_brilliance_pct: 60.0,
    };
    let a = ObjectiveWeights {
        windowing: 1.0,
        extinction: 2.0,
        tilt_brilliance: 3.0,
        yield_weight: 0.0,
        ..ObjectiveWeights::default()
    };
    let b = ObjectiveWeights {
        windowing: 10.0,
        extinction: 20.0,
        tilt_brilliance: 30.0,
        yield_weight: 0.0,
        ..ObjectiveWeights::default()
    };
    assert!((a.score(&components) - b.score(&components)).abs() < 1e-4);
}

/// A negative or non-finite weight counts as zero, so the score cannot be rewarded for the
/// very component it is meant to penalise and stays inside the components' range.
#[test]
fn negative_and_non_finite_weights_count_as_zero() {
    let components = ObjectiveComponents {
        windowing_pct: 40.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 50.0, // loss = 50.0
    };
    let only_extinction = ObjectiveWeights {
        windowing: 0.0,
        extinction: 3.0,
        tilt_brilliance: 0.0,
        ..ObjectiveWeights::default()
    };
    for bad in [-1.0_f32, f32::NEG_INFINITY, f32::NAN, f32::INFINITY] {
        let weights = ObjectiveWeights {
            windowing: bad,
            ..only_extinction
        };
        let score = weights.score(&components);
        assert_eq!(
            score.to_bits(),
            only_extinction.score(&components).to_bits(),
            "windowing {bad}"
        );
        assert!(
            (0.0..=100.0).contains(&score),
            "windowing {bad} gave {score}"
        );
        let tone = ObjectiveWeights {
            tone_weight: bad,
            ..only_extinction
        };
        assert_eq!(
            tone.score_with_tone(&components, 20.0, 90.0).to_bits(),
            only_extinction
                .score_with_tone(&components, 20.0, 90.0)
                .to_bits(),
            "tone_weight {bad}"
        );
    }
}

/// Absurdly large finite weights are capped so five of them cannot overflow the
/// normalising sum: the score stays finite and inside the components' range, and equals the
/// score of the same weights at the cap's ratio.
#[test]
fn huge_finite_weights_do_not_overflow_the_score() {
    let components = ObjectiveComponents {
        windowing_pct: 40.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 50.0,
    };
    let huge = ObjectiveWeights {
        windowing: f32::MAX,
        extinction: f32::MAX,
        tilt_brilliance: f32::MAX,
        yield_weight: f32::MAX,
        tone_weight: f32::MAX,
        ..ObjectiveWeights::default()
    };
    let score = huge.score_with_tone(&components, 20.0, 90.0);
    assert!(score.is_finite(), "got {score}");
    assert!((0.0..=100.0).contains(&score), "got {score}");
    let equal = ObjectiveWeights {
        windowing: 1.0,
        extinction: 1.0,
        tilt_brilliance: 1.0,
        yield_weight: 1.0,
        tone_weight: 1.0,
        ..ObjectiveWeights::default()
    };
    assert!((score - equal.score_with_tone(&components, 20.0, 90.0)).abs() < 1e-3);
    assert!((huge.score(&components) - equal.score(&components)).abs() < 1e-3);
    let loss = huge.score_with_yield(&components, 20.0);
    assert!((loss - equal.score_with_yield(&components, 20.0)).abs() < 1e-3);
    // The full cap and half the cap must retain their 2:1 ratio.
    let weighted = ObjectiveWeights {
        windowing: f32::MAX,
        extinction: f32::MAX / 16.0,
        tilt_brilliance: 0.0,
        ..ObjectiveWeights::default()
    };
    assert!((weighted.score(&components) - 30.0).abs() < 1e-3);
}

/// A finished solid whose volume is not positive and finite is a NaN yield loss (which
/// every scoring path rejects), not the best value `0.0`; a solid that was not measured stays
/// at `0.0`.
#[test]
fn a_finished_solid_without_a_positive_volume_has_a_nan_yield_loss() {
    let solid = |volume: f64| SolidMetrics {
        volume,
        width_axis: 1.0,
        length_axis: 1.0,
        width_caliper: 1.0,
        length_caliper: 1.0,
        total_height: 1.0,
        crown_height: None,
        pavilion_depth: None,
        girdle_thickness: None,
        vertex_count: 8,
    };
    for volume in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let loss = yield_loss_pct_with_preform(Some(8.0), Some(&solid(volume)));
        assert!(loss.is_nan(), "volume {volume} gave {loss}");
    }
    let measured = yield_loss_pct_with_preform(Some(8.0), Some(&solid(2.0)));
    assert!(
        (0.0..=100.0).contains(&measured),
        "a real solid gives a real loss, got {measured}"
    );
    assert_eq!(
        yield_loss_pct_with_preform(Some(8.0), None).to_bits(),
        0.0_f32.to_bits(),
        "no measured solid is not a rejection here"
    );
}

// --- display_score ---

#[test]
fn display_score_flips_the_loss_to_a_zero_worst_hundred_best_scale() {
    assert!((display_score(0.0) - 100.0).abs() < 1e-6);
    assert!(display_score(100.0).abs() < 1e-6);
    assert!((display_score(37.5) - 62.5).abs() < 1e-6);
}

#[test]
fn display_score_clamps_a_penalised_or_negative_loss_into_range() {
    assert!(
        display_score(120.0).abs() < 1e-6,
        "a loss above 100 reads 0"
    );
    assert!(
        (display_score(-1.0) - 100.0).abs() < 1e-6,
        "a negative loss reads 100"
    );
}

#[test]
fn display_score_is_monotone_decreasing_and_keeps_nan() {
    let mut previous = f32::INFINITY;
    for loss in [0.0_f32, 10.0, 25.0, 60.0, 99.0, 100.0] {
        let shown = display_score(loss);
        assert!(shown <= previous, "loss {loss} must not read higher");
        previous = shown;
    }
    assert!(display_score(f32::NAN).is_nan());
}

// --- ObjectiveWeights::score_with_yield ---

/// With the default `yield_weight` (`0.0`), `score_with_yield` reproduces `score` bit for
/// bit whatever `yield_loss_pct` is: a zero-weight term must not perturb the result.
#[test]
fn score_with_yield_at_default_weight_matches_score_bit_for_bit() {
    let weights = ObjectiveWeights::default();
    let components = ObjectiveComponents {
        windowing_pct: 12.0,
        extinction_pct: 8.0,
        tilt_brilliance_pct: 60.0,
    };
    let plain = weights.score(&components);
    for yield_loss_pct in [0.0, 25.0, 100.0] {
        let with_yield = weights.score_with_yield(&components, yield_loss_pct);
        assert_eq!(
            plain.to_bits(),
            with_yield.to_bits(),
            "yield_loss_pct={yield_loss_pct} must not move the score at yield_weight=0.0"
        );
    }
}

/// A non-zero `yield_weight` must actually blend the yield term in: two
/// candidates with identical optical components but different yield loss must
/// score differently once `yield_weight > 0.0`, and the lower-yield-loss
/// candidate must score better (lower).
#[test]
fn score_with_yield_prefers_lower_yield_loss_at_positive_weight() {
    let weights = ObjectiveWeights {
        windowing: 1.0,
        extinction: 1.0,
        tilt_brilliance: 1.0,
        yield_weight: 1.0,
        ..ObjectiveWeights::default()
    };
    let components = ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 80.0,
    };
    let low_loss = weights.score_with_yield(&components, 10.0);
    let high_loss = weights.score_with_yield(&components, 90.0);
    assert!(
        low_loss < high_loss,
        "low_loss={low_loss} must score better than high_loss={high_loss}"
    );
}

// --- the tilt term ---

/// A measured axis whose curves are `brilliance`, `extinction` and `windowing` of the tilt in
/// degrees.
fn axis(
    brilliance: fn(f32) -> f32,
    extinction: fn(f32) -> f32,
    windowing: fn(f32) -> f32,
) -> AxisProfile {
    let curve = |of: fn(f32) -> f32| TILT_ANGLES_DEG.map(of);
    AxisProfile {
        brilliance: curve(brilliance),
        extinction: curve(extinction),
        windowing: curve(windowing),
        measured: true,
        extras: None,
    }
}

/// 100 from 60 degrees of tilt outward, 0 nearer face-up.
const fn outer_step(tilt: f32) -> f32 {
    if tilt.abs() >= 60.0 { 100.0 } else { 0.0 }
}

/// 100 within 30 degrees of face-up, 0 farther out.
const fn central_step(tilt: f32) -> f32 {
    if tilt.abs() <= 30.0 { 100.0 } else { 0.0 }
}

const fn constant_fifty(_: f32) -> f32 {
    50.0
}

#[track_caller]
fn within_a_hundredth(got: f32, expected: f32) {
    assert!(
        (got - expected).abs() < 0.01,
        "got {got}, expected {expected}"
    );
}

/// The tilt means weight a tilt by `cos^2`. By hand: the weights of `-90..=90` sum to
/// `181/2 + (sum of cos 2t)/2 = 90.5 - 0.5 = 90`; those of `|t| >= 60` to
/// `31 - sin 31 cos 30 / sin 1 = 5.442719`, so the outer step reads 6.047465 (its plain mean is
/// `62/181`, 34.25); those of `|t| <= 30` to 55.557281, so the central step reads 61.730312.
/// Fails on a plain mean, another power of the cosine, or one curve read into another figure.
#[test]
fn the_tilt_term_weights_by_cosine_squared() {
    let four = vec![axis(outer_step, central_step, constant_fifty); 4];
    let got = components_from_profiles(&four);
    within_a_hundredth(got.tilt_brilliance_pct, 6.047_465);
    within_a_hundredth(got.extinction_pct, 61.730_31);
    within_a_hundredth(got.windowing_pct, 50.0);
    // Each curve moves its own figure alone.
    let turned = components_from_profiles(&[axis(central_step, constant_fifty, outer_step)]);
    within_a_hundredth(turned.tilt_brilliance_pct, 61.730_31);
    within_a_hundredth(turned.extinction_pct, 50.0);
    within_a_hundredth(turned.windowing_pct, 6.047_465);
    // Control: the tilt window a user selects stays an arithmetic mean over its range.
    let window = TiltWindow {
        max_tilt_deg: 90,
        axes: four,
    };
    within_a_hundredth(tilt_window_means(&window).brilliance, 34.254_14);
    let near = tilt_window_means_within(&window, 30).expect("every axis is measured");
    within_a_hundredth(near.extinction, 100.0);
}

/// The weight is 1 face-up, 3/4 at 30 degrees, 1/4 at 60 and 0 edge-on, the same on both
/// sides, and one axis sums to 90.
#[test]
fn the_weights_of_one_axis_sum_to_ninety() {
    let sum: f64 = TILT_ANGLES_DEG.iter().map(|&tilt| tilt_weight(tilt)).sum();
    assert!((sum - 90.0).abs() < 1e-9, "{sum}");
    for (tilt, weight) in [(0.0, 1.0), (30.0, 0.75), (60.0, 0.25), (90.0, 0.0)] {
        for signed in [tilt, -tilt] {
            let got = tilt_weight(signed);
            assert!((got - weight).abs() < 1e-12, "{signed}: {got}");
        }
    }
}

/// An axis that was not measured adds no value and no weight: three measured axes of 40
/// and one unmeasured give 40, and no measured axis gives the zeros.
#[test]
fn an_unmeasured_profile_adds_no_weight() {
    const fn forty(_: f32) -> f32 {
        40.0
    }
    let mut unmeasured = axis(constant_fifty, constant_fifty, constant_fifty);
    unmeasured.measured = false;
    let measured = axis(forty, forty, forty);
    let got = components_from_profiles(&[
        measured.clone(),
        unmeasured.clone(),
        measured.clone(),
        measured,
    ]);
    for figure in [
        got.tilt_brilliance_pct,
        got.extinction_pct,
        got.windowing_pct,
    ] {
        within_a_hundredth(figure, 40.0);
    }
    let none = components_from_profiles(&[unmeasured]);
    for figure in [
        none.tilt_brilliance_pct,
        none.extinction_pct,
        none.windowing_pct,
    ] {
        assert_eq!(figure.to_bits(), 0.0_f32.to_bits());
    }
}
