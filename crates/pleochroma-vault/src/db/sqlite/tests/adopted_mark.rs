//! The provenance mark of a material's zones: which materials Use Color made,
//! kept in the `adopted` column of `material_zoning`.

use super::{super::*, fixtures::temp_db_path};
use crate::model::{
    material::CustomMaterialRow,
    zoning::{MaterialSwap, MaterialZoningRow, StoredMaterial},
};

/// Writes `name` with its zones and the given mark over whatever is stored under it.
fn write_marked(db: &Database, name: &str, adopted: bool) {
    let expected = db.stored_material(name).unwrap();
    let new = StoredMaterial {
        row: CustomMaterialRow {
            name: name.to_string(),
            refractive_index: 1.55,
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
        },
        zoning: Some(zoning_of(name)),
        pattern: None,
        adopted,
    };
    let answer = db
        .swap_material_if_unchanged(name, expected.as_ref(), Some(&new))
        .unwrap();
    assert!(matches!(answer, MaterialSwap::Written(Some(_))));
}

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn plain_material(name: &str) -> CustomMaterialParams<'_> {
    CustomMaterialParams {
        name,
        refractive_index: 1.55,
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

fn zoning_of(name: &str) -> MaterialZoningRow {
    MaterialZoningRow {
        material_name: name.to_string(),
        zoned_json: "{\"z\":1}".to_string(),
        relative_to_stone: false,
        version: 1,
    }
}

/// A material whose zones the cutter wrote (the ordinary writers) is not marked adopted,
/// even though it has a zone row; only the adoption writer marks.
#[test]
fn a_cutters_own_material_with_zones_is_not_adopted() {
    let db = in_memory_db();
    db.save_custom_material(&plain_material("Mine")).unwrap();
    db.save_material_zoning(&zoning_of("Mine")).unwrap();
    db.save_material_zoning(&zoning_of("Loose")).unwrap();
    assert!(!db.material_zoning_adopted("Mine").unwrap());
    assert!(!db.material_zoning_adopted("Loose").unwrap());
    assert!(!db.material_zoning_adopted("Nothing stored").unwrap());
}

/// The adoption writer marks the zones (case-insensitive lookup), a later ordinary save of
/// the zones leaves the mark, and writing with `adopted = false` clears it.
#[test]
fn the_adoption_writer_marks_and_other_writers_keep_the_mark() {
    let db = in_memory_db();
    write_marked(&db, "Plan - Design color", true);
    assert!(db.material_zoning_adopted("plan - design COLOR").unwrap());
    db.save_material_zoning(&zoning_of("Plan - Design color"))
        .unwrap();
    assert!(db.material_zoning_adopted("Plan - Design color").unwrap());
    write_marked(&db, "Plan - Design color", false);
    assert!(!db.material_zoning_adopted("Plan - Design color").unwrap());
    assert_eq!(db.all_material_zonings().unwrap().len(), 1);
}

/// A library from before the mark loads: its zone rows read as not adopted, a read-only
/// open (no migration) answers the same, and a normal open adds the column and can mark.
#[test]
fn a_library_from_before_the_mark_loads_with_nothing_adopted() {
    let path = temp_db_path("adopted_mark_old_library");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        db.save_custom_material(&plain_material("Old color"))
            .unwrap();
        db.conn
            .execute_batch(
                "DROP TABLE material_zoning;
                 CREATE TABLE material_zoning (
                    material_name TEXT PRIMARY KEY COLLATE NOCASE,
                    relative_to_stone INTEGER NOT NULL DEFAULT 0,
                    version INTEGER NOT NULL,
                    zoned_json TEXT NOT NULL
                 );
                 INSERT INTO material_zoning (material_name, relative_to_stone, version, zoned_json)
                 VALUES ('Old color', 0, 1, '{\"z\":1}');",
            )
            .unwrap();
    }
    let ro = Database::open_read_only(path_text).expect("open read-only");
    assert_eq!(
        ro.load_material_zoning("Old color").unwrap(),
        Some(zoning_of("Old color"))
    );
    assert!(!ro.material_zoning_adopted("Old color").unwrap());
    drop(ro);

    let db = Database::new(Some(path_text)).expect("reopen migrates");
    assert!(!db.material_zoning_adopted("Old color").unwrap());
    assert_eq!(
        db.load_material_zoning("Old color").unwrap(),
        Some(zoning_of("Old color"))
    );
    write_marked(&db, "Old color", true);
    assert!(db.material_zoning_adopted("Old color").unwrap());
    drop(db);
}

/// Adding the column twice (a second process won the race) is not a failure.
#[test]
fn adding_the_adopted_column_twice_is_not_a_failure() {
    let db = in_memory_db();
    super::super::zoning_store::add_material_adopted_column(&db.conn).unwrap();
    super::super::zoning_store::add_material_adopted_column(&db.conn).unwrap();
}
