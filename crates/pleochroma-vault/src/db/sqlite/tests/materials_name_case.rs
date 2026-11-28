//! One custom material per name, whatever its letter case: the save, the delete, and the
//! migration that merges the rows an earlier build stored twice.

use super::super::*;

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn material(name: &str, refractive_index: f32) -> CustomMaterialParams<'_> {
    CustomMaterialParams {
        name,
        refractive_index,
        dispersion: 0.01,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    }
}

/// Every stored material as `(name, refractive index)`, in the reader's order (by name).
fn stored(db: &Database) -> Vec<(String, f32)> {
    db.get_custom_materials()
        .expect("the materials load")
        .into_iter()
        .map(|row| (row.name, row.refractive_index))
        .collect()
}

/// A row as a build before the unique index wrote it.
fn insert_raw(db: &Database, name: &str, refractive_index: f64) -> rusqlite::Result<usize> {
    db.conn.execute(
        "INSERT INTO custom_gem_materials (
             name, refractive_index, dispersion, birefringence,
             absorption_r, absorption_g, absorption_b
         ) VALUES (?1, ?2, 0.01, 0.0, 0.0, 0.0, 0.0)",
        params![name, refractive_index],
    )
}

/// A save under a name that differs from a stored one only in letter case rewrites that
/// material and takes the new spelling. It does not add a second material.
#[test]
fn a_save_under_another_letter_case_replaces_the_material() {
    let db = in_memory_db();
    db.save_custom_material(&material("Melon", 1.55)).unwrap();
    db.save_custom_material(&material("melon", 1.62)).unwrap();
    assert_eq!(stored(&db), vec![("melon".to_string(), 1.62)]);

    // The same spelling again is the ordinary overwrite.
    db.save_custom_material(&material("melon", 1.7)).unwrap();
    assert_eq!(stored(&db), vec![("melon".to_string(), 1.7)]);

    // Another name is another material.
    db.save_custom_material(&material("Lemon", 1.5)).unwrap();
    assert_eq!(
        stored(&db),
        vec![("Lemon".to_string(), 1.5), ("melon".to_string(), 1.7)]
    );
}

#[test]
fn a_delete_finds_the_material_in_any_letter_case() {
    let db = in_memory_db();
    db.save_custom_material(&material("Melon", 1.55)).unwrap();
    db.save_custom_material(&material("Lemon", 1.5)).unwrap();
    db.delete_custom_material("MELON").unwrap();
    assert_eq!(stored(&db), vec![("Lemon".to_string(), 1.5)]);
}

/// One material is read by its name in any letter case, without reading the table.
#[test]
fn one_material_is_read_by_its_name_in_any_letter_case() {
    let db = in_memory_db();
    db.save_custom_material(&material("Melon", 1.55)).unwrap();
    db.save_custom_material(&material("Lemon", 1.5)).unwrap();

    let found = db.get_custom_material("mELON").unwrap().expect("found");
    assert_eq!(
        (found.name.as_str(), found.refractive_index),
        ("Melon", 1.55)
    );
    assert!(db.get_custom_material("Lime").unwrap().is_none());
}

/// A delete says how many rows it removed.
#[test]
fn a_delete_returns_the_row_count() {
    let db = in_memory_db();
    db.save_custom_material(&material("Melon", 1.55)).unwrap();
    assert_eq!(db.delete_custom_material("melon").unwrap(), 1);
    assert_eq!(db.delete_custom_material("melon").unwrap(), 0);
}

/// A material no tracer can use is refused before anything is written.
#[test]
fn a_material_with_a_value_no_tracer_can_use_is_refused() {
    let db = in_memory_db();
    db.save_custom_material(&material("Kept", 1.5)).unwrap();
    for bad in [0.0, -1.5, f32::NAN, f32::INFINITY] {
        assert!(
            db.save_custom_material(&material("Kept", bad)).is_err(),
            "refractive index {bad}"
        );
    }
    let negative_dispersion = CustomMaterialParams {
        dispersion: -0.01,
        ..material("Kept", 1.5)
    };
    assert!(db.save_custom_material(&negative_dispersion).is_err());
    let not_finite = CustomMaterialParams {
        specific_gravity: Some(f32::NAN),
        ..material("Kept", 1.5)
    };
    assert!(db.save_custom_material(&not_finite).is_err());
    assert_eq!(stored(&db), vec![("Kept".to_string(), 1.5)]);
}

