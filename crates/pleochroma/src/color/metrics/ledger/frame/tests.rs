//! The outline of a stone, the frames of its poses and the rays of their cells.

use glam::Vec3;

use super::{super::test_stones::designs, *};
use crate::{
    color::metrics::{
        FinishedStone, camera_view_basis, evaluate_gem_optical_metrics_finished,
        pattern_grid_half_extent, prepared::PreparedEval,
    },
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{LightingPreset, intersect_stone},
    },
};

/// The box with the given half sides as outward-facing planes.
fn box_planes(hx: f32, hy: f32, hz: f32) -> Vec<GpuFacetPlane> {
    [
        (Vec3::X, hx),
        (Vec3::NEG_X, hx),
        (Vec3::Y, hy),
        (Vec3::NEG_Y, hy),
        (Vec3::Z, hz),
        (Vec3::NEG_Z, hz),
    ]
    .into_iter()
    .map(|(normal, half)| GpuFacetPlane::new(normal, -half))
    .collect()
}

/// The cube of half side `half`.
fn cube(half: f32) -> Vec<GpuFacetPlane> {
    box_planes(half, half, half)
}

/// The unshifted 48 x 48 square of `center`.
fn plain(center: PoseFrame, half: f32) -> CellSquare {
    CellSquare {
        center,
        grid: 48,
        half,
        half_cell_shift: false,
    }
}

fn table_up() -> PoseFrame {
    PoseFrame::of(0.0, FACE_UP_PITCH)
}

fn bits(v: DVec3) -> [u64; 3] {
    v.to_array().map(f64::to_bits)
}

/// The measures one preparation of `stone` makes.
fn measures_of_a_preparation(stone: FinishedStone<'_>) -> usize {
    let before = extent_measurements_on_this_thread();
    PreparedEval::new_finished(stone, &GemMaterial::diamond()).expect("a cube prepares");
    extent_measurements_on_this_thread() - before
}

/// Fails when the outline drops or doubles a vertex, or reads another half-width,
/// radius or grid reach off them.
///
/// The cube of half side 2 has the 8 corners (+-2, +-2, +-2), a half-width of 2, a radius of
/// sqrt(12) and a grid reach of 2 x 1.01.
#[test]
fn the_outline_holds_every_vertex_of_the_solid() {
    let outline = StoneOutline::measure(&cube(2.0));
    assert_eq!(outline.vertices.len(), 8);
    for signs in 0..8_u8 {
        let side = |bit: u8| if signs & bit == 0 { -2.0 } else { 2.0 };
        let corner = DVec3::new(side(1), side(2), side(4));
        assert!(
            outline.vertices.iter().any(|v| v.distance(corner) < 1.0e-9),
            "no vertex at {corner}"
        );
    }
    assert!((outline.half_width() - 2.0).abs() < 1.0e-6);
    assert!((outline.radius() - 12.0_f32.sqrt()).abs() < 1.0e-6);
    let reach = outline.grid_reach().expect("a cube measures");
    assert!((reach - 2.02).abs() < 1.0e-6, "{reach}");
    assert!(outline.has_solid());
}

/// Fails when planes that close no solid count as one, or when the fallback values of
/// the outline or of the pattern grid change.
///
/// An empty list, a cube without its bottom and a cube with a plane at no number close no
/// solid. A cube of half side 2e38 closes one, but its radius (3.5e38) is past the largest
/// `f32`: the outline cannot use it, and the pattern grid still reaches 1.01 half sides.
#[test]
fn a_solid_without_vertices_has_no_outline() {
    let mut open = cube(1.0);
    open.remove(3);
    let mut broken = cube(1.0);
    broken[0].d = f32::NAN;
    for planes in [Vec::new(), open, broken] {
        let outline = StoneOutline::measure(&planes);
        assert!(!outline.has_solid());
        assert_eq!(outline.half_width().to_bits(), 1.0_f32.to_bits());
        assert_eq!(outline.radius().to_bits(), 0.0_f32.to_bits());
        assert_eq!(outline.grid_reach(), None);
        assert_eq!(pattern_grid_half_extent(&planes), None);
    }

    let huge = cube(2.0e38);
    let outline = StoneOutline::measure(&huge);
    assert!(!outline.has_solid());
    assert_eq!(outline.half_width().to_bits(), 1.0_f32.to_bits());
    assert_eq!(outline.radius().to_bits(), 0.0_f32.to_bits());
    let reach = pattern_grid_half_extent(&huge).expect("the reach is finite");
    assert!((reach / 2.02e38 - 1.0).abs() < 1.0e-6, "{reach}");
}

