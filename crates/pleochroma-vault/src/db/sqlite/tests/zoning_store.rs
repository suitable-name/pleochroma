//! The rough-color, pose, material-zoning and render-job-zoning side tables.
//!
//! Covers creation and reopening, round trips, atomic replacement, read-only behaviour and
//! orphan pruning.

use super::{
    super::*,
    fixtures::{colour_plan_ids, store_colour, temp_db_path},
};
use crate::model::{
    material::CustomMaterialRow,
    zoning::{
        MaterialSwap, MaterialZoningRow, RoughColourPhotoMeta, RoughColourPhotoRow,
        RoughColourRow, StonePoseChoiceRow, StoredMaterial,
    },
};
use std::collections::BTreeSet;

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn table_names(db: &Database) -> BTreeSet<String> {
    let mut stmt = db
        .conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap();
    stmt.query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<BTreeSet<_>>>()
        .unwrap()
}

fn colour(plan_id: i64, tag: &str) -> RoughColourRow {
    RoughColourRow {
        plan_id,
        zoned_json: format!("{{\"zoned\":\"{tag}\"}}"),
        fit_json: format!("{{\"fit\":\"{tag}\"}}"),
        version: 1,
        created: 1_700_000_000,
    }
}

fn photo(plan_id: i64, view: u32, kind: &str, bytes: Vec<u8>) -> RoughColourPhotoRow {
    RoughColourPhotoRow {
        plan_id,
        view,
        kind: kind.to_string(),
        width: 2,
        height: 3,
        encoding: "f16le".to_string(),
        data: bytes,
    }
}

fn material(name: &str, relative: bool) -> MaterialZoningRow {
    MaterialZoningRow {
        material_name: name.to_string(),
        zoned_json: "{\"z\":1}".to_string(),
        relative_to_stone: relative,
        version: 1,
    }
}

mod photo_reads;
mod pose_writes;

#[test]
fn a_new_database_has_all_side_tables_and_reopening_keeps_them() {
    let path = temp_db_path("zoning_tables");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        let tables = table_names(&db);
        for name in [
            "rough_colour",
            "rough_colour_photo",
            "stone_pose_choice",
            "best_color_plan",
            "material_zoning",
            "render_job_zoning",
        ] {
            assert!(tables.contains(name), "missing {name}");
        }
        store_colour(&db, &colour(7, "a"), &[]).unwrap();
    }
    let db = Database::new(Some(path_text)).expect("reopen");
    assert_eq!(db.load_rough_colour(7).unwrap(), Some(colour(7, "a")));
    drop(db);
}

#[test]
fn rough_colour_round_trips_replaces_and_lists() {
    let db = in_memory_db();
    assert_eq!(db.load_rough_colour(1).unwrap(), None);
    store_colour(&db, &colour(1, "first"), &[]).unwrap();
    store_colour(&db, &colour(2, "second"), &[]).unwrap();
    assert_eq!(db.load_rough_colour(1).unwrap(), Some(colour(1, "first")));
    store_colour(&db, &colour(1, "again"), &[]).unwrap();
    assert_eq!(db.load_rough_colour(1).unwrap(), Some(colour(1, "again")));
    assert_eq!(db.load_rough_colour(2).unwrap(), Some(colour(2, "second")));
    assert_eq!(colour_plan_ids(&db), [1, 2]);
}

#[test]
fn photos_round_trip_bit_exactly_and_list_without_their_bytes() {
    let db = in_memory_db();
    let bytes: Vec<u8> = (0..=255).collect();
    store_colour(
        &db,
        &colour(3, "photos"),
        &[
            photo(3, 1, "variance", bytes.clone()),
            photo(3, 0, "transmittance", vec![9; 12]),
        ],
    )
    .unwrap();
    let loaded = db
        .load_rough_colour_photo(3, 1, "variance")
        .unwrap()
        .expect("stored");
    assert_eq!(loaded.data, bytes);
    assert_eq!((loaded.width, loaded.height), (2, 3));
    assert_eq!(loaded.encoding, "f16le");
    assert_eq!(db.load_rough_colour_photo(3, 1, "mask").unwrap(), None);

    let listing = db.list_rough_colour_photos(3).unwrap();
    assert_eq!(listing.len(), 2);
    assert_eq!(
        (listing[0].view, listing[0].kind.as_str()),
        (0, "transmittance")
    );
    assert_eq!(listing[0].byte_len, 12);
    assert_eq!(listing[1].byte_len, 256);

    // Storing the same view and kind again keeps one row, with the new bytes.
    store_colour(
        &db,
        &colour(3, "photos"),
        &[photo(3, 0, "transmittance", vec![1])],
    )
    .unwrap();
    assert_eq!(db.list_rough_colour_photos(3).unwrap().len(), 1);
    let replaced = db
        .load_rough_colour_photo(3, 0, "transmittance")
        .unwrap()
        .expect("stored");
    assert_eq!(replaced.data, vec![1]);
}

