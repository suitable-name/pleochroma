//! Saved rough plans and what is stored under their `plan_id`: the rough color and the stone
//! choices go with a replaced or deleted plan, a failure midway undoes the whole write, and a
//! stored version out of range is refused on read.

use crate::{
    db::sqlite::Database,
    model::zoning::{RoughColourRow, StoneChoiceRow},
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

/// Stores a stone choice and a rough color for each of `ids`.
fn add_children(db: &Database, ids: &[i64]) {
    for id in ids {
        db.set_stone_choice(*id, &choice()).unwrap();
        db.save_rough_colour(&colour(*id)).unwrap();
    }
}

/// Replacing a plan by name removes its stone choices and rough color in the same transaction;
/// deleting it with its children does too; another plan's stay; the plain delete leaves them.
#[test]
fn replacing_and_deleting_a_plan_remove_its_stone_choices_and_rough_color() {
    let db = in_memory_db();
    let old = db.save_rough_plan("Plan", 1, "old", "old", 100).unwrap();
    let other = db.save_rough_plan("Other", 1, "other", "o", 100).unwrap();
    add_children(&db, &[old, other]);

    let (new_id, replaced) = db
        .replace_saved_rough_plans_named("Plan", 1, "new", "new", 200)
        .unwrap();
    assert_eq!(replaced, Vec::<i64>::new());
    assert_eq!(new_id, old, "the plan keeps its id");
    assert!(
        db.stone_choices(old).unwrap().is_empty(),
        "the replaced plan keeps no stone choice"
    );
    assert!(
        db.load_rough_colour(old).unwrap().is_none(),
        "the replaced plan keeps no rough color"
    );
    assert_eq!(db.stone_choices(other).unwrap().len(), 1);
    assert!(db.load_rough_colour(other).unwrap().is_some());

    add_children(&db, &[new_id]);
    assert_eq!(db.delete_saved_rough_plan_with_children(new_id).unwrap(), 1);
    assert!(db.get_saved_rough_plan(new_id).unwrap().is_none());
    assert!(
        db.stone_choices(new_id).unwrap().is_empty(),
        "the stone choices went with the plan"
    );
    assert!(
        db.load_rough_colour(new_id).unwrap().is_none(),
        "the deleted plan keeps no rough color"
    );
    assert_eq!(db.stone_choices(other).unwrap().len(), 1);

    // The plain delete removes the plan row only.
    assert_eq!(db.delete_saved_rough_plan(other).unwrap(), 1);
    assert!(db.get_saved_rough_plan(other).unwrap().is_none());
    assert_eq!(db.stone_choices(other).unwrap().len(), 1);
    assert!(db.load_rough_colour(other).unwrap().is_some());
}

/// One plan has the name and the removal of its stone choices fails: the update of the row is
/// undone with it.
#[test]
fn a_failed_replace_in_place_keeps_the_old_plan_and_its_children() {
    let db = in_memory_db();
    let id = db.save_rough_plan("Plan", 1, "old", "old", 100).unwrap();
    add_children(&db, &[id]);
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_choice_delete BEFORE DELETE ON stone_pose_choice
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();

    assert!(
        db.replace_saved_rough_plans_named("Plan", 2, "new", "fresh", 500)
            .is_err()
    );
    let stored = db.get_saved_rough_plan(id).unwrap().unwrap();
    assert_eq!(
        (stored.payload.as_str(), stored.payload_version),
        ("old", 1),
        "the update of the row is undone"
    );
    assert_eq!(stored.meta.created_at, 100);
    assert_eq!(db.stone_choices(id).unwrap().len(), 1);
    assert!(db.load_rough_colour(id).unwrap().is_some());
}

/// Several plans have the name and the delete of one fails: the new row that was inserted is
/// undone, so no plan is added and none is lost.
#[test]
fn a_failed_replace_of_duplicates_leaves_the_plans_as_they_were() {
    let db = in_memory_db();
    let first = db.save_rough_plan("Dup", 1, "a", "a", 100).unwrap();
    let second = db.save_rough_plan("Dup", 1, "b", "b", 200).unwrap();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_plan_delete BEFORE DELETE ON saved_rough_plans
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();

    assert!(
        db.replace_saved_rough_plans_named("Dup", 1, "new", "new", 300)
            .is_err()
    );
    assert_eq!(
        db.saved_rough_plan_ids_named("Dup").unwrap(),
        vec![first, second]
    );
    assert_eq!(db.list_saved_rough_plans().unwrap().len(), 2);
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
