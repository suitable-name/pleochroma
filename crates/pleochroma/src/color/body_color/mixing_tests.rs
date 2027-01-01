//! Tests that `body_colors` (one tabulated illuminant, one spectrum evaluation per mode)
//! gives the swatch of the explicit single-spectrum entry for every kind of tensor.

use std::collections::HashMap;

use super::*;
use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};

const PATH_MM: f64 = 4.0;

const ILLUMINANTS: [Illuminant; 2] = [Illuminant::D65, Illuminant::Planckian(3200.0)];

/// The absorption of `bands` at every whole nanometer from 380 to 780, keyed by the bits of
/// the wavelength (the key the single-spectrum entry calls back with).
fn alpha_table(bands: &[AbsorptionBand]) -> HashMap<u64, f64> {
    (380_i16..=780)
        .map(|nm| {
            let lambda = f32::from(nm);
            let alpha = f64::from(bands.iter().map(|b| b.evaluate(lambda)).sum::<f32>());
            (f64::from(nm).to_bits(), alpha)
        })
        .collect()
}

/// The swatch of one eigenmode through the single-spectrum entry.
fn single(table: &HashMap<u64, f64>, ill: Illuminant) -> BodyColor {
    mixed(&[(table, 1.0)], ill)
}

/// The swatch of the weighted mean of the modes' transmittances (weights summing to 1)
/// through the single-spectrum entry: the mixing rule of `docs/physics.md` section 3.
fn mixed(tables: &[(&HashMap<u64, f64>, f64)], ill: Illuminant) -> BodyColor {
    body_color_from_spectra(
        |lambda| {
            tables
                .iter()
                .map(|(table, weight)| weight * transmittance(table[&lambda.to_bits()], PATH_MM))
                .sum::<f64>()
        },
        |lambda| ill.spectral_power(lambda),
        display_adaptation(ill),
    )
}

fn bands(center_nm: f32, peak: f32) -> Vec<AbsorptionBand> {
    vec![
        AbsorptionBand::new(center_nm, 25.0, peak),
        AbsorptionBand::energy(center_nm + 90.0, 2500.0, peak * 0.5),
    ]
}

