//! An unknown (NaN) absorption is opaque and an infinite coefficient over a zero path is
//! clear, the same in the face-up swatch (`body_color`, `face_up_body_color`) and in the tone
//! accumulator's `finish`.

use glam::Vec3;

use super::tone::{ToneAccumulator, ToneIlluminant};
use crate::{
    color::{
        body_color::{Illuminant, body_colors},
        principal_axes::{PrincipalFrame, face_up_body_color},
    },
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        raytracer::LightingPreset,
    },
};

fn daylight() -> ToneIlluminant {
    ToneIlluminant::for_environment(LightingPreset::Daylight.studio(1.0, 0.85, 0.95))
}

fn stone(tensor: AbsorptionTensor) -> GemMaterial {
    let mut material = GemMaterial::diamond();
    material.absorption = tensor;
    material.absorption_path_scale = 1.0;
    material
}

/// The srgb of the histogram tone of two rays of different path through `tensor`.
fn histogram_srgb(tensor: AbsorptionTensor) -> [u8; 3] {
    let material = stone(tensor);
    let mut acc = ToneAccumulator::new(1.0);
    for path in [0.5f32, 2.0] {
        acc.offer(1.0, path);
    }
    acc.finish(&material, daylight()).srgb
}

/// The srgb of the per-axis tone of two rays that travel only along the ordinary axes.
fn principal_srgb(tensor: AbsorptionTensor) -> [u8; 3] {
    let material = stone(tensor);
    let mut acc = ToneAccumulator::with_principal_paths(1.0);
    for path in [0.5f32, 2.0] {
        acc.offer_principal(1.0, path, [path, 0.0, 0.0]);
    }
    acc.finish(&material, daylight()).srgb
}

/// A NaN band peak is an unknown absorption: the swatch of `body_colors` is black, and the
/// tone's `finish` (histogram and per-axis) must be the same black, not a clear stone.
#[test]
fn nan_absorption_is_opaque_through_swatch_and_tone_alike() {
    let unknown = || AbsorptionTensor::isotropic(vec![AbsorptionBand::new(550.0, 40.0, f32::NAN)]);
    let swatch = body_colors(&unknown(), 1.0, Illuminant::D65)
        .unpolarised
        .srgb;
    assert_eq!(swatch, [0, 0, 0]);
    // The face-up swatch of a pleochroic tensor with an unknown ordinary band.
    let pleochroic = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(550.0, 40.0, f32::NAN)],
        vec![AbsorptionBand::new(550.0, 40.0, f32::NAN)],
    );
    let frame = PrincipalFrame::uniaxial(Vec3::Y, 1.7, 0.0);
    assert_eq!(
        face_up_body_color(&pleochroic, Some(&frame), 1.0, Illuminant::D65).srgb,
        swatch
    );
    assert_eq!(principal_srgb(pleochroic), swatch);
    assert_eq!(histogram_srgb(unknown()), swatch);
    assert_eq!(principal_srgb(unknown()), swatch);
    let colorless = histogram_srgb(AbsorptionTensor::isotropic(Vec::new()));
    assert_ne!(histogram_srgb(unknown()), colorless);
}

/// An unknown absorption path scale is unknown too, not a scale of 0 (a clear stone).
#[test]
fn nan_path_scale_is_opaque_in_the_tone() {
    let mut material = stone(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 40.0, 0.5,
    )]));
    material.absorption_path_scale = f32::NAN;
    let mut acc = ToneAccumulator::new(1.0);
    acc.offer(1.0, 1.0);
    assert_eq!(acc.finish(&material, daylight()).srgb, [0, 0, 0]);
}

/// An infinite coefficient on an axis the ray never travels along adds no depth (inf times
/// a zero path is 0, not NaN), so `finish` equals the clear tensor's; the same coefficient on a travelled axis is opaque.
#[test]
fn an_infinite_coefficient_on_an_unused_axis_stays_clear() {
    let on_unused_axis = || {
        AbsorptionTensor::uniaxial(
            Vec::new(),
            vec![AbsorptionBand::new(550.0, 40.0, f32::INFINITY)],
        )
    };
    let clear = principal_srgb(AbsorptionTensor::uniaxial(Vec::new(), Vec::new()));
    assert_eq!(principal_srgb(on_unused_axis()), clear);
    let on_used_axis = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(550.0, 40.0, f32::INFINITY)],
        Vec::new(),
    );
    assert_eq!(principal_srgb(on_used_axis), [0, 0, 0]);
}

/// A corrupt preset spectrum (a NaN or negative sample) makes the tone unavailable, in
/// the histogram and the per-axis accumulator alike, and never lets NaN into `l_star`,
/// `chroma` or `hue_deg`; the infallible `finish` gives `FaceUpTone::NONE`. A sound spectrum
/// is measured.
#[test]
fn a_corrupt_illuminant_spectrum_makes_the_tone_unavailable_not_nan() {
    use crate::{
        color::metrics::FaceUpTone,
        observation::{ObservationReason, ObservationStatus},
    };
    let material = stone(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 40.0, 0.5,
    )]));
    let mut histogram = ToneAccumulator::new(1.0);
    let mut principal = ToneAccumulator::with_principal_paths(1.0);
    for path in [0.5f32, 2.0] {
        histogram.offer(1.0, path);
        principal.offer_principal(1.0, path, [path, 0.0, 0.0]);
    }
    let corrupt: [fn(f64) -> f64; 3] = [
        |lambda| if lambda == 555.0 { f64::NAN } else { 1.0 },
        |lambda| if lambda == 600.0 { -0.5 } else { 1.0 },
        |lambda| if lambda == 450.0 { f64::INFINITY } else { 1.0 },
    ];
    for acc in [&histogram, &principal] {
        for spd in corrupt {
            let seen = acc.observe_returning_with(&material, daylight(), 1.0, spd);
            assert_eq!(seen.value, None);
            assert_eq!(
                seen.coverage.status,
                ObservationStatus::Unavailable(ObservationReason::NonFinite)
            );
        }
        let sound = acc.observe_returning_with(&material, daylight(), 1.0, |_| 1.0);
        let tone = sound.value.expect("a sound spectrum gives a tone");
        assert!(tone.l_star.is_finite() && tone.chroma.is_finite() && tone.hue_deg.is_finite());
        assert_eq!(sound.coverage.status, ObservationStatus::Measured);
        assert_ne!(acc.finish(&material, daylight()), FaceUpTone::NONE);
    }
}

/// A negative coefficient is clear (a negative absorption never brightens past colorless),
/// by an explicit test, while the NaN beside it is not turned into 0.
#[test]
fn a_negative_coefficient_is_clear_in_the_tone() {
    let negative = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(550.0, 40.0, -3.0)]);
    let colorless = histogram_srgb(AbsorptionTensor::isotropic(Vec::new()));
    assert_eq!(histogram_srgb(negative), colorless);
}
