//! Tests for [`LibraryMaterial`]: the material and the file snapshot built from a library row.

use super::{
    super::{per_axis_dispersion_to_json, structure_spec_to_json},
    *,
};
use crate::{
    material::test_fixtures::{cauchy, ruby},
    native::{dispersion_model_to_json, gem_material_from_custom_snapshot},
};
use pleochroma::optics::{
    dispersion::DispersionModel,
    inclusions::{
        CrystalDir, Family, FamilyKind,
        bragg::{StructureKind, StructurePattern, StructureSpec},
    },
    materials::AbsorptionUnit,
};

fn plain(name: &str) -> LibraryMaterial<'_> {
    LibraryMaterial {
        name,
        refractive_index: 1.75,
        dispersion: 0.02,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        specific_gravity: Some(3.9),
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        per_axis_dispersion_json: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    }
}

#[test]
fn the_stored_names_read_back_and_an_unknown_name_is_none() {
    for system in CRYSTAL_SYSTEMS {
        assert_eq!(
            crystal_system_from_name(crystal_system_name(system)),
            Some(system)
        );
    }
    for character in OPTICAL_CHARACTERS {
        assert_eq!(
            optical_character_from_name(optical_character_name(character)),
            Some(character)
        );
    }
    assert_eq!(crystal_system_from_name("Amorphous"), None);
    assert_eq!(crystal_system_from_name(""), None);
    assert_eq!(optical_character_from_name("Isotropy"), None);
    // The spelling is the variant's `Debug` name, which stored rows hold.
    assert_eq!(crystal_system_name(CrystalSystem::Trigonal), "Trigonal");
    assert_eq!(
        optical_character_name(OpticalCharacter::UniaxialNegative),
        "UniaxialNegative"
    );
}

#[test]
fn a_plain_row_is_exactly_what_new_custom_builds() {
    let row = plain("My Spinel");
    assert_eq!(
        row.gem_material(),
        GemMaterial::new_custom("My Spinel", 1.75, 0.02, 0.0, [0.0; 3])
    );
}

#[test]
fn stored_crystal_optics_replace_the_inference_and_unknown_names_are_ignored() {
    let inferred = GemMaterial::new_custom("Biaxial", 1.65, 0.02, 0.01, [0.0; 3]);
    let row = LibraryMaterial {
        refractive_index: 1.65,
        birefringence: 0.01,
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialPositive"),
        biaxial_delta_beta_alpha: Some(0.004),
        ..plain("Biaxial")
    };
    let material = row.gem_material();
    assert_eq!(material.crystal_system, CrystalSystem::Orthorhombic);
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive
    );
    assert_eq!(material.biaxial_delta_beta_alpha, Some(0.004));
    assert_ne!(material.crystal_system, inferred.crystal_system);

    // Names this build does not know leave the inference alone.
    let unknown = LibraryMaterial {
        refractive_index: 1.65,
        birefringence: 0.01,
        crystal_system: Some("Amorphous"),
        optical_character: Some("Mystery"),
        ..plain("Biaxial")
    };
    let material = unknown.gem_material();
    assert_eq!(material.crystal_system, inferred.crystal_system);
    assert_eq!(material.optical_character, inferred.optical_character);
}

#[test]
fn a_stored_dispersion_model_builds_the_curve_and_a_bad_one_takes_the_plain_path() {
    let model = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0,
    };
    let json = dispersion_model_to_json(&model);
    let row = LibraryMaterial {
        dispersion_model_json: Some(&json),
        absorption_bands_json: None,
        ..plain("Glass")
    };
    assert_eq!(row.gem_material().dispersion, model);

    let plain_path = plain("Glass").gem_material();
    for bad in [
        r#"{"kind":"cauchy","a":0.5,"b":0.0,"c":0.0}"#,
        "not json",
        "",
    ] {
        let row = LibraryMaterial {
            dispersion_model_json: Some(bad),
            absorption_bands_json: None,
            ..plain("Glass")
        };
        assert_eq!(row.gem_material(), plain_path, "{bad:?}");
    }
}

