//! The outline a scored stone carries: one measure per geometry, however often it is rated.

use super::{
    super::objective::{
        ObjectiveComponents, ObjectiveFidelity, canonical_environment, evaluate_objective_finished,
    },
    *,
};
use pleochroma::{
    color::metrics::evaluate_gem_optical_metrics_finished_core,
    geometry::stone_metrics::arrangement_walk_count, optics::materials::GemMaterial,
};

/// The cube `[-1, 1]^3` with the top face at `top`.
fn cube_to(top: f64) -> Vec<GpuFacetPlane> {
    let faces = [
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, top),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    to_gpu_planes(&faces)
}

/// The polished flat stone of `planes`, holding the outline the scorer measured for it.
fn held(planes: Vec<GpuFacetPlane>) -> ScoredStone {
    ScoredStone {
        outline: StoneOutline::measure(&planes),
        planes,
        tools: Vec::new(),
        finishes: Vec::new(),
    }
}

fn pose_bits(stone: FinishedStone<'_>, material: &GemMaterial, pose: u8) -> [u32; 3] {
    let figures = evaluate_gem_optical_metrics_finished_core(
        stone,
        material,
        0.3 * f32::from(pose),
        0.05f32.mul_add(-f32::from(pose), 1.5),
        canonical_environment(),
    );
    [
        figures.brilliance_pct.to_bits(),
        figures.windowing_pct.to_bits(),
        figures.extinction_pct.to_bits(),
    ]
}

fn score_bits(components: ObjectiveComponents) -> [u32; 3] {
    [
        components.windowing_pct.to_bits(),
        components.extinction_pct.to_bits(),
        components.tilt_brilliance_pct.to_bits(),
    ]
}

/// Fails when a rating of a scored stone measures it again, when a stone with another
/// top face is rated on the first stone's outline, or when carrying changes a figure.
///
/// The measure is counted by the vertex walks it makes: 20 poses and one objective score of
/// a held stone make none; each pose of a stone without an outline makes those of one measure.
#[test]
fn a_scored_stone_is_measured_once_per_geometry() {
    let material = GemMaterial::diamond();
    let first = held(cube_to(1.0));
    let mut rated = 0;
    for top in [1.0, 1.5] {
        let before = arrangement_walk_count();
        let stone = held(cube_to(top));
        let one_measure = arrangement_walk_count() - before;
        assert!(one_measure > 0);

        let before = arrangement_walk_count();
        let carried: Vec<[u32; 3]> = (0..20)
            .map(|pose| pose_bits(stone.finished(), &material, pose))
            .collect();
        let score =
            evaluate_objective_finished(stone.finished(), &material, ObjectiveFidelity::Fast);
        assert_eq!(arrangement_walk_count() - before, 0, "top {top}");

        let bare = FinishedStone::polished(stone.geometry());
        let before = arrangement_walk_count();
        let fresh: Vec<[u32; 3]> = (0..20)
            .map(|pose| pose_bits(bare, &material, pose))
            .collect();
        assert_eq!(arrangement_walk_count() - before, 20 * one_measure);
        assert_eq!(carried, fresh);
        let fresh_score = evaluate_objective_finished(bare, &material, ObjectiveFidelity::Fast);
        assert_eq!(score_bits(score), score_bits(fresh_score));
        // The first stone's outline is carried onto its own geometry only.
        let other = FinishedStone::polished(stone.geometry()).with_outline(&first.outline);
        assert_eq!(other.outline().is_some(), top < 1.25, "top {top}");
        rated += 1;
    }
    assert_eq!(rated, 2);
}
