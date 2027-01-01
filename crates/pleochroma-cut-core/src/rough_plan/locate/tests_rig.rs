//! Tests of the mesh-to-rig alignment and of the beam-splitter-cube calibration, on synthetic
//! photos (projected points and lines with noise, no rendering).
//!
//! Tolerances from the geometry. At 150 mm with a 4000 px focal length one pixel is 0.0375 mm at
//! the stone, and a rotation of 0.1 degree moves the image by 7 px. A camera shifted sideways by
//! `t` and turned by `t / D` looks the same, so the fit can only pin a camera's position to the
//! prior's width (here 0.5 mm) while its rotation is good to about `0.5 / 150 = 0.2` degrees at
//! the very worst and normally to a few hundredths of a degree.

use glam::{DQuat, DVec2, DVec3};

use super::{
    AlignOptions, CalibrationError, CalibrationOptions, CubeSpec, DiagonalLine, EdgeLine,
    OutlineView, ViewObservations,
    align::convex_hull,
    align_mesh_to_rig,
    calibrate::{CUBE_EDGES, cube_corner, seen_through, visible_edges},
    calibrate_rig, check_diagonal, reproject,
    rig::{RigError, RigProfile, Rigid, ViewPose},
    shapes::{box_mesh, box_points},
    test_support::{
        DISTANCE, IMAGE, Lcg, N_BK7, cube_mesh, noisy, noisy_on_same_face, octant_views, pinhole,
        rig_of,
    },
    trace::Scene,
};

/// The noise of an observed point or edge end, in pixels.
const NOISE_PX: f64 = 0.5;

fn rotation_error_deg(left: &Rigid, right: &Rigid) -> f64 {
    left.quat().angle_between(right.quat()).to_degrees()
}

/// The outline of the box with `half` extents under `truth`, as every view would photograph it.
///
/// The hull of the projected corners, each edge cut in six, with `sigma` pixels of noise.
fn box_outlines(
    rig: &RigProfile,
    half: DVec3,
    truth: &Rigid,
    rng: &mut Lcg,
    sigma: f64,
) -> Vec<OutlineView> {
    let corners = box_points(half);
    let mut outlines = Vec::new();
    for (view, pose) in rig.views.iter().enumerate() {
        let projected: Vec<DVec2> = corners
            .iter()
            .filter_map(|&corner| pose.project(truth.to_rig(corner)))
            .collect();
        let hull = convex_hull(&projected);
        let mut outline = Vec::new();
        for (index, &from) in hull.iter().enumerate() {
            let to = hull[(index + 1) % hull.len()];
            for piece in 0..6 {
                let point = from + (to - from) * (f64::from(piece) / 6.0);
                outline.push(noisy(point, rng, sigma).to_array());
            }
        }
        outlines.push(OutlineView { view, outline });
    }
    outlines
}

#[test]
fn a_rigid_transform_is_recovered_from_synthetic_silhouettes() {
    let half = DVec3::new(12.0, 7.5, 4.5);
    let mesh = box_mesh(half).expect("a box");
    let rig = rig_of(octant_views(pinhole()), N_BK7, 1.0);
    let axis_angle = DVec3::new(1.0, 2.0, 3.0).normalize() * 12.0_f64.to_radians();
    let truth = Rigid {
        rotation: axis_angle.to_array(),
        translation: [1.2, -0.8, 0.6],
    };
    let mut rng = Lcg::new(21);
    let outlines = box_outlines(&rig, half, &truth, &mut rng, 0.3);
    // The user's coarse start: about 3 degrees and 1.4 mm off.
    let start = Rigid {
        rotation: (axis_angle + DVec3::new(0.03, -0.03, 0.03)).to_array(),
        translation: [2.2, -1.5, 1.1],
    };
    let result = align_mesh_to_rig(&mesh, &rig, &outlines, start, &AlignOptions::default())
        .expect("valid outlines");
    assert!(result.accepted, "{:?}", result.note);
    assert_eq!(result.misfit.len(), 8);
    let turned = rotation_error_deg(&truth, &result.transform);
    assert!(turned < 0.3, "rotation error {turned} degrees");
    let moved = (DVec3::from_array(result.transform.translation)
        - DVec3::from_array(truth.translation))
    .length();
    assert!(moved < 0.15, "translation error {moved} mm");
    // The misfit is the noise: 0.3 px, well below a pixel; no outlier point beyond 3 px.
    for entry in &result.misfit {
        assert!(
            entry.rms_px < 1.0,
            "view {}: {} px",
            entry.view,
            entry.rms_px
        );
        assert!(
            entry.max_px < 3.0,
            "view {}: {} px",
            entry.view,
            entry.max_px
        );
    }
    assert!(result.worst_rms_px < 1.0);
}

