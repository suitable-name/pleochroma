//! `ZoneAbsorption::alpha` against the evaluation its doc comment states.

use super::{PleochroicMode, ZoneAbsorption};
use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    birefringence::AbsorptionTensor3,
    raytracer::spectral_absorption,
};
use glam::Vec3;

fn band(peak: f32) -> Vec<AbsorptionBand> {
    vec![AbsorptionBand::new(550.0, 1.0e6, peak)]
}

fn mode(is_biaxial: bool) -> PleochroicMode {
    PleochroicMode {
        e_mode_hat: Vec3::new(0.6, 0.0, 0.8),
        c_axis: Vec3::Z,
        alpha_axis: Some(Vec3::X),
        is_biaxial,
    }
}

/// With a mode, `alpha` reads a `beta_ray` only on a biaxial host (as the tracer does),
/// as `AbsorptionTensor3::biaxial_oriented(..).quadratic_form(e_mode_hat)`; on any other host
/// the tensor is the uniaxial form, whether or not it carries a `beta_ray`.
#[test]
fn alpha_reads_a_beta_ray_only_on_a_biaxial_host() {
    let (o, beta, e) = (band(1.0), band(2.0), band(6.0));
    let at = |bands: &[AbsorptionBand]| spectral_absorption(bands, 550.0);
    let tensor = ZoneAbsorption::per_mm(AbsorptionTensor::biaxial(
        o.clone(),
        beta.clone(),
        e.clone(),
    ));

    let m = mode(true);
    let want =
        AbsorptionTensor3::biaxial_oriented(at(&o), at(&beta), at(&e), m.c_axis, m.alpha_axis)
            .quadratic_form(m.e_mode_hat);
    assert_eq!(
        tensor.alpha(550.0, Some(&m)).to_bits(),
        f64::from(want).to_bits()
    );

    let m = mode(false);
    let want = AbsorptionTensor3::uniaxial(at(&o), at(&e), m.c_axis).quadratic_form(m.e_mode_hat);
    assert_eq!(
        tensor.alpha(550.0, Some(&m)).to_bits(),
        f64::from(want).to_bits()
    );

    let uniaxial = ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(o, e));
    assert_eq!(
        uniaxial.alpha(550.0, Some(&m)).to_bits(),
        f64::from(want).to_bits()
    );
    assert_eq!(
        uniaxial.alpha(550.0, Some(&mode(true))).to_bits(),
        f64::from(want).to_bits()
    );

    let plain = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(band(0.5)));
    assert!((plain.alpha(550.0, Some(&mode(false))) - 0.5).abs() < 1e-6);
}

/// Without a mode the orientation mean reads the `beta_ray` whenever the tensor has one
/// (the host is unknown), and a non-pleochroic tensor gives its `o_ray` sum.
#[test]
fn alpha_without_a_mode_is_the_orientation_mean() {
    let biaxial =
        ZoneAbsorption::per_mm(AbsorptionTensor::biaxial(band(1.0), band(2.0), band(6.0)));
    assert!((biaxial.alpha(550.0, None) - 3.0).abs() < 1e-6);
    let uniaxial = ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(band(1.0), band(3.0)));
    assert!((uniaxial.alpha(550.0, None) - 5.0 / 3.0).abs() < 1e-6);
    let plain = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(band(0.5)));
    assert!((plain.alpha(550.0, None) - 0.5).abs() < 1e-6);
}
