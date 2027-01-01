//! Tests for the zoning types and path-length kernels.
//!
//! Property tests use fixed seeds (a splitmix64 generator, no dependency).

use super::{
    MAX_ZONES, Zone, ZoneAbsorption, ZoneFrame, ZoneKernel, ZoneShape, ZonedAbsorption,
    axis_reference,
    hand_computed_tests::band,
    test_support::{Rng, absorb, build as build_in_frame, cube_shape, test_frame, unit},
    zone_lengths, zone_lengths_f32,
};
use crate::optics::{
    absorption::AbsorptionTensor,
    birefringence::{AbsorptionTensor3, alpha_axis_from_turn},
    raytracer::spectral_absorption,
};
use glam::{DQuat, DVec3, Vec3};
use std::f64::consts::{PI, TAU};

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// A base plus the given shapes in order, in the shared test frame.
pub(super) fn build(shapes: Vec<ZoneShape>, softness: f32) -> ZonedAbsorption {
    build_in_frame(shapes, test_frame(), softness)
}

pub(super) fn one_zone(shape: ZoneShape) -> ZonedAbsorption {
    let mut z = ZonedAbsorption::new(absorb(0.1));
    z.zones.push(Zone {
        shape,
        absorption: absorb(0.2),
    });
    z
}

fn analytic_shapes() -> Vec<(&'static str, Vec<ZoneShape>)> {
    let cylinder = ZoneShape::CoaxialCylinder {
        axis_point: DVec3::new(0.3, 0.1, -0.2),
        axis_dir: unit(0.2, -0.5, 0.9),
        r_in: 0.5,
        r_out: 1.4,
    };
    vec![
        (
            "half space",
            vec![ZoneShape::HalfSpace {
                normal: unit(0.3, 0.5, 0.8),
                offset: 0.2,
            }],
        ),
        (
            "slab",
            vec![ZoneShape::Slab {
                normal: unit(-0.6, 0.2, 0.7),
                offset_min: -0.4,
                offset_max: 0.9,
            }],
        ),
        ("tube", vec![cylinder]),
        (
            "prism 3",
            vec![ZoneShape::CoaxialPrism {
                axis_point: DVec3::new(0.1, -0.2, 0.0),
                axis_dir: unit(-0.4, 0.3, 0.8),
                n_sides: 3,
                r_in: 0.0,
                r_out: 1.0,
                phase: 0.4,
            }],
        ),
        (
            "prism 6 tube",
            vec![ZoneShape::CoaxialPrism {
                axis_point: DVec3::ZERO,
                axis_dir: unit(0.7, 0.1, -0.3),
                n_sides: 6,
                r_in: 0.5,
                r_out: 1.5,
                phase: 0.1,
            }],
        ),
        (
            "sector narrow",
            vec![ZoneShape::Sector {
                axis_point: DVec3::ZERO,
                axis_dir: unit(0.1, 0.9, 0.4),
                angle_from: 0.3,
                angle_to: 1.3,
            }],
        ),
        (
            "sector wide",
            vec![ZoneShape::Sector {
                axis_point: DVec3::new(0.2, 0.0, 0.1),
                axis_dir: unit(0.5, -0.4, 0.6),
                angle_from: -1.0,
                angle_to: 3.2,
            }],
        ),
        (
            "three overlapping",
            vec![
                ZoneShape::HalfSpace {
                    normal: unit(0.1, 0.2, 1.0),
                    offset: -0.3,
                },
                ZoneShape::CoaxialCylinder {
                    axis_point: DVec3::ZERO,
                    axis_dir: unit(1.0, 0.3, 0.2),
                    r_in: 0.0,
                    r_out: 1.2,
                },
                ZoneShape::Slab {
                    normal: unit(0.0, 1.0, 0.2),
                    offset_min: -0.5,
                    offset_max: 0.6,
                },
            ],
        ),
    ]
}