#[test]
fn a_physics_recipe_renders_from_its_bands_and_a_fantasy_color_does_not() {
    let mode = ColorMode::physics(ruby(), [0.4, 0.9, 1.8]);
    let json = mode.try_to_json().expect("serialises");
    let physics = LibraryMaterial {
        absorption_rgb: [0.4, 0.9, 1.8],
        color_recipe_json: Some(&json),
        ..plain("Ruby")
    };
    assert_eq!(physics.gem_material().absorption, mode.resolve_tensor());

    let fantasy_json = ColorMode::fantasy([0.4, 0.9, 1.8])
        .try_to_json()
        .expect("serialises");
    let fantasy = LibraryMaterial {
        absorption_rgb: [0.4, 0.9, 1.8],
        color_recipe_json: Some(&fantasy_json),
        ..plain("Ruby")
    };
    assert_eq!(
        fantasy.gem_material(),
        GemMaterial::new_custom("Ruby", 1.75, 0.02, 0.0, [0.4, 0.9, 1.8])
    );
}

#[test]
fn the_snapshot_holds_the_typed_numbers_and_the_names_as_text() {
    let row = LibraryMaterial {
        crystal_system: Some("Trigonal"),
        optical_character: Some("UniaxialNegative"),
        birefringence: -0.02,
        absorption_rgb: [0.2, 0.4, 0.6],
        ..plain("Typed")
    };
    let snapshot = row.snapshot();
    assert_eq!(snapshot.mean_ri, f64::from(1.75_f32));
    assert_eq!(snapshot.dispersion_delta, f64::from(0.02_f32));
    assert_eq!(snapshot.birefringence_delta, f64::from(-0.02_f32));
    assert_eq!(snapshot.specific_gravity, Some(f64::from(3.9_f32)));
    assert_eq!(snapshot.crystal_system, "Trigonal");
    assert_eq!(snapshot.optical_character, "UniaxialNegative");
    assert_eq!(snapshot.body_color(), Some([0.2, 0.4, 0.6]));
    assert!(snapshot.dispersion_model.is_none());
    assert!(snapshot.color_recipe.is_none());

    // A row with no crystal optics writes empty text.
    let bare = plain("Bare").snapshot();
    assert_eq!(bare.crystal_system, "");
    assert_eq!(bare.optical_character, "");
}

#[test]
fn a_biaxial_rows_snapshot_restores_its_crystal_optics() {
    let row = LibraryMaterial {
        refractive_index: 1.65,
        birefringence: 0.009,
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialPositive"),
        biaxial_delta_beta_alpha: Some(0.004),
        ..plain("Biaxial")
    };
    let snapshot = row.snapshot();
    assert_eq!(
        snapshot.biaxial_delta_beta_alpha,
        Some(f64::from(0.004_f32))
    );

    let restored = gem_material_from_custom_snapshot("Biaxial", &snapshot);
    let direct = row.gem_material();
    assert_eq!(restored.crystal_system, CrystalSystem::Orthorhombic);
    assert_eq!(restored.crystal_system, direct.crystal_system);
    assert_eq!(restored.optical_character, direct.optical_character);
    assert_eq!(
        restored.biaxial_delta_beta_alpha,
        direct.biaxial_delta_beta_alpha
    );
    assert!(restored.biaxial_delta_beta_alpha.is_some());

    // A row with no biaxial delta writes no figure.
    assert!(plain("Bare").snapshot().biaxial_delta_beta_alpha.is_none());
}

/// A row that stores a biaxial delta but no readable names (older rows) is biaxial by the
/// optic-sign rule, directly and through the snapshot it writes.
#[test]
fn a_row_with_a_delta_and_no_names_is_biaxial_by_the_optic_sign_rule() {
    // Topaz-like (beta nearer alpha: positive) and andalusite-like (beta nearer gamma: negative).
    let cases = [
        (0.003_f32, OpticalCharacter::BiaxialPositive),
        (0.006, OpticalCharacter::BiaxialNegative),
    ];
    let unreadable = [
        (None, None),
        (Some(""), Some("")),
        (Some("Amorphous"), Some("Mystery")),
    ];
    for (delta, expected) in cases {
        for (crystal_system, optical_character) in unreadable {
            let row = LibraryMaterial {
                refractive_index: 1.609,
                birefringence: 0.011,
                crystal_system,
                optical_character,
                biaxial_delta_beta_alpha: Some(delta),
                ..plain("Biaxial")
            };
            let direct = row.gem_material();
            assert_eq!(
                direct.optical_character, expected,
                "{crystal_system:?} {optical_character:?} {delta}"
            );
            assert_eq!(direct.biaxial_delta_beta_alpha, Some(delta));

            // The snapshot writes empty names; the open path reaches the same character.
            let restored = gem_material_from_custom_snapshot("Biaxial", &row.snapshot());
            assert_eq!(restored.optical_character, expected, "{delta}");
            assert_eq!(restored.biaxial_delta_beta_alpha, Some(delta));
        }
    }

    // A readable name wins over the rule.
    let named = LibraryMaterial {
        refractive_index: 1.609,
        birefringence: 0.011,
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialNegative"),
        biaxial_delta_beta_alpha: Some(0.003),
        ..plain("Named")
    };
    assert_eq!(
        named.gem_material().optical_character,
        OpticalCharacter::BiaxialNegative
    );
}