/// Fails when an outline of a stone with one plane moved (same plane count) is carried,
/// or the outline of the stone itself is not.
#[test]
fn an_outline_of_other_planes_is_not_carried() {
    let own = cube(1.0);
    let mut moved = cube(1.0);
    moved[2].d = -1.5;
    let outline = StoneOutline::measure(&own);
    assert!(outline.matches(&own));
    assert!(!outline.matches(&moved));
    assert_ne!(StoneOutline::measure(&moved), outline);

    let carried = FinishedStone::polished(StoneGeometry::planes_only(&own));
    let carried = carried.with_outline(&outline);
    assert!(carried.outline().is_some());
    assert_eq!(measures_of_a_preparation(carried), 0);

    let stale = FinishedStone::polished(StoneGeometry::planes_only(&moved));
    let stale = stale.with_outline(&outline);
    assert!(stale.outline().is_none());
    assert_eq!(measures_of_a_preparation(stale), 1);
}

/// Fails when a rating measures a stone that carries its outline, when a stone without
/// one is measured other than once per rating, or when carrying changes a figure.
///
/// 20 table-up and tilted poses of one cube.
#[test]
fn a_candidate_is_measured_once() {
    let planes = cube(1.0);
    let material = GemMaterial::diamond();
    let bare = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let outline = StoneOutline::measure(&planes);
    let carried = bare.with_outline(&outline);
    let rate = |stone: FinishedStone<'_>, pose: u8| {
        let figures = evaluate_gem_optical_metrics_finished(
            stone,
            &material,
            0.3 * f32::from(pose),
            0.05f32.mul_add(-f32::from(pose), 1.5),
            LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        );
        [
            figures.brilliance_pct.to_bits(),
            figures.windowing_pct.to_bits(),
            figures.extinction_pct.to_bits(),
        ]
    };

    let before = extent_measurements_on_this_thread();
    let held: Vec<[u32; 3]> = (0..20).map(|pose| rate(carried, pose)).collect();
    assert_eq!(extent_measurements_on_this_thread() - before, 0);

    let before = extent_measurements_on_this_thread();
    let fresh: Vec<[u32; 3]> = (0..20).map(|pose| rate(bare, pose)).collect();
    assert_eq!(extent_measurements_on_this_thread() - before, 20);
    assert_eq!(held, fresh);
}

/// Fails when the square of the table-up view is not the pattern stack's, bit for bit.
#[test]
fn table_up_view_square_equals_the_pattern_square() {
    for (name, planes) in designs() {
        let half = silhouette_half_extent(&StoneOutline::measure(&planes), table_up());
        let pattern = pattern_grid_half_extent(&planes).expect("the design measures");
        assert_eq!(half.to_bits(), pattern.to_bits(), "{name}");
    }
}

/// Fails when the table-up frame misses the stone's axes by a bit, the yaw moves the
/// view direction, or a pitch beside the quarter turn is taken as one.
#[test]
fn the_table_up_frame_is_exact() {
    let exact = table_up();
    assert_eq!(bits(exact.forward), bits(DVec3::new(0.0, -1.0, 0.0)));
    assert_eq!(bits(exact.right), bits(DVec3::new(1.0, 0.0, 0.0)));
    assert_eq!(bits(exact.down), bits(DVec3::new(0.0, 0.0, 1.0)));

    let turned = PoseFrame::of(0.7, FACE_UP_PITCH);
    assert_eq!(bits(turned.forward), bits(exact.forward));
    assert_eq!(turned.right.y.to_bits(), 0.0_f64.to_bits());
    assert_eq!(turned.down.y.to_bits(), 0.0_f64.to_bits());

    let under = PoseFrame::of(0.0, -FACE_UP_PITCH);
    assert_eq!(bits(under.forward), bits(DVec3::new(0.0, 1.0, 0.0)));

    let beside = PoseFrame::of(0.0, f32::from_bits(FACE_UP_PITCH.to_bits() - 1));
    assert!(beside.forward.z < 0.0, "{}", beside.forward.z);
}