#[test]
fn pose_choices_store_only_non_canonical_poses() {
    let db = in_memory_db();
    db.set_stone_pose_choice(5, 1, 4, 2).unwrap();
    db.set_stone_pose_choice(5, 0, 7, 3).unwrap();
    db.set_stone_pose_choice(6, 0, 0, 1).unwrap();
    assert_eq!(
        db.stone_pose_choices(5).unwrap(),
        vec![
            StonePoseChoiceRow {
                layout_index: 0,
                stone_index: 7,
                pose: 3
            },
            StonePoseChoiceRow {
                layout_index: 1,
                stone_index: 4,
                pose: 2
            },
        ]
    );
    // Back to canonical removes the row.
    db.set_stone_pose_choice(5, 1, 4, 0).unwrap();
    assert_eq!(db.stone_pose_choices(5).unwrap().len(), 1);
    // Changing a choice replaces it.
    db.set_stone_pose_choice(5, 0, 7, 1).unwrap();
    assert_eq!(db.stone_pose_choices(5).unwrap()[0].pose, 1);
    // The last choice of a plan goes the same way and leaves another plan's alone.
    db.set_stone_pose_choice(5, 0, 7, 0).unwrap();
    assert_eq!(
        db.stone_pose_choices(5).unwrap(),
        [] as [StonePoseChoiceRow; 0]
    );
    assert_eq!(db.stone_pose_choices(6).unwrap().len(), 1);
}

#[test]
fn material_zoning_is_keyed_by_name_ignoring_ascii_case() {
    let db = in_memory_db();
    db.save_material_zoning(&material("Rough 1 color", false))
        .unwrap();
    db.save_material_zoning(&material("Library Bicolor", true))
        .unwrap();
    let found = db
        .load_material_zoning("rough 1 COLOR")
        .unwrap()
        .expect("case-insensitive");
    assert!(!found.relative_to_stone);
    assert!(
        db.load_material_zoning("library bicolor")
            .unwrap()
            .unwrap()
            .relative_to_stone
    );
    // The same name in another case replaces, it does not add a row.
    db.save_material_zoning(&material("ROUGH 1 COLOR", true))
        .unwrap();
    assert_eq!(db.all_material_zonings().unwrap().len(), 2);
    assert!(
        db.load_material_zoning("Rough 1 color")
            .unwrap()
            .unwrap()
            .relative_to_stone
    );
    assert_eq!(db.delete_material_zoning("library BICOLOR").unwrap(), 1);
    assert_eq!(db.delete_material_zoning("library BICOLOR").unwrap(), 0);
}

#[test]
fn render_job_zoning_round_trips() {
    let db = in_memory_db();
    assert_eq!(db.load_render_job_zoning(4).unwrap(), None);
    db.save_render_job_zoning(4, 1, "{\"a\":1}").unwrap();
    db.save_render_job_zoning(4, 2, "{\"a\":2}").unwrap();
    assert_eq!(
        db.load_render_job_zoning(4).unwrap(),
        Some((2, "{\"a\":2}".to_string()))
    );
    assert_eq!(db.delete_render_job_zoning(4).unwrap(), 1);
    assert_eq!(db.load_render_job_zoning(4).unwrap(), None);
}

