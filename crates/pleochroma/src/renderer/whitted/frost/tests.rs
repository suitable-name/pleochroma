//! The frost quadrature's point set and its environment draws.

use glam::Vec3;

use super::{Quadrature, SAMPLES, mean, point};
use crate::{
    optics::raytracer::EnvironmentSource,
    renderer::{env_map::EnvironmentMap, whitted::WhittedEnv},
};

/// Every point of every set the quadrature builds lies strictly inside the unit square: a second
/// coordinate of exactly `0` (the van der Corput term of point `0`) draws the pole of an
/// equirectangular map, where the map's own density is zero.
#[test]
fn every_frost_point_is_strictly_interior_in_both_coordinates() {
    for n in [1_u16, 2, 64, 128, SAMPLES] {
        for k in 0..n {
            let (u0, u1) = point(k, n);
            assert!(u0 > 0.0 && u0 < 1.0, "point({k}, {n}).0 = {u0}");
            assert!(u1 > 0.0 && u1 < 1.0, "point({k}, {n}).1 = {u1}");
        }
    }
}

/// A map with a single lit north row (only the first of 8192 rows is white). Its lit texel row
/// holds the pole, so the first point of the environment set draws a direction the map's own
/// density rejects (pdf `0`): that draw belongs to no technique and adds nothing, instead of
/// being divided by the cosine density alone (which gave it the weight of a cosine draw and a
/// contribution about `pi / 128` from a cap of `1.5e-7` sr). Every environment draw is then
/// below a few times `1 / n`, and the facet's mean equals the cap's cosine integral to within
/// the quadrature's own bound.
#[test]
fn a_pole_draw_of_a_single_north_row_map_adds_nothing_and_the_mean_stays_the_cosine_integral() {
    let height = 8_192_usize;
    let width = 4_usize;
    let pixels: Vec<[f32; 3]> = (0..width * height)
        .map(|i| if i < width { [1.0; 3] } else { [0.0; 3] })
        .collect();
    let map = EnvironmentMap::from_rgb(width, height, pixels).expect("a self-consistent map");
    let env = WhittedEnv::new(EnvironmentSource::hdr(&map));
    let quadrature = Quadrature::new(&env, Vec3::Y, Vec3::Z);
    assert_eq!(quadrature.env_count, 128);
    for k in 0..quadrature.env_count {
        let term = quadrature.env_term(k).max_element();
        assert!(
            term < 3.0 / f32::from(quadrature.env_count) * 1e-3,
            "environment draw {k} contributes {term}"
        );
    }
    // The cap's cosine integral over pi is its solid angle over pi, about 1.5e-7.
    let integral = mean(&env, Vec3::Y, Vec3::Z).max_element();
    assert!(integral < 1e-4, "mean {integral} of a 1.5e-7 sr cap");
}

/// A white cap over the top quarter of the map's rows
/// has the polar half angle `t = pi / 4`, so its cosine-weighted mean about `+Y` is
/// `(1 / pi) int_0^t 2 pi cos sin = sin^2 t = 0.5` of the white texel. Fails when the estimator
/// returns zero (or spikes), and when a draw with an unusable map density adds anything.
#[test]
fn the_cap_integral_is_bounded_on_both_sides_and_an_invalid_draw_adds_nothing() {
    let (width, height) = (64_usize, 32_usize);
    let pixels: Vec<[f32; 3]> = (0..width * height)
        .map(|i| {
            if i < width * height / 4 {
                [1.0; 3]
            } else {
                [0.0; 3]
            }
        })
        .collect();
    let map = EnvironmentMap::from_rgb(width, height, pixels).expect("a self-consistent map");
    let env = WhittedEnv::new(EnvironmentSource::hdr(&map));
    let white = env
        .hdr_texel(Vec3::Y)
        .expect("the zenith texel")
        .max_element();
    assert!(white > 0.0, "the cap is lit");
    let ratio = mean(&env, Vec3::Y, Vec3::Z).max_element() / white;
    assert!(
        (0.45..=0.55).contains(&ratio),
        "{ratio} of the white, not 0.5"
    );

    let quadrature = Quadrature::new(&env, Vec3::Y, Vec3::Z);
    let (map, rotation) = quadrature.hdr.expect("an HDR quadrature");
    for k in 0..quadrature.env_count {
        let (u0, u1) = point(k, quadrature.env_count);
        let (dir, _, pdf) = map.sample_rotated(u0, u1, rotation);
        assert!(
            quadrature.env_draw(dir, pdf).max_element() > 0.0,
            "draw {k}"
        );
    }
    let (u0, u1) = point(10, quadrature.env_count);
    let (dir, _, _) = map.sample_rotated(u0, u1, rotation);
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            quadrature.env_draw(dir, invalid),
            Vec3::ZERO,
            "pdf {invalid}"
        );
    }
}
