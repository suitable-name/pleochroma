//! Determinism: the records and the fit are bitwise identical for 1, 4 and 16 threads, and run
//! to run.
//!
//! The scene exercises the parts that could reorder floating point work: a frosted skin with
//! polished windows (the microfacet random numbers), zones (the kernels), several views and
//! chunks, the multi-start fit, the held-out refits and the residual maps.

use std::{f64::consts::TAU, sync::atomic::AtomicBool};

use glam::DVec3;
use pleochroma_cut_core::rough_plan::colour_fit::{
    forward::{ForwardRecords, evaluate},
    solve::{ColourFit, fit_records},
    zones::{
        BoundaryPoints, OverlayOptions, RadialRole, SuggestOptions, SuggestView, fit_cylinder,
        fit_half_space, fit_prism, project_overlay, suggest_zones,
    },
};

use crate::synth::{
    ColourCase, NoiseSpec, POSITIONS, RoughKind, Setup, SetupSpec, photos_forward, quick_fit_config,
};

fn run(threads: usize) -> (ForwardRecords, Vec<Vec<[u32; 3]>>, ColourFit) {
    let setup = Setup::new(&SetupSpec {
        rough: RoughKind::PolishedWindows,
        colour: ColourCase::Bicolour,
        views: 3,
        grid_px: 8,
        samples: 32,
        threads,
        ..SetupSpec::default()
    });
    let records = setup.trace();
    let truth = &setup.truth;
    let alpha = |zone: usize, lambda: f64| truth.alpha(zone, lambda);
    // The predictions, as bit patterns, so that a NaN or a -0.0 cannot hide a difference.
    let predictions = evaluate(&records, &alpha)
        .iter()
        .map(|v| {
            v.rgb
                .iter()
                .map(|px| [px[0].to_bits(), px[1].to_bits(), px[2].to_bits()])
                .collect()
        })
        .collect();
    let photos = photos_forward(&records, &setup.truth, &NoiseSpec::RAW, 5);
    let fit = fit_records(
        &records,
        &photos,
        &quick_fit_config(threads),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("the fit runs");
    (records, predictions, fit)
}

/// A value as the text of its `Debug` form. A float prints with the digits that read back to the
/// same bits, and `-0.0` differs from `0.0`, so equal texts mean equal bits (a derived `==` would
/// call `-0.0` and `0.0` equal).
fn bits_of<T: std::fmt::Debug>(value: &T) -> String {
    format!("{value:?}")
}

/// The comparison is on bits: `bits_of` tells `-0.0` from `0.0` and a NaN from itself
/// being unequal, where a derived `==` would call `-0.0` and `0.0` equal.
#[test]
fn the_comparison_tells_a_negative_zero_from_a_zero() {
    let negative_zero = -std::hint::black_box(0.0_f64);
    assert!(
        negative_zero == 0.0,
        "the derived comparison hides the sign"
    );
    assert_ne!(bits_of(&-0.0_f64), bits_of(&0.0_f64));
    assert_ne!(bits_of(&[-0.0_f32, 1.0]), bits_of(&[0.0_f32, 1.0]));
    assert_eq!(bits_of(&f64::NAN), bits_of(&f64::NAN));
}

/// The quick thread-count check that runs by default: the path records and the
/// predictions (bit patterns compared with `==`) of a small scene do not change between 1 and 4
/// threads. The fit stays in the ignored test below.
#[test]
fn records_and_predictions_are_bitwise_identical_for_1_and_4_threads() {
    let trace = |threads: usize| {
        let setup = Setup::new(&SetupSpec {
            rough: RoughKind::PolishedWindows,
            colour: ColourCase::Bicolour,
            views: 3,
            grid_px: 8,
            samples: 16,
            threads,
            ..SetupSpec::default()
        });
        let records = setup.trace();
        let truth = &setup.truth;
        let alpha = |zone: usize, lambda: f64| truth.alpha(zone, lambda);
        let predictions: Vec<Vec<[u32; 3]>> = evaluate(&records, &alpha)
            .iter()
            .map(|v| {
                v.rgb
                    .iter()
                    .map(|px| [px[0].to_bits(), px[1].to_bits(), px[2].to_bits()])
                    .collect()
            })
            .collect();
        (bits_of(&records), predictions)
    };
    let (records, predictions) = trace(1);
    let (other_records, other_predictions) = trace(4);
    assert!(
        records == other_records,
        "the path records differ between 1 and 4 threads"
    );
    assert!(
        predictions == other_predictions,
        "the predictions differ between 1 and 4 threads"
    );
}

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn records_and_fit_are_bitwise_identical_for_1_4_and_16_threads_and_run_to_run() {
    let (records, predictions, fit) = run(1);
    let (records, fit) = (bits_of(&records), bits_of(&fit));
    for threads in [4, 16, 1] {
        let (other_records, other_predictions, other_fit) = run(threads);
        assert!(
            records == bits_of(&other_records),
            "the path records differ between 1 and {threads} threads"
        );
        assert_eq!(
            predictions, other_predictions,
            "the predictions differ between 1 and {threads} threads"
        );
        assert!(
            fit == bits_of(&other_fit),
            "the fit differs between 1 and {threads} threads"
        );
    }
}

/// The overlay (the boundaries traced on a scanned-like mesh) and the primitive fits are
/// single-threaded and use ordered maps: two runs give the same bits.
#[test]
fn the_overlay_and_the_primitive_fits_are_identical_run_to_run() {
    let once = || {
        let setup = Setup::new(&SetupSpec {
            rough: RoughKind::Irregular,
            colour: ColourCase::Banded,
            ..SetupSpec::default()
        });
        let zoned = setup
            .truth
            .geometry
            .clone()
            .expect("the banded truth has zones");
        let overlay = project_overlay(
            &zoned,
            &setup.scene(),
            &OverlayOptions {
                front_only: false,
                ..OverlayOptions::default()
            },
        );
        // Points without a random number generator: a slanted plane and a ring about Z, each
        // with a small fixed wobble.
        let plane: Vec<DVec3> = (0..40_u32)
            .map(|i| {
                let (x, y) = (f64::from(i % 8) - 3.5, f64::from(i / 8) - 2.0);
                let wobble = 0.002 * f64::from((i * 7) % 5);
                DVec3::new(x, y, 0.3f64.mul_add(x, -0.2 * y) + 1.0 + wobble)
            })
            .collect();
        let ring: Vec<DVec3> = (0..48_u32)
            .map(|i| {
                let angle = TAU * f64::from(i) / 48.0;
                let radius = 0.01f64.mul_add(f64::from((i * 13) % 9) - 4.0, 3.0);
                DVec3::new(
                    radius * angle.cos(),
                    radius * angle.sin(),
                    f64::from(i % 7) - 3.0,
                )
            })
            .collect();
        let plane = BoundaryPoints::from_points(plane);
        let ring = BoundaryPoints::from_points(ring);
        (
            bits_of(&overlay),
            bits_of(&fit_half_space(&plane, Some(DVec3::Z))),
            bits_of(&fit_cylinder(&ring, None, RadialRole::Core)),
            bits_of(&fit_prism(&ring, 6, Some(DVec3::Z), RadialRole::Core)),
        )
    };
    let first = once();
    assert!(
        first.0.contains("polylines: [OverlayPolyline"),
        "the overlay draws something"
    );
    assert!(
        first == once(),
        "the overlay or a primitive fit differs from run to run"
    );
}

/// The suggestion (segmentation, back-projection, primitive fits) is single-threaded and uses
/// ordered maps: two runs give the same bits.
#[test]
fn the_suggestion_is_identical_run_to_run() {
    let suggest = || {
        let setup = Setup::new(&SetupSpec {
            rough: RoughKind::Cube,
            colour: ColourCase::Bicolour,
            offset_mm: 0.0,
            positions: Some(vec![POSITIONS[0], (0.0, -80.0, 60.0), (0.0, 80.0, -60.0)]),
            grid_px: 10,
            samples: 64,
            ..SetupSpec::default()
        });
        let records = setup.trace();
        let truth = &setup.truth;
        let alpha = |zone: usize, lambda: f64| truth.alpha(zone, lambda);
        let views: Vec<SuggestView> = evaluate(&records, &alpha)
            .iter()
            .map(SuggestView::from_prediction)
            .collect();
        let options = SuggestOptions {
            k: Some(2),
            ..SuggestOptions::default()
        };
        let report = suggest_zones(&setup.scene(), &views, &options).expect("a report");
        bits_of(&report)
    };
    let first = suggest();
    assert!(
        first.contains("suggestions: [ZoneSuggestion"),
        "the run suggests something"
    );
    assert!(first == suggest(), "the suggestion differs from run to run");
}