#[test]
fn an_alignment_that_cannot_match_the_outline_is_refused_with_a_note() {
    let half = DVec3::new(12.0, 7.5, 4.5);
    let mesh = box_mesh(half).expect("a box");
    let rig = rig_of(octant_views(pinhole()), N_BK7, 1.0);
    let truth = Rigid::IDENTITY;
    let mut rng = Lcg::new(4);
    // The photographed stone is 30 % larger than the scan: a rigid transform cannot fix that.
    let outlines = box_outlines(&rig, half * 1.3, &truth, &mut rng, 0.3);
    let result = align_mesh_to_rig(&mesh, &rig, &outlines, truth, &AlignOptions::default())
        .expect("valid outlines");
    assert!(!result.accepted);
    assert!(result.worst_rms_px > 4.0, "{}", result.worst_rms_px);
    assert!(result.note.is_some());
}

#[test]
fn unusable_outlines_are_refused_before_any_fitting() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a box");
    let rig = rig_of(octant_views(pinhole()), N_BK7, 1.0);
    let options = AlignOptions::default();
    let none = align_mesh_to_rig(&mesh, &rig, &[], Rigid::IDENTITY, &options);
    assert!(none.is_err());
    let two_points = [OutlineView {
        view: 0,
        outline: vec![[0.0, 0.0], [1.0, 1.0]],
    }];
    assert!(align_mesh_to_rig(&mesh, &rig, &two_points, Rigid::IDENTITY, &options).is_err());
    let missing_view = [OutlineView {
        view: 99,
        outline: vec![[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]],
    }];
    assert!(align_mesh_to_rig(&mesh, &rig, &missing_view, Rigid::IDENTITY, &options).is_err());
}

/// The projected hull is of a sample (an inner approximation for a larger scan): the
/// sample is the stride picks plus the extreme vertices, only mesh vertices, and holds every
/// corner when the limit is not reached (then the hull is exact).
#[test]
fn the_outline_hull_is_built_from_a_sample_of_mesh_vertices() {
    let half = DVec3::new(12.0, 7.5, 4.5);
    let mesh = box_mesh(half).expect("a box");
    let corners = box_points(half);
    let all = super::align::sample_vertices(&mesh, 1000);
    assert_eq!(all.len(), corners.len());
    let few = super::align::sample_vertices(&mesh, 1);
    assert!(few.len() <= 1 + 26, "{}", few.len());
    assert!(few.iter().all(|vertex| corners.contains(vertex)));
}

