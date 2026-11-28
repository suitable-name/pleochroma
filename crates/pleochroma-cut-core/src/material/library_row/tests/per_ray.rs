//! Tests for the per-ray color rows of a custom material that is not isotropic.

use super::*;

// ---- per-ray colors of a custom material that is not isotropic ----

fn two_rays() -> RayBandRows {
    RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1], [620.0, 40.0, 0.05]],
        beta: None,
    }
}

fn three_rays() -> RayBandRows {
    RayBandRows {
        beta: Some(vec![[500.0, 2500.0, 0.2]]),
        ..two_rays()
    }
}

/// A uniaxial row (`optical_character` stored) that carries `json` as its band column.
fn uniaxial_with(json: &str) -> LibraryMaterial<'_> {
    LibraryMaterial {
        birefringence: 0.008,
        optical_character: Some("UniaxialNegative"),
        crystal_system: Some("Trigonal"),
        absorption_rgb: [0.2, 0.4, 0.6],
        absorption_bands_json: Some(json),
        ..plain("Pleochroic")
    }
}

#[test]
fn ray_rows_round_trip_through_their_json() {
    for rays in [two_rays(), three_rays()] {
        let json = absorption_ray_bands_to_json(&rays).expect("rows serialise");
        assert_eq!(absorption_ray_bands_from_json(&json), Some(rays));
    }
    assert_ne!(absorption_ray_bands_to_json(&three_rays()).unwrap(), "");
    // A ray without usable rows, blank and malformed text are refused.
    let mut empty = two_rays();
    empty.e.clear();
    assert_eq!(absorption_ray_bands_to_json(&empty), None);
    let mut bad = two_rays();
    bad.o[0][2] = -1.0;
    assert_eq!(absorption_ray_bands_to_json(&bad), None);
    for text in ["", "{}", "not json", "{\"o\":[],\"e\":[[1.0,2.0,3.0]]}"] {
        assert_eq!(absorption_ray_bands_from_json(text), None, "{text:?}");
    }
}

#[test]
fn the_two_stored_forms_are_told_apart() {
    let list = absorption_bands_to_json(&BANDS).expect("rows serialise");
    assert_eq!(absorption_ray_bands_from_json(&list), None);
    let rays = absorption_ray_bands_to_json(&two_rays()).expect("rows serialise");
    assert_eq!(absorption_bands_from_json(&rays), None);
}

#[test]
fn a_per_ray_row_builds_a_pleochroic_material_of_its_own_rank() {
    let json = absorption_ray_bands_to_json(&two_rays()).expect("rows serialise");
    let material = uniaxial_with(&json).gem_material();
    assert!(material.absorption.is_pleochroic);
    assert!(material.absorption.beta_ray.is_none());
    assert_eq!(material.absorption, two_rays().to_tensor());
    assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
    assert!(material.absorption_path_scale > 1.0);
    // The optics of the stone are the row's own.
    let triple_only = LibraryMaterial {
        absorption_bands_json: None,
        ..uniaxial_with("")
    }
    .gem_material();
    assert_eq!(material.optical_character, triple_only.optical_character);
    assert_eq!(material.crystal_system, triple_only.crystal_system);
    assert_eq!(
        material.birefringence_delta,
        triple_only.birefringence_delta
    );
}

#[test]
fn per_ray_rows_that_do_not_fit_the_optical_character_fall_back_to_the_triple() {
    // Three directions on a uniaxial material, two on a biaxial one, any on an isotropic one.
    let three = absorption_ray_bands_to_json(&three_rays()).expect("rows serialise");
    let triple_only = LibraryMaterial {
        absorption_bands_json: None,
        ..uniaxial_with("")
    }
    .gem_material();
    assert_eq!(uniaxial_with(&three).gem_material(), triple_only);
    let two = absorption_ray_bands_to_json(&two_rays()).expect("rows serialise");
    let isotropic = LibraryMaterial {
        optical_character: Some("Isotropic"),
        crystal_system: Some("Cubic"),
        birefringence: 0.0,
        ..uniaxial_with(&two)
    };
    assert!(!isotropic.gem_material().absorption.is_pleochroic);
    assert!(two_rays().fits(OpticalCharacter::UniaxialPositive));
    assert!(three_rays().fits(OpticalCharacter::BiaxialNegative));
    assert!(!two_rays().fits(OpticalCharacter::BiaxialPositive));
    assert!(!three_rays().fits(OpticalCharacter::UniaxialNegative));
    assert!(!two_rays().fits(OpticalCharacter::Isotropic));
}

#[test]
fn a_row_saved_as_isotropic_bands_still_renders_as_saved_on_a_uniaxial_material() {
    let json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let material = uniaxial_with(&json).gem_material();
    assert!(
        !material.absorption.is_pleochroic,
        "the old isotropic color"
    );
    assert_eq!(
        material.absorption,
        GemMaterial::new_custom("x", 1.75, 0.02, 0.008, [0.2, 0.4, 0.6])
            .with_body_color_bands(&BANDS, 3.5)
            .absorption
    );
}

#[test]
fn ray_rows_come_back_from_a_pleochroic_tensor_and_not_from_an_isotropic_one() {
    let tensor = two_rays().to_tensor();
    assert_eq!(RayBandRows::from_tensor(&tensor), Some(two_rays()));
    let tensor = three_rays().to_tensor();
    assert_eq!(RayBandRows::from_tensor(&tensor), Some(three_rays()));
    let flat = AbsorptionTensor::isotropic(bands_from_rows(&BANDS));
    assert_eq!(RayBandRows::from_tensor(&flat), None);
}
