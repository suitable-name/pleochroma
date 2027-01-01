//! The legacy triple written next to a color variant.

use super::legacy_triple_for_variant;
use crate::material::VariantChoice;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};

fn choice(peak: f32) -> VariantChoice {
    VariantChoice {
        key: "user.cd10".to_owned(),
        label: "Triple Test".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(580.0, 40.0, peak)],
            vec![AbsorptionBand::new(450.0, 30.0, 0.0123)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.5,
    }
}

/// The triple is a pure function of the variant and the host: the same inputs give the
/// same bits on every call, with nothing kept between calls.
#[test]
fn the_legacy_triple_is_a_pure_function_of_the_variant_and_the_host() {
    let variant = choice(0.4321);
    for host in [None, Some("Sapphire")] {
        let first = legacy_triple_for_variant(&variant, host).map(f32::to_bits);
        let second = legacy_triple_for_variant(&variant, host).map(f32::to_bits);
        assert_eq!(first, second, "host {host:?}");
    }
}