/// An alignment is accepted only when two outlined views look along lines apart; the
/// note then names the missing direction.
///
/// One outlined view alone is not accepted either (the one-outline alignment).
#[test]
fn outlines_from_one_line_of_sight_do_not_fix_the_position_along_it() {
    let half = DVec3::new(12.0, 7.5, 4.5);
    let mesh = box_mesh(half).expect("a box");
    let rig = rig_of(octant_views(pinhole()), N_BK7, 1.0);
    let truth = Rigid::IDENTITY;
    let mut rng = Lcg::new(8);
    let all = box_outlines(&rig, half, &truth, &mut rng, 0.3);
    let options = AlignOptions::default();
    let align = |outlines: &[OutlineView]| {
        align_mesh_to_rig(&mesh, &rig, outlines, truth, &options).expect("valid outlines")
    };
    // Views 0 and 7 are opposite corners of the camera cube: they look along one line.
    let opposite = align(&[all[0].clone(), all[7].clone()]);
    assert!(opposite.worst_rms_px < 1.0, "{}", opposite.worst_rms_px);
    assert!(!opposite.accepted, "the translation along the line is free");
    assert!(
        opposite
            .note
            .as_deref()
            .is_some_and(|text| text.contains("line of sight")),
        "{:?}",
        opposite.note
    );
    let single = align(&[all[0].clone()]);
    assert!(!single.accepted);
    // Two views 70 degrees apart fix it.
    let crossed = align(&[all[0].clone(), all[1].clone()]);
    assert!(crossed.accepted, "{:?}", crossed.note);
}

/// A camera whose up vector is its viewing direction (the up-parallel rig) is refused by
/// `validate`, by the scene and by the alignment, so no entry point works with NaN rays.
#[test]
fn a_rig_that_cannot_make_rays_is_refused_everywhere() {
    // A camera whose up vector is its viewing direction has no image roll.
    let mut views = octant_views(pinhole());
    views[0].up = views[0].forward;
    let rig = rig_of(views, N_BK7, 1.0);
    assert_eq!(rig.validate(), Err(RigError::BadView(0)));
    let mut views = octant_views(pinhole());
    views[2].principal_point = [f64::NAN, 768.0];
    assert_eq!(
        rig_of(views, N_BK7, 1.0).validate(),
        Err(RigError::BadView(2))
    );
    let mesh = cube_mesh(10.0);
    assert_eq!(
        Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect_err("an unusable rig"),
        RigError::BadView(0)
    );
    let outline = OutlineView {
        view: 1,
        outline: vec![[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]],
    };
    assert!(
        align_mesh_to_rig(
            &mesh,
            &rig,
            &[outline],
            Rigid::IDENTITY,
            &AlignOptions::default()
        )
        .is_err()
    );
}

/// A scene holds a validated rig. A non-finite `up`, a top-down camera and an infinite
/// principal point are all refused by `Scene::try_new` (so `reproject` and `predict_ghosts`
/// never see NaN rays), a non-finite alignment is refused too, while the sound rig builds a
/// scene in which `reproject` finds the center.
#[test]
fn a_scene_cannot_be_built_from_an_unusable_rig() {
    let mesh = cube_mesh(10.0);
    let target = DVec3::ZERO;
    let sound = rig_of(octant_views(pinhole()), N_BK7, 1.0);
    assert_eq!(sound.validate(), Ok(()));
    let scene = Scene::try_new(&mesh, &sound, Rigid::IDENTITY).expect("a sound rig");
    assert!(
        reproject(&scene, 0, target, None).is_some(),
        "the control: the sound rig reprojects the center"
    );
    let mut bent = Rigid::IDENTITY;
    bent.translation[1] = f64::NAN;
    assert_eq!(
        Scene::try_new(&mesh, &sound, bent).expect_err("a NaN alignment"),
        RigError::BadAlignment
    );
    let mut bad_rigs = Vec::new();
    let mut views = octant_views(pinhole());
    views[0].up = [f64::NAN, 0.0, 1.0];
    bad_rigs.push(rig_of(views, N_BK7, 1.0));
    let mut views = octant_views(pinhole());
    views[0].up = views[0].forward;
    bad_rigs.push(rig_of(views, N_BK7, 1.0));
    let mut views = octant_views(pinhole());
    views[0].principal_point = [f64::INFINITY, 768.0];
    bad_rigs.push(rig_of(views, N_BK7, 1.0));
    for rig in &bad_rigs {
        assert_eq!(rig.validate(), Err(RigError::BadView(0)));
        assert_eq!(
            Scene::try_new(&mesh, rig, Rigid::IDENTITY).expect_err("an unusable rig"),
            RigError::BadView(0)
        );
    }
}

