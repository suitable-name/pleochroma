//! Tests of the band rules of `ZoneAbsorption::validate`.

use super::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption, ZoningError};
use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};
use glam::DVec3;

/// A zoning with one half-space zone whose absorption is `tensor`, in the base (`None`) or in
/// the shaped zone (`Some`).
fn zoning_with(tensor: AbsorptionTensor, zone: Option<usize>) -> ZonedAbsorption {
    let good = || ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
    let mut zoning = ZonedAbsorption::new(good());
    zoning.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Z,
            offset: 0.0,
        },
        absorption: good(),
    });
    match zone {
        None => zoning.base = ZoneAbsorption::per_mm(tensor),
        Some(_) => zoning.zones[0].absorption = ZoneAbsorption::per_mm(tensor),
    }
    zoning
}

/// `ZoneAbsorption::validate` checks the bands of every set a zone carries (the
/// `o_ray`, the `e_ray` and a `beta_ray`) and names the zone, the base as `None` and a shaped
/// zone by its one-based index.
#[test]
fn validation_checks_every_band_set_of_a_zone_and_names_the_zone() {
    let good = || vec![AbsorptionBand::new(550.0, 30.0, 0.1)];
    let bad = || vec![AbsorptionBand::new(550.0, f32::NAN, 0.1)];
    for zone in [None, Some(1)] {
        let expected = Err(ZoningError::BadBands { zone });
        let cases = [
            (
                "o_ray",
                AbsorptionTensor::from_parts(bad(), good(), None, true),
            ),
            (
                "e_ray",
                AbsorptionTensor::from_parts(good(), bad(), None, true),
            ),
            (
                "beta_ray",
                AbsorptionTensor::from_parts(good(), good(), Some(bad()), true),
            ),
        ];
        for (set, tensor) in cases {
            assert_eq!(zoning_with(tensor, zone).validate(), expected, "{set}");
        }
    }
}

/// `validate` has no band-count cap and no `is_pleochroic` gate of its own. The count
/// is bounded where it matters (`GpuZoneDecline::TooManyBands` for the GPU encoding,
/// `ZoningPayloadError::TooManyBands` for the wire), and `AbsorptionTensor::from_parts` makes
/// the flag agree with the data, so a long band list passes `validate` whatever the flag was
/// stored as, and a set that differs from the `o_ray` always reads as pleochroic.
#[test]
fn validation_leaves_the_band_count_and_the_pleochroic_flag_to_their_owners() {
    let many: Vec<AbsorptionBand> = (0..64)
        .map(|_| AbsorptionBand::new(550.0, 30.0, 0.1))
        .collect();
    for stored_flag in [false, true] {
        let tensor = AbsorptionTensor::from_parts(many.clone(), many.clone(), None, stored_flag);
        assert_eq!(
            zoning_with(tensor, Some(1)).validate(),
            Ok(()),
            "flag {stored_flag}"
        );
    }
    let differing = AbsorptionTensor::from_parts(
        many,
        vec![AbsorptionBand::new(600.0, 30.0, 0.1)],
        None,
        false,
    );
    assert!(differing.is_pleochroic, "the flag follows the data");
    assert_eq!(zoning_with(differing, None).validate(), Ok(()));
}