#[test]
fn a_render_job_table_without_the_version_column_is_migrated_and_read_as_version_one() {
    let path = temp_db_path("zoning_job_version_column");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        db.conn
            .execute_batch(
                "DROP TABLE render_job_zoning;
                 CREATE TABLE render_job_zoning (
                    job_id INTEGER PRIMARY KEY,
                    zoned_json TEXT NOT NULL
                 );
                 INSERT INTO render_job_zoning (job_id, zoned_json) VALUES (8, '{\"old\":1}');",
            )
            .unwrap();
    }
    // A read-only open runs no migration: the old row reads as version 1.
    let ro = Database::open_read_only(path_text).expect("open read-only");
    assert_eq!(
        ro.load_render_job_zoning(8).unwrap(),
        Some((1, "{\"old\":1}".to_string()))
    );
    drop(ro);
    // A normal open adds the column, keeps the row, and stores real versions from then on.
    let db = Database::new(Some(path_text)).expect("reopen");
    assert_eq!(
        db.load_render_job_zoning(8).unwrap(),
        Some((1, "{\"old\":1}".to_string()))
    );
    db.save_render_job_zoning(9, 3, "{\"new\":1}").unwrap();
    assert_eq!(
        db.load_render_job_zoning(9).unwrap(),
        Some((3, "{\"new\":1}".to_string()))
    );
    drop(db);
}

#[test]
fn replacing_a_rough_colour_swaps_its_photos_and_removes_the_stale_views() {
    let db = in_memory_db();
    store_colour(
        &db,
        &colour(1, "old"),
        &[
            photo(1, 0, "transmittance", vec![1]),
            photo(1, 5, "transmittance", vec![5]),
        ],
    )
    .unwrap();
    store_colour(
        &db,
        &colour(2, "other"),
        &[photo(2, 0, "transmittance", vec![7])],
    )
    .unwrap();
    db.set_stone_pose_choice(1, 0, 0, 2).unwrap();

    store_colour(
        &db,
        &colour(1, "new"),
        &[
            photo(1, 0, "transmittance", vec![10, 11]),
            photo(1, 0, "variance", vec![12]),
        ],
    )
    .unwrap();

    assert_eq!(db.load_rough_colour(1).unwrap(), Some(colour(1, "new")));
    let listing = db.list_rough_colour_photos(1).unwrap();
    assert_eq!(
        listing
            .iter()
            .map(|meta| (meta.view, meta.kind.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "transmittance"), (0, "variance")],
        "view 5 was not prepared this time and must be gone"
    );
    assert_eq!(
        db.load_rough_colour_photo(1, 0, "transmittance")
            .unwrap()
            .unwrap()
            .data,
        vec![10, 11]
    );
    // Another plan's photos and this plan's pose choices are untouched.
    assert_eq!(db.list_rough_colour_photos(2).unwrap().len(), 1);
    assert_eq!(db.stone_pose_choices(1).unwrap().len(), 1);

    // An empty photo list is a valid replacement: the color with no cached photos.
    store_colour(&db, &colour(1, "bare"), &[]).unwrap();
    assert_eq!(db.list_rough_colour_photos(1).unwrap().len(), 0);
}

#[test]
fn a_failing_photo_rolls_the_whole_replacement_back() {
    let db = in_memory_db();
    store_colour(
        &db,
        &colour(1, "old"),
        &[photo(1, 0, "transmittance", vec![1, 2, 3])],
    )
    .unwrap();
    // A trigger makes the second insert fail after the color and the first photo went in.
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_boom BEFORE INSERT ON rough_colour_photo
             WHEN NEW.kind = 'boom'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let result = store_colour(
        &db,
        &colour(1, "new"),
        &[
            photo(1, 0, "transmittance", vec![9]),
            photo(1, 1, "boom", vec![9]),
        ],
    );
    assert!(result.is_err());
    assert_eq!(db.load_rough_colour(1).unwrap(), Some(colour(1, "old")));
    let kept = db.list_rough_colour_photos(1).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        db.load_rough_colour_photo(1, 0, "transmittance")
            .unwrap()
            .unwrap()
            .data,
        vec![1, 2, 3]
    );
}

#[test]
fn a_photo_of_another_plan_is_refused_before_anything_is_written() {
    let db = in_memory_db();
    let result = store_colour(
        &db,
        &colour(1, "x"),
        &[photo(2, 0, "transmittance", vec![1])],
    );
    assert!(result.is_err());
    assert_eq!(db.load_rough_colour(1).unwrap(), None);
}