/// The ray functions never see an unvalidated rig, because `Scene` has no public
/// constructor but `try_new` and no public field (a rules pin on the source of `trace.rs`).
#[test]
fn trace_ray_never_sees_an_unvalidated_rig() {
    let source = include_str!("trace.rs");
    assert!(source.contains("pub fn try_new("));
    assert!(
        !source.contains("fn new("),
        "Scene has a constructor that skips validate"
    );
    for field in ["pub rig:", "pub mesh:", "pub alignment:"] {
        assert!(
            !source.contains(field),
            "Scene has the public field {field}"
        );
    }
}

/// Eight cameras around the cube, 40 to 50 degrees of azimuth apart, alternately above and below
/// the equator.
///
/// None lies on a diagonal plane of the cube. Every coated-diagonal edge is seen through the glass
/// by at least two of them, and no two of those lie in one plane with the edge.
fn calibration_views() -> Vec<ViewPose> {
    let table = [
        (25.0_f64, 35.0_f64),
        (65.0, -30.0),
        (115.0, 30.0),
        (155.0, -35.0),
        (205.0, 30.0),
        (245.0, -35.0),
        (295.0, 35.0),
        (335.0, -30.0),
    ];
    table
        .iter()
        .enumerate()
        .map(|(index, &(azimuth, elevation))| {
            let (azimuth, elevation) = (azimuth.to_radians(), elevation.to_radians());
            let direction = DVec3::new(
                elevation.cos() * azimuth.cos(),
                elevation.cos() * azimuth.sin(),
                elevation.sin(),
            );
            ViewPose::look_at(
                &format!("cal {index}"),
                direction * DISTANCE,
                DVec3::ZERO,
                DVec3::Z,
                pinhole(),
                IMAGE,
            )
        })
        .collect()
}

/// The visible outer edges of the cube as two noisy points each.
fn edge_lines(pose: &ViewPose, edge_mm: f64, rng: &mut Lcg, sigma: f64) -> Vec<EdgeLine> {
    visible_edges(pose, edge_mm)
        .into_iter()
        .filter_map(|edge| {
            let (corner_0, corner_1) = CUBE_EDGES[edge];
            let first = pose.project(cube_corner(corner_0, edge_mm))?;
            let second = pose.project(cube_corner(corner_1, edge_mm))?;
            Some(EdgeLine {
                a: noisy(first, rng, sigma).to_array(),
                b: noisy(second, rng, sigma).to_array(),
            })
        })
        .collect()
}

/// Six clicks along every coated-diagonal edge in every view that sees it through the glass.
fn diagonal_lines(
    scene: &Scene<'_>,
    cube: &CubeSpec,
    edge_mm: f64,
    rng: &mut Lcg,
    sigma: f64,
) -> Vec<DiagonalLine> {
    let corners = cube.diagonal_corners(edge_mm);
    let mut lines = Vec::new();
    for edge in 0..4_u8 {
        let (end_a, end_b) = (
            corners[usize::from(edge)],
            corners[(usize::from(edge) + 1) % 4],
        );
        for view in 0..scene.rig().views.len() {
            if !seen_through(scene, view, end_a.midpoint(end_b)) {
                continue;
            }
            let pixels: Vec<[f64; 2]> = (0..6_u32)
                .filter_map(|k| {
                    let along = 0.14_f64.mul_add(f64::from(k), 0.15);
                    let target = end_a + (end_b - end_a) * along;
                    let image = reproject(scene, view, target, None)?;
                    (image.miss_mm < 1e-3).then(|| {
                        noisy_on_same_face(scene, view, DVec2::from_array(image.pixel), rng, sigma)
                            .to_array()
                    })
                })
                .collect();
            if pixels.len() >= 3 {
                lines.push(DiagonalLine { edge, view, pixels });
            }
        }
    }
    lines
}

