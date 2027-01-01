//! Tests of the closed-form axis fit and the axis turn.

use super::*;

// ---------------------------------------------------------------------------------------------
// Fits that need care
// ---------------------------------------------------------------------------------------------

/// Marks that lie in one plane give a free-axis fit along the plane normal, not a tilt
/// taken from the click noise.
#[test]
fn marks_in_one_plane_give_the_axis_along_the_plane_normal() {
    // An outline marked on one end face: a ring of radius 2 mm in the plane z = 5 with 0.03 mm of
    // noise. The tilt of a free axis would come from the noise alone.
    let mut rng = Rng(21);
    let outline: Vec<DVec3> = (0..12)
        .map(|i| {
            let t = TAU * f64::from(i) / 12.0;
            DVec3::new(2.0 * t.cos(), 2.0 * t.sin(), 5.0) + rng.noise(0.03)
        })
        .collect();
    let within_a_degree = 1.0_f64.to_radians().cos();
    let bp = BoundaryPoints::from_points(outline);
    let free = fit_cylinder(&bp, None, RadialRole::Core).expect("a cylinder fit");
    match free.shape {
        ZoneShape::CoaxialCylinder {
            axis_dir, r_out, ..
        } => {
            assert!(
                axis_dir.dot(DVec3::Z).abs() > within_a_degree,
                "{axis_dir:?}"
            );
            assert!((r_out - 2.0).abs() < 0.1, "radius {r_out}");
        }
        other => panic!("not a cylinder: {other:?}"),
    }
    let prism = fit_prism(&bp, 6, None, RadialRole::Core).expect("a prism fit");
    match prism.shape {
        ZoneShape::CoaxialPrism { axis_dir, .. } => {
            assert!(
                axis_dir.dot(DVec3::Z).abs() > within_a_degree,
                "{axis_dir:?}"
            );
        }
        other => panic!("not a prism: {other:?}"),
    }
    // The same marks with the axis given give the same answer to within the noise.
    let fixed = fit_cylinder(&bp, Some(DVec3::Z), RadialRole::Core).expect("a fixed-axis fit");
    assert!((fixed.rms_mm - free.rms_mm).abs() < 0.01);
}

/// A fit reports whether its least squares converged, and a non-finite `inside_hint` is
/// refused (`BadHint`) instead of silently selecting the complementary wedge.
#[test]
fn a_closed_form_fit_reports_convergence_and_a_bad_hint_is_refused() {
    let mut rng = Rng(22);
    let plane = fit_half_space(
        &BoundaryPoints::from_points(plane_points(&mut rng, DVec3::Z, 1.0, 20, 0.01)),
        None,
    )
    .expect("a plane fit");
    assert!(plane.converged);

    let axis = DVec3::Z;
    let point = DVec3::ZERO;
    let a = sector_edge(&mut rng, point, axis, 0.4, 30, 0.01);
    let b = sector_edge(&mut rng, point, axis, 1.9, 30, 0.01);
    let bad = fit_sector(
        &BoundaryPoints::from_points(a),
        &BoundaryPoints::from_points(b),
        Some(axis),
        Some(DVec3::new(f64::NAN, 0.0, 0.0)),
    );
    assert_eq!(bad.err(), Some(ZoneFitError::BadHint));
}

/// The `Lsq` struct carries no `#[allow(dead_code)]` any more (the flag is read
/// in production), and the test below pins the flag it stands for.
/// `Lsq::converged` reports whether the iteration stopped on its tolerance (true)
/// or on the iteration cap (false). It is read in production (the fits carry it as their
/// `converged`), so `Lsq` needs no `#[allow(dead_code)]`, and the flag must tell the two stops
/// apart: a circle fitted from a far start converges with room to iterate and does not with a
/// single iteration.
#[test]
fn the_least_squares_flag_tells_a_tolerance_stop_from_the_iteration_cap() {
    let pts: Vec<(f64, f64)> = (0..24)
        .map(|i| {
            let t = TAU * f64::from(i) / 24.0;
            (3.0f64.mul_add(t.cos(), 2.0), 3.0f64.mul_add(t.sin(), -1.0))
        })
        .collect();
    let residuals = |x: &[f64], out: &mut Vec<f64>| {
        out.clear();
        for (px, py) in &pts {
            out.push((px - x[0]).hypot(py - x[1]) - x[2]);
        }
    };
    let start = [1.0, 0.0, 2.0];
    let capped = least_squares(&start, pts.len(), &[1e-6; 3], 1, &residuals);
    assert!(
        !capped.converged,
        "one iteration cannot reach the tolerance"
    );
    let free = least_squares(&start, pts.len(), &[1e-6; 3], 60, &residuals);
    assert!(free.converged);
    assert!((free.x[2] - 3.0).abs() < 1e-6, "{:?}", free.x);
}

// ---------------------------------------------------------------------------------------------
// Edits that keep a zone where it is
// ---------------------------------------------------------------------------------------------

