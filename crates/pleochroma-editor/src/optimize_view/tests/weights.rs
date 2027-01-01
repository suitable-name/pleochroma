//! The Optimize weight form parser and the form number reader.

use crate::optimize_view::{
    MAX_YIELD_WEIGHT, parse_form_number, parse_optimize_weights, signed_tone,
};
use pleochroma_cut_core::{ObjectivePreset, ObjectiveWeights, ToneGoal};

#[test]
fn parse_optimize_weights_accepts_well_formed_input() {
    let weights = parse_optimize_weights("1.0", "2.5", "0", 0.0, 0.0, false).unwrap();
    assert_eq!(weights.windowing, 1.0);
    assert_eq!(weights.extinction, 2.5);
    assert_eq!(weights.tilt_brilliance, 0.0);
    assert_eq!(weights.yield_weight, 0.0);
}

#[test]
fn parse_optimize_weights_rejects_a_non_numeric_field() {
    let err = parse_optimize_weights("not-a-number", "1.0", "1.0", 0.0, 0.0, false).unwrap_err();
    assert!(err.contains("Windowing"));
}

#[test]
fn parse_optimize_weights_rejects_a_negative_weight() {
    // A negative weight is not merely out of range -- it would invert that
    // component's polarity -- so this is checked separately from finiteness.
    let err = parse_optimize_weights("1.0", "-0.5", "1.0", 0.0, 0.0, false).unwrap_err();
    assert!(err.contains("Extinction"));
}

#[test]
fn parse_optimize_weights_rejects_non_finite_values() {
    assert!(parse_optimize_weights("NaN", "1.0", "1.0", 0.0, 0.0, false).is_err());
    assert!(parse_optimize_weights("1.0", "inf", "1.0", 0.0, 0.0, false).is_err());
}

#[test]
fn a_weight_that_is_not_a_number_quotes_what_was_typed() {
    assert_eq!(
        parse_optimize_weights("lots", "1", "1", 0.0, 0.0, false).unwrap_err(),
        "Windowing weight 'lots' is not a number."
    );
    assert_eq!(
        parse_optimize_weights("1", "1", " ? ", 0.0, 0.0, false).unwrap_err(),
        "Tilt brilliance weight '?' is not a number."
    );
}

#[test]
fn an_out_of_range_yield_or_tone_is_refused() {
    for bad in [-1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            parse_optimize_weights("1", "1", "1", bad, 0.0, false).unwrap_err(),
            "Yield weight must be between 0 and 3.",
            "yield {bad}"
        );
    }
    for bad in [4.0, -3.5, f32::NAN, f32::INFINITY] {
        assert_eq!(
            parse_optimize_weights("1", "1", "1", 0.0, bad, false).unwrap_err(),
            "Tone must be a number between -3 and 3.",
            "tone {bad}"
        );
    }
}

#[test]
fn all_weights_at_zero_are_refused() {
    assert_eq!(
        parse_optimize_weights("0", "0", "0", 0.0, 0.0, false).unwrap_err(),
        "At least one weight must be above zero."
    );
    assert!(parse_optimize_weights("0", "0", "0", 0.0, 0.1, false).is_ok());
    assert!(parse_optimize_weights("0", "0", "0", 0.1, 0.0, false).is_ok());
}

#[test]
fn the_yield_weight_runs_to_its_constant_and_zero_needs_another_term() {
    let ones = |yield_weight| parse_optimize_weights("1", "1", "1", yield_weight, 0.0, false);
    assert_eq!(ones(3.0).map(|weights| weights.yield_weight), Ok(3.0));
    assert!(ones(0.0).is_ok());
    for bad in [3.0001, -0.1, f32::NAN, f32::INFINITY] {
        assert_eq!(
            ones(bad),
            Err("Yield weight must be between 0 and 3.".to_string()),
            "yield {bad}"
        );
    }

    let zeros = |yield_weight, tone, term| {
        parse_optimize_weights("0", "0", "0", yield_weight, tone, term)
    };
    assert_eq!(
        zeros(0.0, 0.0, false),
        Err("At least one weight must be above zero.".to_string())
    );
    let alone = zeros(0.0, 0.0, true).expect("a pattern term counts");
    assert_eq!(
        [
            alone.windowing,
            alone.extinction,
            alone.tilt_brilliance,
            alone.yield_weight,
            alone.tone_weight
        ],
        [0.0; 5]
    );
    assert!(zeros(0.1, 0.0, false).is_ok());
    assert!(zeros(0.0, -0.1, false).is_ok());

    assert_eq!(MAX_YIELD_WEIGHT, 3.0);
    for preset in ObjectivePreset::ALL {
        assert!(preset.weights().yield_weight <= MAX_YIELD_WEIGHT, "{preset:?}");
    }
}

/// A yield weight within `0..=3`, as the sliders produce it, passes through into
/// `ObjectiveWeights`; values outside that range are refused above.
#[test]
fn a_yield_weight_in_range_is_carried_through() {
    let weights = parse_optimize_weights("1.0", "1.0", "1.0", 0.4, 0.0, false).unwrap();
    assert_eq!(weights.yield_weight, 0.4);
    let weights = parse_optimize_weights("1.0", "1.0", "1.0", 1.0, 0.0, false).unwrap();
    assert_eq!(weights.yield_weight, 1.0);
}