/// Fails when a component of a frame is -0.0.
#[test]
fn no_frame_holds_a_negative_zero() {
    use std::f32::consts::{FRAC_PI_2, PI};
    let yaws = [0.0, FRAC_PI_2, PI, -FRAC_PI_2];
    let poles = yaws
        .iter()
        .flat_map(|&yaw| [(yaw, FACE_UP_PITCH), (yaw, -FACE_UP_PITCH)]);
    let others = [(0.0, 0.0), (FRAC_PI_2, 0.0), (PI, 0.0), (0.0, 0.4)];
    let mut frames = 0;
    for (yaw, pitch) in poles.chain(others) {
        let frame = PoseFrame::of(yaw, pitch);
        for axis in [frame.right, frame.down, frame.forward] {
            for value in axis.to_array() {
                assert!(
                    value != 0.0 || value.is_sign_positive(),
                    "-0.0 at yaw {yaw}, pitch {pitch}"
                );
            }
        }
        frames += 1;
    }
    assert_eq!(frames, 12);
}

/// Fails when an axis of the frame of `(yaw, pitch)` is not the render camera's.
fn assert_the_cameras_axes(yaw: f32, pitch: f32) {
    let frame = PoseFrame::of(yaw, pitch);
    let (forward, right, up) = camera_view_basis(yaw, pitch);
    for (name, ours, cameras) in [
        ("forward", frame.forward, forward),
        ("right", frame.right, right),
        ("down", frame.down, -up),
    ] {
        assert!(ours.is_finite(), "{name} at {yaw}, {pitch}");
        assert!(
            ours.as_vec3().distance(cameras) < 1.0e-6,
            "{name} at yaw {yaw}, pitch {pitch}: {ours} against {cameras}"
        );
    }
}

/// Fails when `right` next to a pole or past it is not the camera's.
#[test]
fn the_frame_keeps_the_cameras_branch_at_the_pole() {
    for pitch in [
        FACE_UP_PITCH - 5.0e-5,
        FACE_UP_PITCH - 2.0e-4,
        FACE_UP_PITCH + 0.3,
    ] {
        for yaw in [0.0, 0.7, -2.1] {
            assert_the_cameras_axes(yaw, pitch);
        }
    }
}

/// Fails when a way the pose builders write table-up stops being the quarter turn.
#[test]
fn ninety_degrees_in_radians_is_the_face_up_pitch() {
    assert_eq!(90.0_f32.to_radians().to_bits(), FACE_UP_PITCH.to_bits());
    let tilt = 0.0_f32;
    assert_eq!(
        (90.0 - tilt).to_radians().to_bits(),
        FACE_UP_PITCH.to_bits()
    );
}

/// Fails when the frame and the render camera disagree at any pose.
#[test]
fn the_frame_is_the_cameras() {
    for (yaw, pitch) in [
        (0.0, 0.0),
        (0.6, 0.45),
        (1.1, 0.9),
        (-0.8, -0.3),
        (3.0, 1.2),
        (4.5, 0.2),
        (0.3, 1.5),
        (2.0, -1.4),
        (-2.5, 0.7),
        (5.9, -0.05),
        (0.0, FACE_UP_PITCH),
    ] {
        assert_the_cameras_axes(yaw, pitch);
    }
}

/// Fails when a cell point of the table-up view is not the pattern stack's, bit for bit,
/// or columns and rows are exchanged.
#[test]
fn the_cell_centers_are_the_pattern_stacks() {
    for (name, planes) in designs() {
        let half = silhouette_half_extent(&StoneOutline::measure(&planes), table_up());
        for j in 0..48_u16 {
            for i in 0..48_u16 {
                let point = cell_point(plain(table_up(), half), i, j).expect("a cell of the grid");
                let (a, b) = pattern_cell_point(half, 48, false, usize::from(j), usize::from(i));
                let expected = DVec3::new(f64::from(a), 0.0, f64::from(b));
                assert_eq!(bits(point), bits(expected), "{name}, cell ({i}, {j})");
            }
        }
    }
}

