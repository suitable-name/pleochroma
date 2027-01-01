//! The shifted grid against rays built here from the formula of the sampling.

use glam::DVec3;

use super::{
    super::{
        pose::{
            tests::{assert_same_bits, bits, prepare, tilted, walk},
            trace_anchored_ledger, trace_pose_ledger,
        },
        test_stones::designs,
    },
    *,
};
use crate::{
    color::metrics::view_cell_ray,
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Ray, camera::FACE_UP_PITCH},
    },
};

/// The coordinate of cell `k` of `grid` equal cells across `[-half, half]`: its center, which
/// with the shift lies half a cell further, `k + 1` cells from the start.
fn at(half: f32, grid: u16, k: u16, shifted: bool) -> f32 {
    let cell = 2.0 * half / f32::from(grid);
    let offset = if shifted { 1.0 } else { 0.5 };
    (f32::from(k) + offset).mul_add(cell, -half)
}

/// The ledger of the pose `pose` on the cells of the `center` view, one ray after the other,
/// every ray built here: along the pose's view direction, from twice the radius before the
/// cell's point `right x a + down x b` of the central pose.
fn reference(
    eval: &PreparedEval<'_>,
    center: PoseFrame,
    pose: PoseFrame,
    grid: u16,
    shifted: bool,
) -> Ledger {
    let half = silhouette_half_extent(eval.outline(), center);
    let radius = eval.outline().radius();
    let square = CellSquare {
        center,
        grid,
        half,
        half_cell_shift: shifted,
    };
    walk(eval, Ledger::new(square, pose, radius), |i, j| {
        let a = f64::from(at(half, grid, i, shifted));
        let b = f64::from(at(half, grid, j, shifted));
        let point = center.right * a + center.down * b + DVec3::ZERO;
        Some(Ray {
            origin: (point - pose.forward * (2.0 * f64::from(radius))).as_vec3(),
            dir: pose.forward.as_vec3(),
        })
    })
}

/// Fails when a cell center of the shifted grid is one of the grid, in either coordinate: no
/// shift, or a shift of one direction only.
///
/// Table-up at yaw 0 the rays start above their centers, so their `x` and `z` are the centers.
/// The two grids are half a cell apart, so no coordinate comes nearer than a quarter cell.
#[test]
fn the_shifted_grid_has_no_cell_center_in_common_with_the_grid() {
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let half = 1.212_f32;
    for grid in [1_u16, 24, 48] {
        let centers = |shifted| -> Vec<[f32; 2]> {
            (0..grid)
                .map(|k| {
                    let ray = view_cell_ray(frame, half, 2.0, grid, k, k, shifted)
                        .expect("a cell of the grid");
                    [ray.origin.x, ray.origin.z]
                })
                .collect()
        };
        let (plain, moved) = (centers(false), centers(true));
        let quarter = 0.5 * half / f32::from(grid);
        for axis in 0..2 {
            for a in &plain {
                for b in &moved {
                    assert!(
                        (a[axis] - b[axis]).abs() > quarter,
                        "grid {grid}, axis {axis}: {} and {}",
                        a[axis],
                        b[axis]
                    );
                }
            }
        }
    }
}

/// Fails when a production pose is traced on anything but the unshifted cells: a phase that
/// reaches `trace_pose`, or another cell function.
///
/// The expected rays are those of [`reference`], built from the formula.
#[test]
fn the_unshifted_trace_keeps_its_bits() {
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let eval = prepare(&planes, &material);
        for pitch in [FACE_UP_PITCH, tilted()] {
            let frame = PoseFrame::of(0.0, pitch);
            let expected = reference(&eval, frame, frame, 48, false);
            let traced = trace_pose_ledger(&eval, 0.0, pitch, 48, Some(4), false).expect("a solid");
            assert_same_bits(&traced, &expected, &format!("{name} at {pitch}"));
        }
    }
}

