//! Tests of the behavior of a whole fit and of the stored report.

use super::*;

// ---------------------------------------------------------------------------------------------
// Behaviour
// ---------------------------------------------------------------------------------------------

#[test]
#[ignore = "slow color-fit test (over 60 s); run with --ignored"]
fn the_result_is_bitwise_the_same_for_any_thread_count() {
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.05, 0.1);
    let mut first: Option<super::super::ColourFit> = None;
    for (trace_threads, fit_threads) in [(1, 1), (4, 3)] {
        let scene = Scene::new(3, None, trace_threads);
        let records = scene.trace();
        let photos = synthesize(
            &records,
            &basis_alpha(&model, &truth),
            &[1.0, 0.9, 1.1],
            0.003,
            7,
        );
        let config = FitConfig {
            threads: fit_threads,
            ..quick_config()
        };
        let fit = run(&records, &photos, &config);
        match &first {
            None => first = Some(fit),
            Some(reference) => assert_eq!(
                reference, &fit,
                "{trace_threads}/{fit_threads} threads differ"
            ),
        }
    }
}

#[test]
fn a_raised_cancel_flag_stops_the_fit() {
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let cancel = AtomicBool::new(true);
    let result = fit_records(&records, &photos, &quick_config(), &cancel, &mut |_| {});
    assert_eq!(result.err(), Some(FitError::Cancelled));
}

#[test]
fn the_fitting_stage_reports_a_moving_fraction() {
    // The multi-start and the spread search both report, so the fraction of the fitting stage
    // moves while the model is being fitted and never goes back.
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let mut fractions: Vec<f32> = Vec::new();
    fit_records(
        &records,
        &photos,
        &quick_config(),
        &AtomicBool::new(false),
        &mut |p| {
            if p.stage == FitStage::Fitting {
                fractions.push(p.fraction);
            }
        },
    )
    .expect("the fit runs");
    assert!(fractions.len() >= 3, "{fractions:?}");
    assert!(
        fractions.windows(2).all(|w| w[0] <= w[1]),
        "the fraction went back: {fractions:?}"
    );
    assert!(
        fractions.iter().all(|f| (0.0..=1.0).contains(f)),
        "{fractions:?}"
    );
    assert!(
        fractions.last().is_some_and(|f| *f > 0.9),
        "the stage ends near 1: {fractions:?}"
    );
}

/// `iterations` is summed over the stages, not the count of the last L1 round.
#[test]
fn the_per_stage_iterations_add_up_to_the_total() {
    let fit = report_fit();
    let chosen = fit.chosen_fit();
    assert!(chosen.iterations_per_stage.len() >= 2);
    assert_eq!(
        chosen.iterations_per_stage.iter().sum::<usize>(),
        chosen.iterations
    );
}

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn zoning_is_suggested_for_a_bicolour_fitted_with_one_zone_and_not_for_a_uniform_stone() {
    let zoned_scene = Scene::new(4, Some(bicolour_geometry()), 2);
    let zoned_records = zoned_scene.trace();
    let plain_scene = Scene::new(4, None, 2);
    let plain_records = plain_scene.trace();
    let two = SmoothBasisModel::new(2);
    let mut truth = log_linear(0.01, 0.0);
    truth.extend(log_linear(0.25, 0.0));
    let bicolour_photos = synthesize(
        &zoned_records,
        &basis_alpha(&two, &truth),
        &[1.0; 4],
        0.002,
        11,
    );
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let one_zone_fit = run(&plain_records, &bicolour_photos, &config);
    assert!(
        one_zone_fit.suggest_zoning,
        "score {} rms {}",
        one_zone_fit.structured_score, one_zone_fit.residual_rms
    );

    let one = SmoothBasisModel::new(1);
    let uniform = log_linear(0.08, 0.1);
    let uniform_photos = synthesize(
        &plain_records,
        &basis_alpha(&one, &uniform),
        &[1.0; 4],
        0.002,
        12,
    );
    let uniform_fit = run(&plain_records, &uniform_photos, &config);
    assert!(
        !uniform_fit.suggest_zoning,
        "score {} rms {}",
        uniform_fit.structured_score, uniform_fit.residual_rms
    );
}

