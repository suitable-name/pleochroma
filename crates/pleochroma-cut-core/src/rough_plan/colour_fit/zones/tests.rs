//! Tests of the zone geometry.
//!
//! The primitive fits on noisy synthetic points with fixed seeds, the editing backend, the
//! overlay on a cube, and the Gauss-Newton loop of the refinement with an analytic residual. The
//! tests that need the forward tracer and the solver are in `tests_pipeline`.

use std::{
    f64::consts::{PI, TAU},
    sync::atomic::AtomicBool,
};

use glam::{DMat3, DQuat, DVec3};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{
        Zone, ZoneAbsorption, ZoneFrame, ZoneKernel, ZoneShape, ZonedAbsorption, ZoningError,
        axis_reference,
    },
};

use super::{
    BoundaryPoints, OverlayOptions, RadialRole, RefineError, RefineOptions, ZoneEdit,
    ZoneEditError, ZoneFitError, ZoneLocks, ZoneParameter, apply, apply_with_locks, fit_cylinder,
    fit_half_space, fit_prism, fit_sector, fit_slab,
    geometry::{least_squares, polygon_normals, solve_linear, sym_eigen3},
    overlay::surface_traces,
    parameter_value, project_overlay,
    refine::{Evaluation, detached_zones, refine_with},
    test_support::Rng,
};
use crate::rough_plan::locate::{Projection, RigProfile, Rigid, Scene, ViewPose, box_mesh};

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn line_distance(p: DVec3, point: DVec3, dir: DVec3) -> f64 {
    let q = p - point;
    (q - dir * q.dot(dir)).length()
}

fn angle_gap(a: f64, b: f64, period: f64) -> f64 {
    let d = (a - b).rem_euclid(period);
    d.min(period - d)
}

