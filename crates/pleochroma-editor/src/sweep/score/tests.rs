//! Tests of the one scoring path: the plane arrangement a row walks and the figures and
//! notes it reports next to the separate measurements.

use super::*;
use crate::{
    solve_policy::design_to_gpu_planes_from_solved,
    sweep::{
        score_design,
        test_support::{diamond, rbc},
    },
};
use pleochroma::{
    color::metrics::{
        canonical_environment, evaluate_gem_optical_metrics, evaluate_gem_optical_metrics_geom,
    },
    geometry::{StoneGeometry, stone_metrics::arrangement_walk_count},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability};
use std::f32::consts::FRAC_PI_2;

/// One scored row arranges the stone's planes once: the prepared stone's mesh and figures
/// feed the manufacturability check, which does not arrange the stone again.
#[test]
fn a_row_walks_the_plane_arrangement_once() {
    let design = rbc();
    let solved = design.solve().expect("the template solves");
    let before = arrangement_walk_count();
    let stone = PreparedStone::new(&design, &solved).expect("the stone closes");
    let warnings = stone.manufacturability(&design, &solved);
    let walks = arrangement_walk_count() - before;
    assert_eq!(
        walks, 1,
        "the flat stone is arranged once for its mesh, figures and checks"
    );
    assert!(
        warnings
            .iter()
            .all(|warning| !matches!(warning, ManufacturabilityWarning::GeometryIncomplete { .. })),
        "{warnings:?}"
    );
}

#[test]
fn the_row_figures_and_notes_equal_the_separate_measurements() {
    let material = diamond();
    let cancel = AtomicBool::new(false);
    let options = SweepOptions {
        tilt_average: false,
        workers: 1,
    };
    for design in [rbc(), Design::concave_fixture()] {
        let solved = design.solve().expect("the design solves");
        let planes = design.planes_from_solved(&solved);
        let warnings =
            check_manufacturability(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
        let problem_facets: usize = warnings
            .iter()
            .map(ManufacturabilityWarning::problem_facets)
            .sum();
        let measured = measure_solid(&planes).expect("the flat stone measures");
        let row = match score_design(&design, Some(&solved), &material, &options, &cancel) {
            Ok(ScoreOutcome::Scored(scored)) => scored.metrics,
            other => panic!("the design scores: {other:?}"),
        };
        assert_eq!(row.warning_count, problem_facets);
        assert_eq!(
            row.has_girdle,
            measured
                .girdle_thickness
                .is_some_and(|thickness| thickness > 0.0)
        );
        let gpu = design_to_gpu_planes_from_solved(&design, &solved);
        let gem = GemMaterial::diamond();
        let direct = if design.concave_tiers.is_empty() {
            evaluate_gem_optical_metrics(&gpu, &gem, 0.0, FRAC_PI_2, canonical_environment())
        } else {
            let tools = design.tools_for_scoring(&planes);
            evaluate_gem_optical_metrics_geom(
                StoneGeometry {
                    planes: &gpu,
                    tools: &tools,
                },
                &gem,
                0.0,
                FRAC_PI_2,
                canonical_environment(),
            )
        };
        assert!(direct.measured && direct.fire_and_scintillation_measured);
        assert_eq!(
            [
                row.brilliance_pct,
                row.windowing_pct,
                row.extinction_pct,
                row.fire_index,
                row.scintillation_pct,
            ]
            .map(f32::to_bits),
            [
                direct.brilliance_pct,
                direct.windowing_pct,
                direct.extinction_pct,
                direct.fire_index,
                direct.scintillation_pct,
            ]
            .map(f32::to_bits)
        );
        assert_eq!(row.aset, direct.aset);
    }
}
