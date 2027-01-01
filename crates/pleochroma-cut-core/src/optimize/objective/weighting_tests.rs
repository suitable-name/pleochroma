//! The weighted loss, worked out by hand: per-term means, the inverted tilt, the weight rules
//! and the displayed score.

use super::*;
use pleochroma::color::metrics::AxisProfile;

/// The components every hand calculation here uses: windowing 6, extinction 15, tilt
/// brilliance 60 (a tilt loss of 40).
const COMPONENTS: ObjectiveComponents = ObjectiveComponents {
    windowing_pct: 6.0,
    extinction_pct: 15.0,
    tilt_brilliance_pct: 60.0,
};

/// `(1*6 + 1*15 + 1*40) / 3`.
const EQUAL_LOSS: f32 = 61.0 / 3.0;

/// The yield loss and the tone loss of the hand calculations.
const YIELD_LOSS: f32 = 70.0;
const TONE_LOSS: f32 = 30.0;

/// The weights with windowing, extinction, tilt, yield and tone as given.
fn weights(w: [f32; 5]) -> ObjectiveWeights {
    ObjectiveWeights {
        windowing: w[0],
        extinction: w[1],
        tilt_brilliance: w[2],
        yield_weight: w[3],
        tone_weight: w[4],
        ..ObjectiveWeights::default()
    }
}

#[track_caller]
fn close(got: f32, expected: f32) {
    assert!(
        (got - expected).abs() < 1e-3,
        "got {got}, expected {expected}"
    );
}

/// A profile whose three curves are constant.
fn profile(brilliance: f32, extinction: f32, windowing: f32, measured: bool) -> AxisProfile {
    AxisProfile {
        brilliance: [brilliance; 181],
        extinction: [extinction; 181],
        windowing: [windowing; 181],
        measured,
        extras: None,
    }
}

/// Each figure is the mean over the measured profiles only, the tilts
/// weighted by the squared cosine. It fails when an unmeasured profile is averaged in, or when
/// a curve is read into another figure.
#[test]
fn the_components_are_the_means_of_the_measured_profiles_alone() {
    let mut ramp = profile(0.0, 10.0, 4.0, true);
    for (slot, value) in ramp.brilliance.iter_mut().zip(0_u16..) {
        *slot = f32::from(value);
    }
    // The ramp 0..=180 has the mean 90: the weights are symmetric about its middle.
    let second = profile(30.0, 20.0, 8.0, true);
    let unmeasured = profile(999.0, 999.0, 999.0, false);
    let got = components_from_profiles(&[ramp, unmeasured.clone(), second]);
    close(got.tilt_brilliance_pct, 60.0);
    close(got.extinction_pct, 15.0);
    close(got.windowing_pct, 6.0);

    let zero = ObjectiveComponents {
        windowing_pct: 0.0,
        extinction_pct: 0.0,
        tilt_brilliance_pct: 0.0,
    };
    assert_eq!(components_from_profiles(&[]), zero);
    assert_eq!(components_from_profiles(&[unmeasured]), zero);
}

/// The raw loss is the normalised weighted sum with the tilt term inverted
/// once. It fails on a missing division (which the displayed score would clip away) and on a
/// tilt that is not inverted, or inverted twice.
#[test]
fn the_raw_loss_is_the_normalised_sum_and_the_display_is_its_complement() {
    for (w, expected) in [
        ([1.0, 1.0, 1.0, 0.0, 0.0], EQUAL_LOSS),
        // (2*6 + 3*15 + 5*40) / 10.
        ([2.0, 3.0, 5.0, 0.0, 0.0], 25.7),
        ([1.0, 0.0, 0.0, 0.0, 0.0], 6.0),
        ([0.0, 1.0, 0.0, 0.0, 0.0], 15.0),
        ([0.0, 0.0, 1.0, 0.0, 0.0], 40.0),
    ] {
        let raw = weights(w).score(&COMPONENTS);
        close(raw, expected);
        close(display_score(raw), 100.0 - expected);
    }
    // (257 + 10*70) / 20.
    close(
        weights([2.0, 3.0, 5.0, 10.0, 0.0]).score_with_yield(&COMPONENTS, YIELD_LOSS),
        47.85,
    );
    // (957 + 20*30) / 40.
    close(
        weights([2.0, 3.0, 5.0, 10.0, 20.0]).score_with_tone(&COMPONENTS, YIELD_LOSS, TONE_LOSS),
        38.925,
    );
    // A penalised loss above 100 stays what it is; only the display stops at zero.
    assert_eq!(display_score(140.0).to_bits(), 0.0_f32.to_bits());
}