#[test]
fn pruning_removes_only_rows_whose_owner_is_gone() {
    let db = in_memory_db();
    let kept_plan = db.save_rough_plan("Kept", 1, "{}", "s", 10).unwrap();
    let gone_plan = db.save_rough_plan("Gone", 1, "{}", "s", 10).unwrap();
    for plan in [kept_plan, gone_plan] {
        store_colour(
            &db,
            &colour(plan, "x"),
            &[photo(plan, 0, "transmittance", vec![1])],
        )
        .unwrap();
        db.set_stone_pose_choice(plan, 0, 1, 2).unwrap();
        db.conn
            .execute(
                "INSERT INTO best_color_plan (plan_id) VALUES (?1)",
                [plan],
            )
            .unwrap();
    }
    db.save_custom_material(&plain_material("Kept color"))
        .unwrap();
    db.save_material_zoning(&material("Kept color", false))
        .unwrap();
    db.save_material_zoning(&material("Deleted color", false))
        .unwrap();
    db.save_render_job_zoning(404, 1, "{}").unwrap();

    assert_eq!(db.delete_saved_rough_plan(gone_plan).unwrap(), 1);
    let removed = db.prune_zoning_orphans().unwrap();
    // gone plan: color + photo + pose + orientation = 4; deleted material = 1; missing job = 1.
    assert_eq!(removed, 6);
    assert!(db.plan_best_color(kept_plan).unwrap());
    assert_eq!(colour_plan_ids(&db), [kept_plan]);
    assert_eq!(db.list_rough_colour_photos(kept_plan).unwrap().len(), 1);
    assert_eq!(db.stone_pose_choices(kept_plan).unwrap().len(), 1);
    assert!(db.load_material_zoning("Kept color").unwrap().is_some());
    assert!(db.load_material_zoning("Deleted color").unwrap().is_none());
    assert_eq!(db.load_render_job_zoning(404).unwrap(), None);
}

#[test]
fn a_read_only_connection_reads_what_is_there_and_refuses_writes() {
    let path = temp_db_path("zoning_read_only");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        store_colour(&db, &colour(1, "ro"), &[]).unwrap();
        db.save_material_zoning(&material("Ro color", false))
            .unwrap();
    }
    let ro = Database::open_read_only(path_text).expect("open read-only");
    assert_eq!(ro.load_rough_colour(1).unwrap(), Some(colour(1, "ro")));
    assert!(ro.load_material_zoning("ro color").unwrap().is_some());
    assert!(store_colour(&ro, &colour(2, "no"), &[]).is_err());
    drop(ro);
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

/// The zones of `name` as the material tests store them: not relative to the stone.
fn zoning_of(name: &str) -> MaterialZoningRow {
    material(name, false)
}

/// `name` with its zones and the mark, as the adoption writes it.
fn marked_material(name: &str, zones_name: &str) -> StoredMaterial {
    StoredMaterial {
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
        zoning: Some(zoning_of(zones_name)),
        pattern: None,
        adopted: true,
    }
}

/// Writes `name` with its zones over whatever is stored under it.
fn write_material_with_zones(db: &Database, name: &str) -> anyhow::Result<MaterialSwap> {
    let expected = db.stored_material(name)?;
    db.swap_material_if_unchanged(name, expected.as_ref(), Some(&marked_material(name, name)))
}

#[test]
fn a_material_and_its_zones_are_written_together() {
    let db = in_memory_db();
    let save = || {
        write_material_with_zones(&db, "Melon color").unwrap();
    };
    save();
    assert_eq!(db.get_custom_materials().unwrap().len(), 1);
    assert_eq!(
        db.load_material_zoning("Melon color").unwrap(),
        Some(zoning_of("Melon color"))
    );
    // Replacing keeps one row of each.
    save();
    assert_eq!(db.get_custom_materials().unwrap().len(), 1);
    assert_eq!(db.all_material_zonings().unwrap().len(), 1);
}

#[test]
fn a_refused_zoning_write_leaves_no_material_row_behind() {
    let db = in_memory_db();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON material_zoning \
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .unwrap();
    let error = write_material_with_zones(&db, "Melon color").unwrap_err();
    assert!(format!("{error:#}").contains("Melon color"), "{error:#}");
    assert_eq!(
        db.get_custom_materials().unwrap(),
        [] as [crate::model::material::CustomMaterialRow; 0]
    );

    // A mismatching name is refused before anything is written.
    let db = in_memory_db();
    assert!(
        db.swap_material_if_unchanged("A", None, Some(&marked_material("A", "B")))
            .is_err()
    );
    assert_eq!(db.get_custom_materials().unwrap().len(), 0);
}

