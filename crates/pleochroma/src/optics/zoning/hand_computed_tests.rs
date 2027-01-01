//! Hand-computed length cases, soft boundaries against the closed form, and pleochroic zones.

use super::{
    PleochroicMode, Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption, segment_optical_depth,
    segment_optical_depth_mode,
    test_support::{absorb, cube_shape},
    tests::{assert_close, one_zone},
    zone_lengths,
};
use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};
use glam::{DVec3, Vec3};
use std::f64::consts::{PI, TAU};

// ---------------------------------------------------------------------------------------------
// Hand-computed cases
// ---------------------------------------------------------------------------------------------

fn watermelon() -> ZonedAbsorption {
    // Base everywhere; zone 1: the bicolor half space z >= 0; zone 2: a solid trigonal prism
    // of apothem 1 around the z axis (side normals at 0, 120, 240 degrees from +X; the
    // reference direction of axis +Z is +X, the second +Y), overriding both.
    let mut z = ZonedAbsorption::new(absorb(0.1));
    z.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Z,
            offset: 0.0,
        },
        absorption: absorb(0.2),
    });
    z.zones.push(Zone {
        shape: ZoneShape::CoaxialPrism {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            n_sides: 3,
            r_in: 0.0,
            r_out: 1.0,
            phase: 0.0,
        },
        absorption: absorb(0.4),
    });
    assert_eq!(z.validate(), Ok(()));
    z
}

#[test]
fn watermelon_prism_in_a_bicolor_half_space_has_the_hand_computed_lengths() {
    let z = watermelon();
    let s3 = 3.0_f64.sqrt();

    // Along x at y = 0, z = +1: the triangle spans x in [-2, 1] (3 mm), the rest is the
    // half space. [base, half space, prism].
    let l = zone_lengths(&z, DVec3::new(-3.0, 0.0, 1.0), DVec3::new(3.0, 0.0, 1.0));
    assert_close("upper x line", &l, &[0.0, 3.0, 3.0, 0.0, 0.0], 1e-12);

    // The same line below the half space: the rest is the base.
    let l = zone_lengths(&z, DVec3::new(-3.0, 0.0, -1.0), DVec3::new(3.0, 0.0, -1.0));
    assert_close("lower x line", &l, &[3.0, 0.0, 3.0, 0.0, 0.0], 1e-12);

    // Along the axis: always inside the prism, which overrides the half space.
    let l = zone_lengths(&z, DVec3::new(0.0, 0.0, -2.0), DVec3::new(0.0, 0.0, 3.0));
    assert_close("axis", &l, &[0.0, 0.0, 5.0, 0.0, 0.0], 1e-12);

    // Along y at x = 0.5, z = 1 the prism chord is 5 / sqrt(3): the side normal at 120 degrees
    // bounds y by (1 + 0.25) / (sqrt(3) / 2), so the chord is twice that.
    let chord = 5.0 / s3;
    let l = zone_lengths(&z, DVec3::new(0.5, -3.0, 1.0), DVec3::new(0.5, 3.0, 1.0));
    assert_close("y line", &l, &[0.0, 6.0 - chord, chord, 0.0, 0.0], 1e-12);

    // A slanted line that leaves the base, enters the prism, crosses z = 0 inside it and
    // leaves into the half space: from (-3, 0, -1) to (3, 0, 1), parameter t:
    //   t in [0, 1/6]   base          (x < -2, z < 0)
    //   t in [1/6, 2/3] prism         (x in [-2, 1])
    //   t in [2/3, 1]   half space    (x > 1, z > 0)
    let a = DVec3::new(-3.0, 0.0, -1.0);
    let b = DVec3::new(3.0, 0.0, 1.0);
    let len = (b - a).length();
    let l = zone_lengths(&z, a, b);
    assert_close(
        "slanted line",
        &l,
        &[len / 6.0, len / 3.0, len / 2.0, 0.0, 0.0],
        1e-12,
    );
}

#[test]
fn watermelon_optical_depth_is_the_alpha_weighted_sum() {
    let z = watermelon();
    let a = DVec3::new(-3.0, 0.0, 1.0);
    let b = DVec3::new(3.0, 0.0, 1.0);
    let expected = f64::mul_add(f64::from(0.4_f32), 3.0, f64::from(0.2_f32) * 3.0);
    let got = segment_optical_depth(&z, a, b, 550.0);
    assert!((got - expected).abs() < 1e-9, "got {got}, want {expected}");

    let a = DVec3::new(-3.0, 0.0, -1.0);
    let b = DVec3::new(3.0, 0.0, 1.0);
    let len = (b - a).length();
    let expected =
        len * (f64::from(0.1_f32) / 6.0 + f64::from(0.2_f32) / 3.0 + f64::from(0.4_f32) / 2.0);
    let got = segment_optical_depth(&z, a, b, 550.0);
    assert!((got - expected).abs() < 1e-9, "got {got}, want {expected}");
}

