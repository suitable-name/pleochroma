//! Every cell of a two-tier sweep against a rating of the same stone built here.

use super::*;
use pleochroma::color::metrics::evaluate_gem_optical_metrics_geom;

/// Fails when a cell is not the face-grid rating of the concave stone at its own pair of
/// angles, when the axes are swapped or when a column is missing.
#[test]
fn every_cell_is_a_face_grid_rating() {
    // The concave fixture: tier 3 is a crown tier at 32, tier 1 a pavilion tier at -42.
    let design = Design::concave_fixture();
    let plan = plan_sweep_2d(
        &design,
        3,
        &range(31.0, 33.0, 1.0),
        1,
        &range(41.0, 42.0, 1.0),
    )
    .expect("a grid");
    assert_eq!((plan.columns(), plan.rows()), (3, 2));
    let outcome = run(&design, &plan, 1);
    assert_eq!(outcome.cells.len(), 6);
    for row in 0..plan.rows() {
        for col in 0..plan.columns() {
            let cell = outcome.cell_at(col, row).expect("the cell finished");
            let figures = cell.metrics.expect("a measured cell");
            let mut at_pair = design.clone();
            at_pair.tiers[3].angle_deg = plan.angles_a[col];
            at_pair.tiers[1].angle_deg = plan.angles_b[row];
            let solved = at_pair.solve().expect("the pair solves");
            let planes = design_to_gpu_planes_from_solved(&at_pair, &solved);
            let tools = at_pair.tools_for_scoring(&at_pair.planes_from_solved(&solved));
            assert!(!tools.is_empty(), "the concave tools are there");
            let direct = evaluate_gem_optical_metrics_geom(
                StoneGeometry {
                    planes: &planes,
                    tools: &tools,
                },
                &GemMaterial::diamond(),
                0.0,
                std::f32::consts::FRAC_PI_2,
                canonical_environment(),
            );
            let shown = [
                figures.brilliance_pct,
                figures.windowing_pct,
                figures.extinction_pct,
            ];
            let rated = [
                direct.brilliance_pct,
                direct.windowing_pct,
                direct.extinction_pct,
            ];
            assert_eq!(
                shown.map(f32::to_bits),
                rated.map(f32::to_bits),
                "column {col}, row {row}"
            );
        }
    }
}
