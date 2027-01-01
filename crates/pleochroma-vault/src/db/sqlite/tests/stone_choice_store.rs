//! The full stone choice (pose, free pose, lock, Reason) in `stone_pose_choice`: the guarded
//! migration, the round trip, and what a pose reset keeps.

use super::{super::*, fixtures::temp_db_path};
use crate::model::zoning::{StoneChoiceRow, StonePoseChoiceRow};

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn choice(layout: u32, stone: u32, pose: u8) -> StoneChoiceRow {
    StoneChoiceRow {
        layout_index: layout,
        stone_index: stone,
        pose,
        free_pose_json: None,
        locked: false,
        reason: String::new(),
    }
}

fn columns(db: &Database) -> Vec<String> {
    let mut stmt = db
        .conn
        .prepare("SELECT name FROM pragma_table_info('stone_pose_choice') ORDER BY cid")
        .unwrap();
    stmt.query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

#[test]
fn a_new_database_has_the_nullable_columns() {
    let db = in_memory_db();
    assert_eq!(
        columns(&db),
        [
            "plan_id",
            "layout_index",
            "stone_index",
            "pose",
            "free_pose_json",
            "locked",
            "reason",
            "wizard_pose"
        ]
    );
}

#[test]
fn an_older_table_gains_the_columns_and_keeps_its_rows() {
    let path = temp_db_path("stone_choice_migration");
    let path_text = path.to_str().unwrap();
    {
        let db = Database::new(Some(path_text)).expect("create");
        // The table before the choice columns existed: four columns.
        db.conn
            .execute_batch(
                "DROP TABLE stone_pose_choice;
                 CREATE TABLE stone_pose_choice (
                     plan_id INTEGER NOT NULL,
                     layout_index INTEGER NOT NULL,
                     stone_index INTEGER NOT NULL,
                     pose INTEGER NOT NULL,
                     PRIMARY KEY (plan_id, layout_index, stone_index)
                 );
                 INSERT INTO stone_pose_choice VALUES (4, 0, 2, 3);",
            )
            .unwrap();
        assert_eq!(columns(&db).len(), 4);
    }
    // Opening it twice adds the columns once and keeps the row as it was.
    for _ in 0..2 {
        let db = Database::new(Some(path_text)).expect("reopen");
        assert_eq!(columns(&db).len(), 8);
        assert_eq!(
            db.stone_pose_choices(4).unwrap(),
            [StonePoseChoiceRow {
                layout_index: 0,
                stone_index: 2,
                pose: 3
            }]
        );
        // The migrated row holds a pose an older build wrote for the wizard: it is no
        // planner choice.
        assert_eq!(db.stone_choices(4).unwrap(), Vec::new());
    }
}

#[test]
fn the_full_choice_round_trips_and_a_default_one_is_not_stored() {
    let db = in_memory_db();
    let full = StoneChoiceRow {
        free_pose_json: Some("{\"center_mm\":[1,2,3]}".to_string()),
        locked: true,
        reason: "cut for color".to_string(),
        ..choice(1, 4, 2)
    };
    db.set_stone_choice(9, &full).unwrap();
    db.set_stone_choice(9, &choice(0, 0, 1)).unwrap();
    assert_eq!(
        db.stone_choices(9).unwrap(),
        [choice(0, 0, 1), full.clone()]
    );
    // The pose-only reader lists the wizard's slot, and these are the
    // planner's poses, so it lists none of them.
    assert_eq!(db.stone_pose_choices(9).unwrap(), Vec::new());

    // Storing again replaces; a default row removes the stone's row.
    let relocked = StoneChoiceRow {
        locked: false,
        ..full
    };
    db.set_stone_choice(9, &relocked).unwrap();
    assert_eq!(db.stone_choices(9).unwrap()[1], relocked);
    db.set_stone_choice(9, &choice(1, 4, 0)).unwrap();
    assert_eq!(db.stone_choices(9).unwrap(), [choice(0, 0, 1)]);
    assert_eq!(db.stone_choices(10).unwrap(), Vec::new());
}

/// The wizard's Keep clears the wizard's slot only; the planner's pose,
/// lock and Reason stay, and a row left empty is removed.
#[test]
fn resetting_the_wizard_pose_keeps_the_planners_choice_and_drops_an_empty_row() {
    let db = in_memory_db();
    let locked = StoneChoiceRow {
        locked: true,
        reason: "keep this one".to_string(),
        ..choice(0, 1, 3)
    };
    db.set_stone_choice(5, &locked).unwrap();
    db.set_stone_pose_choice(5, 0, 1, 0).unwrap();
    // The wizard's Keep clears the wizard's slot only; the planner's box pose, lock and
    // Reason of the stone stay (zeroing the planner's pose too would be wrong).
    assert_eq!(db.stone_choices(5).unwrap(), [locked]);
    // The planner's own pose is not a pose choice of the wizard.
    assert_eq!(db.stone_pose_choices(5).unwrap(), Vec::new());

    // A pose-only row is removed when its pose returns to canonical.
    db.set_stone_pose_choice(5, 0, 2, 2).unwrap();
    db.set_stone_pose_choice(5, 0, 2, 0).unwrap();
    assert_eq!(db.stone_choices(5).unwrap().len(), 1);

    // Setting the wizard's pose on a stone that has a planner choice leaves the planner's pose
    // and Reason alone and is read back as the wizard's pose.
    db.set_stone_pose_choice(5, 0, 1, 2).unwrap();
    let kept = &db.stone_choices(5).unwrap()[0];
    assert_eq!((kept.pose, kept.reason.as_str()), (3, "keep this one"));
    assert_eq!(
        db.stone_pose_choices(5).unwrap(),
        [StonePoseChoiceRow {
            layout_index: 0,
            stone_index: 1,
            pose: 2
        }]
    );
}

/// The wizard's pose and the planner's pose of a stone are two slots. A wizard-only row is
/// no planner choice, an emptied planner choice leaves the wizard's pose, and a row an older
/// build wrote (NULL wizard slot) is the wizard's pose alone, never a planner choice.
#[test]
fn the_wizards_pose_and_the_planners_pose_are_two_slots_of_one_row() {
    let db = in_memory_db();
    db.set_stone_pose_choice(7, 0, 0, 2).unwrap();
    assert_eq!(db.stone_choices(7).unwrap(), Vec::new());
    assert_eq!(db.stone_pose_choices(7).unwrap()[0].pose, 2);

    // The planner empties its own choice of the stone: the wizard's pose survives.
    db.set_stone_choice(7, &choice(0, 0, 0)).unwrap();
    assert_eq!(db.stone_pose_choices(7).unwrap()[0].pose, 2);
    // The planner sets a pose of its own: the wizard's pose is untouched.
    db.set_stone_choice(7, &choice(0, 0, 3)).unwrap();
    assert_eq!(db.stone_choices(7).unwrap()[0].pose, 3);
    assert_eq!(db.stone_pose_choices(7).unwrap()[0].pose, 2);
    // Keep: the wizard's slot is cleared, the planner's pose stays.
    db.set_stone_pose_choice(7, 0, 0, 0).unwrap();
    assert_eq!(db.stone_choices(7).unwrap()[0].pose, 3);
    assert_eq!(db.stone_pose_choices(7).unwrap(), Vec::new());

    // A row of the older layout (wizard slot NULL) is the wizard's pose alone (code changed by
    // design: the old assertion pinned the defect that it also loaded as a planner choice).
    // Clearing the wizard's slot leaves nothing, and a planner pose set on such a row does not
    // take the old pose with it.
    db.conn
        .execute(
            "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose)
             VALUES (8, 0, 1, 2)",
            [],
        )
        .unwrap();
    assert_eq!(db.stone_choices(8).unwrap(), Vec::new());
    assert_eq!(db.stone_pose_choices(8).unwrap()[0].pose, 2);
    db.set_stone_pose_choice(8, 0, 1, 0).unwrap();
    assert_eq!(db.stone_pose_choices(8).unwrap(), Vec::new());
    assert_eq!(db.stone_choices(8).unwrap(), Vec::new());

    // A planner pose set on an older row keeps the old pose as the wizard's.
    db.conn
        .execute(
            "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose)
             VALUES (9, 0, 1, 2)",
            [],
        )
        .unwrap();
    db.set_stone_choice(9, &choice(0, 1, 3)).unwrap();
    assert_eq!(db.stone_choices(9).unwrap()[0].pose, 3);
    assert_eq!(db.stone_pose_choices(9).unwrap()[0].pose, 2);
}

/// Deleting a saved plan removes its stone choices in the same transaction; another plan's stay,
/// and the plain delete leaves the choices where they are.
#[test]
fn deleting_a_saved_plan_with_its_children_clears_its_stone_choices() {
    let db = in_memory_db();
    let full = StoneChoiceRow {
        locked: true,
        ..choice(0, 0, 0)
    };
    let kept = db.save_rough_plan("Kept", 1, "{}", "kept", 10).unwrap();
    let gone = db.save_rough_plan("Gone", 1, "{}", "gone", 10).unwrap();
    let plain = db.save_rough_plan("Plain", 1, "{}", "plain", 10).unwrap();
    for plan in [kept, gone, plain] {
        db.set_stone_choice(plan, &full).unwrap();
    }

    assert_eq!(db.delete_saved_rough_plan(plain).unwrap(), 1);
    assert_eq!(
        db.stone_choices(plain).unwrap(),
        std::slice::from_ref(&full),
        "the plain delete leaves the choices"
    );

    assert_eq!(db.delete_saved_rough_plan_with_children(gone).unwrap(), 1);
    assert_eq!(db.stone_choices(gone).unwrap(), Vec::new());
    assert_eq!(db.stone_choices(kept).unwrap(), [full]);
}

/// A stored index outside the `u32` range or a pose above 255 is an error, not a wrapped value.
#[test]
fn a_stored_value_out_of_range_is_an_error() {
    let db = in_memory_db();
    db.set_stone_choice(
        7,
        &StoneChoiceRow {
            locked: true,
            ..choice(0, 1, 2)
        },
    )
    .unwrap();
    db.conn
        .execute("UPDATE stone_pose_choice SET pose = 256", [])
        .unwrap();
    assert!(db.stone_choices(7).is_err());
    db.conn
        .execute(
            "UPDATE stone_pose_choice SET pose = 2, stone_index = -1",
            [],
        )
        .unwrap();
    assert!(db.stone_choices(7).is_err());
}

/// A file without the table reads as "no choices", as a read-only open of an older file does.
#[test]
fn a_database_without_the_table_has_no_choices() {
    let db = in_memory_db();
    db.conn
        .execute_batch("DROP TABLE stone_pose_choice;")
        .unwrap();
    assert_eq!(db.stone_choices(1).unwrap(), Vec::new());
}
