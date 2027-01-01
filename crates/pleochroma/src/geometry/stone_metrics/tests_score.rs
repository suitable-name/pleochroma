//! The comparison of measured metrics with printed figures: values, counts and reasons at
//! the limits, from dimensions chosen by hand.

use super::{ExternalProportions, SolidMetrics};
use crate::observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus};

const MEASURED: ObservationStatus = ObservationStatus::Measured;
const PARTIAL: ObservationStatus = ObservationStatus::Estimated(ObservationReason::PartialCoverage);
const SKIPPED_NON_FINITE: ObservationStatus =
    ObservationStatus::Estimated(ObservationReason::NonFinite);
const NON_FINITE: ObservationStatus = ObservationStatus::Failed(ObservationReason::NonFinite);

/// `Vol/W^3 = 3`, `L/W = 1.5`, `C/W = 0.25`, `P/W = 0.625`, `H/W = 1.25`.
const fn solid() -> SolidMetrics {
    SolidMetrics {
        volume: 24.0,
        width_axis: 2.0,
        length_axis: 3.0,
        width_caliper: 2.0,
        length_caliper: 3.0,
        total_height: 2.5,
        crown_height: Some(0.5),
        pavilion_depth: Some(1.25),
        girdle_thickness: Some(0.75),
        vertex_count: 8,
    }
}

/// Deviations from [`solid`]: 1/2, 1/4, 1/2, 1/4, 1/4.
const fn targets() -> ExternalProportions {
    ExternalProportions {
        vol_w3: Some(2.0),
        lw: Some(1.2),
        cw: Some(0.5),
        pw: Some(0.5),
        hw: Some(1.0),
    }
}

fn height_only(target: f64) -> ExternalProportions {
    ExternalProportions {
        hw: Some(target),
        ..ExternalProportions::default()
    }
}

#[track_caller]
fn assert_score(
    targets: &ExternalProportions,
    metrics: &SolidMetrics,
    value: f64,
    status: ObservationStatus,
    counts: (usize, usize),
) {
    let observed = targets.combined_deviation_observed(metrics);
    assert_eq!(
        observed.coverage,
        ObservationCoverage::new(status, counts.0, counts.1)
    );
    let got = observed.value.expect("a value");
    assert!(
        (got - value).abs() <= 1e-12 * value.abs().max(1.0),
        "{got} vs {value}"
    );
    assert_eq!(
        targets.combined_deviation(metrics).is_some(),
        status == MEASURED
    );
}

#[track_caller]
fn assert_no_score(
    targets: &ExternalProportions,
    metrics: &SolidMetrics,
    status: ObservationStatus,
    expected: usize,
) {
    let observed = targets.combined_deviation_observed(metrics);
    assert_eq!(
        observed,
        Observation {
            value: None,
            coverage: ObservationCoverage::new(status, 0, expected),
        }
    );
}

/// None, one and all five figures. Fails when the mean is taken over another count.
#[test]
fn the_mean_runs_over_the_supplied_figures() {
    assert_no_score(
        &ExternalProportions::default(),
        &solid(),
        ObservationStatus::Unavailable(ObservationReason::MissingReference),
        0,
    );
    assert_score(&height_only(1.0), &solid(), 0.25, MEASURED, (1, 1));
    assert_score(&targets(), &solid(), 0.35, MEASURED, (5, 5));
}

