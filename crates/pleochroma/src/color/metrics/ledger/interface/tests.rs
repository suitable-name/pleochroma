//! The single interface against the angle forms of the Fresnel equations, and its frame
//! rotation against the renderer's.

use glam::Vec3;

use super::*;
use crate::optics::raytracer::{NUM_CHANNELS, absorption::rotate_stokes_to_plane_of_incidence};

const INDEX: f32 = 1.544;

/// Light at `degrees` from the normal `+Y`, inside the stone on its way out.
fn from_inside(degrees: f64) -> (InterfaceHit, Option<Vec3>) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let k_hat = Vec3::new(
        crate::cast::f64_to_f32(sin),
        crate::cast::f64_to_f32(cos),
        0.0,
    );
    InterfaceHit::leaving(k_hat, Vec3::Y, INDEX)
}

/// Light at `degrees` from the normal `+Y`, outside the stone on its way in.
fn from_outside(degrees: f64) -> (InterfaceHit, Option<Vec3>) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let k_hat = Vec3::new(
        crate::cast::f64_to_f32(sin),
        crate::cast::f64_to_f32(-cos),
        0.0,
    );
    InterfaceHit::entering(k_hat, Vec3::Y, INDEX)
}

/// The reflectances `[Rs, Rp]` in the angle form, `sin^2(i-t)/sin^2(i+t)` and
/// `tan^2(i-t)/tan^2(i+t)`, from `n1` into `n2` at `degrees`; not at normal incidence.
fn angle_form(n1: f64, n2: f64, degrees: f64) -> [f64; 2] {
    let incident = degrees.to_radians();
    let refracted = (n1 * incident.sin() / n2).asin();
    let (difference, sum) = (incident - refracted, incident + refracted);
    [
        (difference.sin() / sum.sin()).powi(2),
        (difference.tan() / sum.tan()).powi(2),
    ]
}

fn close(value: f32, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (f64::from(value) - expected).abs() < tolerance,
        "{what}: {value} against {expected}"
    );
}

/// Fails when reflection and transmission of one hit stop adding up to the incident power, or
/// when a totally reflected hit transmits or loses light.
///
/// Forty angles from 1 to 79 degrees in steps of 2, inside a stone of index 1.544, whose
/// critical angle is asin(1/1.544) = 40.4 degrees: twenty on each side. The inputs are
/// unpolarized light and fully polarized light of each of the four kinds.
#[test]
fn reflected_and_transmitted_intensities_add_up() {
    let inputs = [
        StokesVector::unpolarized(1.0),
        StokesVector::new(1.0, 1.0, 0.0, 0.0),
        StokesVector::new(1.0, -1.0, 0.0, 0.0),
        StokesVector::new(1.0, 0.0, 1.0, 0.0),
        StokesVector::new(1.0, 0.0, 0.0, 1.0),
    ];
    let mut totally = 0;
    let mut partly = 0;
    for step in 0..40_u8 {
        let degrees = f64::from(step).mul_add(2.0, 1.0);
        let (hit, through) = from_inside(degrees);
        if through.is_some() {
            partly += 1;
        } else {
            totally += 1;
        }
        for input in inputs {
            let back = reflected(input, hit).intensity();
            let out = transmitted(input, hit).intensity();
            close(back + out, 1.0, 1.0e-6, "sum");
            if through.is_none() {
                assert_eq!(out.to_bits(), 0.0_f32.to_bits(), "{degrees}");
            }
        }
    }
    assert_eq!([partly, totally], [20, 20]);
}

/// Fails when unpolarized light does not meet the mean of the two reflectances: a hit that
/// uses one amplitude for both, or swaps the two media.
///
/// The expected value is `(Rs + Rp) / 2` of the angle form, computed in `f64`: from outside
/// at 2 to 70 degrees and from inside at 2 to 34 degrees (well below the critical angle).
#[test]
fn unpolarized_light_meets_the_mean_reflectance() {
    let index = f64::from(INDEX);
    let light = StokesVector::unpolarized(1.0);
    for step in 0..18_u8 {
        let degrees = f64::from(step).mul_add(4.0, 2.0);
        let [r_perp, r_par] = angle_form(1.0, index, degrees);
        let (hit, _) = from_outside(degrees);
        let mean = f64::midpoint(r_perp, r_par);
        close(reflected(light, hit).intensity(), mean, 1.0e-6, "outside");
        if degrees < 35.0 {
            let [r_perp, r_par] = angle_form(index, 1.0, degrees);
            let (hit, _) = from_inside(degrees);
            let mean = f64::midpoint(r_perp, r_par);
            close(reflected(light, hit).intensity(), mean, 1.0e-6, "inside");
        }
    }
}

