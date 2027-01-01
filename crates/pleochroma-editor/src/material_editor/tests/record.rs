//! Tests for [`LibraryMaterialRecord`]: the owned stored shape both libraries keep.

use super::super::LibraryMaterialRecord;

/// A record with every optional column set, as a stored material can hold it.
fn full_record() -> LibraryMaterialRecord {
    LibraryMaterialRecord {
        name: "Custom Sapphire".to_string(),
        refractive_index: 1.768,
        dispersion: 0.0182,
        birefringence: -0.008,
        absorption_rgb: [0.4, 0.5, 0.6],
        crystal_system: Some("Trigonal".to_string()),
        optical_character: Some("UniaxialNegative".to_string()),
        biaxial_delta_beta_alpha: Some(0.004),
        per_axis_dispersion_json: Some(
            r#"{"e":{"kind":"cauchy","a":1.7,"b":0.004,"c":0.0}}"#.to_string(),
        ),
        specific_gravity: Some(3.98),
        color_recipe_json: Some(r#"{"active":"fantasy"}"#.to_string()),
        dispersion_model_json: Some(
            r#"{"kind":"cauchy","a":1.768,"b":0.0042,"c":0.0}"#.to_string(),
        ),
        absorption_bands_json: Some("[[460.0,45.0,0.25]]".to_string()),
        c_axis_tilt_deg: Some(30.0),
        c_axis_azimuth_deg: Some(45.5),
        c_axis_second_azimuth_deg: Some(10.0),
        inclusion_families_json: Some("[]".to_string()),
        structure_json: Some(r#"{"kind":"opal"}"#.to_string()),
        gem_data_json: Some(r#"{"mohs":[8.0,8.5]}"#.to_string()),
    }
}

#[test]
fn a_library_record_round_trips_through_json() {
    let record = full_record();
    let json = serde_json::to_string(&record).expect("the record serialises");
    let back: LibraryMaterialRecord = serde_json::from_str(&json).expect("the record reads back");
    assert_eq!(back, record);
}

#[test]
fn a_library_record_lends_every_field_to_the_borrowed_view() {
    let record = full_record();
    let library = record.as_library();
    assert_eq!(library.name, record.name);
    assert_eq!(library.refractive_index, record.refractive_index);
    assert_eq!(library.dispersion, record.dispersion);
    assert_eq!(library.birefringence, record.birefringence);
    assert_eq!(library.absorption_rgb, record.absorption_rgb);
    assert_eq!(library.crystal_system, record.crystal_system.as_deref());
    assert_eq!(
        library.optical_character,
        record.optical_character.as_deref()
    );
    assert_eq!(
        library.biaxial_delta_beta_alpha,
        record.biaxial_delta_beta_alpha
    );
    assert_eq!(
        library.per_axis_dispersion_json,
        record.per_axis_dispersion_json.as_deref()
    );
    assert_eq!(library.specific_gravity, record.specific_gravity);
    assert_eq!(
        library.color_recipe_json,
        record.color_recipe_json.as_deref()
    );
    assert_eq!(
        library.dispersion_model_json,
        record.dispersion_model_json.as_deref()
    );
    assert_eq!(
        library.absorption_bands_json,
        record.absorption_bands_json.as_deref()
    );
    assert_eq!(library.c_axis_tilt_deg, record.c_axis_tilt_deg);
    assert_eq!(library.c_axis_azimuth_deg, record.c_axis_azimuth_deg);
    assert_eq!(
        library.c_axis_second_azimuth_deg,
        record.c_axis_second_azimuth_deg
    );
    assert_eq!(
        library.inclusion_families_json,
        record.inclusion_families_json.as_deref()
    );
    assert_eq!(library.structure_json, record.structure_json.as_deref());
    assert_eq!(library.gem_data_json, record.gem_data_json.as_deref());
}

#[test]
fn a_library_record_reads_json_that_leaves_every_option_out() {
    let minimal: LibraryMaterialRecord = serde_json::from_str(
        r#"{"name":"Plain","refractive_index":1.5,"dispersion":0.01,"birefringence":0.0,"absorption_rgb":[0.0,0.0,0.0]}"#,
    )
    .expect("every optional column may be left out");
    assert_eq!(minimal.name, "Plain");
    assert_eq!(minimal.refractive_index, 1.5);
    assert_eq!(minimal.dispersion, 0.01);
    assert_eq!(minimal.birefringence, 0.0);
    assert_eq!(minimal.absorption_rgb, [0.0, 0.0, 0.0]);
    assert_eq!(minimal.crystal_system, None);
    assert_eq!(minimal.optical_character, None);
    assert_eq!(minimal.biaxial_delta_beta_alpha, None);
    assert_eq!(minimal.per_axis_dispersion_json, None);
    assert_eq!(minimal.specific_gravity, None);
    assert_eq!(minimal.color_recipe_json, None);
    assert_eq!(minimal.dispersion_model_json, None);
    assert_eq!(minimal.absorption_bands_json, None);
    assert_eq!(minimal.c_axis_tilt_deg, None);
    assert_eq!(minimal.c_axis_azimuth_deg, None);
    assert_eq!(minimal.c_axis_second_azimuth_deg, None);
    assert_eq!(minimal.inclusion_families_json, None);
    assert_eq!(minimal.structure_json, None);
    assert_eq!(minimal.gem_data_json, None);
}
