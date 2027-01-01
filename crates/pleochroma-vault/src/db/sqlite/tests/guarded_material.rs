//! The checked writer of everything stored under one custom material's name
//! (`Database::swap_material_if_unchanged`) and its reader (`Database::stored_material`).

use super::{super::*, fixtures::temp_db_path};
use crate::model::{
    material::CustomMaterialRow,
    zoning::{
        MaterialColorVariantRow, MaterialPatternRow, MaterialSwap, MaterialZoningRow,
        StoredMaterial,
    },
};

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn plain_material(name: &str) -> CustomMaterialRow {
    CustomMaterialRow {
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

fn pattern_of(name: &str) -> MaterialPatternRow {
    MaterialPatternRow {
        material_name: name.to_string(),
        pattern_json: "{\"p\":1}".to_string(),
        version: 1,
    }
}

/// A marked material with zones and a pattern.
fn full(name: &str) -> StoredMaterial {
    StoredMaterial {
        row: plain_material(name),
        zoning: Some(zoning_of(name)),
        pattern: Some(pattern_of(name)),
        adopted: true,
    }
}

/// A marked material with zones and no pattern.
fn without_pattern(name: &str) -> StoredMaterial {
    StoredMaterial {
        pattern: None,
        ..full(name)
    }
}

/// Stores `new` under the free name it carries.
fn create(db: &Database, new: &StoredMaterial) {
    let answer = db
        .swap_material_if_unchanged(&new.row.name, None, Some(new))
        .expect("stores");
    assert!(matches!(answer, MaterialSwap::Written(Some(_))));
}

fn stored(db: &Database) -> Option<StoredMaterial> {
    db.stored_material("Melon").expect("reads")
}

/// Swaps "Melon" and gives what is stored now, `None` for a removed material.
fn written(
    db: &Database,
    expected: Option<&StoredMaterial>,
    new: Option<&StoredMaterial>,
) -> Option<StoredMaterial> {
    let before = db.materials_revision().expect("a revision");
    let answer = db
        .swap_material_if_unchanged("Melon", expected, new)
        .expect("swaps");
    assert_ne!(db.materials_revision().expect("a revision"), before);
    match answer {
        MaterialSwap::Written(now) => now.map(|material| *material),
        MaterialSwap::Changed => panic!("the library was expected to hold what was read"),
    }
}

fn set_mark_off(db: &Database) {
    db.conn
        .execute_batch("UPDATE material_zoning SET adopted = 0")
        .expect("clears the mark");
}

#[test]
fn a_material_is_swapped_only_while_the_library_holds_what_was_read() {
    type Change = (&'static str, fn(&Database));
    let changes: [Change; 5] = [
        ("index", |db| {
            let mut row = plain_material("Melon");
            row.refractive_index = 1.62;
            db.save_custom_material(&CustomMaterialParams::from(&row))
                .expect("saves");
        }),
        ("zones", |db| {
            let mut zoning = zoning_of("Melon");
            zoning.zoned_json = "{\"z\":2}".to_string();
            db.save_material_zoning(&zoning).expect("saves");
        }),
        ("pattern", |db| {
            let mut pattern = pattern_of("Melon");
            pattern.pattern_json = "{\"p\":2}".to_string();
            db.save_material_pattern(&pattern).expect("saves");
        }),
        ("mark", set_mark_off),
        ("deleted", |db| {
            db.delete_custom_material("Melon").expect("deletes");
        }),
    ];
    let mut new = full("Melon");
    new.row.dispersion = 0.02;
    for (label, change) in changes {
        let path = temp_db_path("guarded_changed");
        let text = path.to_str().unwrap();
        let a = Database::new(Some(text)).expect("window A");
        create(&a, &full("Melon"));
        let b = Database::new(Some(text)).expect("window B");
        let seen = a.stored_material("melon").expect("reads");
        change(&b);
        let left = stored(&b);
        let zones = b.load_material_zoning("Melon").expect("reads");
        let answer = a
            .swap_material_if_unchanged("Melon", seen.as_ref(), Some(&new))
            .expect("compares");
        assert_eq!(answer, MaterialSwap::Changed, "{label}");
        assert_eq!(stored(&b), left, "{label}");
        assert_eq!(
            b.load_material_zoning("Melon").expect("reads"),
            zones,
            "{label}"
        );
    }

    let path = temp_db_path("guarded_undisturbed");
    let a = Database::new(Some(path.to_str().unwrap())).expect("window A");
    create(&a, &full("Melon"));
    let seen = a.stored_material("melon").expect("reads");
    let now = written(&a, seen.as_ref(), Some(&new)).expect("stored");
    assert_eq!(Some(&now), stored(&a).as_ref());
    assert!(now.adopted);
}

#[test]
fn a_swap_can_create_remove_and_drop_parts() {
    let db = in_memory_db();
    let first = without_pattern("Melon");

    // (a) A free name.
    assert_eq!(written(&db, None, Some(&first)), Some(first.clone()));

    // (b) The same again, still expecting a free name.
    let revision = db.materials_revision().expect("a revision");
    let answer = db
        .swap_material_if_unchanged("Melon", None, Some(&first))
        .expect("compares");
    assert_eq!(answer, MaterialSwap::Changed);
    assert_eq!(db.materials_revision().expect("a revision"), revision);

    // (c) Zones and pattern are dropped.
    db.save_material_pattern(&pattern_of("Melon")).expect("saves");
    let seen = stored(&db);
    let plain = StoredMaterial {
        row: plain_material("Melon"),
        zoning: None,
        pattern: None,
        adopted: false,
    };
    assert_eq!(written(&db, seen.as_ref(), Some(&plain)), Some(plain.clone()));
    assert_eq!(db.load_material_zoning("Melon").expect("reads"), None);
    assert_eq!(db.load_material_pattern("Melon").expect("reads"), None);

    // (d) Removed, with every row, but the saved color variants stay.
    db.save_color_variant(&MaterialColorVariantRow {
        key: "user.melon".to_string(),
        material_name: "Melon".to_string(),
        label: "Green".to_string(),
        version: 1,
        variant_json: "{}".to_string(),
        created_utc: String::new(),
        updated_utc: String::new(),
    })
    .expect("saves the variant");
    let before_full = stored(&db);
    assert_eq!(
        written(&db, before_full.as_ref(), Some(&full("Melon"))),
        Some(full("Melon"))
    );
    assert_eq!(written(&db, Some(&full("Melon")), None), None);
    assert_eq!(db.get_custom_material("Melon").expect("reads"), None);
    assert_eq!(db.load_material_zoning("Melon").expect("reads"), None);
    assert_eq!(db.load_material_pattern("Melon").expect("reads"), None);
    assert_eq!(
        db.load_color_variants_of_material("Melon")
            .expect("reads")
            .len(),
        1
    );

    // (e) Nothing to remove from a free name.
    assert_eq!(written(&db, None, None), None);

    check_parts_under_another_name(&db);
    check_renaming_and_putting_back(&db);
}

/// Rows (f) and (g) of `a_swap_can_create_remove_and_drop_parts`, on a free "Melon".
fn check_parts_under_another_name(db: &Database) {
    let mut other_row = without_pattern("Melon");
    other_row.row.name = "Other".to_string();
    let mut other_zones = without_pattern("Melon");
    other_zones.zoning = Some(zoning_of("Other"));
    let mut other_pattern = full("Melon");
    other_pattern.pattern = Some(pattern_of("Other"));
    for wrong in [&other_row, &other_zones, &other_pattern] {
        assert!(
            db.swap_material_if_unchanged("Melon", None, Some(wrong))
                .is_err()
        );
        assert_eq!(db.get_custom_material("Melon").expect("reads"), None);
        assert_eq!(db.get_custom_material("Other").expect("reads"), None);
    }
}

/// Rows (h) and (i) of `a_swap_can_create_remove_and_drop_parts`, on a free "Melon".
fn check_renaming_and_putting_back(db: &Database) {
    // (h) Another spelling renames all three rows.
    create(db, &full("Melon"));
    let seen = stored(db);
    let now = written(db, seen.as_ref(), Some(&full("MELON"))).expect("stored");
    assert_eq!(now.row.name, "MELON");
    assert_eq!(now.zoning.expect("zones").material_name, "MELON");
    assert_eq!(now.pattern.expect("a pattern").material_name, "MELON");

    // (i) The sides exchanged put the first value back, pattern and mark included.
    let seen = stored(db);
    assert_eq!(
        written(db, seen.as_ref(), Some(&full("Melon"))),
        Some(full("Melon"))
    );
    let first = stored(db).expect("stored");
    let second = written(db, Some(&first), Some(&without_pattern("Melon"))).expect("stored");
    assert_eq!(db.load_material_pattern("Melon").expect("reads"), None);
    assert_eq!(
        written(db, Some(&second), Some(&first)),
        Some(first.clone())
    );
    assert_eq!(stored(db), Some(first.clone()));

    // Zones without the mark are stored without it.
    let unmarked = StoredMaterial {
        adopted: false,
        ..without_pattern("Melon")
    };
    assert_eq!(
        written(db, Some(&first), Some(&unmarked)),
        Some(unmarked.clone())
    );
}

#[test]
fn a_swap_that_fails_midway_changes_nothing() {
    // The material row cannot be deleted: the zones and the pattern must stay.
    let db = in_memory_db();
    create(&db, &full("Melon"));
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE DELETE ON custom_gem_materials \
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .expect("adds the trigger");
    let seen = stored(&db);
    assert!(
        db.swap_material_if_unchanged("Melon", seen.as_ref(), None)
            .is_err()
    );
    assert_eq!(stored(&db), Some(full("Melon")));

    // The zones cannot be inserted: no material row stays.
    let db = in_memory_db();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON material_zoning \
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .expect("adds the trigger");
    assert!(
        db.swap_material_if_unchanged("Melon", None, Some(&full("Melon")))
            .is_err()
    );
    assert_eq!(db.get_custom_material("Melon").expect("reads"), None);
    assert_eq!(db.load_material_pattern("Melon").expect("reads"), None);

    // An index that is no number is refused and nothing is written.
    let db = in_memory_db();
    create(&db, &full("Melon"));
    let mut broken = full("Melon");
    broken.row.refractive_index = f32::NAN;
    let seen = stored(&db);
    assert!(
        db.swap_material_if_unchanged("Melon", seen.as_ref(), Some(&broken))
            .is_err()
    );
    assert_eq!(stored(&db), Some(full("Melon")));
}

#[test]
fn a_material_is_read_in_one_picture() {
    let db = in_memory_db();
    assert_eq!(stored(&db), None);

    db.save_custom_material(&CustomMaterialParams::from(&plain_material("Melon")))
        .expect("saves");
    let plain = stored(&db).expect("stored");
    assert_eq!(
        (plain.zoning, plain.pattern, plain.adopted),
        (None, None, false)
    );

    db.save_material_zoning(&zoning_of("Melon")).expect("saves");
    let zoned = stored(&db).expect("stored");
    assert_eq!(zoned.zoning, Some(zoning_of("Melon")));
    assert!(!zoned.adopted);

    let db = in_memory_db();
    create(&db, &full("Melon"));
    assert_eq!(stored(&db), Some(full("Melon")));

    // A library from before the mark, opened without the migration that adds it.
    let path = temp_db_path("guarded_old_library");
    let text = path.to_str().unwrap();
    {
        let db = Database::new(Some(text)).expect("create");
        db.save_custom_material(&CustomMaterialParams::from(&plain_material("Melon")))
            .expect("saves");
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
                 VALUES ('Melon', 0, 1, '{\"z\":1}');",
            )
            .expect("rebuilds the old table");
    }
    let old = Database::open_read_only(text).expect("open read-only");
    let read = stored(&old).expect("stored");
    assert_eq!(read.zoning, Some(zoning_of("Melon")));
    assert!(!read.adopted);
}