/// A12/01: fails when [`trace_pose_shifted`] traces other cells than the shifted ones, on some
/// worker or on all.
#[test]
fn a_shifted_pose_is_traced_on_the_shifted_cells() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    for grid in [24, 48] {
        for pitch in [FACE_UP_PITCH, tilted()] {
            let frame = PoseFrame::of(0.4, pitch);
            let expected = reference(&eval, frame, frame, grid, true);
            let unshifted = reference(&eval, frame, frame, grid, false);
            assert!(
                expected.leaves != unshifted.leaves,
                "the shift changes no leaf"
            );
            for threads in [1, 16] {
                let traced =
                    trace_pose_shifted(&eval, 0.4, pitch, grid, Some(threads)).expect("a solid");
                assert_same_bits(&traced, &expected, &format!("{grid} at {pitch}, {threads}"));
            }
        }
    }
}

/// Fails when the ray a kept ledger gives for a cell is not the ray its pose was traced
/// with: plain, tilted, anchored (the cells of one view, the rays of another) or on the grid
/// shifted by half a cell.
///
/// The expected ray is built here from the formula of the sampling, as in [`reference`].
#[test]
fn a_ledger_gives_back_the_ray_of_every_cell() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    let radius = eval.outline().radius();
    let step = 3.0_f32.to_radians();
    let turns = [
        PoseFrame::of(0.0, tilted() + step),
        PoseFrame::of(0.0, tilted() - step),
        PoseFrame::of(step, tilted()),
        PoseFrame::of(-step, tilted()),
    ];
    let check = |ledger: &Ledger, center: PoseFrame, pose: PoseFrame, shifted: bool| {
        let half = silhouette_half_extent(eval.outline(), center);
        let grid = ledger.grid;
        for j in 0..grid {
            for i in 0..grid {
                let a = f64::from(at(half, grid, i, shifted));
                let b = f64::from(at(half, grid, j, shifted));
                let point = center.right * a + center.down * b + DVec3::ZERO;
                let origin = (point - pose.forward * (2.0 * f64::from(radius))).as_vec3();
                let ray = ledger.cell_ray(i, j).expect("a cell of the grid");
                assert_eq!(
                    ray.origin.to_array().map(f32::to_bits),
                    origin.to_array().map(f32::to_bits),
                    "cell ({i}, {j})"
                );
                assert_eq!(
                    ray.dir.to_array().map(f32::to_bits),
                    pose.forward.as_vec3().to_array().map(f32::to_bits)
                );
            }
        }
        assert!(ledger.cell_ray(grid, 0).is_none());
    };
    for pitch in [FACE_UP_PITCH, tilted()] {
        let frame = PoseFrame::of(0.4, pitch);
        let plain = trace_pose_ledger(&eval, 0.4, pitch, 12, Some(2), false).expect("a solid");
        check(&plain, frame, frame, false);
    }
    let center = PoseFrame::of(0.0, tilted());
    let half = silhouette_half_extent(eval.outline(), center);
    let anchored =
        trace_anchored_ledger(&eval, center, turns[2], 12, half, Some(2), false).expect("a solid");
    check(&anchored, center, turns[2], false);
    let stack = trace_stack_shifted(&eval, center, &turns, 12, Some(2), false).expect("a solid");
    let poses = [center, turns[0], turns[1], turns[2], turns[3]];
    for (ledger, pose) in stack.iter().zip(poses) {
        check(ledger, center, pose, true);
    }
}

/// A12/02: fails when a pose of the shifted stack keeps the unshifted cells, takes the cells of
/// its own frame, or the poses are out of order; a shifted center with ordinary turns fails.
#[test]
fn every_pose_of_the_shifted_stack_has_the_shifted_cells() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    let center = PoseFrame::of(0.0, tilted());
    let step = 3.0_f32.to_radians();
    let turns = [
        PoseFrame::of(0.0, tilted() + step),
        PoseFrame::of(0.0, tilted() - step),
        PoseFrame::of(step, tilted()),
        PoseFrame::of(-step, tilted()),
    ];
    let stack = trace_stack_shifted(&eval, center, &turns, 24, Some(4), false).expect("a solid");
    let poses = [center, turns[0], turns[1], turns[2], turns[3]];
    assert_eq!(eval.pose_probe().requests(), poses);
    for (at, (ledger, pose)) in stack.iter().zip(poses).enumerate() {
        let expected = reference(&eval, center, pose, 24, true);
        assert_same_bits(ledger, &expected, &format!("pose {at}"));
        let ordinary = reference(&eval, center, pose, 24, false);
        assert!(bits(ledger) != bits(&ordinary), "pose {at} is not shifted");
    }
}