#[test]
fn a_comma_in_an_optimize_weight_says_what_to_type() {
    for (window, extinction, tilt, label) in [
        (" 1,5 + 0.5 ", "1", "1", "Windowing"),
        ("1", "1,5 + 0.5", "1", "Extinction"),
        ("1", "1", "1,5 + 0.5", "Tilt brilliance"),
    ] {
        let message =
            parse_optimize_weights(window, extinction, tilt, 0.0, 0.0, false).unwrap_err();
        assert_eq!(
            message,
            format!("{label} weight '1,5 + 0.5' uses a comma as the decimal mark: type 1.5 + 0.5.")
        );
    }
    let weights = parse_optimize_weights("1,5", "1,5", "1,5", 0.0, 0.0, false).unwrap();
    assert_eq!(
        [
            weights.windowing,
            weights.extinction,
            weights.tilt_brilliance
        ],
        [1.5; 3]
    );
}

#[test]
fn parse_optimize_weights_accepts_arithmetic_in_a_weight_box() {
    let weights = parse_optimize_weights("1 + 1", "3 / 2", " 0 ", 0.5, 0.0, false).unwrap();
    assert_eq!(weights.windowing, 2.0);
    assert_eq!(weights.extinction, 1.5);
    assert_eq!(weights.tilt_brilliance, 0.0);
    assert_eq!(weights.yield_weight, 0.5);
}

#[test]
fn parse_optimize_weights_reads_a_plain_number_exactly_as_the_f32_parse_does() {
    // Weights feed the score directly, so a plain number must parse to the same bits as `f32`.
    let weights = parse_optimize_weights("0.1", "0.3", "1e0", 0.0, 0.0, false).unwrap();
    assert_eq!(
        weights.windowing.to_bits(),
        "0.1".parse::<f32>().unwrap().to_bits()
    );
    assert_eq!(
        weights.extinction.to_bits(),
        "0.3".parse::<f32>().unwrap().to_bits()
    );
    assert_eq!(weights.tilt_brilliance, 1.0);
}

#[test]
fn parse_optimize_weights_explains_a_calculation_it_cannot_do() {
    let err = parse_optimize_weights("1 +", "1.0", "1.0", 0.0, 0.0, false).unwrap_err();
    assert!(
        err.starts_with("Windowing weight '1 +' cannot be calculated"),
        "{err}"
    );
    let err = parse_optimize_weights("1.0", "1.0", "2 * -3", 0.0, 0.0, false).unwrap_err();
    assert!(err.contains("Tilt brilliance"), "{err}");
    assert!(err.contains("non-negative"), "{err}");
}

#[test]
fn the_tone_slider_is_signed_lighter_negative_deeper_positive() {
    let lighter = parse_optimize_weights("1", "1", "1", 0.0, -2.5, false).unwrap();
    assert_eq!(
        (lighter.tone_weight, lighter.tone_goal),
        (2.5, ToneGoal::Lighter)
    );
    let deeper = parse_optimize_weights("1", "1", "1", 0.0, 3.0, false).unwrap();
    assert_eq!(
        (deeper.tone_weight, deeper.tone_goal),
        (3.0, ToneGoal::Deeper)
    );
    let off = parse_optimize_weights("1", "1", "1", 0.0, 0.0, false).unwrap();
    assert_eq!(off.tone_weight, 0.0);
    assert!(parse_optimize_weights("1", "1", "1", 0.0, f32::NAN, false).is_err());
    assert!(parse_optimize_weights("1", "1", "1", 0.0, f32::INFINITY, false).is_err());
}

#[test]
fn signed_tone_is_the_inverse_of_the_slider() {
    for slider in [-3.0f32, -1.5, 0.0, 0.5, 3.0] {
        let weights = parse_optimize_weights("1", "1", "1", 0.0, slider, false).unwrap();
        assert_eq!(signed_tone(&weights), slider);
    }
    assert_eq!(signed_tone(&ObjectivePreset::LightenDark.weights()), -3.0);
    assert_eq!(signed_tone(&ObjectivePreset::IntensifyPale.weights()), 3.0);
    assert_eq!(signed_tone(&ObjectiveWeights::default()), 0.0);
}

#[test]
fn a_form_number_reads_arithmetic_and_refuses_text() {
    assert_eq!(parse_form_number("Tone", "-1 - 1"), Ok(-2.0));
    assert_eq!(
        parse_form_number("Tone", "nan").unwrap_err(),
        "Tone 'nan' is not a number."
    );
    assert_eq!(
        parse_form_number("Yield weight", "inf").unwrap_err(),
        "Yield weight 'inf' is not a number."
    );
    assert!(parse_form_number("Tone", "   ").is_err());
    assert_eq!(parse_form_number("Yield weight", " 0.25 "), Ok(0.25));
}