/// The rig with every camera shifted by up to 0.2 mm per axis, turned by up to 0.15 degrees per
/// axis and its focal length changed by up to 2 %.
fn perturbed(rig: &RigProfile, rng: &mut Lcg) -> RigProfile {
    let mut out = rig.clone();
    for pose in &mut out.views {
        let shift = DVec3::new(
            rng.uniform(-0.2, 0.2),
            rng.uniform(-0.2, 0.2),
            rng.uniform(-0.2, 0.2),
        );
        pose.position = (DVec3::from_array(pose.position) + shift).to_array();
        let limit = 0.15_f64.to_radians();
        let turn = DQuat::from_scaled_axis(DVec3::new(
            rng.uniform(-limit, limit),
            rng.uniform(-limit, limit),
            rng.uniform(-limit, limit),
        ));
        pose.forward = (turn * DVec3::from_array(pose.forward)).to_array();
        pose.up = (turn * DVec3::from_array(pose.up)).to_array();
        let factor = 1.0 + rng.uniform(-0.02, 0.02);
        pose.projection = pose
            .projection
            .with_scale(pose.projection.scale_px() * factor);
    }
    out
}

#[test]
fn the_diagonal_is_a_rectangle_in_a_plane_of_the_cube() {
    for mirrored in [false, true] {
        for axis in 0..3_u8 {
            let cube = CubeSpec {
                diagonal_axis: axis,
                mirrored,
                ..CubeSpec::default()
            };
            let corners = cube.diagonal_corners(10.0);
            let normal = cube.diagonal_normal();
            for corner in corners {
                assert!(normal.dot(corner - corners[0]).abs() < 1e-12, "axis {axis}");
                assert!(
                    (corner.abs() - DVec3::splat(5.0)).length() < 1e-12,
                    "a cube corner"
                );
            }
            // Corners 0 and 1 share a cube edge along the axis; so do 2 and 3.
            assert!(((corners[0] - corners[1]).length() - 10.0).abs() < 1e-12);
            assert!(((corners[2] - corners[3]).length() - 10.0).abs() < 1e-12);
        }
    }
}

/// The bounds of the calibration test are met by the start itself: the fit must also do better
/// than its start, in mean pointing and mean focal error against `truth_rig`.
fn assert_fit_beats_start(fit: &RigProfile, start: &RigProfile, truth_rig: &RigProfile) {
    let mean_errors = |candidate: &RigProfile| -> (f64, f64) {
        let count = candidate.views.len() as f64;
        let (mut pointing, mut focal) = (0.0, 0.0);
        for (view, truth) in candidate.views.iter().zip(&truth_rig.views) {
            let unit = |v: [f64; 3]| DVec3::from_array(v).normalize();
            pointing += unit(view.forward)
                .angle_between(unit(truth.forward))
                .to_degrees();
            focal += (view.projection.scale_px() / truth.projection.scale_px() - 1.0).abs();
        }
        (pointing / count, focal / count)
    };
    let (start_pointing, start_focal) = mean_errors(start);
    let (fit_pointing, fit_focal) = mean_errors(fit);
    assert!(
        fit_pointing < start_pointing,
        "pointing {fit_pointing} degrees against {start_pointing} at the start"
    );
    assert!(
        fit_focal < start_focal,
        "focal {fit_focal} against {start_focal} at the start"
    );
}