/// The optic-sign rule on its own: `beta` nearer `alpha` is positive, the exact midpoint is
/// negative, and a delta that cannot describe a biaxial material gives no character.
#[test]
fn the_optic_sign_rule_picks_the_character_and_rejects_unusable_deltas() {
    use OpticalCharacter::{BiaxialNegative, BiaxialPositive};
    // Topaz (1.606 / 1.609 / 1.617) and andalusite (1.632 / 1.638 / 1.643).
    assert_eq!(
        biaxial_character_from_deltas(0.003, 0.011),
        Some(BiaxialPositive)
    );
    assert_eq!(
        biaxial_character_from_deltas(0.006, 0.011),
        Some(BiaxialNegative)
    );

    // The boundary 2 (beta - alpha) == gamma - alpha is negative; just under it is positive.
    // 0.25 and 0.5 are exact in binary, so the product is exactly the birefringence.
    assert_eq!(
        biaxial_character_from_deltas(0.25, 0.5),
        Some(BiaxialNegative)
    );
    assert_eq!(
        biaxial_character_from_deltas(0.249, 0.5),
        Some(BiaxialPositive)
    );
    // beta on gamma (delta == birefringence) is still negative, by the rule.
    assert_eq!(
        biaxial_character_from_deltas(0.5, 0.5),
        Some(BiaxialNegative)
    );
    // The sign of the birefringence is ignored.
    assert_eq!(
        biaxial_character_from_deltas(0.003, -0.011),
        Some(BiaxialPositive)
    );

    // Unusable pairs: a delta that is zero, negative or not finite, a birefringence that is not
    // finite or zero, and a delta above the birefringence.
    let unusable = [
        (0.0, 0.011),
        (-0.003, 0.011),
        (f64::NAN, 0.011),
        (f64::INFINITY, 0.011),
        (f64::NEG_INFINITY, 0.011),
        (0.003, f64::NAN),
        (0.003, f64::INFINITY),
        (0.003, 0.0),
        (0.012, 0.011),
    ];
    for (delta, birefringence) in unusable {
        assert_eq!(
            biaxial_character_from_deltas(delta, birefringence),
            None,
            "delta {delta}, birefringence {birefringence}"
        );
    }
}

#[test]
fn the_snapshot_carries_a_stored_model_and_a_recipe_with_its_fallback_color() {
    let model = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0,
    };
    let model_json = dispersion_model_to_json(&model);
    let mode = ColorMode::physics(ruby(), [0.4, 0.9, 1.8]);
    let recipe_json = mode.try_to_json().expect("serialises");
    let row = LibraryMaterial {
        absorption_rgb: [0.1, 0.2, 0.3],
        color_recipe_json: Some(&recipe_json),
        dispersion_model_json: Some(&model_json),
        absorption_bands_json: None,
        ..plain("Ruby")
    };
    let snapshot = row.snapshot();
    assert_eq!(
        snapshot
            .dispersion_model
            .as_ref()
            .and_then(crate::native::dispersion_model_from_dto),
        Some(model)
    );
    let dto = snapshot.color_recipe.expect("a recipe is carried");
    // The fallback color is the top-level color as written.
    assert_eq!(Some(dto.fallback_rgb), snapshot.absorption_rgb);
    assert_eq!(ColorMode::from_json(&dto.recipe_json), Some(mode));

    // A fantasy color (a payload with no recipe) writes no recipe at all.
    let fantasy_json = ColorMode::fantasy([0.4, 0.9, 1.8])
        .try_to_json()
        .expect("serialises");
    let fantasy = LibraryMaterial {
        color_recipe_json: Some(&fantasy_json),
        ..plain("Ruby")
    };
    assert!(fantasy.snapshot().color_recipe.is_none());
}

