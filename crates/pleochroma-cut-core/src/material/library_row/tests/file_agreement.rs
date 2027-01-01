//! Tests that a library row and the snapshot the crate writes for it build the same stone. Both
//! paths run the one build of `CustomBuild::build`; these tests keep the two adapters honest
//! (one function over a library row and a design file's snapshot).

use super::*;
use crate::native::try_gem_material_from_custom_snapshot;

/// The material of `row`, and the material of the snapshot the crate writes for it.
fn both(row: &LibraryMaterial<'_>) -> (GemMaterial, GemMaterial) {
    let snapshot = row.snapshot();
    let from_file = gem_material_from_custom_snapshot(row.name, &snapshot);
    let checked = try_gem_material_from_custom_snapshot(row.name, &snapshot)
        .expect("the numbers of a row's own snapshot pass the checks");
    assert_eq!(checked, from_file, "the checked form builds the same stone");
    (row.gem_material(), from_file)
}

/// Requires the row and its snapshot to build the same material, field by field and as a whole.
fn assert_paths_agree(row: &LibraryMaterial<'_>) -> GemMaterial {
    let (from_row, from_file) = both(row);
    assert_eq!(
        from_row.absorption, from_file.absorption,
        "absorption tensor"
    );
    assert_eq!(
        from_row.absorption_unit, from_file.absorption_unit,
        "absorption unit"
    );
    assert_eq!(
        from_row.absorption_path_scale, from_file.absorption_path_scale,
        "path scale"
    );
    assert_eq!(from_row.zoning, from_file.zoning, "zoning");
    assert_eq!(
        from_row.optical_character, from_file.optical_character,
        "optical character"
    );
    assert_eq!(
        from_row.crystal_system, from_file.crystal_system,
        "crystal system"
    );
    assert_eq!(
        from_row.biaxial_delta_beta_alpha, from_file.biaxial_delta_beta_alpha,
        "biaxial delta"
    );
    assert_eq!(
        from_row.birefringence_delta, from_file.birefringence_delta,
        "birefringence"
    );
    assert_eq!(from_row.c_axis, from_file.c_axis, "crystal axis");
    assert_eq!(from_row.alpha_axis, from_file.alpha_axis, "second axis");
    assert_eq!(from_row.dispersion, from_file.dispersion, "dispersion");
    assert_eq!(from_row, from_file, "the whole material");
    from_row
}

/// A uniaxial row with the typed numbers of a trigonal stone.
fn uniaxial_row(name: &str) -> LibraryMaterial<'_> {
    LibraryMaterial {
        birefringence: 0.008,
        crystal_system: Some("Trigonal"),
        optical_character: Some("UniaxialNegative"),
        absorption_rgb: [0.2, 0.4, 0.6],
        ..plain(name)
    }
}

/// A biaxial row whose delta the optic-sign rule accepts (`2 * 0.004 < 0.009`: positive).
fn biaxial_row(name: &str) -> LibraryMaterial<'_> {
    LibraryMaterial {
        refractive_index: 1.65,
        birefringence: 0.009,
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialPositive"),
        biaxial_delta_beta_alpha: Some(0.004),
        absorption_rgb: [0.1, 0.3, 0.5],
        ..plain(name)
    }
}

/// A non-finite axis angle is dropped by the row and by the file, so the stone keeps
/// the material's own axis on both paths (the file never turns NaN into 0).
#[test]
fn a_non_finite_axis_angle_is_dropped_by_the_row_and_by_the_file() {
    for tilt in [f32::NAN, f32::INFINITY] {
        let row = LibraryMaterial {
            c_axis_tilt_deg: Some(tilt),
            c_axis_azimuth_deg: Some(45.0),
            ..uniaxial_row("Bad Axis")
        };
        let material = assert_paths_agree(&row);
        assert_eq!(
            material.c_axis,
            uniaxial_row("Plain Axis").gem_material().c_axis
        );
    }
}

/// A recipe beside stored bands leaves the path scale at the per-millimetre value
/// on both paths (never 1.0 from the bands alone).
#[test]
fn a_recipe_beside_bands_keeps_the_per_millimetre_path_scale_on_both_paths() {
    let mode = ColorMode::physics(ruby(), [0.4, 0.9, 1.8]);
    let recipe_json = mode.try_to_json().expect("serialises");
    let bands_json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let row = LibraryMaterial {
        absorption_rgb: [0.4, 0.9, 1.8],
        color_recipe_json: Some(&recipe_json),
        absorption_bands_json: Some(&bands_json),
        ..uniaxial_row("Both")
    };
    let (from_row, from_file) = both(&row);
    assert_eq!(from_row.absorption_path_scale, PER_MM_PATH_SCALE);
    assert_eq!(from_file.absorption_path_scale, PER_MM_PATH_SCALE);
}

#[test]
fn a_plain_triple_color_builds_the_same_stone_from_the_row_and_the_file() {
    let material = assert_paths_agree(&uniaxial_row("Triple"));
    assert_eq!(material.absorption_unit, AbsorptionUnit::ModelUnit);
    assert_eq!(
        material.optical_character,
        OpticalCharacter::UniaxialNegative
    );
    // An isotropic row with a model curve agrees as well.
    let model_json = dispersion_model_to_json(&cauchy(1.7, 0.006));
    assert_paths_agree(&LibraryMaterial {
        dispersion_model_json: Some(&model_json),
        ..plain("Model")
    });
}