/// The world direction of the angle `theta` about `axis`, measured from the kernels' reference.
fn direction_at(axis: DVec3, theta: f64) -> DVec3 {
    let (u, v) = axis_reference(axis);
    u * theta.cos() + v * theta.sin()
}

/// A `SetDirection` across the reference switch keeps a sector and a prism in place.
#[test]
fn turning_the_axis_across_the_reference_switch_keeps_a_sector_and_a_prism_in_place() {
    // The reference direction changes seed from X to Y at |axis.x| = 0.9: these two axes lie on
    // either side of it, a couple of degrees apart.
    let before = DVec3::new(0.89, 0.456, 0.0).normalize();
    let after = DVec3::new(0.91, 0.415, 0.0).normalize();
    assert!(before.x < 0.9 && after.x > 0.9);
    let turn = DQuat::from_rotation_arc(before, after);

    let mut zoned = ZonedAbsorption::new(band(0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::Sector {
            axis_point: DVec3::ZERO,
            axis_dir: before,
            angle_from: 0.2,
            angle_to: 1.2,
        },
        absorption: band(0.2),
    });
    zoned.zones.push(Zone {
        shape: ZoneShape::CoaxialPrism {
            axis_point: DVec3::ZERO,
            axis_dir: before,
            n_sides: 3,
            r_in: 0.0,
            r_out: 2.0,
            phase: 0.3,
        },
        absorption: band(0.3),
    });
    let mut moved = zoned.clone();
    for zone in 1..=2 {
        moved = apply(
            &moved,
            &ZoneEdit::SetDirection {
                zone,
                direction: after,
            },
        )
        .expect("a direction");
    }

    // The edges of the wedge turn with the axis along the shortest way.
    match moved.zones[0].shape {
        ZoneShape::Sector {
            angle_from,
            angle_to,
            ..
        } => {
            for (old, new) in [(0.2, angle_from), (1.2, angle_to)] {
                let expected = turn * direction_at(before, old);
                assert!(
                    (direction_at(after, new) - expected).length() < 1e-9,
                    "edge {old} -> {new}"
                );
            }
            // A point inside the wedge stays inside it.
            // Far enough out to be beyond the prism (zone 2) in every direction.
            let inside = direction_at(before, 0.7) * 6.0;
            let kernel = ZoneKernel::new(&moved);
            assert_eq!(kernel.zone_index_at(turn * inside), 1);
        }
        _ => panic!("not a sector"),
    }
    // The first face of the prism turns the same way.
    match moved.zones[1].shape {
        ZoneShape::CoaxialPrism { phase, .. } => {
            let (u, v) = axis_reference(after);
            let face = polygon_normals(3, phase, u, v)[0];
            let (u_before, v_before) = axis_reference(before);
            let expected = turn * polygon_normals(3, 0.3, u_before, v_before)[0];
            assert!(
                (face - expected).length() < 1e-9,
                "{face:?} against {expected:?}"
            );
        }
        _ => panic!("not a prism"),
    }
    // A locked phase keeps its number.
    let (_, locks) = apply_with_locks(
        &zoned,
        &ZoneLocks::new(),
        &ZoneEdit::Lock {
            zone: 2,
            parameter: ZoneParameter::Phase,
        },
    )
    .expect("a lock");
    let (kept, _) = apply_with_locks(
        &zoned,
        &locks,
        &ZoneEdit::SetDirection {
            zone: 2,
            direction: after,
        },
    )
    .expect("a direction");
    assert_eq!(
        parameter_value(&kept.zones[1].shape, ZoneParameter::Phase),
        Some(0.3)
    );
}

#[test]
fn the_leave_one_view_out_residual_covers_slabs_and_cylinders() {
    let mut rng = Rng(31);
    let normal = DVec3::new(0.6, 0.0, 0.8);
    let a = plane_points(&mut rng, normal, 1.0, 30, 0.01);
    let b = plane_points(&mut rng, normal, 3.5, 30, 0.01);
    let mut first = BoundaryPoints::from_points(a.clone());
    let mut second = BoundaryPoints::from_points(b.clone());
    for view in 0..3 {
        let looser_a = a.iter().map(|p| *p + rng.noise(0.02)).collect();
        let looser_b = b.iter().map(|p| *p + rng.noise(0.02)).collect();
        first = first.with_left_out(view, looser_a);
        second = second.with_left_out(view, looser_b);
    }
    let slab = fit_slab(&first, &second).expect("a slab fit");
    let lovo = slab
        .leave_one_view_out_rms
        .expect("left-out sets were given");
    assert!(lovo < 0.1, "slab leave-one-view-out rms {lovo}");

    let surface_points = cylinder_points(
        &mut rng,
        &CylinderSample {
            point: DVec3::ZERO,
            axis: DVec3::Z,
            radius: 3.0,
            half_length: 6.0,
            count: 80,
            arc: (0.0, TAU),
            sigma: 0.01,
        },
    );
    let mut points = BoundaryPoints::from_points(surface_points.clone());
    for view in 0..3 {
        let looser = surface_points
            .iter()
            .map(|p| *p + rng.noise(0.02))
            .collect();
        points = points.with_left_out(view, looser);
    }
    let cylinder = fit_cylinder(&points, None, RadialRole::Core).expect("a cylinder fit");
    let lovo = cylinder
        .leave_one_view_out_rms
        .expect("left-out sets were given");
    assert!(lovo < 0.1, "cylinder leave-one-view-out rms {lovo}");
}

