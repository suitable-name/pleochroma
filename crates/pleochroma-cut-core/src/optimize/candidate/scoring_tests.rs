//! The yield and shape terms of a candidate's score, worked out by hand.

use super::*;
use crate::optimize::tests::fixtures::brilliant;

/// A solid with `volume` and the two heights the shape ratio reads.
fn solid(volume: f64, crown_height: Option<f64>, pavilion_depth: Option<f64>) -> SolidMetrics {
    SolidMetrics {
        volume,
        width_axis: 2.0,
        length_axis: 2.0,
        width_caliper: 2.0,
        length_caliper: 2.0,
        total_height: 2.0,
        crown_height,
        pavilion_depth,
        girdle_thickness: None,
        vertex_count: 8,
    }
}

/// 3 units out of a preform of 4 lose 25 percent; a missing input is no
/// loss figure (0), and an invalid finished volume is NaN with or without a preform. It fails
/// when an invalid volume reads as the free cut `0.0`.
#[test]
fn yield_loss_needs_both_volumes_and_never_reads_an_invalid_solid_as_free() {
    let finished = solid(3.0, None, None);
    let loss = |preform: Option<f64>, finished: Option<&SolidMetrics>| {
        yield_loss_pct_with_preform(preform, finished).to_bits()
    };
    assert_eq!(loss(Some(4.0), Some(&finished)), 25.0_f32.to_bits());
    for (preform, finished) in [
        (None, Some(&finished)),
        (Some(4.0), None),
        (None, None),
        (Some(0.0), Some(&finished)),
        (Some(f64::NAN), Some(&finished)),
    ] {
        assert_eq!(loss(preform, finished), 0.0_f32.to_bits(), "{preform:?}");
    }
    for volume in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let invalid = solid(volume, None, None);
        for preform in [Some(4.0), None] {
            let got = yield_loss_pct_with_preform(preform, Some(&invalid));
            assert!(got.is_nan(), "volume {volume}, preform {preform:?}: {got}");
        }
    }
}

/// A candidate whose finished volume is invalid has a non-finite score and
/// is refused, while the same candidate with its real volume is accepted. It fails when the
/// score is not checked for finiteness or the invalid volume maps to a zero loss.
#[test]
fn a_candidate_with_a_nonfinite_score_is_rejected() {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");
    let baseline =
        BaselineWarningCounts::count(&crate::manufacturability::check_manufacturability(
            &design,
            &solved,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ));
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let evaluate = |volume: Option<f64>, preform: Option<f64>| {
        let geometry = evaluated_geometry(&design, &solved, None).expect("the brilliant closes");
        let mut metrics = geometry.metrics.expect("the brilliant measures");
        if let Some(volume) = volume {
            metrics.volume = volume;
        }
        let certified = Certified {
            solved: solved.clone(),
            geometry: Some(CertifiedMesh {
                planes: geometry.planes,
                mesh: geometry.mesh,
                metrics,
                schedule: geometry.schedule,
            }),
        };
        evaluate_candidate_controlled(
            Cow::Borrowed(&design),
            Some(certified),
            &Scoring::for_test(
                &material,
                &weights,
                &baseline,
                LightingPreset::Daylight,
                None,
                None,
                preform,
            ),
        )
    };
    let preform = preform_volume(&design);
    assert!(preform.is_some());
    assert!(matches!(
        evaluate(None, preform),
        CandidateOutcome::Accepted { .. }
    ));
    for volume in [f64::NAN, f64::INFINITY, 0.0] {
        for preform in [preform, None] {
            assert!(
                matches!(evaluate(Some(volume), preform), CandidateOutcome::Rejected),
                "volume {volume}, preform {preform:?}"
            );
        }
    }
}

/// The target of the hand calculation: table 50 percent, crown over pavilion 0.5.
const fn target(weight: f32) -> ShapeTarget {
    ShapeTarget {
        table_percent: Some(50.0),
        crown_to_pavilion: Some(0.5),
        weight,
    }
}

