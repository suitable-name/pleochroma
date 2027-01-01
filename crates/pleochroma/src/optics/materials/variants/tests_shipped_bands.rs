//! Tests of the shipped bands outside the band limits: a copy or a snapshot of a shipped color is a
//! valid color of the cutter's own.

use super::{
    ColorVariant, VariantProblem, VariantProvenance, built_in_variants, data,
    tests_support::{band, built_in, variant_of},
    validate::{bands_outside_bounds, check_user_band, shipped_outside_bounds},
};
use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
    materials::GemMaterial,
};

#[test]
fn every_shipped_color_is_accepted_as_a_color_of_the_cutters_own() {
    let mut checked: Vec<String> = Vec::new();
    for material in GemMaterial::built_in() {
        for variant in built_in_variants(&material.name) {
            let own = ColorVariant {
                key: "user.copy".to_owned(),
                provenance: VariantProvenance::User,
                ..variant.clone()
            };
            assert_eq!(own.validate_for(material), Ok(()), "{}", variant.key);
            checked.push(variant.key);
        }
    }
    assert_eq!(
        checked.len(),
        GemMaterial::built_in().len() + data::file_entries().len()
    );
    for key in ["rutile.orange", "chrysoberyl__yellow_.default"] {
        assert!(checked.iter().any(|seen| seen == key), "{key}");
    }
}

/// Saved copies carry these bands; a changed or removed band makes the copies unusable.
#[test]
fn the_shipped_bands_outside_the_limits_stay_what_they_are() {
    let mut found: Vec<(u32, u32, BandShape)> = shipped_outside_bounds()
        .iter()
        .map(|band| {
            (
                band.center_nm.to_bits(),
                band.width_nm.to_bits(),
                band.shape,
            )
        })
        .collect();
    // Positive numbers sort like their bits.
    found.sort_unstable_by_key(|band| band.0);
    let uv_edge = AbsorptionBand::energy(234.5, 17_746.5, 1.0);
    assert_eq!(
        found,
        [
            (
                234.5_f32.to_bits(),
                uv_edge.width_nm.to_bits(),
                BandShape::GaussianEnergy
            ),
            (
                1500.0_f32.to_bits(),
                12_000.0_f32.to_bits(),
                BandShape::GaussianEnergy
            ),
        ]
    );
}

#[test]
fn only_the_same_band_is_exempt() {
    // The fields, not `energy`, which takes a full width and stores the sigma.
    let shipped = AbsorptionBand {
        center_nm: 1500.0,
        width_nm: 12_000.0,
        peak: 0.1,
        shape: BandShape::GaussianEnergy,
    };
    let narrower = AbsorptionBand {
        width_nm: 11_999.0,
        ..shipped
    };

    assert_eq!(check_user_band(&shipped), Ok(()));
    assert_eq!(
        check_user_band(&AbsorptionBand {
            peak: 5.0,
            ..shipped
        }),
        Ok(())
    );
    let others = [
        narrower,
        AbsorptionBand {
            center_nm: 1500.5,
            ..shipped
        },
        AbsorptionBand {
            shape: BandShape::GaussianWavelength,
            ..shipped
        },
        AbsorptionBand::energy(1500.0, 12_000.0, 0.1),
        band(249.0, 45.0, 0.1),
    ];
    for other in others {
        assert_eq!(
            check_user_band(&other),
            Err(VariantProblem::CentreOutOfRange),
            "{other:?}"
        );
    }
    assert_eq!(
        check_user_band(&AbsorptionBand::energy(500.0, 50_000.0, 0.1)),
        Err(VariantProblem::WidthTooLarge)
    );
    for inside in [
        band(540.0, 45.0, 0.1),
        band(250.0, 30.0, 0.1),
        band(1300.0, 30.0, 0.1),
    ] {
        assert_eq!(check_user_band(&inside), Ok(()), "{inside:?}");
    }

    let sapphire = built_in("Sapphire");
    let user = |b: AbsorptionBand| {
        variant_of(&sapphire, AbsorptionTensor::uniaxial(vec![b], vec![b])).validate_for(&sapphire)
    };
    assert_eq!(user(shipped), Ok(()));
    assert_eq!(user(narrower), Err(VariantProblem::CentreOutOfRange));
}

#[test]
fn a_band_outside_the_limits_is_listed_once() {
    let outside = AbsorptionBand {
        center_nm: 1400.0,
        width_nm: 900.0,
        peak: 0.1,
        shape: BandShape::GaussianEnergy,
    };
    let again = AbsorptionBand {
        peak: 0.7,
        ..outside
    };
    let wide = AbsorptionBand::energy(500.0, 50_000.0, 0.1);
    let first = AbsorptionTensor::uniaxial(vec![band(540.0, 45.0, 0.1), outside], vec![wide]);
    let second =
        AbsorptionTensor::biaxial(vec![again], vec![band(540.0, 45.0, 0.1)], vec![outside]);

    assert_eq!(
        bands_outside_bounds([&first, &second].into_iter()),
        [outside, wide]
    );
    assert_eq!(
        bands_outside_bounds(std::iter::empty()),
        [] as [AbsorptionBand; 0]
    );
}
