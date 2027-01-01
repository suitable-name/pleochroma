//! Custom material specs: what the spec's snapshot keeps for the scene (body color, biaxial
//! optics, per-ray color bands) and the guard that every comparison material is built through
//! the checked snapshot builder.

use super::*;

#[test]
fn a_custom_material_spec_keeps_its_snapshots_body_color() {
    let snapshot = CustomMaterialSnapshot::new(1.74, 0.024, 0.0, None, "Cubic", "Isotropic")
        .with_absorption_rgb(Some([0.25, 0.5, 1.5]));
    let spec = CustomMaterialSpec::from_snapshot("Garnet 1.74", &snapshot);
    assert_eq!(spec.absorption_rgb, Some([0.25, 0.5, 1.5]));
    let colored = spec.try_to_gem_material().expect("a usable snapshot");
    let expected = GemMaterial::new_custom("Garnet 1.74", 1.74, 0.024, 0.0, [0.25, 0.5, 1.5]);
    assert_eq!(colored.absorption, expected.absorption);
    let clear = CustomMaterialSpec {
        absorption_rgb: None,
        ..spec
    }
    .try_to_gem_material()
    .expect("a usable snapshot");
    assert_ne!(colored.absorption, clear.absorption);
}

#[test]
fn a_custom_material_spec_keeps_a_biaxial_snapshots_crystal_optics() {
    use pleochroma::optics::materials::{CrystalSystem, OpticalCharacter};

    let snapshot =
        CustomMaterialSnapshot::new(1.70, 0.02, 0.009, None, "Orthorhombic", "BiaxialPositive")
            .with_biaxial_delta(Some(0.004));
    let spec = CustomMaterialSpec::from_snapshot("Biaxial", &snapshot);
    assert_eq!(spec.crystal_system, "Orthorhombic");
    assert_eq!(spec.optical_character, "BiaxialPositive");
    assert_eq!(spec.biaxial_delta_beta_alpha, Some(0.004));

    // The three fields come back out of the spec's own snapshot ...
    let back = spec.to_snapshot();
    assert_eq!(back.crystal_system, "Orthorhombic");
    assert_eq!(back.optical_character, "BiaxialPositive");
    assert_eq!(back.biaxial_delta_beta_alpha, Some(0.004));

    // ... and the material built through the spec has the biaxial optics.
    let material = spec.try_to_gem_material().expect("a usable snapshot");
    assert_eq!(material.crystal_system, CrystalSystem::Orthorhombic);
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive
    );
    let delta = material
        .biaxial_delta_beta_alpha
        .expect("the biaxial delta is restored");
    assert!((f64::from(delta) - 0.004).abs() < 1e-6, "{delta}");

    // A spec with empty names and no delta (the shape of an older payload) infers the optics
    // from the birefringence.
    let inferred = CustomMaterialSpec {
        crystal_system: String::new(),
        optical_character: String::new(),
        biaxial_delta_beta_alpha: None,
        ..spec
    }
    .try_to_gem_material()
    .expect("a usable snapshot");
    assert_eq!(
        inferred.optical_character,
        OpticalCharacter::UniaxialPositive
    );
    assert_eq!(inferred.biaxial_delta_beta_alpha, None);
}

/// Guard row. This file builds its comparison material through the checked
/// `try_gem_material_from_custom_snapshot` and no longer calls the unchecked builder without the
/// `try_` prefix (the names are assembled below so the row does not match itself).
#[test]
fn the_scene_tests_use_only_the_checked_snapshot_builder() {
    let source = include_str!("custom_materials.rs");
    let unchecked = ["gem_material_", "from_custom_snapshot"].concat();
    let checked = ["try_", &unchecked].concat();
    assert!(source.contains(&checked), "the checked builder is used");
    assert_eq!(
        source.matches(&unchecked).count(),
        source.matches(&checked).count(),
        "every use of the builder is the checked one"
    );
}

/// The spec's material equals the checked builder's, per ray.
#[test]
fn a_custom_material_spec_keeps_a_per_ray_color_and_stays_pleochroic() {
    use pleochroma_formats::native::RayBandsTable;

    let table = RayBandsTable::from_rows(&[[520.0, 40.0, 0.3]], &[[430.0, 40.0, 0.1]], None);
    let snapshot =
        CustomMaterialSnapshot::new(1.76, 0.02, -0.008, None, "Trigonal", "UniaxialNegative")
            .with_absorption_ray_bands(Some(table.clone()));
    let spec = CustomMaterialSpec::from_snapshot("Pleo", &snapshot);
    let rows = spec
        .absorption_ray_bands
        .as_ref()
        .expect("the spec carries the rows");
    assert_eq!(rows.o, table.o);
    assert_eq!(rows.e, table.e);
    assert_eq!(rows.beta, None);

    // The material built through the spec colors each direction, like the desktop's.
    let material = spec.try_to_gem_material().expect("a usable snapshot");
    assert!(material.absorption.is_pleochroic);
    assert_eq!(
        material.absorption,
        try_gem_material_from_custom_snapshot("Pleo", &snapshot)
            .expect("a usable snapshot")
            .absorption
    );

    // The rows come back out of the spec's own snapshot, and over the wire.
    assert_eq!(spec.to_snapshot().absorption_ray_bands_per_mm, Some(table));
    let bytes = postcard::to_allocvec(&spec).expect("encodes");
    let back: CustomMaterialSpec = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, spec);

    // Without the rows the spec is isotropic and its encoding ends in one `None` tag byte.
    let plain = CustomMaterialSpec {
        absorption_ray_bands: None,
        ..spec
    };
    assert!(
        !plain
            .try_to_gem_material()
            .expect("a usable snapshot")
            .absorption
            .is_pleochroic
    );
    let mut expected = postcard::to_allocvec(&plain).expect("encodes");
    assert_eq!(expected.pop(), Some(0), "the last byte is the None tag");
    let shorter = postcard::to_allocvec(&(
        &plain.name,
        plain.mean_ri,
        plain.dispersion_delta,
        plain.birefringence_delta,
        plain.absorption_rgb,
        &plain.color_recipe,
        &plain.absorption_bands,
        &plain.crystal_system,
        &plain.optical_character,
        plain.biaxial_delta_beta_alpha,
    ))
    .expect("encodes");
    assert_eq!(expected, shorter, "the older fields keep their bytes");
}

#[test]
fn a_custom_materials_bands_colour_the_restored_material() {
    let spec = CustomMaterialSpec {
        name: "Banded".to_string(),
        mean_ri: 1.74,
        dispersion_delta: 0.024,
        birefringence_delta: 0.0,
        absorption_rgb: Some([0.25, 0.5, 1.5]),
        color_recipe: None,
        absorption_bands: vec![[460.0, 45.0, 0.25]],
        crystal_system: String::new(),
        optical_character: String::new(),
        biaxial_delta_beta_alpha: None,
        absorption_ray_bands: None,
    };
    let banded = spec.try_to_gem_material().expect("a usable snapshot");
    let triple_only = CustomMaterialSpec {
        absorption_bands: Vec::new(),
        ..spec
    }
    .try_to_gem_material()
    .expect("a usable snapshot");
    assert_ne!(banded.absorption, triple_only.absorption);
}