/// The largest XYZ difference of two swatches.
fn xyz_drift(a: &BodyColor, b: &BodyColor) -> f64 {
    a.xyz
        .iter()
        .zip(&b.xyz)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

/// A trichroic tensor's swatches equal those of the explicit spectra.
#[test]
fn a_biaxial_tensor_gives_the_swatches_of_its_three_spectra() {
    let (o, e, b) = (bands(450.0, 0.3), bands(540.0, 0.2), bands(610.0, 0.4));
    let tensor = AbsorptionTensor {
        o_ray: o.clone(),
        e_ray: e.clone(),
        beta_ray: Some(b.clone()),
        is_pleochroic: true,
    };
    let (to, te, tb) = (alpha_table(&o), alpha_table(&e), alpha_table(&b));
    let third = 1.0 / 3.0;
    for ill in ILLUMINANTS {
        let colors = body_colors(&tensor, PATH_MM, ill);
        assert_eq!(colors.o_ray, single(&to, ill), "{ill:?}");
        assert_eq!(colors.e_ray, single(&te, ill), "{ill:?}");
        assert_eq!(colors.beta_ray, Some(single(&tb, ill)), "{ill:?}");
        let expected = mixed(&[(&to, third), (&tb, third), (&te, third)], ill);
        let drift = xyz_drift(&colors.unpolarised, &expected);
        assert!(drift < 1e-12, "{ill:?}: unpolarised drifts by {drift}");
        assert_eq!(colors.unpolarised.srgb, expected.srgb, "{ill:?}");
    }
}

/// A dichroic uniaxial tensor mixes two thirds ordinary and one third extraordinary.
#[test]
fn a_dichroic_tensor_mixes_two_thirds_ordinary_and_one_third_extraordinary() {
    let (o, e) = (bands(480.0, 0.25), bands(600.0, 0.35));
    let tensor = AbsorptionTensor {
        o_ray: o.clone(),
        e_ray: e.clone(),
        beta_ray: None,
        is_pleochroic: true,
    };
    let (to, te) = (alpha_table(&o), alpha_table(&e));
    for ill in ILLUMINANTS {
        let colors = body_colors(&tensor, PATH_MM, ill);
        assert_eq!(colors.o_ray, single(&to, ill), "{ill:?}");
        assert_eq!(colors.e_ray, single(&te, ill), "{ill:?}");
        assert_eq!(colors.beta_ray, None, "{ill:?}");
        let expected = mixed(&[(&to, 2.0 / 3.0), (&te, 1.0 / 3.0)], ill);
        let drift = xyz_drift(&colors.unpolarised, &expected);
        assert!(drift < 1e-12, "{ill:?}: unpolarised drifts by {drift}");
        assert_eq!(colors.unpolarised.srgb, expected.srgb, "{ill:?}");
    }
}

/// A tensor whose stored flag denies its differing rays is read as pleochroic by the
/// swatch, the Ray-Traced tint and the rank, exactly as the tensor made by `uniaxial`.
#[test]
fn a_tensor_whose_stored_flag_denies_its_differing_rays_is_read_as_pleochroic_everywhere() {
    use crate::{
        optics::{
            materials::{
                GemMaterial,
                variants::{TensorRank, tensor_rank},
            },
            raytracer::LightingPreset,
        },
        renderer::whitted::tint::binned_absorption_for,
    };

    let o = vec![AbsorptionBand::energy(450.0, 3_000.0, 0.5)];
    let e = vec![AbsorptionBand::energy(620.0, 3_000.0, 0.5)];
    let good = AbsorptionTensor::uniaxial(o.clone(), e.clone());
    let odd = AbsorptionTensor {
        o_ray: o,
        e_ray: e,
        beta_ray: None,
        is_pleochroic: false,
    };
    let bits = |lab: [f64; 3]| lab.map(f64::to_bits);
    let odd_colors = body_colors(&odd, 5.0, Illuminant::D65);
    let good_colors = body_colors(&good, 5.0, Illuminant::D65);
    assert_eq!(
        bits(odd_colors.unpolarised.lab),
        bits(good_colors.unpolarised.lab)
    );
    assert_eq!(bits(odd_colors.o_ray.lab), bits(good_colors.o_ray.lab));
    assert_eq!(bits(odd_colors.e_ray.lab), bits(good_colors.e_ray.lab));
    assert_ne!(
        bits(odd_colors.unpolarised.lab),
        bits(odd_colors.o_ray.lab),
        "the swatch mixes both rays"
    );

    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let mut material = GemMaterial::sapphire();
    material.absorption = odd.clone();
    let odd_tint = binned_absorption_for(&material, environment);
    material.absorption = good.clone();
    let good_tint = binned_absorption_for(&material, environment);
    assert_eq!(odd_tint, good_tint);

    assert_eq!(tensor_rank(&odd), TensorRank::Uniaxial);
    assert_eq!(tensor_rank(&good), TensorRank::Uniaxial);
}

/// Counts of the steps the callees of one `body_colors` call made: band sums, exponentials,
/// illuminant tabulations.
fn counted(tensor: &AbsorptionTensor) -> (BodyColors, [usize; 3]) {
    let (colors, counts) = work::measure(|| body_colors(tensor, PATH_MM, Illuminant::D65));
    let counts = [
        counts.band_sums,
        counts.exponentials,
        counts.illuminant_weights,
    ];
    (colors, counts)
}

/// 873212b2, C4: `body_colors` evaluates each band sum and each exponential once per wavelength and axis
/// (3 axes for a biaxial tensor, 2 for a uniaxial dichroic one, 1 for an isotropic one; a band
/// sum is counted once per wavelength, not per band) and the illuminant once. Every call
/// repeats the same counts (no cross-call cache), and the swatches keep their values. The
/// counts come from the callees, so a transmittance recomputed inside the mix, however it is
/// reached, raises the biaxial total to 1604 and fails.
#[test]
fn body_colors_evaluates_each_band_sum_and_each_exponential_once_per_wavelength_and_axis() {
    let (o, e, b) = (bands(450.0, 0.3), bands(540.0, 0.2), bands(610.0, 0.4));
    let biaxial = AbsorptionTensor {
        o_ray: o.clone(),
        e_ray: e.clone(),
        beta_ray: Some(b.clone()),
        is_pleochroic: true,
    };
    let (first, counts) = counted(&biaxial);
    // 401 whole nanometers from 380 to 780, on three axes.
    assert_eq!(counts, [1203, 1203, 1], "biaxial");
    let (second, again) = counted(&biaxial);
    assert_eq!(again, counts, "a second call does the same work again");
    assert_eq!(first, second);

    let (to, te, tb) = (alpha_table(&o), alpha_table(&e), alpha_table(&b));
    let ill = Illuminant::D65;
    assert_eq!(first.o_ray, single(&to, ill));
    assert_eq!(first.e_ray, single(&te, ill));
    assert_eq!(first.beta_ray, Some(single(&tb, ill)));
    let mean = body_color_from_spectra(
        |lambda| {
            let key = lambda.to_bits();
            let t_o = transmittance(to[&key], PATH_MM);
            let t_b = transmittance(tb[&key], PATH_MM);
            let t_e = transmittance(te[&key], PATH_MM);
            (t_o + t_b + t_e) / 3.0
        },
        |lambda| ill.spectral_power(lambda),
        display_adaptation(ill),
    );
    assert_eq!(
        first.unpolarised, mean,
        "the unpolarised mix keeps its order"
    );

    let uniaxial = AbsorptionTensor::uniaxial(o.clone(), e);
    assert_eq!(counted(&uniaxial).1, [802, 802, 1], "uniaxial");
    let isotropic = AbsorptionTensor {
        o_ray: o.clone(),
        e_ray: o,
        beta_ray: None,
        is_pleochroic: false,
    };
    assert_eq!(counted(&isotropic).1, [401, 401, 1], "isotropic");
}

/// An isotropic tensor with equal band sets gives one swatch for all three readings.
#[test]
fn an_isotropic_tensor_gives_one_swatch_for_every_reading() {
    let o = bands(520.0, 0.3);
    let tensor = AbsorptionTensor {
        o_ray: o.clone(),
        e_ray: o.clone(),
        beta_ray: None,
        is_pleochroic: false,
    };
    let table = alpha_table(&o);
    for ill in ILLUMINANTS {
        let colors = body_colors(&tensor, PATH_MM, ill);
        let expected = single(&table, ill);
        assert_eq!(colors.o_ray, expected, "{ill:?}");
        assert_eq!(colors.e_ray, expected, "{ill:?}");
        assert_eq!(colors.unpolarised, expected, "{ill:?}");
    }
}
