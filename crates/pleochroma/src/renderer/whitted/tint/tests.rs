//! Tests of `binned_absorption_for`, the tint shared by the Ray-Traced picture and the shadow.

use glam::Vec3;

use super::{ABSORPTION_BINS, BinnedAbsorption, binned_absorption_for};
use crate::{
    color::cie1931::CIE_1931_TABLE,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        raytracer::LightingPreset,
    },
};

/// The spectral tracers read a `beta_ray` set only on a biaxial host
/// (`biaxial_delta_beta_alpha`). The tint reads it under the same rule, so a third band set on a
/// uniaxial host tints the stone as the two-set uniaxial tensor and a biaxial host as three sets.
#[test]
fn the_tint_reads_a_beta_ray_only_on_a_biaxial_host() {
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let o_ray = vec![AbsorptionBand::new(450.0, 30.0, 1.0)];
    let e_ray = vec![AbsorptionBand::new(550.0, 30.0, 2.0)];
    let beta_ray = vec![AbsorptionBand::new(650.0, 30.0, 3.0)];
    let mut material = GemMaterial::by_name("Emerald").expect("built-in material");
    assert!(material.biaxial_delta_beta_alpha.is_none());
    material.absorption =
        AbsorptionTensor::from_parts(o_ray.clone(), e_ray.clone(), Some(beta_ray.clone()), true);
    let scale = material.absorption_path_scale;
    let axis = {
        let normalized = material.c_axis.normalize_or_zero();
        if normalized == Vec3::ZERO {
            Vec3::Y
        } else {
            normalized
        }
    };
    let two_sets = BinnedAbsorption::new(&[&o_ray, &e_ray], Some(axis), scale, environment);
    let three_sets = BinnedAbsorption::new(&[&o_ray, &beta_ray, &e_ray], None, scale, environment);
    assert_ne!(two_sets, three_sets);

    assert_eq!(binned_absorption_for(&material, environment), two_sets);
    material.biaxial_delta_beta_alpha = Some(0.01);
    assert_eq!(binned_absorption_for(&material, environment), three_sets);
}

/// CIE illuminant D65, 380-780 nm every 10 nm (CIE 15:2004 Table T.3), typed here so the
/// reference does not read the renderer's table.
const D65_10NM: [f64; 41] = [
    49.9755, 54.6482, 82.7549, 91.486, 93.4318, 86.6823, 104.865, 117.008, 117.812, 114.861,
    115.923, 108.811, 109.354, 107.802, 104.79, 107.689, 104.405, 104.046, 100.0, 96.3342, 95.788,
    88.6856, 90.0062, 89.5991, 87.6987, 83.2886, 83.6992, 80.0268, 80.2146, 82.2778, 78.2842,
    69.7213, 71.6091, 74.349, 61.604, 69.8856, 75.087, 63.5927, 46.4182, 66.8054, 63.3828,
];

/// D65 at the 5 nm step `step`: the table, or half way between two of its entries.
fn d65(step: usize) -> f64 {
    f64::midpoint(D65_10NM[step / 2], D65_10NM[step.div_ceil(2)])
}

/// CIE illuminant A at the 5 nm step `step`: a Planckian radiator at 2856 K with
/// `c2 = 1.4388e7 nm K`, one at 560 nm.
fn illuminant_a(step: usize) -> f64 {
    let step = u16::try_from(step).expect("a step of the table");
    let lambda = f64::from(step).mul_add(5.0, 380.0);
    let exponent = |nm: f64| (1.4388e7 / (nm * 2856.0)).exp_m1();
    (560.0 / lambda).powi(5) * exponent(560.0) / exponent(lambda)
}