/// The calibration recovers poses and focal lengths. The bounds on the pose and focal
/// length alone hold at the perturbed start already, so the test also requires the fit to beat
/// its start (`assert_fit_beats_start`).
#[test]
fn calibration_recovers_poses_and_focal_lengths_and_the_diagonal_lands_within_the_noise() {
    let cube = CubeSpec::default();
    let truth_rig = rig_of(calibration_views(), N_BK7, 1.0);
    let mesh = CubeSpec::mesh(cube.edge_mm).expect("the cube");
    let truth_scene = Scene::try_new(&mesh, &truth_rig, Rigid::IDENTITY).expect("a sound rig");
    let mut rng = Lcg::new(2026);
    let observations: Vec<ViewObservations> = truth_rig
        .views
        .iter()
        .enumerate()
        .map(|(view, pose)| ViewObservations {
            view,
            lines: edge_lines(pose, cube.edge_mm, &mut rng, NOISE_PX),
            mark: pose
                .project(cube_corner(7, cube.edge_mm))
                .map(|pixel| pixel.to_array()),
        })
        .collect();
    let diagonal = diagonal_lines(&truth_scene, &cube, cube.edge_mm, &mut rng, NOISE_PX);
    assert!(
        diagonal.len() >= 8,
        "{} diagonal observations",
        diagonal.len()
    );
    let start = perturbed(&truth_rig, &mut rng);

    let outcome = calibrate_rig(
        &start,
        &cube,
        &observations,
        &diagonal,
        &CalibrationOptions::default(),
    )
    .expect("a calibration");
    let result = &outcome.result;
    // The fit is as good as the noise: one end of an edge line carries about 0.5 px in one axis.
    assert!(
        result.edge_rms_px > 0.1 && result.edge_rms_px < 1.0,
        "edge rms {} px",
        result.edge_rms_px
    );
    assert!(
        result.lines_used >= 56,
        "{} lines matched",
        result.lines_used
    );
    // The scale stays within 1 % of the datasheet: the cube's tolerance prior is 0.4 % and the
    // position prior allows 0.3 % more.
    assert!(
        (result.scale_ratio - 1.0).abs() < 0.01,
        "ratio {}",
        result.scale_ratio
    );
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    assert!(
        outcome
            .mark_error_px
            .iter()
            .flatten()
            .all(|&error| error < 5.0)
    );

    for (fitted, truth) in outcome.rig.views.iter().zip(&truth_rig.views) {
        let unit = |v: [f64; 3]| DVec3::from_array(v).normalize();
        let pointing = unit(fitted.forward)
            .angle_between(unit(truth.forward))
            .to_degrees();
        let rolling = unit(fitted.up).angle_between(unit(truth.up)).to_degrees();
        // At worst the position prior's width over the distance, 0.2 degrees; in practice less.
        assert!(
            pointing < 0.2 && rolling < 0.3,
            "{}: {pointing} / {rolling} degrees",
            fitted.name
        );
        let focal = fitted.projection.scale_px() / truth.projection.scale_px() - 1.0;
        assert!(focal.abs() < 0.02, "{}: focal off by {focal}", fitted.name);
        let shift =
            (DVec3::from_array(fitted.position) - DVec3::from_array(truth.position)).length();
        // The perturbation was at most 0.35 mm; the data can only improve on the prior.
        assert!(shift < 0.45, "{}: position off by {shift} mm", fitted.name);
    }
    assert_fit_beats_start(&outcome.rig, &start, &truth_rig);

    // Pass 2: the triangulated diagonal edges against the true ones. The rig's pose errors
    // (at most a few tenths of a millimetre, see above) bound the result; the noise alone gives
    // about 0.05 mm.
    let check = outcome.diagonal.as_ref().expect("pass 2 ran");
    assert!(
        check.edges.len() >= 3,
        "{:?} / {:?}",
        check.edges,
        check.skipped
    );
    assert!(check.edges.iter().all(|edge| edge.views >= 2));
    assert!(
        check.deviation_rms_mm < 0.8,
        "{} mm",
        check.deviation_rms_mm
    );
    assert!(check.plane_rms_mm < 0.8, "{} mm", check.plane_rms_mm);
    assert_eq!(result.diagonal_rms_mm, Some(check.deviation_rms_mm));
    assert_eq!(outcome.rig.calibration.as_ref(), Some(result));
}