/// With no weight above zero a run with a pattern term is scored by that term alone; in every
/// other case the loss beside the pattern is the weighted one, bit for bit.
#[test]
fn with_no_weight_the_pattern_alone_is_the_loss() {
    let other = ObjectiveComponents {
        windowing_pct: 30.0,
        extinction_pct: 5.0,
        tilt_brilliance_pct: 40.0,
    };
    let at = 1e-6_f32;
    for components in [COMPONENTS, other] {
        for w in [
            [0.0; 5],
            [-1.0, f32::NAN, 0.0, 0.0, 0.0],
            [at, 0.0, 0.0, 0.0, 0.0],
        ] {
            let alone = weights(w).loss_beside_pattern(true, &components, YIELD_LOSS, TONE_LOSS);
            assert_eq!(alone.to_bits(), 0.0_f32.to_bits(), "{w:?}");
            let plain = weights(w).loss_beside_pattern(false, &components, YIELD_LOSS, TONE_LOSS);
            let full = weights(w).score_with_tone(&components, YIELD_LOSS, TONE_LOSS);
            assert_eq!(plain.to_bits(), full.to_bits(), "{w:?}");
        }
        for w in [
            [at.next_up(), 0.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 0.0, 2.0],
            [1.0, 1.0, 1.0, 0.0, 0.0],
        ] {
            let full = weights(w).score_with_tone(&components, YIELD_LOSS, TONE_LOSS);
            for has_pattern in [false, true] {
                let got = weights(w).loss_beside_pattern(
                    has_pattern,
                    &components,
                    YIELD_LOSS,
                    TONE_LOSS,
                );
                assert_eq!(got.to_bits(), full.to_bits(), "{w:?} {has_pattern}");
            }
        }
    }
    close(
        weights([0.0; 5]).loss_beside_pattern(false, &COMPONENTS, YIELD_LOSS, TONE_LOSS),
        EQUAL_LOSS,
    );
    close(
        weights([at.next_up(), 0.0, 0.0, 0.0, 0.0]).loss_beside_pattern(
            true,
            &COMPONENTS,
            YIELD_LOSS,
            TONE_LOSS,
        ),
        6.0,
    );
}

/// A negative or non-finite weight of any term reads as zero. It fails when
/// one of the five is left unsanitised.
#[test]
fn an_invalid_weight_of_any_term_counts_as_zero() {
    let base = [2.0, 3.0, 5.0, 10.0, 20.0];
    for term in 0..base.len() {
        let mut without = base;
        without[term] = 0.0;
        let expected = weights(without).score_with_tone(&COMPONENTS, YIELD_LOSS, TONE_LOSS);
        for bad in [-2.0_f32, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut with_bad = base;
            with_bad[term] = bad;
            let got = weights(with_bad).score_with_tone(&COMPONENTS, YIELD_LOSS, TONE_LOSS);
            assert_eq!(got.to_bits(), expected.to_bits(), "term {term}: {bad}");
        }
    }
}

/// The fallback to equal optical weights holds up to a sum of `1e-6`
/// inclusive, and no further. It fails when the boundary moves to either side.
#[test]
fn the_equal_weight_fallback_ends_just_above_one_millionth() {
    let at = 1e-6_f32;
    for (weight, expected) in [
        (at.next_down(), EQUAL_LOSS),
        (at, EQUAL_LOSS),
        (at.next_up(), 6.0),
    ] {
        close(
            weights([weight, 0.0, 0.0, 0.0, 0.0]).score(&COMPONENTS),
            expected,
        );
    }
    for (weight, expected) in [(at, EQUAL_LOSS), (at.next_up(), YIELD_LOSS)] {
        close(
            weights([0.0, 0.0, 0.0, weight, 0.0]).score_with_yield(&COMPONENTS, YIELD_LOSS),
            expected,
        );
    }
    for (weight, expected) in [(at, EQUAL_LOSS), (at.next_up(), TONE_LOSS)] {
        close(
            weights([0.0, 0.0, 0.0, 0.0, weight]).score_with_tone(
                &COMPONENTS,
                YIELD_LOSS,
                TONE_LOSS,
            ),
            expected,
        );
    }
}

/// Scaling every weight changes nothing, on both sides of the internal
/// rescaling of huge weights (`f32::MAX / 512`). It fails when the rescaling loses a term.
#[test]
fn scaling_every_weight_keeps_the_loss_across_the_large_value_range() {
    for scale in [
        1e-3_f32,
        1.0,
        f32::MAX / 16_384.0,
        f32::MAX / 2048.0,
        f32::MAX / 256.0,
    ] {
        let scaled = weights([2.0, 3.0, 5.0, 10.0, 20.0].map(|w| w * scale));
        close(scaled.score(&COMPONENTS), 25.7);
        close(scaled.score_with_yield(&COMPONENTS, YIELD_LOSS), 47.85);
        close(
            scaled.score_with_tone(&COMPONENTS, YIELD_LOSS, TONE_LOSS),
            38.925,
        );
    }
}