/// Errors of 0.3 and 0.4 give the distance 0.5 and the penalty
/// `50 * weight`; a missing or unusable figure on either side drops its term only. It fails on
/// raw units or a dropped square.
#[test]
fn errors_of_three_and_four_tenths_cost_fifty_points_per_unit_of_weight() {
    // 65 against 50 is 0.3; 0.7 against 0.5 is 0.4.
    let (table, ratio) = (Some(65.0), Some(0.7));
    assert!((target(1.0).distance(table, ratio) - 0.5).abs() < 1e-12);
    for (weight, expected) in [(1.0, 50.0), (2.0, 100.0), (0.5, 25.0)] {
        let penalty = target(weight).penalty(table, ratio);
        assert!((penalty - expected).abs() < 1e-4, "{weight}: {penalty}");
    }
    assert!((target(1.0).distance(None, ratio) - 0.4).abs() < 1e-12);
    assert!((target(1.0).distance(table, None) - 0.3).abs() < 1e-12);
    for unusable in [
        None,
        Some(0.0),
        Some(-1.0),
        Some(f64::NAN),
        Some(f64::INFINITY),
    ] {
        let no_table = ShapeTarget {
            table_percent: unusable,
            ..target(1.0)
        };
        assert!(
            (no_table.distance(table, ratio) - 0.4).abs() < 1e-12,
            "target table {unusable:?}"
        );
        let no_ratio = ShapeTarget {
            crown_to_pavilion: unusable,
            ..target(1.0)
        };
        assert!(
            (no_ratio.distance(table, ratio) - 0.3).abs() < 1e-12,
            "target ratio {unusable:?}"
        );
    }
    assert!((target(1.0).distance(Some(f64::NAN), ratio) - 0.4).abs() < 1e-12);
}

/// A weight that is not positive and finite is no penalty, and a huge finite
/// one is never `NaN` on a stone on its target. It fails when `weight * 100` overflows before
/// it meets a zero drift.
#[test]
fn an_unusable_shape_weight_costs_nothing_and_a_huge_one_is_never_nan() {
    for weight in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let penalty = target(weight).penalty(Some(65.0), Some(0.7));
        assert_eq!(penalty.to_bits(), 0.0_f32.to_bits(), "{weight}");
    }
    let on_target = target(f32::MAX).penalty(Some(50.0), Some(0.5));
    assert_eq!(on_target.to_bits(), 0.0_f32.to_bits());
}

/// The ratio exists only for a known crown and a positive pavilion depth,
/// and no target, or no solid, costs nothing. It fails when a missing or zero depth divides.
#[test]
fn the_ratio_needs_a_known_crown_and_a_positive_depth() {
    let planes: Vec<(DVec3, f64)> = [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .map(|normal| (normal, 1.0))
    .to_vec();
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("the cube closes");
    };
    let ratio = |crown, depth| shape_figures(&solid(8.0, crown, depth), &mesh, &planes).1;
    assert_eq!(ratio(Some(1.0), Some(2.0)), Some(0.5));
    for (crown, depth) in [
        (Some(1.0), None),
        (Some(1.0), Some(0.0)),
        (Some(1.0), Some(-1.0)),
        (None, Some(2.0)),
    ] {
        assert_eq!(ratio(crown, depth), None, "{crown:?} over {depth:?}");
    }
    let metrics = solid(8.0, Some(1.0), Some(1.0));
    for penalty in [
        shape_penalty(None, Some(&metrics), &mesh, &planes),
        shape_penalty(Some(target(1.0)), None, &mesh, &planes),
    ] {
        assert_eq!(penalty.to_bits(), 0.0_f32.to_bits());
    }
    // The cube's table is its whole top face (100 percent, an error of 1.0 against 50) and
    // the ratio 1.0 (an error of 1.0 against 0.5): 100 * sqrt(2).
    let penalty = shape_penalty(Some(target(1.0)), Some(&metrics), &mesh, &planes);
    assert!((penalty - 141.421_36).abs() < 1e-3, "{penalty}");
}
