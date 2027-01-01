//! One custom material per name, whatever its letter case: the save, the delete, and the
//! migration that merges the rows an earlier build stored twice.

use super::super::*;

#[test]
fn the_material_name_key_folds_as_the_vault_does() {
    use crate::model::material::material_name_key;

    let db = in_memory_db();
    for (name, ri) in [
        ("Émeraude", 1.57),
        ("émeraude", 1.58),
        ("My Garnet", 1.74),
        ("MY GARNET", 1.75),
    ] {
        db.save_custom_material(&material(name, ri))
            .expect("save material");
    }
    assert_eq!(stored(&db).len(), 3);

    let read = |name| db.get_custom_material(name).expect("read material").expect("stored material");
    assert_eq!(read("My Garnet").refractive_index.to_bits(), 1.75_f32.to_bits());
    let names = ["Émeraude", "émeraude", "My Garnet", "MY GARNET", "my garnet"];
    for a in names {
        for b in names {
            assert_eq!(material_name_key(a) == material_name_key(b), read(a) == read(b));
        }
    }
    assert_eq!(material_name_key("ÉMERAUDE"), "Émeraude".to_ascii_lowercase());
    assert_ne!(material_name_key("ÉMERAUDE"), material_name_key("émeraude"));
}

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

/// A delete finds the material whatever the letter case of the name.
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

/// The materials revision moves with every insert, update and delete
/// (so a reader keeps its read of the catalogue exactly until it moves) and stays still for a
/// read and for a delete that finds nothing.
#[test]
fn the_materials_revision_moves_with_every_write_and_not_otherwise() {
    let db = in_memory_db();
    let start = db.materials_revision().expect("the revision reads");
    let _ = stored(&db);
    assert_eq!(db.materials_revision().expect("reads"), start, "a read");
    db.save_custom_material(&material("Boom", 1.7))
        .expect("insert");
    let inserted = db.materials_revision().expect("reads");
    assert_ne!(inserted, start, "an insert");
    db.save_custom_material(&material("boom", 1.8))
        .expect("update");
    let updated = db.materials_revision().expect("reads");
    assert_ne!(updated, inserted, "an update");
    assert_eq!(db.delete_custom_material("BOOM").expect("delete"), 1);
    let deleted = db.materials_revision().expect("reads");
    assert_ne!(deleted, updated, "a delete");
    assert_eq!(db.delete_custom_material("BOOM").expect("delete"), 0);
    assert_eq!(
        db.materials_revision().expect("reads"),
        deleted,
        "a delete that finds nothing"
    );
}

/// The stored color pattern and zones are part of a material's optics: the revision moves with
/// each of their writes, so a reader reads the catalogue again. Fails when one of the writes
/// leaves it still.
#[test]
fn the_materials_revision_moves_with_pattern_and_zone_writes() {
    use crate::model::zoning::{MaterialPatternRow, MaterialZoningRow};

    let db = in_memory_db();
    db.save_custom_material(&material("Melon", 1.55)).unwrap();
    let mut last = db.materials_revision().expect("reads");
    let mut moved = |what: &str| {
        let now = db.materials_revision().expect("reads");
        assert_ne!(now, last, "{what}");
        last = now;
    };
    db.save_material_pattern(&MaterialPatternRow {
        material_name: "Melon".to_string(),
        pattern_json: "{}".to_string(),
        version: 1,
    })
    .unwrap();
    moved("a pattern write");
    db.save_material_zoning(&MaterialZoningRow {
        material_name: "Melon".to_string(),
        zoned_json: "{}".to_string(),
        relative_to_stone: false,
        version: 1,
    })
    .unwrap();
    moved("a zone write");
    assert_eq!(db.delete_material_zoning("Melon").unwrap(), 1);
    moved("a zone delete");
    db.delete_material_pattern_and_zoning("Melon").unwrap();
    moved("a pattern delete");
}