#[test]
fn simple_shapes_have_the_hand_computed_lengths() {
    // Slab z in [0, 1].
    let z = one_zone(ZoneShape::Slab {
        normal: DVec3::Z,
        offset_min: 0.0,
        offset_max: 1.0,
    });
    let l = zone_lengths(&z, DVec3::new(0.0, 0.0, -1.0), DVec3::new(0.0, 0.0, 2.0));
    assert_close("slab", &l, &[2.0, 1.0, 0.0, 0.0, 0.0], 1e-12);

    // Tube r in [1, 2] about z: along x through the axis the core goes to the base.
    let z = one_zone(ZoneShape::CoaxialCylinder {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        r_in: 1.0,
        r_out: 2.0,
    });
    let l = zone_lengths(&z, DVec3::new(-3.0, 0.0, 0.0), DVec3::new(3.0, 0.0, 0.0));
    assert_close("tube", &l, &[4.0, 2.0, 0.0, 0.0, 0.0], 1e-12);

    // First-quadrant sector about +Z (reference direction +X, second +Y).
    let z = one_zone(ZoneShape::Sector {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        angle_from: 0.0,
        angle_to: PI / 2.0,
    });
    let l = zone_lengths(&z, DVec3::new(-2.0, 1.0, 0.0), DVec3::new(2.0, 1.0, 0.0));
    assert_close("sector", &l, &[2.0, 2.0, 0.0, 0.0, 0.0], 1e-12);

    // Three-quarter sector (everything but the fourth quadrant), a span above pi.
    let z = one_zone(ZoneShape::Sector {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        angle_from: 0.0,
        angle_to: 1.5 * PI,
    });
    let l = zone_lengths(&z, DVec3::new(-2.0, -1.0, 0.0), DVec3::new(2.0, -1.0, 0.0));
    assert_close("wide sector", &l, &[2.0, 2.0, 0.0, 0.0, 0.0], 1e-12);

    // Full turn: all space.
    let z = one_zone(ZoneShape::Sector {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        angle_from: 0.0,
        angle_to: TAU,
    });
    let l = zone_lengths(&z, DVec3::new(-2.0, -1.0, 0.0), DVec3::new(2.0, -1.0, 0.0));
    assert_close("full sector", &l, &[0.0, 4.0, 0.0, 0.0, 0.0], 1e-12);
}

#[test]
fn mesh_cube_has_the_hand_computed_lengths_including_through_an_edge() {
    let z = one_zone(cube_shape(DVec3::ZERO, 1.0));
    assert_eq!(z.validate(), Ok(()));
    // Straight through two faces.
    let l = zone_lengths(&z, DVec3::new(-3.0, 0.2, 0.1), DVec3::new(3.0, 0.2, 0.1));
    assert_close("through faces", &l, &[4.0, 2.0, 0.0, 0.0, 0.0], 1e-12);
    // Along the diagonal of the square section, exactly through two vertical edges.
    let l = zone_lengths(&z, DVec3::new(-2.0, -2.0, 0.0), DVec3::new(2.0, 2.0, 0.0));
    let s2 = 2.0_f64.sqrt();
    assert_close(
        "through edges",
        &l,
        &[2.0 * s2, 2.0 * s2, 0.0, 0.0, 0.0],
        1e-9,
    );
    // Starting inside, ending outside.
    let l = zone_lengths(&z, DVec3::ZERO, DVec3::new(3.0, 0.1, 0.2));
    let total = DVec3::new(3.0, 0.1, 0.2).length();
    let inside = total / 3.0;
    assert_close(
        "from inside",
        &l,
        &[total - inside, inside, 0.0, 0.0, 0.0],
        1e-12,
    );
}