/// A color recipe that cannot be written as the file's DTO is not dropped from the
/// snapshot: `try_snapshot` returns the typed error naming the field. A stored text reads back
/// finite, so the mode of the failing case is handed in directly (the one path `try_snapshot`
/// also takes); a sound recipe still gives its snapshot.
#[test]
fn a_recipe_that_cannot_build_its_dto_is_an_error_of_the_snapshot_not_a_dropped_color() {
    let mut recipe = ruby();
    recipe.strength = f64::NAN;
    let broken = ColorMode::physics(recipe, [0.0; 3]);
    let row = plain("Ruby");
    assert_eq!(
        row.snapshot_of(Some(broken)).err(),
        Some(ColorModeError::NonFinite {
            field: "last_recipe.strength"
        })
    );

    let sound_json = ColorMode::physics(ruby(), [0.4, 0.9, 1.8])
        .try_to_json()
        .expect("serialises");
    let sound = LibraryMaterial {
        color_recipe_json: Some(&sound_json),
        ..plain("Ruby")
    };
    let snapshot = sound.try_snapshot().expect("a sound recipe snapshots");
    assert!(snapshot.color_recipe.is_some());
    assert!(row.try_snapshot().is_ok(), "a row with no recipe snapshots");
}

#[test]
fn a_snapshot_restores_the_material_the_row_describes() {
    let row = LibraryMaterial {
        absorption_rgb: [0.2, 0.4, 0.6],
        ..plain("Round trip")
    };
    let restored = gem_material_from_custom_snapshot("Round trip", &row.snapshot());
    let direct = row.gem_material();
    assert_eq!(restored.dispersion, direct.dispersion);
    assert_eq!(restored.absorption, direct.absorption);
}

const BANDS: [[f32; 3]; 2] = [[460.0, 45.0, 0.25], [540.0, 45.0, 0.1]];

#[test]
fn band_rows_round_trip_through_their_json_and_bad_text_is_none() {
    let json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    assert_eq!(absorption_bands_from_json(&json), Some(BANDS.to_vec()));
    assert_eq!(absorption_bands_to_json(&[]), None);
    assert_eq!(absorption_bands_from_json(""), None);
    assert_eq!(absorption_bands_from_json("[]"), None);
    assert_eq!(absorption_bands_from_json("not json"), None);
    assert_eq!(absorption_bands_from_json("[[460.0,0.0,0.25]]"), None);
    assert_eq!(absorption_bands_from_json("[[460.0,45.0,-1.0]]"), None);
}

#[test]
fn a_row_with_bands_is_colored_by_them_and_without_bands_by_the_triple() {
    let json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let banded = LibraryMaterial {
        absorption_rgb: [0.2, 0.4, 0.6],
        absorption_bands_json: Some(&json),
        ..plain("Banded")
    };
    let triple_only = LibraryMaterial {
        absorption_rgb: [0.2, 0.4, 0.6],
        ..plain("Banded")
    };
    assert_ne!(
        banded.gem_material().absorption,
        triple_only.gem_material().absorption
    );
    assert!(banded.gem_material().absorption_path_scale > 1.0);
    // Unusable text falls back to the triple, as a row without the column does.
    let broken = LibraryMaterial {
        absorption_bands_json: Some("[[460.0,0.0,0.25]]"),
        ..triple_only
    };
    assert_eq!(broken.gem_material(), triple_only.gem_material());
}

#[test]
fn a_banded_row_carries_its_bands_into_the_file_snapshot() {
    let json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let banded = LibraryMaterial {
        absorption_bands_json: Some(&json),
        ..plain("Banded")
    };
    assert!(banded.snapshot().absorption_bands().is_some());
    assert!(plain("Plain").snapshot().absorption_bands().is_none());
}

// ---- absorption units ----

fn sized(width_mm: f32) -> pleochroma::render_setup::MaterialOverrides {
    pleochroma::render_setup::MaterialOverrides {
        inclusion_sigma_s: 0.0,
        c_axis_override: None,
        alpha_axis_override: None,
        edge_rounding_radius: 0.0,
        stone_width_mm: width_mm,
    }
}