/// The fixtures; mesh fixtures only when sharp (a mesh shell has sharp edges only).
fn fixtures(softness: f32) -> Vec<(&'static str, ZonedAbsorption)> {
    let mut out: Vec<(&'static str, ZonedAbsorption)> = analytic_shapes()
        .into_iter()
        .map(|(name, shapes)| (name, build(shapes, softness)))
        .collect();
    if softness == 0.0 {
        let cube = cube_shape(DVec3::new(0.2, -0.1, 0.3), 1.1);
        out.push(("cube shell", build(vec![cube.clone()], 0.0)));
        out.push((
            "cube shell and tube",
            build(
                vec![
                    cube,
                    ZoneShape::CoaxialCylinder {
                        axis_point: DVec3::ZERO,
                        axis_dir: unit(0.3, 0.3, 1.0),
                        r_in: 0.0,
                        r_out: 0.8,
                    },
                ],
                0.0,
            ),
        ));
    }
    out
}

pub(super) fn assert_close(name: &str, got: &[f64], want: &[f64], tol: f64) {
    for (k, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(
            (g - w).abs() <= tol,
            "{name}: zone {k}: got {g}, want {w} (tol {tol})"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Brute-force reference (independent of the kernels' interval algebra)
// ---------------------------------------------------------------------------------------------

pub(super) fn depth_of(shape: &ZoneShape, local: DVec3, sharp: bool) -> f64 {
    match shape {
        ZoneShape::HalfSpace { normal, offset } => normal.dot(local) - offset,
        ZoneShape::Slab {
            normal,
            offset_min,
            offset_max,
        } => {
            let along = normal.dot(local);
            (along - offset_min).min(offset_max - along)
        }
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_in,
            r_out,
        } => {
            let rel = local - *axis_point;
            let radius = (rel - *axis_dir * rel.dot(*axis_dir)).length();
            let outer = r_out - radius;
            if *r_in > 0.0 {
                outer.min(radius - r_in)
            } else {
                outer
            }
        }
        ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            n_sides,
            r_in,
            r_out,
            phase,
        } => {
            let (basis_u, basis_v) = axis_reference(*axis_dir);
            let rel = local - *axis_point;
            let (qx, qy) = (rel.dot(basis_u), rel.dot(basis_v));
            let mut support = f64::NEG_INFINITY;
            for k in 0..*n_sides {
                let side_angle = phase + TAU * f64::from(k) / f64::from(*n_sides);
                support = support.max(side_angle.sin().mul_add(qy, side_angle.cos() * qx));
            }
            let outer = r_out - support;
            if *r_in > 0.0 {
                outer.min(support - r_in)
            } else {
                outer
            }
        }
        ZoneShape::Sector {
            axis_point,
            axis_dir,
            angle_from,
            angle_to,
        } => {
            let (basis_u, basis_v) = axis_reference(*axis_dir);
            let rel = local - *axis_point;
            let (qx, qy) = (rel.dot(basis_u), rel.dot(basis_v));
            let span = angle_to - angle_from;
            if span >= TAU - 1e-12 {
                return 1.0;
            }
            if sharp {
                let ang = (qy.atan2(qx) - angle_from).rem_euclid(TAU);
                return if ang <= span { 1.0 } else { -1.0 };
            }
            let (e0x, e0y) = (angle_from.cos(), angle_from.sin());
            let (e1x, e1y) = (angle_to.cos(), angle_to.sin());
            if span <= PI {
                f64::mul_add(e0y, -qx, e0x * qy).min(f64::mul_add(qy, -e1x, qx * e1y))
            } else {
                -(f64::mul_add(e1y, -qx, e1x * qy).min(f64::mul_add(qy, -e0x, qx * e0y)))
            }
        }
        ZoneShape::MeshShell { vertices, .. } => {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for vert in vertices {
                for i in 0..3 {
                    lo[i] = lo[i].min(vert[i]);
                    hi[i] = hi[i].max(vert[i]);
                }
            }
            let inside = (0..3).all(|i| local[i] >= lo[i] && local[i] <= hi[i]);
            if inside { 1.0 } else { -1.0 }
        }
    }
}

fn smooth(sd: f64, width: f64) -> f64 {
    if width > 0.0 {
        let x = (sd / width + 0.5).clamp(0.0, 1.0);
        x * x * 2.0f64.mul_add(-x, 3.0)
    } else if sd >= 0.0 {
        1.0
    } else {
        0.0
    }
}

fn brute_weights(z: &ZonedAbsorption, p: DVec3) -> [f64; MAX_ZONES + 1] {
    let local = z.frame.inverse_point(p);
    let width = f64::from(z.boundary_softness_mm);
    let mut out = [0.0; MAX_ZONES + 1];
    let mut rest = 1.0;
    for j in (0..z.zones.len()).rev() {
        let weight = smooth(depth_of(&z.zones[j].shape, local, width == 0.0), width);
        out[j + 1] = weight * rest;
        rest *= 1.0 - weight;
    }
    out[0] = rest;
    out
}

fn brute_lengths(
    z: &ZonedAbsorption,
    start: DVec3,
    end: DVec3,
    steps: usize,
) -> [f64; MAX_ZONES + 1] {
    let mut acc = [0.0; MAX_ZONES + 1];
    for i in 0..steps {
        let t = (i as f64 + 0.5) / steps as f64;
        let weights = brute_weights(z, start + (end - start) * t);
        for k in 0..=MAX_ZONES {
            acc[k] += weights[k];
        }
    }
    let scale = (end - start).length() / steps as f64;
    for v in &mut acc {
        *v *= scale;
    }
    acc
}

// ---------------------------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------------------------

#[test]
fn lengths_are_non_negative_and_sum_to_the_segment_length() {
    for softness in [0.0_f32, 0.15] {
        for (name, z) in fixtures(softness) {
            let mut rng = Rng(11);
            for _ in 0..200 {
                let a = rng.point(2.5);
                let b = rng.point(2.5);
                let l = zone_lengths(&z, a, b);
                let total = (b - a).length();
                assert!(
                    l.iter().all(|&x| x >= 0.0),
                    "{name} (softness {softness}): negative length {l:?}"
                );
                let sum: f64 = l.iter().sum();
                assert!(
                    (sum - total).abs() <= 1e-12 * total,
                    "{name} (softness {softness}): sum {sum} vs segment {total}"
                );
            }
        }
    }
}

#[test]
fn unused_zone_slots_stay_zero() {
    for (name, z) in fixtures(0.0) {
        let mut rng = Rng(5);
        for _ in 0..50 {
            let l = zone_lengths(&z, rng.point(2.5), rng.point(2.5));
            for (k, v) in l.iter().enumerate().skip(z.zones.len() + 1) {
                assert_eq!(*v, 0.0, "{name}: slot {k}");
            }
        }
    }
}

#[test]
fn lengths_are_invariant_under_a_rigid_motion_of_segment_and_zone_frame() {
    for softness in [0.0_f32, 0.15] {
        for (name, z) in fixtures(softness) {
            let mut rng = Rng(23);
            for _ in 0..50 {
                let rigid = ZoneFrame {
                    rotation: DQuat::from_axis_angle(rng.direction(), rng.range(0.0, TAU)),
                    translation: rng.point(3.0),
                };
                let moved = z.transformed(&rigid);
                let a = rng.point(2.5);
                let b = rng.point(2.5);
                let before = zone_lengths(&z, a, b);
                let after = zone_lengths(&moved, rigid.point(a), rigid.point(b));
                assert_close(
                    &format!("{name} (softness {softness})"),
                    &after,
                    &before,
                    1e-8,
                );
            }
        }
    }
}

#[test]
fn translating_only_the_zone_frame_shifts_the_zones_not_the_total() {
    // Pure translation of segment and frame together.
    for (name, z) in fixtures(0.0) {
        let mut rng = Rng(31);
        for _ in 0..30 {
            let shift = ZoneFrame {
                rotation: DQuat::IDENTITY,
                translation: rng.point(4.0),
            };
            let moved = z.transformed(&shift);
            let a = rng.point(2.5);
            let b = rng.point(2.5);
            assert_close(
                name,
                &zone_lengths(&moved, shift.point(a), shift.point(b)),
                &zone_lengths(&z, a, b),
                1e-8,
            );
        }
    }
}

#[test]
fn reversing_the_segment_gives_the_same_lengths() {
    for softness in [0.0_f32, 0.15] {
        for (name, z) in fixtures(softness) {
            let mut rng = Rng(41);
            for _ in 0..100 {
                let a = rng.point(2.5);
                let b = rng.point(2.5);
                assert_close(
                    &format!("{name} (softness {softness})"),
                    &zone_lengths(&z, b, a),
                    &zone_lengths(&z, a, b),
                    1e-10,
                );
            }
        }
    }
}

#[test]
fn agrees_with_brute_force_midpoint_sampling() {
    // 400_000 midpoints: each boundary crossing costs at most half a step, 1.25e-6 of the
    // segment, so even eight crossings stay under the 1e-5 relative (to the segment) bound.
    for softness in [0.0_f32, 0.15] {
        for (name, z) in fixtures(softness) {
            let mut rng = Rng(77);
            for _ in 0..3 {
                let a = rng.point(2.5);
                let b = rng.point(2.5);
                let exact = zone_lengths(&z, a, b);
                let brute = brute_lengths(&z, a, b, 400_000);
                assert_close(
                    &format!("{name} (softness {softness})"),
                    &exact,
                    &brute,
                    1e-5 * (b - a).length(),
                );
            }
        }
    }
}

#[test]
fn f32_twin_matches_f64_within_1e_4() {
    for softness in [0.0_f32, 0.15] {
        for (name, z) in fixtures(softness) {
            let Some(_) = zone_lengths_f32(&z, Vec3::ZERO, Vec3::X) else {
                continue; // mesh shells are f64 only
            };
            let mut rng = Rng(59);
            for _ in 0..100 {
                // Round the endpoints to f32 first so both precisions see the same segment.
                let a = rng.point(2.5).as_vec3();
                let b = rng.point(2.5).as_vec3();
                let l32 = zone_lengths_f32(&z, a, b).expect("no mesh");
                let l64 = zone_lengths(&z, a.as_dvec3(), b.as_dvec3());
                let got: Vec<f64> = l32.iter().map(|&x| f64::from(x)).collect();
                assert_close(
                    &format!("{name} (softness {softness})"),
                    &got,
                    &l64,
                    1e-4 * f64::from((b - a).length()),
                );
            }
        }
    }
}

#[test]
fn f32_twin_refuses_mesh_shells() {
    let z = build(vec![cube_shape(DVec3::ZERO, 1.0)], 0.0);
    assert!(zone_lengths_f32(&z, Vec3::ZERO, Vec3::X).is_none());
}

#[test]
fn tiny_softness_converges_to_the_sharp_result() {
    for (name, sharp) in fixtures(0.0) {
        if sharp
            .zones
            .iter()
            .any(|zone| matches!(zone.shape, ZoneShape::MeshShell { .. }))
        {
            continue;
        }
        let mut soft = sharp.clone();
        soft.boundary_softness_mm = 1e-6;
        let mut rng = Rng(67);
        for _ in 0..20 {
            let a = rng.point(2.5);
            let b = rng.point(2.5);
            assert_close(
                name,
                &zone_lengths(&soft, a, b),
                &zone_lengths(&sharp, a, b),
                1e-5 * (b - a).length(),
            );
        }
    }
}

#[test]
fn scaling_the_zoning_scales_the_lengths() {
    let factor = 1.7;
    for softness in [0.0_f32, 0.15] {
        for (name, z) in fixtures(softness) {
            let scaled = z.scaled(factor);
            assert_eq!(scaled.validate(), Ok(()), "{name}");
            let mut rng = Rng(83);
            for _ in 0..30 {
                let a = rng.point(2.5);
                let b = rng.point(2.5);
                let base = zone_lengths(&z, a, b);
                let want: Vec<f64> = base.iter().map(|v| v * factor).collect();
                assert_close(
                    &format!("{name} (softness {softness})"),
                    &zone_lengths(&scaled, a * factor, b * factor),
                    &want,
                    1e-6,
                );
            }
        }
    }
}

#[test]
fn a_kernel_built_once_equals_the_one_shot_function() {
    for (name, z) in fixtures(0.15) {
        let kernel = ZoneKernel::new(&z);
        let mut rng = Rng(91);
        for _ in 0..20 {
            let a = rng.point(2.5);
            let b = rng.point(2.5);
            assert_eq!(kernel.lengths(a, b), zone_lengths(&z, a, b), "{name}");
        }
    }
}

#[test]
fn no_zones_and_degenerate_segments() {
    let z = ZonedAbsorption::new(absorb(0.1));
    let l = zone_lengths(&z, DVec3::new(1.0, 2.0, 3.0), DVec3::new(4.0, 6.0, 3.0));
    assert_close("base only", &l, &[5.0, 0.0, 0.0, 0.0, 0.0], 1e-12);
    for (name, fixture) in fixtures(0.0) {
        let p = DVec3::new(0.2, 0.3, 0.4);
        assert_eq!(zone_lengths(&fixture, p, p), [0.0; MAX_ZONES + 1], "{name}");
    }
}

#[test]
fn frames_compose_and_invert() {
    let mut rng = Rng(101);
    for _ in 0..50 {
        let a = ZoneFrame {
            rotation: DQuat::from_axis_angle(rng.direction(), rng.range(0.0, TAU)),
            translation: rng.point(3.0),
        };
        let b = ZoneFrame {
            rotation: DQuat::from_axis_angle(rng.direction(), rng.range(0.0, TAU)),
            translation: rng.point(3.0),
        };
        let p = rng.point(2.0);
        let composed = a.compose(&b).point(p);
        let stepwise = a.point(b.point(p));
        assert!((composed - stepwise).length() < 1e-12);
        let back = a.inverse().point(a.point(p));
        assert!((back - p).length() < 1e-12);
        assert!((a.inverse_point(a.point(p)) - p).length() < 1e-12);
    }
    let rv = [0.1, -0.2, 0.3];
    let from_vec = ZoneFrame::from_rotation_vector(rv, [1.0, 2.0, 3.0]);
    let q = DQuat::from_scaled_axis(DVec3::from_array(rv));
    assert!((from_vec.rotation.dot(q) - 1.0).abs() < 1e-12);
}

// ---------------------------------------------------------------------------------------------
// Frame, scaling, sectors, oriented midpoint, mesh through vertices
// ---------------------------------------------------------------------------------------------

#[test]
fn along_axis_snaps_to_the_identity_and_ignores_the_sign_of_the_line() {
    for axis in [DVec3::Y, -DVec3::Y, DVec3::ZERO, DVec3::NAN] {
        assert_eq!(ZoneFrame::along_axis(axis), ZoneFrame::IDENTITY, "{axis:?}");
    }
    for v in [
        DVec3::new(0.3, 0.8, 0.5),
        DVec3::X,
        DVec3::Z,
        DVec3::new(1.0, 0.0, -1e-13),
    ] {
        let frame = ZoneFrame::along_axis(v);
        assert_eq!(frame, ZoneFrame::along_axis(-v), "{v:?}");
        // Every axis here is already in the canonical half space, so the +Y of the zones goes
        // onto the axis itself.
        let mapped = frame.rotation * DVec3::Y;
        assert!(
            (mapped - v.normalize()).length() < 1e-12,
            "{v:?}: {mapped:?}"
        );
        assert!((frame.rotation * DVec3::X).y.abs() < 1e-12, "{v:?}");
    }
}

/// The sign of a sector's signed depth is the wedge, and it is zero on the two bounding rays.
#[test]
fn a_sector_depth_is_positive_exactly_inside_its_wedge_and_zero_on_its_rays() {
    let (u, v) = axis_reference(DVec3::Z);
    let on_ring = |angle: f64| (u * angle.cos() + v * angle.sin()) * 0.7;
    let spans = [
        (0.0, 1.5 * PI),
        (0.3, 0.3 + 200f64.to_radians()),
        (0.3, 0.3 + 100f64.to_radians()),
    ];
    for (from, to) in spans {
        let z = build_in_frame(
            vec![ZoneShape::Sector {
                axis_point: DVec3::ZERO,
                axis_dir: DVec3::Z,
                angle_from: from,
                angle_to: to,
            }],
            ZoneFrame::IDENTITY,
            0.0,
        );
        let kernel = ZoneKernel::new(&z);
        for k in 0..72 {
            let angle = TAU * (f64::from(k) + 0.5) / 72.0;
            let inside = (angle - from).rem_euclid(TAU) <= to - from;
            let depth = kernel.depth_at(0, on_ring(angle));
            assert_eq!(
                depth > 0.0,
                inside,
                "sector [{from}, {to}] at {angle}: depth {depth}"
            );
        }
        for ray in [from, to] {
            let depth = kernel.depth_at(0, on_ring(ray));
            assert!(
                depth.abs() < 1e-12,
                "sector [{from}, {to}] ray {ray}: {depth}"
            );
        }
    }
}

#[test]
fn the_reference_of_an_axis_is_x_or_y_without_its_part_along_the_axis() {
    let close = |a: DVec3, b: DVec3| (a - b).length() < 1e-12;

    let (u, v) = axis_reference(DVec3::Z);
    assert!(close(u, DVec3::X) && close(v, DVec3::Y), "{u} {v}");
    let (u, v) = axis_reference(DVec3::X);
    assert!(close(u, DVec3::Y) && close(v, DVec3::Z), "{u} {v}");
    let (u, v) = axis_reference(-DVec3::X);
    assert!(close(u, DVec3::Y) && close(v, -DVec3::Z), "{u} {v}");

    // At the limit the X axis is still the seed, so `u` lies in the plane of X and the axis.
    let at_limit = DVec3::new(0.9, 0.19_f64.sqrt(), 0.0);
    let (u, _) = axis_reference(at_limit);
    assert!(u.x > 0.0, "{u}");
    let above = DVec3::new(0.91, 0.91_f64.mul_add(-0.91, 1.0).sqrt(), 0.0);
    let (u, _) = axis_reference(above);
    assert!(u.y > 0.0 && u.x < 0.0, "{u}");

    for axis in [DVec3::Z, DVec3::X, -DVec3::X, at_limit, above] {
        let (u, v) = axis_reference(axis);
        assert!((u.length() - 1.0).abs() < 1e-12, "{axis}");
        assert!(u.dot(axis).abs() < 1e-12, "{axis}");
        assert!(close(v, axis.cross(u)), "{axis}");
    }

    let (u, v) = axis_reference(DVec3::ZERO);
    assert!(u == DVec3::X && v == DVec3::ZERO, "{u} {v}");
}

#[test]
fn the_oriented_midpoint_reads_the_alpha_axis_of_a_biaxial_zone() {
    let tensor = AbsorptionTensor::biaxial(band(1.0), band(2.0), band(6.0));
    let zone = ZoneAbsorption::per_mm(tensor.clone());
    let lambda = 550.0f32;
    let o = spectral_absorption(&tensor.o_ray, lambda);
    let e = spectral_absorption(&tensor.e_ray, lambda);
    let b = spectral_absorption(
        tensor
            .beta_ray
            .as_ref()
            .expect("a biaxial tensor has a beta ray"),
        lambda,
    );
    let c = Vec3::new(0.3, 0.8, 0.5).normalize();
    let alpha = alpha_axis_from_turn(c, 40.0);
    let (eigen_a, eigen_b) = (Vec3::X, Vec3::Z);
    let tensor3 = AbsorptionTensor3::biaxial_oriented(o, b, e, c, Some(alpha));
    let want = f64::from(f32::midpoint(
        tensor3.quadratic_form(eigen_a),
        tensor3.quadratic_form(eigen_b),
    ));
    let got = zone.alpha_midpoint_oriented(550.0, eigen_a, eigen_b, c, Some(alpha));
    assert_eq!(got.to_bits(), want.to_bits());
    let completion = zone.alpha_midpoint_oriented(550.0, eigen_a, eigen_b, c, None);
    assert_eq!(
        completion.to_bits(),
        zone.alpha_midpoint(550.0, eigen_a, eigen_b, c).to_bits()
    );
    assert_ne!(got.to_bits(), completion.to_bits());
}

#[test]
fn a_segment_through_two_opposite_cube_vertices_is_split_without_loss() {
    let z = one_zone(cube_shape(DVec3::ZERO, 0.5));
    let kernel = ZoneKernel::new(&z);
    let lengths = kernel.lengths(DVec3::splat(-1.0), DVec3::splat(1.0));
    assert!(
        lengths.iter().all(|l| l.is_finite() && *l >= 0.0),
        "{lengths:?}"
    );
    let total: f64 = lengths.iter().sum();
    assert!(
        2.0_f64.mul_add(-3f64.sqrt(), total).abs() < 1e-12,
        "sum {total}"
    );
    assert!(
        (lengths[1] - 3f64.sqrt()).abs() < 1e-9,
        "inside {}",
        lengths[1]
    );
}