/// Deleting a custom material alone leaves its zones (they are keyed by name), which
/// is why the app deletes them in its own guarded transaction (`custom_materials::save`, tested
/// there through `apply_custom_material_delete`).
#[test]
fn deleting_a_material_alone_leaves_its_zones_for_the_caller_to_remove() {
    let db = in_memory_db();
    write_material_with_zones(&db, "Melon color").unwrap();
    assert_eq!(db.delete_custom_material("Melon color").unwrap(), 1);
    assert!(db.load_material_zoning("MELON COLOR").unwrap().is_some());
    assert_eq!(db.delete_material_zoning("melon color").unwrap(), 1);
    assert_eq!(db.all_material_zonings().unwrap().len(), 0);
}

/// One row with an impossible number (a negative `version`, `width` or `pose`) leaves the
/// rest of each listing readable instead of failing all three.
#[test]
fn a_damaged_row_is_left_out_of_a_listing_instead_of_failing_it() {
    let db = in_memory_db();
    db.set_stone_pose_choice(1, 0, 0, 2).unwrap();
    db.conn
        .execute(
            "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose)
             VALUES (1, 0, 1, 300)",
            [],
        )
        .unwrap();
    assert_eq!(db.stone_pose_choices(1).unwrap().len(), 1);
    db.save_material_zoning(&material("Good", false)).unwrap();
    db.conn
        .execute(
            "INSERT INTO material_zoning (material_name, relative_to_stone, version, zoned_json)
             VALUES ('Damaged', 0, -5, '{}')",
            [],
        )
        .unwrap();
    let listed = db.all_material_zonings().unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|row| row.material_name.as_str())
            .collect::<Vec<_>>(),
        ["Good"]
    );

    store_colour(
        &db,
        &colour(1, "listed"),
        &[photo(1, 0, "transmittance", vec![1])],
    )
    .unwrap();
    db.conn
        .execute(
            "INSERT INTO rough_colour_photo (plan_id, view, kind, width, height, encoding, data_blob)
             VALUES (1, 7, 'bad', -1, 3, 'f16le', x'01')",
            [],
        )
        .unwrap();
    assert_eq!(db.list_rough_colour_photos(1).unwrap().len(), 1);
}

/// A color saved on its own removes the photos of the color before it, and the
/// zones-only read returns no fit report.
#[test]
fn a_color_saved_alone_drops_the_photos_of_the_earlier_color() {
    let db = in_memory_db();
    store_colour(
        &db,
        &colour(1, "old"),
        &[photo(1, 0, "transmittance", vec![1, 2, 3])],
    )
    .unwrap();
    store_colour(&db, &colour(1, "new"), &[]).unwrap();
    assert_eq!(db.load_rough_colour(1).unwrap(), Some(colour(1, "new")));
    assert_eq!(db.list_rough_colour_photos(1).unwrap().len(), 0);

    let zones = db.load_rough_colour_zones(1).unwrap().expect("stored");
    assert_eq!(zones.zoned_json, colour(1, "new").zoned_json);
    assert_eq!(zones.fit_json, "");
    assert_eq!(zones.version, 1);
    assert_eq!(db.load_rough_colour_zones(2).unwrap(), None);
}

/// A text over the limit is refused with nothing written.
#[test]
fn a_rough_colour_text_over_the_limit_is_refused() {
    let db = in_memory_db();
    let mut big = colour(1, "big");
    big.fit_json = "x".repeat(16 * 1024 * 1024 + 1);
    assert!(store_colour(&db, &big, &[]).is_err());
    assert_eq!(db.load_rough_colour(1).unwrap(), None);
    big.fit_json = "x".repeat(16 * 1024 * 1024);
    assert!(store_colour(&db, &big, &[]).is_ok());

    // The zones text has the same limit, and a photo over 64 MiB is refused with the color
    // and the photos the plan had left as they were.
    let mut big_zones = colour(2, "zones");
    big_zones.zoned_json = "x".repeat(16 * 1024 * 1024 + 1);
    assert!(store_colour(&db, &big_zones, &[]).is_err());
    assert_eq!(db.load_rough_colour(2).unwrap(), None);
    let over = photo(1, 0, "transmittance", vec![0; 64 * 1024 * 1024 + 1]);
    assert!(store_colour(&db, &colour(1, "new"), &[over]).is_err());
    assert_eq!(db.load_rough_colour(1).unwrap(), Some(big));
}