/// The app's editor saves materials through a connection of its own
/// (`VaultWriter`); the revision of another handle on the file moves with that write.
#[test]
fn a_write_by_another_connection_moves_the_materials_revision() {
    let reader = super::fixtures::temp_db("materials_revision");
    let before = reader.materials_revision().expect("reads");
    let writer = Database::new(reader.path()).expect("a second handle on the file");
    writer
        .save_custom_material(&material("Boom", 1.7))
        .expect("insert");
    assert_ne!(reader.materials_revision().expect("reads"), before);
    assert_eq!(stored(&reader).len(), 1);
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

/// A failed step of the read (busy, I/O, corruption: not a decode failure) is an error,
/// not a shortened list. A decode failure still skips only its row.
#[test]
fn a_failed_step_of_the_materials_read_is_an_error() {
    use super::super::materials::collect_material_rows;

    let damaged = rusqlite::Error::InvalidColumnType(
        1,
        "refractive_index".to_string(),
        rusqlite::types::Type::Text,
    );

    let row = |name: &str| Ok((Some(name.to_owned()), Ok(db_row(name))));
    let busy = || {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None)
    };

    let skipped = collect_material_rows(vec![
        row("A"),
        Ok((Some("D".to_owned()), Err(damaged))),
        row("B"),
    ])
    .expect("a decode failure skips its row only");
    assert_eq!(skipped.rows.len(), 2);
    assert_eq!(skipped.damaged, [Some("D".to_owned())]);

    let failed_step = collect_material_rows(vec![row("A"), Err(busy()), row("B")]);
    assert!(
        failed_step.is_err(),
        "a failed step must not return a shortened list"
    );

    let failed_value = collect_material_rows(vec![
        row("A"),
        Ok((Some("C".to_owned()), Err(busy()))),
    ]);
    assert!(
        failed_value.is_err(),
        "an error that is no decode failure must not cost only its row"
    );
}

/// A row that cannot be decoded is left out and named; a row whose name cannot be read either
/// is counted without one.
#[test]
fn a_damaged_material_is_named_and_the_others_are_read() {
    let db = in_memory_db();
    let empty = db.read_custom_materials().expect("an empty library reads");
    assert!(empty.rows.is_empty() && empty.damaged.is_empty());

    for (name, ri) in [("Alpha", 1.55), ("My Garnet", 1.76), ("Nameless", 1.6)] {
        db.save_custom_material(&material(name, ri))
            .expect("save material");
    }
    let sound = db.read_custom_materials().expect("a sound library reads");
    assert_eq!(sound.rows.len(), 3);
    assert_eq!(sound.damaged, [] as [Option<String>; 0]);

    db.conn
        .execute_batch(
            "UPDATE custom_gem_materials SET refractive_index = 'broken' WHERE name = 'My Garnet';
             UPDATE custom_gem_materials SET name = CAST(X'FF' AS TEXT) WHERE name = 'Nameless';",
        )
        .expect("the rows are damaged");
    let read = db.read_custom_materials().expect("the read goes on");
    let names: Vec<&str> = read.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["Alpha"]);
    assert_eq!(read.damaged, [Some("My Garnet".to_owned()), None]);
    assert_eq!(db.get_custom_materials().expect("the list reads"), read.rows);
}

/// A material row as the reader returns it.
fn db_row(name: &str) -> crate::model::material::CustomMaterialRow {
    let db = in_memory_db();
    db.save_custom_material(&material(name, 1.5)).unwrap();
    db.get_custom_material(name).unwrap().expect("saved")
}

/// A save is one unit inside the caller's transaction. A save the database refuses
/// (here by a trigger on the insert) leaves the rows written before it, and the caller's
/// transaction stays open and usable.
#[test]
fn a_refused_save_is_undone_and_leaves_the_callers_transaction_usable() {
    let db = in_memory_db();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_boom BEFORE INSERT ON custom_gem_materials
             WHEN NEW.name = 'Boom' BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    db.save_custom_material(&material("Kept", 1.5)).unwrap();

    let tx = db.conn.unchecked_transaction().unwrap();
    db.save_custom_material(&material("Inside", 1.6)).unwrap();
    assert!(db.save_custom_material(&material("Boom", 1.7)).is_err());
    assert!(
        !db.conn.is_autocommit(),
        "the caller's transaction is still open"
    );
    db.save_custom_material(&material("After", 1.8)).unwrap();
    tx.commit().unwrap();

    assert_eq!(
        stored(&db),
        vec![
            ("After".to_string(), 1.8),
            ("Inside".to_string(), 1.6),
            ("Kept".to_string(), 1.5)
        ]
    );
    assert!(db.conn.is_autocommit());

    // Alone, the refused save leaves no transaction behind either.
    assert!(db.save_custom_material(&material("Boom", 1.7)).is_err());
    assert!(db.conn.is_autocommit());
    assert_eq!(stored(&db).len(), 3);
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
