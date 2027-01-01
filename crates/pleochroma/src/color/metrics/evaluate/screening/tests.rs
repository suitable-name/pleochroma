//! The screening entry points against the pose figures of the two grids.

use super::*;
use crate::{
    color::metrics::{
        canonical_environment,
        ledger::{Head, Sky},
        model::{FACE_GRID, STANDARD_HEAD_DEG},
    },
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::raytracer::camera::FACE_UP_PITCH,
};

/// The figures of the standard on a grid of `grid` cells, from the pose figures themselves.
fn on_grid(planes: &[crate::geometry::plane::GpuFacetPlane], grid: u16) -> String {
    let stone = FinishedStone::polished(StoneGeometry::planes_only(planes));
    let figures = super::super::evaluate_pose_figures(
        stone,
        &GemMaterial::diamond(),
        (0.0, FACE_UP_PITCH),
        grid,
        &Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
        MetricsWanted::CONSUMED_ONLY,
    );
    format!("{:?}", figures.into_display())
}

/// A screening figure is the figure of the screening grid. Fails when the screening entry
/// points trace the face-up grid, or the one with a tone gives other figures than the plain one.
#[test]
fn a_screening_figure_is_traced_on_the_screening_grid() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let environment = canonical_environment();
    let pose = (0.0, FACE_UP_PITCH);
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));

    let plain =
        evaluate_screening_metrics_finished(stone(), &material, pose.0, pose.1, environment);
    let (with_tone, tone) = evaluate_screening_metrics_with_tone_finished(
        stone(),
        &material,
        pose.0,
        pose.1,
        environment,
    );

    let coarse = on_grid(&planes, SCREEN_GRID);
    assert_ne!(
        coarse,
        on_grid(&planes, FACE_GRID),
        "premise: the grids differ"
    );
    assert_eq!(format!("{plain:?}"), coarse);
    assert_eq!(format!("{with_tone:?}"), coarse);
    assert!(tone.value.is_some());
}

/// The screening observations are the observations of the screening grid, the full set with
/// Fire and the core set without. Fails when either traces the face-up grid or asks for the
/// other set.
#[test]
fn a_screening_observation_is_traced_on_the_screening_grid() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let environment = canonical_environment();
    let pose = (0.0, FACE_UP_PITCH);
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let under_the_standard = |grid: u16, wanted: MetricsWanted| {
        let sky = Sky::standard();
        let head = Head::soft(STANDARD_HEAD_DEG);
        let figures =
            super::super::evaluate_pose_figures(stone(), &material, pose, grid, &sky, head, wanted);
        format!("{figures:?}")
    };

    let full = evaluate_screening_metrics_observed(stone(), &material, pose.0, pose.1, environment);
    let core =
        evaluate_screening_metrics_core_observed(stone(), &material, pose.0, pose.1, environment);

    assert_ne!(
        under_the_standard(SCREEN_GRID, MetricsWanted::ALL),
        under_the_standard(FACE_GRID, MetricsWanted::ALL),
        "premise: the grids differ"
    );
    assert_eq!(
        format!("{full:?}"),
        under_the_standard(SCREEN_GRID, MetricsWanted::ALL)
    );
    assert_eq!(
        format!("{core:?}"),
        under_the_standard(SCREEN_GRID, MetricsWanted::CONSUMED_ONLY)
    );
    assert!(full.fire_and_scintillation.value.is_some());
    assert!(core.fire_and_scintillation.value.is_none());
}