/// The sector fit takes two point sets (one per edge) and reports the leave-one-view-out
/// residual over both; without left-out sets there is none.
#[test]
fn the_leave_one_view_out_residual_covers_the_two_sets_of_a_sector() {
    let mut rng = Rng(32);
    let axis = DVec3::new(0.1, -0.2, 1.0).normalize();
    let point = DVec3::new(0.5, 0.5, 0.0);
    let a = sector_edge(&mut rng, point, axis, 0.4, 50, 0.01);
    let b = sector_edge(&mut rng, point, axis, 1.9, 50, 0.01);
    let (u, v) = axis_reference(axis);
    let inside = point + (u * 1.15_f64.cos() + v * 1.15_f64.sin()) * 3.0;
    let plain = fit_sector(
        &BoundaryPoints::from_points(a.clone()),
        &BoundaryPoints::from_points(b.clone()),
        None,
        Some(inside),
    )
    .expect("a sector fit");
    assert!(plain.leave_one_view_out_rms.is_none());
    let (mut first, mut second) = (
        BoundaryPoints::from_points(a.clone()),
        BoundaryPoints::from_points(b.clone()),
    );
    for view in 0..3 {
        first = first.with_left_out(view, a.iter().map(|p| *p + rng.noise(0.02)).collect());
        second = second.with_left_out(view, b.iter().map(|p| *p + rng.noise(0.02)).collect());
    }
    let fit = fit_sector(&first, &second, None, Some(inside)).expect("a sector fit");
    let lovo = fit
        .leave_one_view_out_rms
        .expect("left-out sets were given");
    assert!(lovo < 0.1, "sector leave-one-view-out rms {lovo}");
}

#[test]
fn the_overlay_follows_a_turned_and_shifted_zone_frame() {
    // The half space `x >= 0` of the zone frame, turned a quarter turn about Z and moved to
    // y = 3: in the mesh it is the plane y = 3.
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let mut zoned = bicolour(0.0);
    zoned.frame = ZoneFrame {
        rotation: DQuat::from_rotation_z(PI / 2.0),
        translation: DVec3::new(0.0, 3.0, 0.0),
    };
    let traces = surface_traces(&zoned, &mesh, &OverlayOptions::default());
    assert_eq!(traces.len(), 1);
    for p in &traces[0].points {
        assert!((p.y - 3.0).abs() < 1e-9, "off the plane y = 3: {p:?}");
    }
}

/// A side count outside the range is the kernels' `BadSideCount`, not "no such parameter".
#[test]
fn a_side_count_out_of_range_is_a_bad_side_count_not_a_missing_parameter() {
    let mut zoned = ZonedAbsorption::new(band(0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::CoaxialPrism {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            n_sides: 6,
            r_in: 0.0,
            r_out: 2.0,
            phase: 0.0,
        },
        absorption: band(0.3),
    });
    for value in [5000.0, -3.0, 2.0, 13.0] {
        assert!(
            matches!(
                apply(
                    &zoned,
                    &ZoneEdit::SetParameter {
                        zone: 1,
                        parameter: ZoneParameter::NSides,
                        value,
                    }
                ),
                Err(ZoneEditError::Invalid(ZoningError::BadSideCount {
                    zone: 1,
                    ..
                }))
            ),
            "side count {value}"
        );
    }
    // A shape without sides still has no such parameter.
    assert!(matches!(
        apply(
            &two_zones(),
            &ZoneEdit::SetParameter {
                zone: 2,
                parameter: ZoneParameter::NSides,
                value: 5000.0
            }
        ),
        Err(ZoneEditError::NoSuchParameter { zone: 2, .. })
    ));
}

/// The subdivision depth follows the curvature, so a curved boundary is drawn within the
/// tolerance (0.02 mm, where a fixed depth of 4 left 0.03 mm on this cube), and a huge
/// `max_subdivision` is limited, not followed.
#[test]
fn a_curved_boundary_is_drawn_within_the_tolerance_and_the_depth_is_bounded() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let mut z = ZonedAbsorption::new(band(0.05));
    z.zones.push(tube(0.0, 3.0));
    let traces = surface_traces(&z, &mesh, &OverlayOptions::default());
    assert!(!traces.is_empty(), "the surface is traced");
    for trace in &traces {
        for p in &trace.points {
            assert!(
                (p.x.hypot(p.y) - 3.0).abs() < 0.02,
                "radius {}",
                p.x.hypot(p.y)
            );
        }
    }
    // A depth of a million levels is limited, not followed.
    let wild = OverlayOptions {
        max_subdivision: u32::MAX,
        ..OverlayOptions::default()
    };
    assert!(
        !surface_traces(&z, &mesh, &wild).is_empty(),
        "the surface is traced"
    );
}