#[test]
fn a_view_without_a_photo_is_an_error() {
    let Small {
        records,
        mut photos,
        ..
    } = small_fixture(0.0);
    photos.pop();
    let result = fit_records(
        &records,
        &photos,
        &quick_config(),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert_eq!(result.err(), Some(FitError::MissingObservation(1)));
}

#[test]
fn an_unknown_host_is_an_error() {
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let config = FitConfig {
        host_id: Some("no such host".to_owned()),
        ..quick_config()
    };
    let result = fit_records(
        &records,
        &photos,
        &config,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(matches!(result.err(), Some(FitError::UnknownHost(_))));
}

/// A small fit of one zone from two views, for the tests of the report itself. The fit runs once
/// for all of them; each caller gets its own copy.
fn report_fit() -> super::super::ColourFit {
    static FIT: std::sync::OnceLock<super::super::ColourFit> = std::sync::OnceLock::new();
    FIT.get_or_init(|| {
        let Small {
            records, photos, ..
        } = small_fixture(0.0);
        let config = FitConfig {
            lovo: false,
            ..quick_config()
        };
        run(&records, &photos, &config)
    })
    .clone()
}

/// The predicted colors are computed over the face-up path the renderer gives a per-millimetre
/// absorption at the same stone width (9.905 mm at 7 mm), not over twice that.
#[test]
fn the_predictions_use_the_face_up_path_of_their_stone_width() {
    let fit = report_fit();
    assert_eq!(fit.version, FIT_VERSION);
    for (size_mm, width_mm) in [(7.0, 7.0_f32), (12.0, 12.0_f32)] {
        let prediction = fit
            .prediction(0, size_mm, Illuminant::D65)
            .expect("a prediction");
        let expected = face_up_swatch_path(AbsorptionUnit::PerMm, width_mm);
        assert!(
            (prediction.path_mm - expected).abs() < 1e-12,
            "a {size_mm} mm stone is predicted over {} mm, its face-up path is {expected} mm",
            prediction.path_mm
        );
    }
}

/// A report of version 1 holds colors over twice the face-up path of the width it names. Read
/// back, each prediction names the width its path belongs to, and nothing else changes.
#[test]
fn a_version_1_report_is_read_with_the_stone_widths_of_its_paths() {
    let mut old = report_fit();
    old.version = 1;
    for model in &mut old.fits {
        for prediction in &mut model.predictions {
            prediction.path_mm *= 2.0;
        }
    }
    let text = serde_json::to_string(&old).expect("serialises");
    let read = decode_fit(&text).expect("an older report is read");
    assert_eq!(read.version, FIT_VERSION);
    let pairs = old
        .chosen_fit()
        .predictions
        .iter()
        .zip(&read.chosen_fit().predictions);
    for (before, after) in pairs {
        assert!(
            2.0f64.mul_add(-before.size_mm, after.size_mm).abs() < 1e-9,
            "{} mm became {} mm",
            before.size_mm,
            after.size_mm
        );
        assert!((after.path_mm - before.path_mm).abs() < 1e-9);
        for (a, b) in after.lab.iter().zip(&before.lab) {
            assert!((a - b).abs() < 1e-9);
        }
    }
    assert!(read.prediction(0, 14.0, Illuminant::D65).is_some());
    assert!(read.prediction(0, 7.0, Illuminant::D65).is_none());
}

/// A report with the residual maps of a full fit (eight views of 384 working pixels) is stored
/// without them and read back. With the maps its text is larger than the reader accepts.
#[test]
fn a_report_with_full_size_residual_maps_is_stored_and_read_back() {
    const SIDE: usize = 384;
    let mut fit = report_fit();
    fit.residuals = (0..8)
        .map(|view| ResidualMap {
            view,
            width: SIDE,
            height: SIDE,
            whitened: (0..SIDE * SIDE)
                .map(|pixel| {
                    if pixel % 3 == 0 {
                        [0.0; 3]
                    } else {
                        [0.75, -1.25, 0.0625]
                    }
                })
                .collect(),
            valid: (0..SIDE * SIDE).map(|pixel| pixel % 3 != 0).collect(),
            moran: 0.1,
            rms: 1.0,
        })
        .collect();

    let text = encode_fit(&fit).expect("the report is stored");
    assert!(
        text.len() < 1024 * 1024,
        "the stored report of this small fit is {} bytes",
        text.len()
    );
    let back = decode_fit(&text).expect("the stored report is read back");
    assert!(back.residuals.is_empty(), "the maps are not stored");
    assert_eq!(fit.residuals.len(), 8, "the fit itself keeps its maps");
    assert_eq!(back.version, fit.version);
    assert_eq!(back.chosen_index, fit.chosen_index);
    assert_eq!(back.suggest_zoning, fit.suggest_zoning);
    assert_eq!(
        back.chosen_fit().predictions.len(),
        fit.chosen_fit().predictions.len()
    );
    assert!((back.residual_rms - fit.residual_rms).abs() <= 1e-12 * fit.residual_rms.max(1.0));

    // A report that is too large even without its maps is refused when it is stored, not when
    // it is read back.
    fit.warnings.push(FitWarning {
        kind: WarningKind::NotConverged,
        message: "x".repeat(MAX_TEXT_BYTES),
    });
    assert!(matches!(
        encode_fit(&fit),
        Err(CodecError::TooLarge(bytes)) if bytes > MAX_TEXT_BYTES
    ));
}

/// The JSON round trip of a whole fit is `assert_eq!(fit, back)`, not a comparison of the
/// version and two lengths.
#[test]
fn the_fit_round_trips_through_json() {
    let fit = report_fit();
    let json = serde_json::to_string(&fit).expect("serialises");
    let back: super::super::ColourFit = serde_json::from_str(&json).expect("deserialises");
    assert_eq!(fit, back);
    assert_eq!(back.validate(), Ok(()));
    assert_eq!(back.chosen_fit().zone_absorptions().len(), 1);
}

#[test]
fn a_report_that_does_not_hold_together_fails_validation() {
    let fit = report_fit();
    assert_eq!(fit.validate(), Ok(()));
    let failing: Vec<(&str, super::super::ColourFit)> = vec![
        ("no model", {
            let mut bad = fit.clone();
            bad.fits.clear();
            bad
        }),
        ("chosen index", {
            let mut bad = fit.clone();
            bad.chosen_index = bad.fits.len();
            bad
        }),
        ("score count", {
            let mut bad = fit.clone();
            bad.comparison.scores.pop();
            bad
        }),
        ("no zone", {
            let mut bad = fit.clone();
            bad.n_zones = 0;
            bad
        }),
        ("prediction zone", {
            let mut bad = fit.clone();
            bad.fits[0].predictions[0].zone = bad.n_zones;
            bad
        }),
        ("cost", {
            let mut bad = fit.clone();
            bad.fits[0].cost = f64::NAN;
            bad
        }),
        ("covariance", {
            let mut bad = fit.clone();
            bad.fits[0].covariance[0] = f64::INFINITY;
            bad
        }),
        ("lab", {
            let mut bad = fit.clone();
            bad.fits[0].predictions[0].lab[1] = f64::NAN;
            bad
        }),
    ];
    for (what, bad) in &failing {
        assert!(bad.validate().is_err(), "{what} passed");
    }
    // A stored report with an empty list of models is refused when it is read, not when the
    // first accessor indexes it.
    let mut stored: serde_json::Value = serde_json::to_value(&fit).expect("serialises");
    stored["fits"] = serde_json::json!([]);
    assert!(
        decode_fit(&stored.to_string()).is_err(),
        "the codec lets a report without models through"
    );
}