/// A row that cannot be decoded is skipped; the other materials are still listed.
#[test]
fn a_row_that_cannot_be_decoded_is_skipped() {
    let db = in_memory_db();
    db.save_custom_material(&material("Fine", 1.5)).unwrap();
    db.conn
        .execute_batch(
            "INSERT INTO custom_gem_materials (
                 name, refractive_index, dispersion, birefringence,
                 absorption_r, absorption_g, absorption_b
             ) VALUES ('Damaged', 'not a number', 0.01, 0.0, 0.0, 0.0, 0.0)",
        )
        .unwrap();
    assert_eq!(stored(&db), vec![("Fine".to_string(), 1.5)]);
}

/// Deleting a material removes its row and nothing else: its pattern, zones and color variants
/// are keyed by name without a foreign key, and the caller removes them (the start-up prune
/// takes the pattern and zone rows; `delete_color_variants_of_material` the variants).
#[test]
fn a_delete_leaves_the_pattern_zones_and_variants_to_the_caller() {
    use crate::model::zoning::{MaterialColorVariantRow, MaterialPatternRow, MaterialZoningRow};

    let db = in_memory_db();
    db.save_custom_material(&material("Melon", 1.55)).unwrap();
    db.save_material_pattern(&MaterialPatternRow {
        material_name: "Melon".to_string(),
        pattern_json: "{}".to_string(),
        version: 1,
    })
    .unwrap();
    db.save_material_zoning(&MaterialZoningRow {
        material_name: "Melon".to_string(),
        zoned_json: "{}".to_string(),
        relative_to_stone: false,
        version: 1,
    })
    .unwrap();
    db.save_color_variant(&MaterialColorVariantRow {
        key: "user.1".to_string(),
        material_name: "Melon".to_string(),
        label: "Deep".to_string(),
        version: 1,
        variant_json: "{}".to_string(),
        created_utc: String::new(),
        updated_utc: String::new(),
    })
    .unwrap();

    assert_eq!(db.delete_custom_material("Melon").unwrap(), 1);
    assert!(db.load_material_pattern("Melon").unwrap().is_some());
    assert!(db.load_material_zoning("Melon").unwrap().is_some());
    assert_eq!(
        db.load_color_variants_of_material("Melon").unwrap().len(),
        1
    );

    // The caller's own removal takes each one.
    db.delete_material_pattern_and_zoning("Melon").unwrap();
    assert_eq!(db.delete_color_variants_of_material("Melon").unwrap(), 1);
    assert!(db.load_material_pattern("Melon").unwrap().is_none());
    assert!(db.load_material_zoning("Melon").unwrap().is_none());
    assert!(
        db.load_color_variants_of_material("Melon")
            .unwrap()
            .is_empty(),
        "no color variant of the material is left"
    );
}

/// A library of an earlier build can hold two rows whose names differ only in letter case.
/// The migration keeps the one stored last, and the database then refuses such a pair.
#[test]
fn rows_that_differ_only_in_letter_case_are_merged_by_the_migration() {
    let db = in_memory_db();
    // The state an earlier build left: no index, and "melon" saved over "Melon" as a new row.
    db.conn
        .execute_batch("DROP INDEX idx_custom_gem_materials_name_nocase;")
        .unwrap();
    insert_raw(&db, "Melon", 1.55).unwrap();
    insert_raw(&db, "melon", 1.62).unwrap();
    insert_raw(&db, "Lemon", 1.5).unwrap();
    assert_eq!(stored(&db).len(), 3);

    db.migrate_custom_material_name_nocase().unwrap();
    assert_eq!(
        stored(&db),
        vec![("Lemon".to_string(), 1.5), ("melon".to_string(), 1.62)]
    );

    // A second run changes nothing.
    db.migrate_custom_material_name_nocase().unwrap();
    assert_eq!(stored(&db).len(), 2);
    assert!(
        insert_raw(&db, "MELON", 1.0).is_err(),
        "the unique index refuses a name that differs only in letter case"
    );
}