#[test]
fn a_perfect_rig_stays_put_and_the_diagonal_through_the_glass_lands_on_the_true_plane() {
    let cube = CubeSpec::default();
    let truth_rig = rig_of(calibration_views(), N_BK7, 1.0);
    let mesh = CubeSpec::mesh(cube.edge_mm).expect("the cube");
    let truth_scene = Scene::try_new(&mesh, &truth_rig, Rigid::IDENTITY).expect("a sound rig");
    let mut rng = Lcg::new(77);

    // Without noise and from the true poses nothing moves.
    let observations: Vec<ViewObservations> = truth_rig
        .views
        .iter()
        .enumerate()
        .map(|(view, pose)| ViewObservations {
            view,
            lines: edge_lines(pose, cube.edge_mm, &mut rng, 0.0),
            mark: None,
        })
        .collect();
    let exact = calibrate_rig(
        &truth_rig,
        &cube,
        &observations,
        &[],
        &CalibrationOptions::default(),
    )
    .expect("a calibration");
    assert!(
        exact.result.edge_rms_px < 1e-6,
        "{}",
        exact.result.edge_rms_px
    );
    assert!((exact.result.scale_ratio - 1.0).abs() < 1e-9);
    assert!(exact.result.scale_within_tolerance);
    assert!(exact.diagonal.is_none());

    // Pass 2 alone, on exact clicks: the solver starts a millimetre off the true edge and must
    // come back to it through the refraction.
    let clean = diagonal_lines(&truth_scene, &cube, cube.edge_mm, &mut rng, 0.0);
    let check = check_diagonal(&truth_rig, &cube, cube.edge_mm, &clean).expect("the diagonal");
    assert!(check.edges.len() >= 3, "{:?}", check.skipped);
    assert!(
        check.deviation_rms_mm < 0.01,
        "{} mm",
        check.deviation_rms_mm
    );
    assert!(check.plane_rms_mm < 0.01, "{} mm", check.plane_rms_mm);

    // With 0.5 px of noise: about 0.025 mm per ray at the edge, a line fitted to 12 to 24 rays
    // and read at its ends is good to about 0.05 mm; allow 3 times that.
    let noisy_lines = diagonal_lines(&truth_scene, &cube, cube.edge_mm, &mut rng, NOISE_PX);
    let noisy_check =
        check_diagonal(&truth_rig, &cube, cube.edge_mm, &noisy_lines).expect("the diagonal");
    assert!(
        noisy_check.deviation_rms_mm < 0.15,
        "{} mm",
        noisy_check.deviation_rms_mm
    );
    assert!(
        noisy_check.plane_rms_mm < 0.15,
        "{} mm",
        noisy_check.plane_rms_mm
    );
}

/// The exact edge lines of every calibration view.
fn exact_observations(rig: &RigProfile, edge_mm: f64) -> Vec<ViewObservations> {
    let mut rng = Lcg::new(1);
    rig.views
        .iter()
        .enumerate()
        .map(|(view, pose)| ViewObservations {
            view,
            lines: edge_lines(pose, edge_mm, &mut rng, 0.0),
            mark: None,
        })
        .collect()
}

/// A sigma or gate of zero, NaN or below zero is refused (`BadOptions`), not divided by.
#[test]
fn calibration_options_that_are_divided_by_must_be_positive() {
    let cube = CubeSpec::default();
    let rig = rig_of(calibration_views(), N_BK7, 1.0);
    let observations = exact_observations(&rig, cube.edge_mm);
    for bad in [0.0, f64::NAN, -1.0] {
        for options in [
            CalibrationOptions {
                edge_sigma_px: bad,
                ..CalibrationOptions::default()
            },
            CalibrationOptions {
                position_sigma_mm: bad,
                ..CalibrationOptions::default()
            },
            CalibrationOptions {
                focal_sigma: bad,
                ..CalibrationOptions::default()
            },
            CalibrationOptions {
                rotation_sigma_rad: bad,
                ..CalibrationOptions::default()
            },
        ] {
            let result = calibrate_rig(&rig, &cube, &observations, &[], &options);
            assert_eq!(result.err(), Some(CalibrationError::BadOptions));
        }
    }
}

