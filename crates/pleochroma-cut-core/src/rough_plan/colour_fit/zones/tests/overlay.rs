//! Tests of the overlay of the zones on a cube.

use super::*;

#[test]
fn a_half_space_meets_a_cube_in_a_closed_square_loop() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let traces = surface_traces(&bicolour(0.0), &mesh, &OverlayOptions::default());
    assert_eq!(traces.len(), 1, "one loop");
    let trace = &traces[0];
    assert!(trace.closed);
    assert!(trace.points.len() >= 4);
    for p in &trace.points {
        assert!(p.x.abs() < 1e-9, "off the plane: {p:?}");
        assert!(
            (p.y.abs().max(p.z.abs()) - 5.0).abs() < 1e-9,
            "off the surface: {p:?}"
        );
    }
    assert_eq!(trace.normals.len(), trace.points.len());
}

#[test]
fn the_overlay_of_a_front_view_is_a_straight_line_at_the_expected_pixels() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let rig = RigProfile::new("rig", vec![front_pose(), oblique_pose()], 1.5);
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let overlay = project_overlay(&bicolour(0.0), &scene, &OverlayOptions::default());
    assert_eq!(overlay.len(), 2);
    let front = &overlay[0];
    assert_eq!(front.polylines.len(), 1, "only the front face is drawn");
    let line = &front.polylines[0];
    assert!(!line.closed && line.zone == 1);
    for [u, _] in &line.pixels {
        assert!((u - 100.0).abs() < 1e-9, "u = {u}");
    }
    let v_min = line
        .pixels
        .iter()
        .map(|p| p[1])
        .fold(f64::INFINITY, f64::min);
    let v_max = line
        .pixels
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (v_min - 50.0).abs() < 1e-9 && (v_max - 150.0).abs() < 1e-9,
        "{v_min} {v_max}"
    );

    // Without the facing test the whole loop is drawn, the top and bottom edges on the same u.
    let all = project_overlay(
        &bicolour(0.0),
        &scene,
        &OverlayOptions {
            front_only: false,
            ..OverlayOptions::default()
        },
    );
    let drawn: usize = all[0].polylines.iter().map(|p| p.pixels.len()).sum();
    assert!(drawn >= 4);
    for line in &all[0].polylines {
        for [u, _] in &line.pixels {
            assert!((u - 100.0).abs() < 1e-9);
        }
    }
}

/// With a non-identity alignment (the mesh turned 90 degrees about X and shifted by
/// (1, 0, 2) mm into the rig) the overlay goes through `alignment.to_rig` for the points and
/// `dir_to_rig` for the facing test. By hand: the trace of the plane `x = 0` on the top face
/// (mesh z = 5, normal +Z, which the turn makes face the front camera) has the mesh points
/// `(0, y, 5)`, rig points `(1, -5, y + 2)`, so `u = 100 + 10 * 1 = 110` and
/// `v = 100 - 10 * (y + 2)`, from 30 (y = 5) to 130 (y = -5). No other face looks at the camera.
#[test]
fn the_overlay_of_a_turned_and_shifted_mesh_lands_on_hand_computed_pixels() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let rig = RigProfile::new("rig", vec![front_pose()], 1.5);
    let alignment = Rigid::from_parts(DQuat::from_rotation_x(PI / 2.0), DVec3::new(1.0, 0.0, 2.0));
    let scene = Scene::try_new(&mesh, &rig, alignment).expect("a sound rig");
    let overlay = project_overlay(&bicolour(0.0), &scene, &OverlayOptions::default());
    assert_eq!(overlay[0].polylines.len(), 1, "only the top face is drawn");
    let line = &overlay[0].polylines[0];
    assert!(!line.closed && line.zone == 1);
    for [u, _] in &line.pixels {
        assert!((u - 110.0).abs() < 1e-6, "u = {u}");
    }
    let rows: Vec<f64> = line.pixels.iter().map(|p| p[1]).collect();
    let v_min = rows.iter().copied().fold(f64::INFINITY, f64::min);
    let v_max = rows.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (v_min - 30.0).abs() < 1e-6 && (v_max - 130.0).abs() < 1e-6,
        "{v_min} {v_max}"
    );
}

