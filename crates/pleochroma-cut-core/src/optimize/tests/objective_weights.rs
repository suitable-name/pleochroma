//! Tests for [`super::super::objective`]'s [`ObjectiveWeights::score`] and
//! [`ObjectiveWeights::score_with_yield`].

use super::super::{
    ObjectiveComponents, ObjectiveFidelity, ObjectiveWeights, display_score, evaluate_objective,
    evaluate_objective_under,
};
use pleochroma::optics::{materials::GemMaterial, raytracer::LightingPreset};

// --- evaluate_objective ---

/// With no planes there is no stone: the tracer's stand-in figures (a poor, unmeasured stone)
/// are not offered as a measurement at either fidelity.
#[test]
fn a_stone_with_no_planes_has_no_objective_figures() {
    let material = GemMaterial::diamond();
    for fidelity in [ObjectiveFidelity::Fast, ObjectiveFidelity::Full] {
        assert_eq!(evaluate_objective(&[], &material, fidelity), None);
        assert_eq!(
            evaluate_objective_under(&[], &material, fidelity, LightingPreset::Daylight),
            None
        );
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