/// A view with fewer than three matched lines is reported and its rotation stays near the
/// profile's (the weak rotation prior), not wherever the damping left it.
#[test]
fn a_view_with_too_few_lines_is_reported_and_keeps_its_orientation() {
    let cube = CubeSpec::default();
    let rig = rig_of(calibration_views(), N_BK7, 1.0);
    let mut observations = exact_observations(&rig, cube.edge_mm);
    // View 3 gives one line only: two residuals for seven unknowns.
    observations[3].lines.truncate(1);
    let outcome = calibrate_rig(
        &rig,
        &cube,
        &observations,
        &[],
        &CalibrationOptions::default(),
    )
    .expect("a calibration");
    assert!(
        outcome.warnings.iter().any(|text| text.contains("view 4")),
        "{:?}",
        outcome.warnings
    );
    // The weak prior holds its rotation where the line leaves it free.
    let turned = DVec3::from_array(outcome.rig.views[3].forward)
        .angle_between(DVec3::from_array(rig.views[3].forward))
        .to_degrees();
    assert!(turned < 1.0, "{turned} degrees");
}

/// A calibration whose fit hit the iteration limit says so in its warnings; one that
/// settled does not. Also the matched lines of the fit are the ones counted (`lines_used`).
#[test]
fn a_calibration_that_did_not_settle_warns() {
    let cube = CubeSpec::default();
    let truth = rig_of(calibration_views(), N_BK7, 1.0);
    let observations = exact_observations(&truth, cube.edge_mm);
    let given: usize = observations.iter().map(|view| view.lines.len()).sum();
    let one_step = CalibrationOptions {
        rounds: 1,
        max_iterations: 1,
        ..CalibrationOptions::default()
    };
    let settled = calibrate_rig(
        &truth,
        &cube,
        &observations,
        &[],
        &CalibrationOptions::default(),
    )
    .expect("pass 1");
    assert!(
        !settled
            .warnings
            .iter()
            .any(|w| w.contains("did not settle")),
        "{:?}",
        settled.warnings
    );
    assert_eq!(settled.result.lines_used, given);
    // A start 20 px off in one view cannot be absorbed in one step.
    let mut views = calibration_views();
    views[0].principal_point[0] += 20.0;
    let start = rig_of(views, N_BK7, 1.0);
    let cut = calibrate_rig(&start, &cube, &observations, &[], &one_step).expect("pass 1");
    assert!(
        cut.warnings.iter().any(|w| w.contains("did not settle")),
        "{:?}",
        cut.warnings
    );
}

#[test]
fn a_finished_pass_one_survives_a_pass_two_without_diagonal_edges() {
    let cube = CubeSpec::default();
    let rig = rig_of(calibration_views(), N_BK7, 1.0);
    let observations = exact_observations(&rig, cube.edge_mm);
    // One click line in one view: no edge has two views through the glass.
    let lonely = [DiagonalLine {
        edge: 0,
        view: 0,
        pixels: vec![[1000.0, 700.0], [1010.0, 700.0], [1020.0, 700.0]],
    }];
    let outcome = calibrate_rig(
        &rig,
        &cube,
        &observations,
        &lonely,
        &CalibrationOptions::default(),
    )
    .expect("pass 1 is kept");
    assert!(outcome.diagonal.is_none());
    assert!(
        outcome
            .warnings
            .iter()
            .any(|text| text.contains("coated diagonal")),
        "{:?}",
        outcome.warnings
    );
}