#[test]
fn seven_bands_build_the_same_stone_from_the_row_and_the_file() {
    let json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let row = LibraryMaterial {
        absorption_bands_json: Some(&json),
        ..uniaxial_row("Banded")
    };
    let material = assert_paths_agree(&row);
    assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(material.absorption_path_scale, PER_MM_PATH_SCALE);
    assert!(material.zoning.is_none());
}

#[test]
fn per_ray_bands_on_a_uniaxial_material_build_the_same_stone_from_the_row_and_the_file() {
    let rays = RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1], [620.0, 40.0, 0.05]],
        beta: None,
    };
    let json = absorption_ray_bands_to_json(&rays).expect("rows serialise");
    let row = LibraryMaterial {
        absorption_bands_json: Some(&json),
        ..uniaxial_row("Pleochroic")
    };
    let material = assert_paths_agree(&row);
    assert!(material.absorption.is_pleochroic);
    assert_eq!(material.absorption, rays.to_tensor());
    assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(material.absorption_path_scale, PER_MM_PATH_SCALE);

    // Rays that do not fit the character (three directions on a uniaxial stone) are ignored by
    // both, and both color the stone from the triple.
    let three = RayBandRows {
        beta: Some(vec![[500.0, 2500.0, 0.2]]),
        ..rays
    };
    let three_json = absorption_ray_bands_to_json(&three).expect("rows serialise");
    let misfit = LibraryMaterial {
        absorption_bands_json: Some(&three_json),
        ..uniaxial_row("Misfit")
    };
    let material = assert_paths_agree(&misfit);
    assert!(!material.absorption.is_pleochroic);
    assert_eq!(material, uniaxial_row("Misfit").gem_material());
}

/// A recipe that is active while bands are stored beside it. The
/// row colors by the recipe alone, the file applies the bands and the recipe on top; the stones
/// are the same.
#[test]
fn an_active_physics_recipe_beside_stored_bands_builds_the_same_stone() {
    let mode = ColorMode::physics(ruby(), [0.4, 0.9, 1.8]);
    let recipe_json = mode.try_to_json().expect("serialises");
    let bands_json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let rays = RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1]],
        beta: None,
    };
    let rays_json = absorption_ray_bands_to_json(&rays).expect("rows serialise");
    for stored in [None, Some(&bands_json), Some(&rays_json)] {
        let row = LibraryMaterial {
            absorption_rgb: [0.4, 0.9, 1.8],
            color_recipe_json: Some(&recipe_json),
            absorption_bands_json: stored.map(String::as_str),
            ..uniaxial_row("Recipe")
        };
        let material = assert_paths_agree(&row);
        assert_eq!(material.absorption, mode.resolve_tensor(), "{stored:?}");
        assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
        assert_eq!(material.absorption_path_scale, PER_MM_PATH_SCALE);
        assert!(material.zoning.is_none());
    }
}

#[test]
fn a_biaxial_material_with_a_delta_builds_the_same_stone_from_the_row_and_the_file() {
    let row = LibraryMaterial {
        c_axis_tilt_deg: Some(30.0),
        c_axis_azimuth_deg: Some(45.0),
        c_axis_second_azimuth_deg: Some(20.0),
        ..biaxial_row("Biaxial")
    };
    let material = assert_paths_agree(&row);
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive
    );
    assert_eq!(material.crystal_system, CrystalSystem::Orthorhombic);
    assert_eq!(material.biaxial_delta_beta_alpha, Some(0.004));
    assert_eq!(material.birefringence_delta, 0.009);
    assert!(material.alpha_axis.is_some());

    // The same stone with per-ray bands of three directions.
    let rays = RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1]],
        beta: Some(vec![[500.0, 2500.0, 0.2]]),
    };
    let json = absorption_ray_bands_to_json(&rays).expect("rows serialise");
    let pleochroic = LibraryMaterial {
        absorption_bands_json: Some(&json),
        ..row
    };
    let material = assert_paths_agree(&pleochroic);
    assert_eq!(material.absorption, rays.to_tensor());
}

/// A row that stores a delta and no names is biaxial by the optic-sign rule on both paths.
#[test]
fn a_delta_without_names_gives_the_same_biaxial_stone_on_both_paths() {
    let row = LibraryMaterial {
        crystal_system: None,
        optical_character: None,
        ..biaxial_row("Unnamed")
    };
    let material = assert_paths_agree(&row);
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive
    );
    assert_eq!(material.biaxial_delta_beta_alpha, Some(0.004));
}

/// A named biaxial row whose delta the optic-sign rule rejects (here: larger than the
/// birefringence) installs no delta, and neither does the file: the character stays biaxial and
/// the stones are the same.
#[test]
fn a_rejected_delta_is_dropped_by_the_row_and_by_the_file() {
    let row = LibraryMaterial {
        birefringence: 0.005,
        biaxial_delta_beta_alpha: Some(0.009),
        ..biaxial_row("Too Big")
    };
    let material = assert_paths_agree(&row);
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive
    );
    assert_eq!(material.biaxial_delta_beta_alpha, None);
}

/// A negative birefringence of a biaxial material is held as a magnitude on both paths, with the
/// delta and the character the row names.
#[test]
fn a_negative_biaxial_birefringence_is_a_magnitude_on_both_paths() {
    let row = LibraryMaterial {
        birefringence: -0.011,
        biaxial_delta_beta_alpha: Some(0.003),
        ..biaxial_row("Negative")
    };
    let material = assert_paths_agree(&row);
    assert_eq!(material.birefringence_delta, 0.011);
    assert_eq!(material.biaxial_delta_beta_alpha, Some(0.003));
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive
    );
}