/// A second process that added the `version` column between the check and the `ALTER`
/// leaves the second opener with a "duplicate column name" error; that is the wanted state, so
/// the step reads it as done, and any other failure still fails.
#[test]
fn adding_the_render_job_version_column_twice_is_not_a_failure() {
    let db = in_memory_db();
    // The column exists already (the other process won the race): the ALTER fails and is
    // tolerated.
    super::super::zoning_store::add_render_job_version_column(&db.conn).unwrap();
    super::super::zoning_store::add_render_job_version_column(&db.conn).unwrap();
    // A different failure (the table is gone) is still reported.
    db.conn
        .execute_batch("DROP TABLE render_job_zoning")
        .unwrap();
    assert!(super::super::zoning_store::add_render_job_version_column(&db.conn).is_err());
}

/// The multi-table writers open their own transaction and say so (in their error and in
/// the module doc) when the caller holds one.
#[test]
fn the_multi_table_writers_fail_inside_a_transaction_of_the_caller() {
    let db = in_memory_db();
    let expected = db.colour_revision(1).unwrap();
    db.conn.execute_batch("BEGIN").unwrap();
    assert!(
        db.replace_rough_colour_if_unchanged(&colour(1, "x"), &[], &expected)
            .is_err()
    );
    assert!(db.prune_zoning_orphans().is_err());
    db.conn.execute_batch("ROLLBACK").unwrap();
    store_colour(&db, &colour(1, "x"), &[]).unwrap();
}

/// A statement that fails after an earlier one of the same writer went through undoes the earlier
/// one: the prune runs in one transaction.
#[test]
fn a_failure_in_the_middle_of_a_prune_undoes_the_earlier_statements() {
    let db = in_memory_db();
    store_colour(&db, &colour(1, "x"), &[]).unwrap();
    db.set_stone_pose_choice(1, 0, 0, 2).unwrap();
    // The color goes first, the pose rows last; refusing the pose delete fails the prune after
    // its first statement. Plan 1 has no saved plan, so the prune finds it an orphan.
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_pose_delete BEFORE DELETE ON stone_pose_choice
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(db.prune_zoning_orphans().is_err());
    assert_eq!(
        db.load_rough_colour(1).unwrap(),
        Some(colour(1, "x")),
        "the prune left the color in place"
    );
    assert_eq!(db.stone_pose_choices(1).unwrap().len(), 1);
}

#[test]
fn a_read_only_connection_to_a_file_without_the_tables_reads_nothing() {
    let path = temp_db_path("zoning_ro_without_tables");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        db.conn
            .execute_batch(
                "DROP TABLE rough_colour; DROP TABLE rough_colour_photo;
                 DROP TABLE stone_pose_choice; DROP TABLE material_zoning;
                 DROP TABLE render_job_zoning; DROP TABLE best_color_plan;",
            )
            .unwrap();
    }
    let ro = Database::open_read_only(path_text).expect("open read-only");
    assert!(!ro.plan_best_color(1).unwrap());
    assert_eq!(ro.load_rough_colour(1).unwrap(), None);
    assert_eq!(
        ro.list_rough_colour_photos(1).unwrap(),
        [] as [RoughColourPhotoMeta; 0]
    );
    assert_eq!(
        ro.stone_pose_choices(1).unwrap(),
        [] as [StonePoseChoiceRow; 0]
    );
    assert_eq!(ro.load_material_zoning("x").unwrap(), None);
    assert_eq!(
        ro.all_material_zonings().unwrap(),
        [] as [MaterialZoningRow; 0]
    );
    assert_eq!(ro.load_render_job_zoning(1).unwrap(), None);
    // The deletes and the prune have nothing to remove from tables that are not there; they do
    // not fail with "no such table".
    assert_eq!(ro.delete_material_zoning("x").unwrap(), 0);
    assert_eq!(ro.delete_render_job_zoning(1).unwrap(), 0);
    assert_eq!(ro.prune_zoning_orphans().unwrap(), 0);
    drop(ro);
}