/// A4/01: fails when the s and p channels are exchanged or mixed, when Brewster's angle still
/// reflects p light, or when total reflection transmits.
///
/// Normal incidence reflects `((n - 1) / (n + 1))^2`. `Q = +1` is s light and `Q = -1` p
/// light. At the internal Brewster angle `atan(1/n)` p light is not reflected and s light is
/// reflected `((n^2 - 1) / (n^2 + 1))^2` (the angle form with `i + t = 90` degrees). At 60
/// degrees inside, above the critical angle, all light stays.
#[test]
fn the_two_channels_follow_their_closed_values() {
    let index = f64::from(INDEX);
    let s_light = StokesVector::new(1.0, 1.0, 0.0, 0.0);
    let p_light = StokesVector::new(1.0, -1.0, 0.0, 0.0);

    let normal = ((index - 1.0) / (index + 1.0)).powi(2);
    let (hit, through) = from_outside(0.0);
    assert_eq!(through, Some(Vec3::NEG_Y));
    for light in [s_light, p_light] {
        close(reflected(light, hit).intensity(), normal, 1.0e-6, "normal");
        close(
            transmitted(light, hit).intensity(),
            1.0 - normal,
            1.0e-6,
            "normal",
        );
    }

    let [r_perp, r_par] = angle_form(1.0, index, 50.0);
    let (hit, _) = from_outside(50.0);
    close(
        reflected(s_light, hit).intensity(),
        r_perp,
        2.0e-6,
        "s at 50",
    );
    close(
        reflected(p_light, hit).intensity(),
        r_par,
        2.0e-6,
        "p at 50",
    );
    close(
        transmitted(s_light, hit).intensity(),
        1.0 - r_perp,
        2.0e-6,
        "s through",
    );
    close(
        transmitted(p_light, hit).intensity(),
        1.0 - r_par,
        2.0e-6,
        "p through",
    );

    let brewster = (1.0 / index).atan().to_degrees();
    let square = index * index;
    let s_at_brewster = ((square - 1.0) / (square + 1.0)).powi(2);
    let (hit, _) = from_inside(brewster);
    close(
        reflected(p_light, hit).intensity(),
        0.0,
        1.0e-6,
        "p at Brewster",
    );
    close(
        reflected(s_light, hit).intensity(),
        s_at_brewster,
        2.0e-6,
        "s at Brewster",
    );

    let (hit, through) = from_inside(60.0);
    assert!(through.is_none());
    let oblique = StokesVector::new(1.0, 0.0, 1.0, 0.0);
    let back = reflected(oblique, hit);
    close(back.intensity(), 1.0, 1.0e-6, "total");
    close(
        back.degree_of_polarization(),
        1.0,
        1.0e-6,
        "still polarized",
    );
    assert!(back.v.abs() > 0.1, "a total reflection retards: {back:?}");
    assert_eq!(
        transmitted(oblique, hit).intensity().to_bits(),
        0.0_f32.to_bits()
    );
}

/// Fails when light that only grazes the stone from outside gets in, or is not all reflected.
#[test]
fn grazing_light_is_all_reflected() {
    let (hit, _) = from_outside(90.0);
    let light = StokesVector::unpolarized(1.0);
    close(reflected(light, hit).intensity(), 1.0, 1.0e-6, "reflected");
    close(transmitted(light, hit).intensity(), 0.0, 1.0e-6, "through");
}

/// Fails when the rotation of one vector differs from the renderer's rotation of its eight
/// channels in any bit: another axis, another sign or another order of the calls.
///
/// Twenty hits with spread directions and normals; the previous plane normal is absent on
/// every fifth, zero on one and otherwise a turned perpendicular of the direction.
#[test]
fn one_vector_is_rotated_like_the_renderers_eight() {
    let stokes = StokesVector::new(1.0, 0.3, -0.4, 0.5);
    let bits = |s: StokesVector| [s.i, s.q, s.u, s.v].map(f32::to_bits);
    let mut turned = 0;
    for step in 0..20_u8 {
        let t = f32::from(step);
        let k_hat = Vec3::new((t * 2.4).cos(), (t * 1.7).sin(), 0.4).normalize();
        let normal = Vec3::new(0.3, (t * 0.9).cos(), (t * 3.1).sin()).normalize();
        let previous = match step {
            7 => Some(Vec3::ZERO),
            _ if step % 5 == 0 => None,
            _ => Some(k_hat.cross(Vec3::new(t.sin(), 0.2, t.cos())).normalize()),
        };
        let (rotated, plane) = to_plane_of_incidence(stokes, k_hat, normal, previous);
        let mut eight = [stokes; NUM_CHANNELS];
        let renderers = rotate_stokes_to_plane_of_incidence(k_hat, normal, previous, &mut eight);
        assert_eq!(
            plane.to_array().map(f32::to_bits),
            renderers.to_array().map(f32::to_bits),
            "hit {step}"
        );
        for channel in eight {
            assert_eq!(bits(rotated), bits(channel), "hit {step}");
        }
        if bits(rotated) != bits(stokes) {
            turned += 1;
        }
    }
    assert!(turned > 10, "only {turned} hits turned the vector");
}
