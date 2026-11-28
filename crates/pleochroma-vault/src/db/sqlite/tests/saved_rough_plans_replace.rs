//! Replacing a saved rough plan by name: one plan of the name is updated in place and keeps its
//! `plan_id`, and what is stored for that id is replaced in the same transaction.

use super::super::*;
use crate::model::zoning::StoneChoiceRow;

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn choice(pose: u8) -> StoneChoiceRow {
    StoneChoiceRow {
        layout_index: 0,
        stone_index: 1,
        pose,
        free_pose_json: None,
        locked: true,
        reason: String::new(),
    }
}

/// The plan keeps its id, takes the new payload and loses the children of the old one, and no
/// other plan is touched.
#[test]
fn the_only_plan_of_a_name_is_updated_in_place_and_its_children_are_replaced() {
    let db = in_memory_db();
    let plan = db.save_rough_plan("Plan", 1, "old", "old", 100).unwrap();
    let other = db.save_rough_plan("Other", 1, "other", "o", 100).unwrap();
    db.set_stone_choice(plan, &choice(2)).unwrap();
    db.set_stone_choice(other, &choice(3)).unwrap();

    let (id, removed) = db
        .replace_saved_rough_plans_named("Plan", 2, "new", "fresh", 500)
        .unwrap();
    assert_eq!(id, plan, "the plan keeps its id");
    assert!(removed.is_empty(), "no plan was removed: {removed:?}");
    assert_eq!(db.list_saved_rough_plans().unwrap().len(), 2);
    let stored = db.get_saved_rough_plan(plan).unwrap().unwrap();
    assert_eq!(stored.payload, "new");
    assert_eq!(stored.payload_version, 2);
    assert_eq!(stored.meta.summary.as_deref(), Some("fresh"));
    assert_eq!((stored.meta.created_at, stored.meta.updated_at), (500, 500));
    assert!(
        db.stone_choices(plan).unwrap().is_empty(),
        "what described the old plan is gone, in the same call"
    );
    assert_eq!(db.stone_choices(other).unwrap(), [choice(3)]);

    // The caller writes the new plan's children under the same id; the next replacement
    // clears them again.
    db.set_stone_choice(plan, &choice(4)).unwrap();
    assert_eq!(db.stone_choices(plan).unwrap(), [choice(4)]);
    db.replace_saved_rough_plans_named("Plan", 2, "newer", "fresher", 600)
        .unwrap();
    assert!(
        db.stone_choices(plan).unwrap().is_empty(),
        "the replacement clears the stone choices again"
    );
}

/// A failure while the children are replaced leaves the plan as it was, children included.
#[test]
fn a_failure_while_the_children_are_replaced_leaves_the_plan_and_its_children() {
    let db = in_memory_db();
    let plan = db.save_rough_plan("Plan", 1, "old", "old", 100).unwrap();
    db.set_stone_choice(plan, &choice(2)).unwrap();
    db.conn
        .execute_batch(
            "CREATE TRIGGER keep_choices BEFORE DELETE ON stone_pose_choice
             BEGIN SELECT RAISE(ABORT, 'choices kept'); END;",
        )
        .unwrap();

    let error = db
        .replace_saved_rough_plans_named("Plan", 2, "new", "fresh", 500)
        .expect_err("the refused delete fails the replacement");
    assert!(format!("{error:#}").contains("choices kept"), "{error:#}");
    let stored = db.get_saved_rough_plan(plan).unwrap().unwrap();
    assert_eq!(stored.payload, "old", "the update was rolled back");
    assert_eq!(stored.meta.created_at, 100);
    assert_eq!(db.stone_choices(plan).unwrap(), [choice(2)]);
}

#[test]
fn several_plans_of_one_name_become_one_new_plan_and_a_new_name_is_inserted() {
    let db = in_memory_db();
    let first = db.save_rough_plan("Plan", 1, "a", "a", 100).unwrap();
    let second = db.save_rough_plan("Plan", 1, "b", "b", 200).unwrap();
    db.set_stone_choice(first, &choice(1)).unwrap();
    db.set_stone_choice(second, &choice(2)).unwrap();

    let (id, removed) = db
        .replace_saved_rough_plans_named("Plan", 1, "c", "c", 300)
        .unwrap();
    assert_eq!(removed, vec![first, second]);
    assert!(id != first && id != second);
    assert_eq!(db.saved_rough_plan_ids_named("Plan").unwrap(), vec![id]);
    assert!(
        db.stone_choices(first).unwrap().is_empty(),
        "the first plan's stone choices are gone"
    );
    assert!(
        db.stone_choices(second).unwrap().is_empty(),
        "the second plan's stone choices are gone"
    );

    let (fresh, none) = db
        .replace_saved_rough_plans_named("Brand New", 1, "p", "s", 400)
        .unwrap();
    assert!(none.is_empty(), "a new name replaces no plan");
    assert_ne!(fresh, id);
    assert_eq!(db.list_saved_rough_plans().unwrap().len(), 2);
}
