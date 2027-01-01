//! The shifted twin of the pose figures.

use glam::Vec3;

use super::{
    super::{evaluate_pose_figures, trace_pose_set},
    *,
};
use crate::{
    color::metrics::model::FACE_GRID,
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::raytracer::camera::FACE_UP_PITCH,
};

const FACE_UP: (f32, f32) = (0.0, FACE_UP_PITCH);

fn stone_of(planes: &[GpuFacetPlane]) -> FinishedStone<'_> {
    FinishedStone::polished(StoneGeometry::planes_only(planes))
}

/// A box 2 by 2 as seen from above and a half high.
fn square_box() -> Vec<GpuFacetPlane> {
    [
        (Vec3::X, 1.0),
        (Vec3::NEG_X, 1.0),
        (Vec3::Z, 1.0),
        (Vec3::NEG_Z, 1.0),
        (Vec3::Y, 0.25),
        (Vec3::NEG_Y, 0.25),
    ]
    .into_iter()
    .map(|(normal, offset)| GpuFacetPlane::new(normal, -offset))
    .collect()
}

/// C13/04: fails when the shifted trace keeps the cells of the grid, or the cells on the stone
/// in both traces are counted wrong.
///
/// The half side of the sampling square is 1.01, so a cell of a grid of 4 is 0.505 wide. The
/// centers are -0.7575, -0.2525, 0.2525 and 0.7575, all on the face that ends at 1: 16 cells.
/// Shifted by half a cell they are -0.505, 0, 0.505 and 1.01, and the last is off the stone in
/// each direction: 9 cells, each of which has a cell on the stone in the first grid too.
#[test]
fn the_cells_of_the_two_grids_are_counted() {
    let planes = square_box();
    let material = GemMaterial::diamond();
    let wanted = MetricsWanted::CONSUMED_ONLY;
    let plain = trace_pose_set(stone_of(&planes), &material, FACE_UP, 4, wanted);
    let shifted = trace_pose_set_shifted(stone_of(&planes), &material, FACE_UP, 4, wanted);
    assert_eq!(
        plain.cell_overlap(&shifted),
        Some(CellOverlap {
            first: 16,
            second: 9,
            common: 9
        })
    );
    let other_grid = trace_pose_set(stone_of(&planes), &material, FACE_UP, 8, wanted);
    assert_eq!(plain.cell_overlap(&other_grid), None);
    let refused = trace_pose_set(stone_of(&planes), &material, FACE_UP, 0, wanted);
    assert_eq!(plain.cell_overlap(&refused), None);
}

/// C13/04: fails when the shifted trace changes what an ordinary evaluation gives, when it is
/// the ordinary trace again, or when the rock of the set is not traced for it.
#[test]
fn a_shifted_trace_reads_other_cells_and_leaves_the_ordinary_figures() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let (sky, head) = (Sky::standard(), Head::soft(16.0));
    let all = MetricsWanted::ALL;
    let before = evaluate_pose_figures(
        stone_of(&planes),
        &material,
        FACE_UP,
        FACE_GRID,
        &sky,
        head,
        all,
    );
    let shifted = trace_pose_set_shifted(stone_of(&planes), &material, FACE_UP, FACE_GRID, all);
    let shifted = sum_pose_figures(&shifted, &sky, head);
    let after = evaluate_pose_figures(
        stone_of(&planes),
        &material,
        FACE_UP,
        FACE_GRID,
        &sky,
        head,
        all,
    );
    assert_eq!(before, after);
    let value = |observed: ObservedOpticalMetrics| observed.d_line.value.expect("figures");
    assert_ne!(value(before), value(shifted));
    assert!(shifted.fire_and_scintillation.value.is_some());
}

/// Fails when the list evaluation answers in another order than its poses, or sums other
/// traces than the single ones.
#[test]
fn a_list_of_poses_is_each_pose_on_its_own() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let (sky, head) = (Sky::even_dome(), Head::hard(10.0));
    let poses = [FACE_UP, (0.0, 1.2), (std::f32::consts::PI, 0.9)];
    let wanted = MetricsWanted::CONSUMED_ONLY;
    for shifted in [false, true] {
        let listed = evaluate_pose_list(
            stone_of(&planes),
            &material,
            &poses,
            24,
            shifted,
            (&sky, head),
        );
        assert_eq!(listed.len(), poses.len());
        for (&pose, observed) in poses.iter().zip(&listed) {
            let trace = if shifted {
                trace_pose_set_shifted(stone_of(&planes), &material, pose, 24, wanted)
            } else {
                trace_pose_set(stone_of(&planes), &material, pose, 24, wanted)
            };
            assert_eq!(*observed, sum_pose_figures(&trace, &sky, head));
        }
        assert_ne!(listed[0], listed[1]);
    }
}