/// Each 10 nm bin's share of the white of `illuminant`, per linear sRGB channel: the CIE 1931
/// observer every 5 nm from 380 to 780 nm inclusive, two steps to a bin with 780 nm in the
/// last, then the sRGB (D65) matrix.
fn expected_shares(illuminant: fn(usize) -> f64) -> [[f64; 3]; ABSORPTION_BINS] {
    const TO_LINEAR_SRGB: [[f64; 3]; 3] = [
        [3.240_454_2, -1.537_138_5, -0.498_531_4],
        [-0.969_266, 1.876_010_8, 0.041_556],
        [0.055_643_4, -0.204_025_9, 1.057_225_2],
    ];
    let mut xyz = [[0.0_f64; 3]; ABSORPTION_BINS];
    for (step, observer) in CIE_1931_TABLE.iter().enumerate() {
        let power = illuminant(step);
        let bin = (step / 2).min(ABSORPTION_BINS - 1);
        for (sum, &response) in xyz[bin].iter_mut().zip(observer) {
            *sum = f64::from(response).mul_add(power, *sum);
        }
    }
    let rgb = xyz
        .map(|bin| TO_LINEAR_SRGB.map(|row| row.iter().zip(bin).map(|(m, v)| m * v).sum::<f64>()));
    let white: [f64; 3] = std::array::from_fn(|c| rgb.iter().map(|bin| bin[c]).sum());
    rgb.map(|bin| std::array::from_fn(|c| bin[c] / white[c]))
}

/// Every bin holds its own share of the illuminant's white, under two
/// illuminants whose shares differ. Equal shares in every bin, the first illuminant kept for
/// both, or two bins swapped keep every total and fail a bin here.
#[test]
fn the_bin_weights_are_each_bins_share_of_the_illuminant_white() {
    // The shares are sums of at most 81 `f32` terms no larger than about one: under 1e-5.
    const TOLERANCE: f64 = 2.0e-5;
    let daylight = expected_shares(d65);
    let tungsten = expected_shares(illuminant_a);
    // The blue of the 450-460 nm bin, each as a share of its own illuminant's blue white: the
    // larger share is tungsten's (about 0.25 against 0.21), whose blue white is small because
    // its strong green and yellow count negative in this channel.
    assert!(tungsten[7][2] - daylight[7][2] > 100.0 * TOLERANCE);
    // Neighboring bins are apart by far more than the tolerance, so a swap shows.
    assert!((daylight[7][2] - daylight[9][2]).abs() > 100.0 * TOLERANCE);
    let mut material = GemMaterial::by_name("Emerald").expect("built-in material");
    material.absorption_path_scale = 1.0;
    for (preset, expected) in [
        (LightingPreset::Daylight, daylight),
        (LightingPreset::IlluminantA, tungsten),
    ] {
        let weights = binned_absorption_for(&material, preset.studio(1.0, 0.85, 0.95)).weights;
        for (bin, (actual, wanted)) in weights.iter().zip(&expected).enumerate() {
            assert!(actual.is_finite(), "{preset:?} bin {bin}: {actual}");
            for (channel, &share) in wanted.iter().enumerate() {
                let got = f64::from(actual[channel]);
                assert!(
                    (got - share).abs() < TOLERANCE,
                    "{preset:?} bin {bin} channel {channel}: {got} for {share}"
                );
            }
        }
        let total: Vec3 = weights.iter().copied().sum();
        assert!(
            (total - Vec3::ONE).abs().max_element() < 1.0e-4,
            "{preset:?}: the shares sum to {total}"
        );
    }
}

/// The axial share of a segment is the squared cosine to the optic axis times its length: a
/// segment along the axis keeps its whole length, across it none, at 45 degrees half. A constant
/// return fails one of the three.
#[test]
fn the_axial_share_is_the_squared_cosine_to_the_optic_axis() {
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let o_ray = vec![AbsorptionBand::new(450.0, 30.0, 1.0)];
    let e_ray = vec![AbsorptionBand::new(550.0, 30.0, 2.0)];
    let tint = BinnedAbsorption::new(&[&o_ray, &e_ray], Some(Vec3::Z), 1.0, environment);
    assert!((tint.axial(Vec3::Z, 2.0) - 2.0).abs() < 1.0e-6);
    assert!(tint.axial(Vec3::X, 2.0).abs() < 1.0e-6);
    let diagonal = Vec3::new(1.0, 0.0, 1.0).normalize();
    assert!((tint.axial(diagonal, 2.0) - 1.0).abs() < 1.0e-5);
}