/// A missing crown or pavilion leaves the comparison partial and ineligible, also when
/// all other figures agree exactly. Fails when the sum is divided by the expected count.
#[test]
fn a_missing_measurement_leaves_a_partial_comparison() {
    let no_band = SolidMetrics {
        crown_height: None,
        pavilion_depth: None,
        ..solid()
    };
    assert_score(&targets(), &no_band, 1.0 / 3.0, PARTIAL, (3, 5));
    let exact = ExternalProportions {
        vol_w3: Some(3.0),
        lw: Some(1.5),
        cw: Some(0.25),
        pw: Some(0.625),
        hw: Some(1.25),
    };
    let no_crown = SolidMetrics {
        crown_height: None,
        ..solid()
    };
    assert_score(&exact, &no_crown, 0.0, PARTIAL, (4, 5));
    let band_only = ExternalProportions {
        cw: Some(0.5),
        pw: Some(0.5),
        ..ExternalProportions::default()
    };
    assert_no_score(
        &band_only,
        &no_band,
        ObservationStatus::Unavailable(ObservationReason::NoSamples),
        2,
    );
}

/// Unusable targets are skipped; nonfinite ones are told apart from nonpositive ones.
#[test]
fn unusable_targets_are_skipped_and_counted_as_expected() {
    for bad in [f64::NAN, f64::INFINITY] {
        let mixed = ExternalProportions {
            lw: Some(bad),
            ..targets()
        };
        assert_score(&mixed, &solid(), 0.375, SKIPPED_NON_FINITE, (4, 5));
    }
    let negative = ExternalProportions {
        lw: Some(-1.0),
        ..targets()
    };
    assert_score(&negative, &solid(), 0.375, PARTIAL, (4, 5));
    assert_no_score(&height_only(f64::NAN), &solid(), NON_FINITE, 1);
    assert_no_score(
        &height_only(0.0),
        &solid(),
        ObservationStatus::Unavailable(ObservationReason::NoSamples),
        1,
    );
}

/// The width limit is inclusive at `1e-9`, the target limit exclusive.
#[test]
fn width_and_target_limits_are_exact() {
    let limit = 1e-9_f64;
    let below = f64::from_bits(limit.to_bits() - 1);
    let above = f64::from_bits(limit.to_bits() + 1);
    let thin = |width_axis: f64| SolidMetrics {
        width_axis,
        total_height: 2e-9,
        ..solid()
    };
    assert_score(&height_only(2.0), &thin(limit), 0.0, MEASURED, (1, 1));
    for width in [below, 0.0, -2.0] {
        assert_no_score(
            &height_only(2.0),
            &thin(width),
            ObservationStatus::Unavailable(ObservationReason::NoGeometry),
            1,
        );
    }
    assert_no_score(
        &height_only(limit),
        &solid(),
        ObservationStatus::Unavailable(ObservationReason::NoSamples),
        1,
    );
    assert_score(
        &height_only(above),
        &solid(),
        (1.25 - above) / above,
        MEASURED,
        (1, 1),
    );
}

/// Nonfinite measurements and an overflowing sum never yield a measured score.
#[test]
fn nonfinite_measurements_and_overflow_are_reported() {
    for width_axis in [f64::NAN, f64::INFINITY] {
        let metrics = SolidMetrics {
            width_axis,
            ..solid()
        };
        assert_no_score(&targets(), &metrics, NON_FINITE, 5);
    }
    let no_volume = SolidMetrics {
        volume: f64::INFINITY,
        ..solid()
    };
    // The other deviations: 1/4, 1/2, 1/4, 1/4.
    assert_score(&targets(), &no_volume, 0.3125, SKIPPED_NON_FINITE, (4, 5));
    let volume_only = ExternalProportions {
        vol_w3: Some(2.0),
        ..ExternalProportions::default()
    };
    let nan_volume = SolidMetrics {
        volume: f64::NAN,
        ..solid()
    };
    assert_no_score(&volume_only, &nan_volume, NON_FINITE, 1);

    let huge = SolidMetrics {
        width_axis: 1.0,
        length_axis: 1e308,
        total_height: 1e308,
        ..solid()
    };
    assert_score(&height_only(1.0), &huge, 1e308, MEASURED, (1, 1));
    let two = ExternalProportions {
        lw: Some(1.0),
        hw: Some(1.0),
        ..ExternalProportions::default()
    };
    assert_no_score(&two, &huge, NON_FINITE, 2);
}