fn plane_points(rng: &mut Rng, normal: DVec3, offset: f64, count: usize, sigma: f64) -> Vec<DVec3> {
    let (u, v) = axis_reference(normal);
    (0..count)
        .map(|_| {
            let (a, b) = (rng.range(-5.0, 5.0), rng.range(-5.0, 5.0));
            normal * offset + u * a + v * b + rng.noise(sigma)
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Numerics
// ---------------------------------------------------------------------------------------------

#[test]
fn the_eigen_solver_recovers_a_known_spectrum() {
    let q = DQuat::from_axis_angle(DVec3::new(1.0, 2.0, -0.5).normalize(), 0.9);
    let r = DMat3::from_quat(q);
    let d = DMat3::from_diagonal(DVec3::new(1.0, 2.0, 5.0));
    let m = (r * d * r.transpose()).to_cols_array_2d();
    let (values, vectors) = sym_eigen3(m);
    for (value, expected) in values.iter().zip([1.0, 2.0, 5.0]) {
        assert!((value - expected).abs() < 1e-12, "eigenvalue {value}");
    }
    for (vector, column) in vectors.iter().zip([r.x_axis, r.y_axis, r.z_axis]) {
        assert!(vector.dot(column).abs() > 1.0 - 1e-12);
    }
    // A diagonal matrix needs no rotation and keeps the order.
    let (values, _) = sym_eigen3([[3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 2.0]]);
    assert_eq!(values, [1.0, 2.0, 3.0]);
}

#[test]
fn the_linear_solver_solves_and_reports_a_singular_system() {
    let mut a = vec![2.0, 1.0, 1.0, 3.0];
    let mut b = vec![5.0, 10.0];
    assert!(solve_linear(2, &mut a, &mut b));
    assert!((b[0] - 1.0).abs() < 1e-12 && (b[1] - 3.0).abs() < 1e-12);
    let mut s = vec![1.0, 2.0, 2.0, 4.0];
    let mut c = vec![1.0, 2.0];
    assert!(!solve_linear(2, &mut s, &mut c));
}

#[test]
fn the_gauss_newton_driver_fits_a_circle() {
    let mut rng = Rng(5);
    let pts: Vec<(f64, f64)> = (0..50)
        .map(|_| {
            let t = rng.range(0.0, TAU);
            (
                0.01f64.mul_add(rng.gauss(), 3.0f64.mul_add(t.cos(), 2.0)),
                0.01f64.mul_add(rng.gauss(), 3.0f64.mul_add(t.sin(), -1.0)),
            )
        })
        .collect();
    let residuals = |x: &[f64], out: &mut Vec<f64>| {
        out.clear();
        for (px, py) in &pts {
            out.push((px - x[0]).hypot(py - x[1]) - x[2]);
        }
    };
    let sol = least_squares(&[1.0, 0.0, 2.0], pts.len(), &[1e-6; 3], 60, &residuals);
    assert!((sol.x[0] - 2.0).abs() < 0.02 && (sol.x[1] + 1.0).abs() < 0.02);
    assert!((sol.x[2] - 3.0).abs() < 0.02);
    assert!(sol.converged);
}

// ---------------------------------------------------------------------------------------------
// Primitive fits (within 0.05 mm on noisy points)
// ---------------------------------------------------------------------------------------------

#[test]
fn a_plane_is_recovered_from_noisy_points() {
    let mut rng = Rng(1);
    let normal = DVec3::new(0.3, -0.5, 0.8).normalize();
    let pts = plane_points(&mut rng, normal, 1.7, 60, 0.01);
    let fit = fit_half_space(&BoundaryPoints::from_points(pts), Some(normal * 10.0))
        .expect("a plane fit");
    match fit.shape {
        ZoneShape::HalfSpace { normal: n, offset } => {
            assert!(n.dot(normal) > 0.9999, "normal {n:?}");
            assert!((offset - 1.7).abs() < 0.05, "offset {offset}");
        }
        other => panic!("not a half space: {other:?}"),
    }
    assert!(fit.rms_mm < 0.03, "rms {}", fit.rms_mm);
    assert_eq!(fit.per_point_residual.len(), 60);
    assert!(fit.leave_one_view_out_rms.is_none());
}

#[test]
fn the_plane_orientation_follows_the_hint_and_collinear_points_are_refused() {
    let mut rng = Rng(2);
    let normal = DVec3::Z;
    let pts = plane_points(&mut rng, normal, 0.0, 30, 0.0);
    let up = fit_half_space(
        &BoundaryPoints::from_points(pts.clone()),
        Some(DVec3::Z * 3.0),
    )
    .expect("up");
    let down =
        fit_half_space(&BoundaryPoints::from_points(pts), Some(DVec3::Z * -3.0)).expect("down");
    let z = |f: &super::FittedZoneShape| match f.shape {
        ZoneShape::HalfSpace { normal, .. } => normal.z,
        _ => f64::NAN,
    };
    assert!(z(&up) > 0.99 && z(&down) < -0.99);
    let line: Vec<DVec3> = (0..10)
        .map(|i| DVec3::new(f64::from(i), 0.0, 0.0))
        .collect();
    assert!(fit_half_space(&BoundaryPoints::from_points(line), None).is_err());
    assert!(fit_half_space(&BoundaryPoints::from_points(vec![DVec3::ZERO; 2]), None).is_err());
}

#[test]
fn the_leave_one_view_out_residual_is_reported_and_small_for_a_consistent_set() {
    let mut rng = Rng(3);
    let normal = DVec3::new(0.0, 1.0, 0.2).normalize();
    let pts = plane_points(&mut rng, normal, 2.0, 40, 0.01);
    let mut bp = BoundaryPoints::from_points(pts.clone());
    for view in 0..4 {
        let looser: Vec<DVec3> = pts.iter().map(|p| *p + rng.noise(0.02)).collect();
        bp = bp.with_left_out(view, looser);
    }
    let fit = fit_half_space(&bp, None).expect("a plane fit");
    let lovo = fit
        .leave_one_view_out_rms
        .expect("left-out sets were given");
    assert!(lovo < 0.1, "leave-one-view-out rms {lovo}");
}

#[test]
fn a_slab_is_recovered_from_two_polylines() {
    let mut rng = Rng(4);
    let normal = DVec3::new(0.6, 0.0, 0.8);
    let a = plane_points(&mut rng, normal, 1.0, 30, 0.01);
    let b = plane_points(&mut rng, normal, 3.5, 30, 0.01);
    let fit = fit_slab(
        &BoundaryPoints::from_points(b),
        &BoundaryPoints::from_points(a),
    )
    .expect("a slab fit");
    match fit.shape {
        ZoneShape::Slab {
            normal: n,
            offset_min,
            offset_max,
        } => {
            assert!(n.dot(normal) > 0.9999);
            assert!((offset_min - 1.0).abs() < 0.05, "min {offset_min}");
            assert!((offset_max - 3.5).abs() < 0.05, "max {offset_max}");
        }
        other => panic!("not a slab: {other:?}"),
    }
    assert_eq!(fit.per_point_residual.len(), 60);
    assert!(fit.rms_mm < 0.03);
    let same = fit_slab(
        &BoundaryPoints::from_points(plane_points(&mut rng, normal, 1.0, 10, 0.0)),
        &BoundaryPoints::from_points(plane_points(&mut rng, normal, 1.0, 10, 0.0)),
    );
    assert!(same.is_err(), "coincident planes must be refused");
}

/// The geometry of a noisy sample of a cylinder's surface.
struct CylinderSample {
    point: DVec3,
    axis: DVec3,
    radius: f64,
    half_length: f64,
    count: usize,
    arc: (f64, f64),
    sigma: f64,
}

fn cylinder_points(rng: &mut Rng, sample: &CylinderSample) -> Vec<DVec3> {
    let CylinderSample {
        point,
        axis,
        radius,
        half_length,
        count,
        arc,
        sigma,
    } = *sample;
    let (u, v) = axis_reference(axis);
    (0..count)
        .map(|_| {
            let theta = rng.range(arc.0, arc.1);
            let h = rng.range(-half_length, half_length);
            point + axis * h + (u * theta.cos() + v * theta.sin()) * radius + rng.noise(sigma)
        })
        .collect()
}

#[test]
fn a_cylinder_with_a_free_axis_is_recovered() {
    let mut rng = Rng(6);
    let axis = DVec3::new(0.2, 0.9, -0.3).normalize();
    let point = DVec3::new(1.0, -2.0, 0.5);
    let pts = cylinder_points(
        &mut rng,
        &CylinderSample {
            point,
            axis,
            radius: 3.0,
            half_length: 6.0,
            count: 150,
            arc: (0.0, TAU),
            sigma: 0.01,
        },
    );
    let fit = fit_cylinder(&BoundaryPoints::from_points(pts), None, RadialRole::Core)
        .expect("a cylinder fit");
    match fit.shape {
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_in,
            r_out,
        } => {
            assert_eq!(r_in, 0.0);
            assert!((r_out - 3.0).abs() < 0.05, "radius {r_out}");
            assert!(axis_dir.dot(axis).abs() > 0.9995, "axis {axis_dir:?}");
            assert!(line_distance(axis_point, point, axis) < 0.05);
        }
        other => panic!("not a cylinder: {other:?}"),
    }
    assert!(fit.rms_mm < 0.03);
}

#[test]
fn a_cylinder_with_a_fixed_axis_is_recovered_from_a_half_arc() {
    let mut rng = Rng(7);
    let axis = DVec3::new(0.0, 0.3, 1.0).normalize();
    let point = DVec3::new(-1.0, 0.5, 0.0);
    let pts = cylinder_points(
        &mut rng,
        &CylinderSample {
            point,
            axis,
            radius: 2.5,
            half_length: 4.0,
            count: 80,
            arc: (0.2, 0.2 + PI),
            sigma: 0.01,
        },
    );
    let fit = fit_cylinder(
        &BoundaryPoints::from_points(pts),
        Some(axis),
        RadialRole::Core,
    )
    .expect("a fixed-axis cylinder fit");
    match fit.shape {
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_out,
            ..
        } => {
            assert!(axis_dir.dot(axis) > 0.999_999, "the axis stays fixed");
            assert!((r_out - 2.5).abs() < 0.05, "radius {r_out}");
            assert!(line_distance(axis_point, point, axis) < 0.05);
        }
        other => panic!("not a cylinder: {other:?}"),
    }
}

#[test]
fn the_role_beyond_gives_a_tube_wall() {
    let mut rng = Rng(8);
    let axis = DVec3::Z;
    let pts = cylinder_points(
        &mut rng,
        &CylinderSample {
            point: DVec3::ZERO,
            axis,
            radius: 2.0,
            half_length: 3.0,
            count: 60,
            arc: (0.0, TAU),
            sigma: 0.005,
        },
    );
    let fit = fit_cylinder(
        &BoundaryPoints::from_points(pts.clone()),
        Some(axis),
        RadialRole::Beyond { r_out: 5.0 },
    )
    .expect("a tube");
    match fit.shape {
        ZoneShape::CoaxialCylinder { r_in, r_out, .. } => {
            assert!((r_in - 2.0).abs() < 0.05 && (r_out - 5.0).abs() < 1e-12);
        }
        other => panic!("not a cylinder: {other:?}"),
    }
    let too_small = fit_cylinder(
        &BoundaryPoints::from_points(pts),
        Some(axis),
        RadialRole::Beyond { r_out: 1.0 },
    );
    assert!(too_small.is_err());
}

/// The geometry of a noisy sample of a prism's side faces.
struct PrismSample {
    point: DVec3,
    axis: DVec3,
    sides: u32,
    apothem: f64,
    phase: f64,
    half_length: f64,
    count: usize,
    sigma: f64,
}

fn prism_points(rng: &mut Rng, sample: &PrismSample) -> Vec<DVec3> {
    let PrismSample {
        point,
        axis,
        sides,
        apothem,
        phase,
        half_length,
        count,
        sigma,
    } = *sample;
    let (u, v) = axis_reference(axis);
    let half_side = apothem * (PI / f64::from(sides)).tan() * 0.95;
    (0..count)
        .map(|index| {
            let side = u32::try_from(index).expect("test point counts fit in u32") % sides;
            let theta = phase + TAU * f64::from(side) / f64::from(sides);
            let normal = u * theta.cos() + v * theta.sin();
            let tangent = -u * theta.sin() + v * theta.cos();
            let across = rng.range(-half_side, half_side);
            let along = rng.range(-half_length, half_length);
            point + axis * along + normal * apothem + tangent * across + rng.noise(sigma)
        })
        .collect()
}

#[test]
fn a_hexagonal_prism_with_a_fixed_axis_recovers_apothem_and_phase() {
    let mut rng = Rng(9);
    let axis = DVec3::new(0.0, 0.3, 1.0).normalize();
    let point = DVec3::new(0.5, -0.5, 0.0);
    let pts = prism_points(
        &mut rng,
        &PrismSample {
            point,
            axis,
            sides: 6,
            apothem: 3.0,
            phase: 0.2,
            half_length: 5.0,
            count: 180,
            sigma: 0.01,
        },
    );
    let fit = fit_prism(
        &BoundaryPoints::from_points(pts),
        6,
        Some(axis),
        RadialRole::Core,
    )
    .expect("a prism fit");
    match fit.shape {
        ZoneShape::CoaxialPrism {
            axis_point,
            n_sides,
            r_out,
            phase,
            ..
        } => {
            assert_eq!(n_sides, 6);
            assert!((r_out - 3.0).abs() < 0.05, "apothem {r_out}");
            assert!(
                angle_gap(phase, 0.2, TAU / 6.0) < 0.02,
                "phase {phase} against 0.2"
            );
            assert!(line_distance(axis_point, point, axis) < 0.05);
        }
        other => panic!("not a prism: {other:?}"),
    }
    assert!(fit.rms_mm < 0.03);
}

#[test]
fn a_trigonal_prism_with_a_free_axis_is_recovered() {
    let mut rng = Rng(10);
    let axis = DVec3::new(0.1, -0.2, 1.0).normalize();
    let point = DVec3::new(0.0, 0.0, 0.0);
    let pts = prism_points(
        &mut rng,
        &PrismSample {
            point,
            axis,
            sides: 3,
            apothem: 2.5,
            phase: 1.0,
            half_length: 7.0,
            count: 150,
            sigma: 0.01,
        },
    );
    let fit = fit_prism(&BoundaryPoints::from_points(pts), 3, None, RadialRole::Core)
        .expect("a prism fit");
    match fit.shape {
        ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            r_out,
            phase,
            ..
        } => {
            assert!((r_out - 2.5).abs() < 0.05, "apothem {r_out}");
            assert!(axis_dir.dot(axis).abs() > 0.999, "axis {axis_dir:?}");
            assert!(line_distance(axis_point, point, axis) < 0.05);
            // The phase is measured in the frame of the FITTED axis, which differs from the true
            // one by a fraction of a degree: compare through the frame of the fitted axis.
            let (u, v) = axis_reference(axis_dir);
            let (tu, tv) = axis_reference(axis);
            let true_normal = tu * 1.0_f64.cos() + tv * 1.0_f64.sin();
            let true_phase = true_normal
                .dot(v)
                .atan2(true_normal.dot(u))
                .rem_euclid(TAU / 3.0);
            assert!(
                angle_gap(phase, true_phase, TAU / 3.0) < 0.03,
                "phase {phase}"
            );
        }
        other => panic!("not a prism: {other:?}"),
    }
    assert!(
        fit_prism(
            &BoundaryPoints::from_points(vec![]),
            2,
            None,
            RadialRole::Core
        )
        .is_err()
    );
}