/// An oval of 1.2 by 1.0 half axes as a prism of 16 walls that touch the ellipse.
fn oval() -> Vec<GpuFacetPlane> {
    let mut planes: Vec<GpuFacetPlane> = (0..16_u8)
        .map(|k| {
            let angle = f32::from(k) * std::f32::consts::TAU / 16.0;
            let normal = Vec3::new(angle.cos() / 1.2, 0.0, angle.sin());
            GpuFacetPlane::new(normal.normalize(), -1.0 / normal.length())
        })
        .collect();
    planes.push(GpuFacetPlane::new(Vec3::Y, -0.5));
    planes.push(GpuFacetPlane::new(Vec3::NEG_Y, -0.5));
    planes
}

/// Fails when the square is sized by the short axis of an oval, so its ends are not
/// sampled.
///
/// The half square is 1.01 x 1.2; the outermost occupied columns lie past the short half
/// width of 1.
#[test]
fn an_oval_is_sampled_to_its_ends() {
    let planes = oval();
    let outline = StoneOutline::measure(&planes);
    let half = silhouette_half_extent(&outline, table_up());
    assert!((half - 1.212).abs() < 1.0e-4, "{half}");
    let columns: Vec<u16> = (0..48)
        .filter(|&i| {
            (0..48).any(|j| {
                let ray = view_cell_ray(table_up(), half, outline.radius(), 48, i, j, false)
                    .expect("a cell of the grid");
                intersect_stone(ray, StoneGeometry::planes_only(&planes)).is_some()
            })
        })
        .collect();
    for &column in [columns.first(), columns.last()].into_iter().flatten() {
        let (a, _) = pattern_cell_point(half, 48, false, 0, usize::from(column));
        assert!(a.abs() > 1.0, "column {column} at {a}");
    }
    assert!(columns.len() > 40, "{}", columns.len());
}

/// Fails when the square of a side view does not reach over the stone's height.
///
/// A box 1 wide and 4 high seen from the side: the half square is 1.01 x 2.
#[test]
fn a_side_view_covers_the_profile() {
    let outline = StoneOutline::measure(&box_planes(0.5, 2.0, 0.5));
    let half = silhouette_half_extent(&outline, PoseFrame::of(0.0, 0.0));
    assert!((half - 2.02).abs() < 1.0e-5, "{half}");
    let from_above = silhouette_half_extent(&outline, table_up());
    assert!((from_above - 0.505).abs() < 1.0e-5, "{from_above}");
}

/// Fails when the anchored cells are not on the plane across the central line of sight,
/// or the ray of a turned pose misses its cell's point.
#[test]
fn the_anchored_cells_of_a_tilted_stack_lie_across_its_central_line_of_sight() {
    let outline = StoneOutline::measure(&StandardGemCuts::standard_round_brilliant());
    let pitch = FACE_UP_PITCH - 40.0_f32.to_radians();
    let center = PoseFrame::of(0.4, pitch);
    let turned = PoseFrame::of(0.4, pitch + 3.0_f32.to_radians());
    let radius = outline.radius();
    let half = silhouette_half_extent(&outline, center);
    let back = 2.0 * radius;
    for j in 0..48 {
        for i in 0..48 {
            let square = plain(center, half);
            let central = anchored_cell_ray(square, radius, i, j, center.forward).expect("a cell");
            let point = central.origin + central.dir * back;
            let off_plane = point.as_dvec3().dot(-center.forward);
            assert!(off_plane.abs() < 1.0e-6, "cell ({i}, {j}): {off_plane}");
            let ray = anchored_cell_ray(square, radius, i, j, turned.forward).expect("a cell");
            let miss = (point - ray.origin).cross(ray.dir).length();
            assert!(miss < 1.0e-5, "cell ({i}, {j}): {miss}");
        }
    }
}

/// Fails when the anchored ray of the central pose is not the view ray, bit for bit.
#[test]
fn the_anchored_ray_of_the_central_pose_is_the_view_ray() {
    for (name, planes) in designs() {
        let outline = StoneOutline::measure(&planes);
        let radius = outline.radius();
        for center in [
            table_up(),
            PoseFrame::of(0.0, FACE_UP_PITCH - 40.0_f32.to_radians()),
        ] {
            let half = silhouette_half_extent(&outline, center);
            for j in 0..48 {
                for i in 0..48 {
                    let view =
                        view_cell_ray(center, half, radius, 48, i, j, false).expect("a cell");
                    let square = plain(center, half);
                    let anchored =
                        anchored_cell_ray(square, radius, i, j, center.forward).expect("a cell");
                    let ray_bits =
                        |ray: Ray| [ray.origin, ray.dir].map(|v| v.to_array().map(f32::to_bits));
                    assert_eq!(ray_bits(view), ray_bits(anchored), "{name} ({i}, {j})");
                }
            }
        }
    }
}

