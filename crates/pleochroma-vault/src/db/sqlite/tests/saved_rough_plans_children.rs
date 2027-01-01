//! Saved rough plans and what is stored under their `plan_id`: the rough color and the stone
//! choices go with a deleted plan, a failure midway undoes the whole delete, and a stored
//! version out of range is refused on read.

use super::fixtures::store_colour;
use crate::{
    db::sqlite::Database,
    model::zoning::{RoughColourPhotoRow, RoughColourRow, StoneChoiceRow},
};

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn choice() -> StoneChoiceRow {
    StoneChoiceRow {
        layout_index: 0,
        stone_index: 1,
        pose: 2,
        free_pose_json: None,
        locked: true,
        reason: String::new(),
    }
}

fn colour(plan_id: i64) -> RoughColourRow {
    RoughColourRow {
        plan_id,
        zoned_json: "{}".to_string(),
        fit_json: "{}".to_string(),
        version: 1,
        created: 100,
    }
}

fn photo(plan_id: i64) -> RoughColourPhotoRow {
    RoughColourPhotoRow {
        plan_id,
        view: 4,
        kind: "mask".to_string(),
        width: 2,
        height: 2,
        encoding: "u8".to_string(),
        data: vec![0, 1, 0, 2],
    }
}

/// Stores a stone choice, a rough color and a cached photo for each of `ids`.
fn add_children(db: &Database, ids: &[i64]) {
    for id in ids {
        db.set_stone_choice(*id, &choice()).unwrap();
        store_colour(db, &colour(*id), &[photo(*id)]).unwrap();
        db.conn
            .execute(
                "INSERT OR IGNORE INTO best_color_plan (plan_id) VALUES (?1)",
                [id],
            )
            .unwrap();
    }
}

/// The number of Stone Orientation rows of plan `id`.
fn option_rows(db: &Database, id: i64) -> i64 {
    db.conn
        .query_row(
            "SELECT COUNT(*) FROM best_color_plan WHERE plan_id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

/// Deleting a plan with its children removes its stone choices and rough color, and another
/// plan's stay; the plain delete leaves them; a refused delete removes nothing.
#[test]
fn deleting_a_plan_removes_its_children() {
    let db = in_memory_db();
    let plan = db.save_rough_plan("Plan", 1, "old", "old", 100).unwrap();
    let other = db.save_rough_plan("Other", 1, "other", "o", 100).unwrap();
    add_children(&db, &[plan, other]);

    assert_eq!(db.delete_saved_rough_plan_with_children(plan).unwrap(), 1);
    assert!(db.get_saved_rough_plan(plan).unwrap().is_none());
    assert!(
        db.stone_choices(plan).unwrap().is_empty(),
        "the stone choices went with the plan"
    );
    assert!(
        db.load_rough_colour(plan).unwrap().is_none(),
        "the deleted plan keeps no rough color"
    );
    assert_eq!(db.stone_choices(other).unwrap().len(), 1);
    assert!(db.load_rough_colour(other).unwrap().is_some());
    assert_eq!(db.list_rough_colour_photos(plan).unwrap().len(), 0);
    assert_eq!(db.list_rough_colour_photos(other).unwrap().len(), 1);
    assert_eq!(option_rows(&db, plan), 0);
    assert_eq!(option_rows(&db, other), 1);
    assert_eq!(db.delete_saved_rough_plan_with_children(plan).unwrap(), 0);

    // The plain delete removes the plan row only.
    assert_eq!(db.delete_saved_rough_plan(other).unwrap(), 1);
    assert!(db.get_saved_rough_plan(other).unwrap().is_none());
    assert_eq!(db.stone_choices(other).unwrap().len(), 1);
    assert!(db.load_rough_colour(other).unwrap().is_some());
    assert_eq!(option_rows(&db, other), 1);

    // A refused delete of a child undoes the delete of the plan.
    let third = db.save_rough_plan("Third", 1, "third", "t", 100).unwrap();
    add_children(&db, &[third]);
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_choice_delete BEFORE DELETE ON stone_pose_choice
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(db.delete_saved_rough_plan_with_children(third).is_err());
    assert!(db.get_saved_rough_plan(third).unwrap().is_some());
    assert_eq!(db.stone_choices(third).unwrap().len(), 1);
    assert!(db.load_rough_colour(third).unwrap().is_some());
}

/// A stored version that does not fit a `u32` is refused when the plan is read; the list does
/// not read it and still shows the plan.
#[test]
fn a_payload_version_out_of_range_is_an_error_on_read() {
    let db = in_memory_db();
    let id = db.save_rough_plan("Plan", 1, "p", "s", 100).unwrap();
    db.conn
        .execute(
            "UPDATE saved_rough_plans SET payload_version = -1 WHERE plan_id = ?1",
            [id],
        )
        .unwrap();

    assert!(db.get_saved_rough_plan(id).is_err());
    assert_eq!(db.list_saved_rough_plans().unwrap().len(), 1);
}