#[test]
fn soft_half_space_matches_the_closed_form_integral() {
    // Half space z >= 0 with a 0.4 mm smoothstep: weight S(z / 0.4 + 0.5), S(x) = 3x^2 - 2x^3,
    // antiderivative x^3 - x^4 / 2 in x.
    let width = 0.4_f64;
    let mut zoning = one_zone(ZoneShape::HalfSpace {
        normal: DVec3::Z,
        offset: 0.0,
    });
    let softness = crate::cast::f64_to_f32(width);
    zoning.boundary_softness_mm = softness;
    let band = f64::from(zoning.boundary_softness_mm);
    let prim = |t: f64| (0.5 * t * t * t).mul_add(-t, t * t * t);

    // Across the whole band the smoothstep is symmetric, so the zone gets exactly its sharp
    // share.
    let lengths = zone_lengths(
        &zoning,
        DVec3::new(0.0, 0.0, -1.0),
        DVec3::new(0.0, 0.0, 2.0),
    );
    assert_close(
        "symmetric band",
        &lengths,
        &[1.0, 2.0, 0.0, 0.0, 0.0],
        1e-12,
    );

    // Inside the band only: z from -0.3 w to 0.4 w, x from 0.2 to 0.9.
    let start = DVec3::new(0.0, 0.0, -0.3 * band);
    let end = DVec3::new(0.0, 0.0, 0.4 * band);
    let zone_len = band * (prim(0.9) - prim(0.2));
    let lengths = zone_lengths(&zoning, start, end);
    assert_close(
        "inside the band",
        &lengths,
        &[(end - start).length() - zone_len, zone_len, 0.0, 0.0, 0.0],
        1e-13,
    );
}

#[test]
fn soft_slab_thicker_than_the_band_keeps_its_sharp_length() {
    let mut z = one_zone(ZoneShape::Slab {
        normal: DVec3::Z,
        offset_min: 0.0,
        offset_max: 1.0,
    });
    z.boundary_softness_mm = 0.2;
    let l = zone_lengths(&z, DVec3::new(0.0, 0.0, -1.0), DVec3::new(0.0, 0.0, 2.0));
    assert_close("soft slab", &l, &[2.0, 1.0, 0.0, 0.0, 0.0], 1e-12);
}

// ---------------------------------------------------------------------------------------------
// Optical depth and tensors
// ---------------------------------------------------------------------------------------------

pub(super) fn band(peak: f32) -> Vec<AbsorptionBand> {
    vec![AbsorptionBand::new(550.0, 1.0e6, peak)]
}

#[test]
fn pleochroic_zone_absorption_follows_the_tracer_evaluation() {
    let zone = ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(band(1.0), band(3.0)));
    // Orientation mean.
    assert!((zone.alpha(550.0, None) - 5.0 / 3.0).abs() < 1e-6);
    // E field along the c axis reads the extraordinary coefficient, across it the ordinary.
    let along = PleochroicMode {
        e_mode_hat: Vec3::Z,
        c_axis: Vec3::Z,
        alpha_axis: None,
        is_biaxial: false,
    };
    let across = PleochroicMode {
        e_mode_hat: Vec3::X,
        c_axis: Vec3::Z,
        alpha_axis: None,
        is_biaxial: false,
    };
    assert!((zone.alpha(550.0, Some(&along)) - 3.0).abs() < 1e-6);
    assert!((zone.alpha(550.0, Some(&across)) - 1.0).abs() < 1e-6);
    assert!((zone.alpha_midpoint(550.0, Vec3::X, Vec3::Z, Vec3::Z) - 2.0).abs() < 1e-6);

    // Biaxial orientation mean.
    let tri = ZoneAbsorption::per_mm(AbsorptionTensor::biaxial(band(1.0), band(2.0), band(6.0)));
    assert!((tri.alpha(550.0, None) - 3.0).abs() < 1e-6);

    // Not pleochroic: the single band set, mode ignored.
    let iso = absorb(0.5);
    assert!((iso.alpha(550.0, Some(&along)) - 0.5).abs() < 1e-6);
}

#[test]
fn optical_depth_of_a_pleochroic_zone_uses_the_mode() {
    let mut z = ZonedAbsorption::new(absorb(0.0));
    z.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Z,
            offset: 0.0,
        },
        absorption: ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(band(1.0), band(3.0))),
    });
    let a = DVec3::new(0.0, 0.0, -1.0);
    let b = DVec3::new(0.0, 0.0, 3.0);
    let mean = segment_optical_depth(&z, a, b, 550.0);
    assert!((mean - 3.0 * 5.0 / 3.0).abs() < 1e-5, "mean form: {mean}");
    let mode = PleochroicMode {
        e_mode_hat: Vec3::Z,
        c_axis: Vec3::Z,
        alpha_axis: None,
        is_biaxial: false,
    };
    let along = segment_optical_depth_mode(&z, a, b, 550.0, Some(&mode));
    assert!((along - 9.0).abs() < 1e-5, "along c: {along}");
}