/// Fails when a ray starts inside a stone that is long along the line of sight.
///
/// A baguette of 4 by 1 seen end-on: the start is twice the radius sqrt(4.5) before the
/// plane through the origin.
#[test]
fn a_ray_starts_outside_a_long_stone() {
    let planes = box_planes(2.0, 0.5, 0.5);
    let outline = StoneOutline::measure(&planes);
    let radius = outline.radius();
    let end_on = PoseFrame::of(std::f32::consts::FRAC_PI_2, 0.0);
    assert!(end_on.forward.x < -0.999);
    let half = silhouette_half_extent(&outline, end_on);
    let mut hits = 0;
    for j in 0..48 {
        for i in 0..48 {
            let ray = view_cell_ray(end_on, half, radius, 48, i, j, false).expect("a cell");
            assert!(ray.origin.length() > radius, "cell ({i}, {j})");
            if let Some(hit) = intersect_stone(ray, StoneGeometry::planes_only(&planes)) {
                assert!(hit.normal.dot(ray.dir) < 0.0, "cell ({i}, {j}) from inside");
                hits += 1;
            }
        }
    }
    assert!(hits > 2000, "{hits}");
}

/// The `f32` unit vector along `(1, 1, 0)`, whose `f32` self-dot is 0.99999994 (not 1).
fn diagonal() -> Vec3 {
    Vec3::new(1.0, 1.0, 0.0).normalize()
}

/// Fails when a rating depends on what its thread rated before it.
///
/// A cube, a cube twice as large, the first cube again: the two ratings of the first are the
/// same bit for bit, and the second stone measures twice the half-width.
#[test]
fn what_a_thread_scored_before_changes_no_figure() {
    let small = cube(1.0);
    let large = cube(2.0);
    let material = GemMaterial::diamond();
    let rate = |planes: &[GpuFacetPlane]| {
        let figures = evaluate_gem_optical_metrics_finished(
            FinishedStone::polished(StoneGeometry::planes_only(planes)),
            &material,
            0.6,
            0.45,
            LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        );
        [
            figures.brilliance_pct.to_bits(),
            figures.fire_index.to_bits(),
            figures.scintillation_pct.to_bits(),
            figures.windowing_pct.to_bits(),
            figures.extinction_pct.to_bits(),
        ]
    };
    let first = rate(&small);
    let _other = rate(&large);
    assert_eq!(rate(&small), first);
    assert_eq!(
        StoneOutline::measure(&large).half_width().to_bits(),
        (StoneOutline::measure(&small).half_width() * 2.0).to_bits()
    );
}

/// Two `f32` copies of one direction are exactly 0 degrees apart; near and opposite pairs
/// agree with an independent `f64` half-angle reference.
#[test]
fn the_separation_of_equal_directions_is_exactly_zero_and_near_pairs_are_exact() {
    let a = diagonal();
    assert_eq!(separation_deg(a, a), 0.0);
    // An `acos` of the `f32` dot product would read about 0.0198 degrees here.
    let old = a.dot(a).clamp(-1.0, 1.0).acos().to_degrees();
    assert!(
        old > 0.01,
        "premise: the f32 dot product rounds below one ({old})"
    );
    assert_eq!(separation_deg(Vec3::ZERO, a), 0.0);
    let diag = Vec3::new(0.5, 0.5, 0.5);
    let adjacent = Vec3::new(0.5, 0.5_f32.next_up(), 0.5);
    for (p, q) in [
        (diag, adjacent),
        (Vec3::X, Vec3::Y),
        (Vec3::X, Vec3::NEG_X),
        (a, -a),
    ] {
        let (up, uq) = (p.as_dvec3().normalize(), q.as_dvec3().normalize());
        let expected = (up - uq).length().atan2((up + uq).length()).to_degrees() * 2.0;
        let got = separation_deg(p, q);
        assert!(
            (got - expected).abs() <= 1e-12_f64.mul_add(expected.abs(), 1e-13),
            "{p} / {q}: {got} vs {expected}"
        );
    }
}