fn sector_edge(
    rng: &mut Rng,
    point: DVec3,
    axis: DVec3,
    angle: f64,
    count: usize,
    sigma: f64,
) -> Vec<DVec3> {
    let (u, v) = axis_reference(axis);
    let along = u * angle.cos() + v * angle.sin();
    (0..count)
        .map(|_| {
            point + axis * rng.range(-4.0, 4.0) + along * rng.range(1.0, 5.0) + rng.noise(sigma)
        })
        .collect()
}

#[test]
fn a_sector_is_recovered_from_its_two_edges() {
    let mut rng = Rng(11);
    let axis = DVec3::new(0.1, -0.2, 1.0).normalize();
    let point = DVec3::new(0.5, 0.5, 0.0);
    let a = sector_edge(&mut rng, point, axis, 0.4, 50, 0.01);
    let b = sector_edge(&mut rng, point, axis, 1.9, 50, 0.01);
    let (u, v) = axis_reference(axis);
    let inside = point + (u * 1.15_f64.cos() + v * 1.15_f64.sin()) * 3.0;
    let fit = fit_sector(
        &BoundaryPoints::from_points(a.clone()),
        &BoundaryPoints::from_points(b.clone()),
        None,
        Some(inside),
    )
    .expect("a sector fit");
    match fit.shape {
        ZoneShape::Sector {
            axis_point,
            axis_dir,
            angle_from,
            angle_to,
        } => {
            assert!(axis_dir.dot(axis).abs() > 0.999, "axis {axis_dir:?}");
            assert!(line_distance(axis_point, point, axis) < 0.05);
            // The angles are measured in the frame of the fitted axis; the tilt is tiny.
            assert!(angle_gap(angle_from, 0.4, TAU) < 0.02, "from {angle_from}");
            assert!(angle_gap(angle_to, 1.9, TAU) < 0.02, "to {angle_to}");
            assert!(angle_to > angle_from && angle_to - angle_from < PI);
        }
        other => panic!("not a sector: {other:?}"),
    }
    // A hint on the other side selects the complementary wedge.
    let outside = point - (u * 1.15_f64.cos() + v * 1.15_f64.sin()) * 3.0;
    let other = fit_sector(
        &BoundaryPoints::from_points(a),
        &BoundaryPoints::from_points(b),
        Some(axis),
        Some(outside),
    )
    .expect("the complementary sector");
    match other.shape {
        ZoneShape::Sector {
            angle_from,
            angle_to,
            ..
        } => {
            assert!(
                ((angle_to - angle_from) - (TAU - 1.5)).abs() < 0.02,
                "span {}",
                angle_to - angle_from
            );
        }
        other => panic!("not a sector: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------

fn band(peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 40.0, peak,
    )]))
}

fn half_space(offset: f64) -> Zone {
    Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset,
        },
        absorption: band(0.2),
    }
}

fn tube(r_in: f64, r_out: f64) -> Zone {
    Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            r_in,
            r_out,
        },
        absorption: band(0.3),
    }
}

fn two_zones() -> ZonedAbsorption {
    let mut z = ZonedAbsorption::new(band(0.05));
    z.zones.push(half_space(0.0));
    z.zones.push(tube(0.0, 2.0));
    z
}

fn offset_of(z: &ZonedAbsorption, zone: usize) -> f64 {
    parameter_value(&z.zones[zone - 1].shape, ZoneParameter::Offset).expect("an offset")
}

// ---------------------------------------------------------------------------------------------
// Overlay fixture: a bicolor stone, the one half-space zone the overlay tests start from
// ---------------------------------------------------------------------------------------------

fn bicolour(offset: f64) -> ZonedAbsorption {
    let mut z = ZonedAbsorption::new(band(0.05));
    z.zones.push(half_space(offset));
    z
}

mod axis;
mod edit;
mod overlay;
mod refine;
mod refine_base;