/// The vault row and the design file's snapshot of the same banded material build the identical
/// material (absorption, unit and scale). The render setup gives both `W / model_width`, with
/// W = 7 mm while no size is set.
#[test]
fn a_banded_row_and_its_snapshot_build_the_same_per_mm_material() {
    let json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let banded = LibraryMaterial {
        absorption_bands_json: Some(&json),
        ..plain("Banded")
    };
    let from_row = banded.gem_material();
    let from_file = gem_material_from_custom_snapshot("Banded", &banded.snapshot());
    assert_eq!(from_row.absorption, from_file.absorption);
    assert_eq!(from_row.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(from_file.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(
        from_row.absorption_path_scale,
        from_file.absorption_path_scale
    );
    let model_width = 2.3_f64;
    for (width_mm, expected_mm) in [(0.0_f32, 7.0_f64), (10.87, f64::from(10.87_f32))] {
        let row = pleochroma::render_setup::apply_material_overrides(
            from_row.clone(),
            &sized(width_mm),
            Some(model_width),
        );
        let file = pleochroma::render_setup::apply_material_overrides(
            from_file.clone(),
            &sized(width_mm),
            Some(model_width),
        );
        assert_eq!(row, file);
        assert!((f64::from(row.absorption_path_scale) - expected_mm / model_width).abs() < 1e-5);
    }
}

/// A physics recipe row is per millimetre too (a pure-host one included).
#[test]
fn a_physics_recipe_row_is_per_mm_and_scales_with_the_model_width() {
    let mode = ColorMode::physics(ruby(), [0.0; 3]);
    let json = mode.try_to_json().expect("serialises");
    let row = LibraryMaterial {
        color_recipe_json: Some(&json),
        ..plain("Physics Ruby")
    };
    let material = row.gem_material();
    assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
    let one = pleochroma::render_setup::apply_material_overrides(
        material.clone(),
        &sized(0.0),
        Some(2.0),
    );
    let two = pleochroma::render_setup::apply_material_overrides(material, &sized(0.0), Some(4.0));
    assert!((one.absorption_path_scale - 3.5).abs() < 1e-6);
    assert!((two.absorption_path_scale - 1.75).abs() < 1e-6);
}

#[test]
fn the_default_orientation_needs_both_tilt_and_azimuth() {
    assert!(plain("None").default_orientation().is_none());
    let tilt_only = LibraryMaterial {
        c_axis_tilt_deg: Some(30.0),
        ..plain("Half")
    };
    assert!(tilt_only.default_orientation().is_none());
    let set = LibraryMaterial {
        c_axis_tilt_deg: Some(30.0),
        c_axis_azimuth_deg: Some(45.0),
        c_axis_second_azimuth_deg: Some(20.0),
        ..plain("Set")
    };
    let orientation = set.default_orientation().expect("both angles stored");
    assert!((orientation.axis.tilt_deg() - 30.0).abs() < 1e-9);
    assert!((orientation.axis.azimuth_deg() - 45.0).abs() < 1e-9);
    assert_eq!(orientation.second_turn_deg, Some(20.0));
}

#[test]
fn the_default_orientation_rides_in_the_snapshot_and_a_plain_row_writes_none() {
    let set = LibraryMaterial {
        c_axis_tilt_deg: Some(30.0),
        c_axis_azimuth_deg: Some(45.5),
        ..plain("Set")
    };
    let snapshot = set.snapshot();
    assert_eq!(
        snapshot.default_orientation(),
        (Some(30.0), Some(45.5), None)
    );
    let bare = plain("Bare").snapshot();
    assert_eq!(bare.default_orientation(), (None, None, None));
}

/// A stored delta reaches the material only for a biaxial character, and only when the optic-sign
/// rule accepts it; a biaxial material holds the magnitude of its birefringence.
#[test]
fn a_stored_delta_reaches_only_a_biaxial_material_that_the_rule_accepts() {
    // A uniaxial character with a leftover delta.
    let leftover = LibraryMaterial {
        optical_character: Some("UniaxialNegative"),
        crystal_system: Some("Trigonal"),
        birefringence: -0.008,
        biaxial_delta_beta_alpha: Some(0.004),
        ..plain("Leftover")
    };
    let material = leftover.gem_material();
    assert_eq!(
        material.optical_character,
        OpticalCharacter::UniaxialNegative
    );
    assert_eq!(material.biaxial_delta_beta_alpha, None);
    assert_eq!(material.birefringence_delta, -0.008);

    // No names, and a delta above the birefringence: the rule rejects it, the inferred
    // character stays and the delta is not installed.
    let too_big = LibraryMaterial {
        birefringence: 0.005,
        biaxial_delta_beta_alpha: Some(0.009),
        ..plain("Too Big")
    };
    let material = too_big.gem_material();
    assert_eq!(
        material.optical_character,
        OpticalCharacter::UniaxialPositive
    );
    assert_eq!(material.biaxial_delta_beta_alpha, None);

    // A named biaxial character keeps its name, and a rejected delta is not installed.
    let named = LibraryMaterial {
        optical_character: Some("BiaxialNegative"),
        crystal_system: Some("Orthorhombic"),
        ..too_big
    };
    let material = named.gem_material();
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialNegative
    );
    assert_eq!(material.biaxial_delta_beta_alpha, None);

    // A negative birefringence of a biaxial row is a magnitude, so gamma lies above alpha.
    let negative = LibraryMaterial {
        optical_character: Some("BiaxialPositive"),
        crystal_system: Some("Orthorhombic"),
        birefringence: -0.011,
        biaxial_delta_beta_alpha: Some(0.003),
        ..plain("Negative")
    };
    let material = negative.gem_material();
    assert_eq!(material.birefringence_delta, 0.011);
    assert_eq!(material.biaxial_delta_beta_alpha, Some(0.003));
}

/// The plain numbers of a row are made safe: a refractive index the dispersion model refuses
/// gives the curve of Diamond, and a negative or missing dispersion, color component or
/// birefringence reads as zero.
#[test]
fn unusable_plain_numbers_do_not_reach_the_material() {
    let diamond = GemMaterial::diamond().dispersion;
    for refractive_index in [f32::NAN, f32::INFINITY, 0.5, 1.0, -2.0] {
        let row = LibraryMaterial {
            refractive_index,
            ..plain("Bad Index")
        };
        let material = row.gem_material();
        assert_eq!(material.dispersion, diamond, "{refractive_index}");
        assert_eq!(material.dispersion.validate(), Ok(()));
    }
    let row = LibraryMaterial {
        dispersion: f32::NAN,
        birefringence: f32::NAN,
        absorption_rgb: [-1.0, f32::NAN, 0.2],
        ..plain("Bad Numbers")
    };
    assert_eq!(
        row.gem_material(),
        GemMaterial::new_custom("Bad Numbers", 1.75, 0.0, 0.0, [0.0, 0.0, 0.2])
    );
    let negative = LibraryMaterial {
        dispersion: -0.5,
        ..plain("Bad Numbers")
    };
    assert_eq!(
        negative.gem_material(),
        GemMaterial::new_custom("Bad Numbers", 1.75, 0.0, 0.0, [0.0; 3])
    );
    // A specific gravity of zero or less is not written into a design file.
    for sg in [0.0, -3.0, f32::NAN] {
        let row = LibraryMaterial {
            specific_gravity: Some(sg),
            ..plain("No Weight")
        };
        assert_eq!(row.snapshot().specific_gravity, None, "{sg}");
    }
}

/// A physics row takes the path scale of every other per-millimeter color, and the stone it
/// builds agrees with the one the snapshot of a row with both columns builds.
#[test]
fn a_physics_row_has_the_path_scale_of_a_banded_one() {
    let physics_json = ColorMode::physics(ruby(), [0.0; 3])
        .try_to_json()
        .expect("serialises");
    let bands_json = absorption_bands_to_json(&BANDS).expect("rows serialise");
    let physics = LibraryMaterial {
        color_recipe_json: Some(&physics_json),
        ..plain("Physics")
    }
    .gem_material();
    let banded = LibraryMaterial {
        absorption_bands_json: Some(&bands_json),
        ..plain("Banded")
    }
    .gem_material();
    assert_eq!(physics.absorption_path_scale, banded.absorption_path_scale);
    assert_eq!(physics.absorption_path_scale, PER_MM_PATH_SCALE);

    let both = LibraryMaterial {
        color_recipe_json: Some(&physics_json),
        absorption_bands_json: Some(&bands_json),
        ..plain("Both")
    };
    let from_file = gem_material_from_custom_snapshot("Both", &both.snapshot());
    assert_eq!(
        both.gem_material().absorption_path_scale,
        from_file.absorption_path_scale
    );
}

/// The snapshot writes the default orientation under the rule of `default_orientation`: both
/// angles stored and finite.
#[test]
fn a_non_finite_orientation_angle_is_not_written_to_the_snapshot() {
    let row = LibraryMaterial {
        c_axis_tilt_deg: Some(f32::NAN),
        c_axis_azimuth_deg: Some(45.0),
        ..plain("Bad Tilt")
    };
    assert!(row.default_orientation().is_none());
    assert_eq!(row.snapshot().default_orientation(), (None, None, None));
}

/// The open path reads a file whose default orientation holds a number that is not finite
/// as a file without an orientation (as a row does), while a finite pair bakes the axis in.
#[test]
fn a_file_with_a_non_finite_orientation_angle_opens_without_an_orientation() {
    let row = LibraryMaterial {
        birefringence: 0.02,
        ..plain("Axis")
    };
    let none = gem_material_from_custom_snapshot("Axis", &row.snapshot());
    let broken = row
        .snapshot()
        .with_default_orientation(Some(f32::NAN), Some(45.0), None);
    assert_eq!(gem_material_from_custom_snapshot("Axis", &broken), none);
    let broken_second =
        row.snapshot()
            .with_default_orientation(Some(30.0), Some(45.0), Some(f32::INFINITY));
    let set = row
        .snapshot()
        .with_default_orientation(Some(30.0), Some(45.0), None);
    assert_ne!(
        gem_material_from_custom_snapshot("Axis", &set),
        none,
        "a finite pair reaches the material, so the comparison above can fail"
    );
    assert_eq!(
        gem_material_from_custom_snapshot("Axis", &broken_second),
        gem_material_from_custom_snapshot("Axis", &set)
    );
}

/// The writer of the isotropic band list leaves out the rows its reader would refuse, so
/// the list it writes reads back whole.
#[test]
fn the_band_writer_leaves_out_unusable_rows() {
    let rows = [
        [460.0, 45.0, 0.25],
        [500.0, 45.0, 0.0],
        [f32::NAN, 45.0, 0.25],
        [540.0, 45.0, 0.1],
    ];
    let json = absorption_bands_to_json(&rows).expect("two rows are usable");
    assert_eq!(absorption_bands_from_json(&json), Some(BANDS.to_vec()));
    assert_eq!(absorption_bands_to_json(&[[500.0, 45.0, 0.0]]), None);
}

/// The explicit clear ray row is the one zero-amplitude row a reader
/// and a writer accept, and it becomes a zero-absorption band; any other row of amplitude zero
/// is still unusable.
#[test]
fn the_explicit_clear_ray_row_is_usable_and_other_zero_rows_are_not() {
    use super::super::pattern::{bands_from_rows, rows_from_bands, usable_row};
    use pleochroma::optics::{
        absorption::{CLEAR_RAY_ROW, clear_ray_band},
        materials::GemMaterial,
    };
    assert!(usable_row(&CLEAR_RAY_ROW));
    assert!(!usable_row(&[500.0, 45.0, 0.0]));
    assert!(!usable_row(&[CLEAR_RAY_ROW[0], CLEAR_RAY_ROW[1], -1.0e-6]));
    assert_eq!(bands_from_rows(&[CLEAR_RAY_ROW]), vec![clear_ray_band()]);
    assert_eq!(rows_from_bands(&[clear_ray_band()]), vec![CLEAR_RAY_ROW]);
    let rows = vec![[460.0, 45.0, 0.25], CLEAR_RAY_ROW];
    let json = absorption_bands_to_json(&rows).expect("both rows are usable");
    assert_eq!(absorption_bands_from_json(&json), Some(rows));
    // The material builder follows the same rule.
    let material = GemMaterial::new_custom("probe", 1.76, 0.0, 0.0, [0.0, 0.0, 0.0])
        .with_body_color_bands(&[CLEAR_RAY_ROW, [500.0, 45.0, 0.0]], 3.5);
    assert_eq!(material.absorption.o_ray, vec![clear_ray_band()]);
}

mod file_agreement;
mod per_ray;
mod physics_columns;