#[test]
fn an_oblique_overlay_projects_the_traced_points_through_the_camera() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let rig = RigProfile::new("rig", vec![oblique_pose()], 1.5);
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let zoned = bicolour(0.0);
    let overlay = project_overlay(&zoned, &scene, &OverlayOptions::default());
    let traces = surface_traces(&zoned, &mesh, &OverlayOptions::default());
    let expected: Vec<[f64; 2]> = traces
        .iter()
        .flat_map(|t| t.points.iter())
        .map(|p| oblique_pose().project(*p).expect("in front").to_array())
        .collect();
    assert_ne!(
        overlay[0].polylines,
        [] as [crate::rough_plan::colour_fit::zones::overlay::OverlayPolyline; 0]
    );
    for line in &overlay[0].polylines {
        for pixel in &line.pixels {
            assert!(
                expected
                    .iter()
                    .any(|e| (e[0] - pixel[0]).abs() < 1e-9 && (e[1] - pixel[1]).abs() < 1e-9),
                "{pixel:?} is not the projection of a traced vertex"
            );
        }
    }
}

#[test]
fn a_cylinder_meets_the_cube_faces_in_circles() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let mut z = ZonedAbsorption::new(band(0.05));
    z.zones.push(tube(0.0, 3.0));
    let traces = surface_traces(&z, &mesh, &OverlayOptions::default());
    assert!(traces.len() >= 2);
    for trace in &traces {
        for p in &trace.points {
            assert!((p.z.abs() - 5.0).abs() < 1e-9, "not on a cap: {p:?}");
            assert!(
                (p.x.hypot(p.y) - 3.0).abs() < 0.03,
                "radius {}",
                p.x.hypot(p.y)
            );
        }
    }
}

#[test]
fn a_sector_meets_the_cube_along_its_two_half_planes() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let mut z = ZonedAbsorption::new(band(0.05));
    z.zones.push(Zone {
        shape: ZoneShape::Sector {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            angle_from: 0.0,
            angle_to: PI / 2.0,
        },
        absorption: band(0.2),
    });
    let traces = surface_traces(&z, &mesh, &OverlayOptions::default());
    assert!(traces.iter().any(|t| t.boundary == 0) && traces.iter().any(|t| t.boundary == 1));
    for trace in &traces {
        for p in &trace.points {
            if trace.boundary == 0 {
                assert!(p.y.abs() < 1e-9 && p.x > -1e-9, "edge 0: {p:?}");
            } else {
                assert!(p.x.abs() < 1e-9 && p.y > -1e-9, "edge 1: {p:?}");
            }
        }
    }
}

#[test]
fn a_mesh_shell_meets_the_cube_in_a_square() {
    let cube = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let shell_mesh = box_mesh(DVec3::splat(2.5)).expect("a shell");
    let mut z = ZonedAbsorption::new(band(0.05));
    z.zones.push(Zone {
        shape: ZoneShape::MeshShell {
            vertices: shell_mesh
                .vertices()
                .iter()
                .map(|v| (*v + DVec3::new(4.0, 0.0, 0.0)).to_array())
                .collect(),
            triangles: shell_mesh.triangles().to_vec(),
        },
        absorption: band(0.2),
    });
    let traces = surface_traces(&z, &cube, &OverlayOptions::default());
    assert_ne!(
        traces,
        [] as [crate::rough_plan::colour_fit::zones::overlay::SurfaceTrace; 0]
    );
    let mut max_y = 0.0_f64;
    let mut max_z = 0.0_f64;
    for trace in &traces {
        for p in &trace.points {
            assert!((p.x - 5.0).abs() < 1e-9, "not on the face x = 5: {p:?}");
            assert!(p.y.abs() <= 2.5 + 1e-9 && p.z.abs() <= 2.5 + 1e-9);
            max_y = max_y.max(p.y.abs());
            max_z = max_z.max(p.z.abs());
        }
    }
    assert!((max_y - 2.5).abs() < 1e-9 && (max_z - 2.5).abs() < 1e-9);
}
fn front_pose() -> ViewPose {
    ViewPose::look_at(
        "front",
        DVec3::new(0.0, -100.0, 0.0),
        DVec3::ZERO,
        DVec3::Z,
        Projection::Orthographic { px_per_mm: 10.0 },
        [200, 200],
    )
}

fn oblique_pose() -> ViewPose {
    ViewPose::look_at(
        "oblique",
        DVec3::new(-70.0, -70.0, 30.0),
        DVec3::ZERO,
        DVec3::Z,
        Projection::Orthographic { px_per_mm: 10.0 },
        [200, 200],
    )
}
