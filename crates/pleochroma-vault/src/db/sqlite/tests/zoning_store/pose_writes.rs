//! The checked write of the pose choices and of the plan's Stone Orientation.

use super::*;
use crate::model::zoning::{PoseRevision, PoseWrite};
use std::cell::Cell;

const fn row(layout_index: u32, stone_index: u32, pose: u8) -> StonePoseChoiceRow {
    StonePoseChoiceRow {
        layout_index,
        stone_index,
        pose,
    }
}

/// A database with one saved plan that has a color.
fn colored_plan() -> (Database, i64) {
    let db = in_memory_db();
    let plan = db.save_rough_plan("Plan", 1, "{}", "s", 10).unwrap();
    store_colour(&db, &colour(plan, "pose"), &[]).unwrap();
    (db, plan)
}

fn revision(db: &Database, plan: i64) -> PoseRevision {
    db.pose_revision(plan).unwrap()
}

#[test]
fn a_withdrawn_write_stores_nothing() {
    let (db, plan) = colored_plan();
    let expected = revision(&db, plan);
    let choices = [row(0, 0, 1), row(0, 1, 2)];
    let asked = Cell::new(0);
    let answer = |wanted: bool| {
        asked.set(asked.get() + 1);
        wanted
    };
    let write = |choices: &[StonePoseChoiceRow], wanted: bool| {
        db.set_stone_pose_choices_if_unchanged(plan, &expected, choices, true, &|| answer(wanted))
    };

    assert_eq!(write(&choices, false).unwrap(), PoseWrite::Withdrawn);
    assert_eq!(asked.replace(0), 1);
    assert_eq!(
        db.stone_pose_choices(plan).unwrap(),
        [] as [StonePoseChoiceRow; 0]
    );
    assert!(!db.plan_best_color(plan).unwrap());

    assert_eq!(write(&choices, true).unwrap(), PoseWrite::Stored);
    assert_eq!(asked.replace(0), 1);
    assert_eq!(db.stone_pose_choices(plan).unwrap(), choices);

    let changed = write(&[row(0, 0, 3)], true).unwrap();
    assert_eq!(changed, PoseWrite::Changed);
    assert_eq!(asked.get(), 0, "changed data is not asked about");
    assert_eq!(db.stone_pose_choices(plan).unwrap(), choices);

    let fresh = revision(&db, plan);
    db.conn.execute_batch("BEGIN").unwrap();
    let inside = db.set_stone_pose_choices_if_unchanged(plan, &fresh, &choices, true, &|| true);
    assert!(inside.is_err());
    db.conn.execute_batch("ROLLBACK").unwrap();
    assert_eq!(db.stone_pose_choices(plan).unwrap(), choices);

    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_second BEFORE INSERT ON stone_pose_choice
             WHEN NEW.layout_index = 1 AND NEW.stone_index = 1
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .unwrap();
    let more = [row(1, 0, 1), row(1, 1, 2)];
    let refused = db.set_stone_pose_choices_if_unchanged(plan, &fresh, &more, true, &|| true);
    assert!(refused.is_err());
    assert_eq!(db.stone_pose_choices(plan).unwrap(), choices);
}

#[test]
fn poses_without_the_option_table_mean_best_color() {
    let (db, plan) = colored_plan();
    let write = |best: bool, wanted: bool| {
        let expected = revision(&db, plan);
        db.set_stone_pose_choices_if_unchanged(plan, &expected, &[], best, &|| wanted)
            .unwrap()
    };
    assert!(!db.plan_best_color(plan).unwrap(), "no row, no pose");

    assert_eq!(write(true, true), PoseWrite::Stored);
    assert!(db.plan_best_color(plan).unwrap(), "the row");

    assert_eq!(write(false, true), PoseWrite::Stored);
    assert!(!db.plan_best_color(plan).unwrap(), "written back");

    assert_eq!(write(true, false), PoseWrite::Withdrawn);
    assert!(!db.plan_best_color(plan).unwrap(), "a withdrawn write");

    db.conn
        .execute(
            "INSERT INTO best_color_plan (plan_id) VALUES (?1)",
            [plan + 100],
        )
        .unwrap();
    assert!(!db.plan_best_color(plan).unwrap(), "another plan's row");

    db.set_stone_pose_choice(plan, 0, 0, 1).unwrap();
    assert!(db.plan_best_color(plan).unwrap(), "a pose without the row");

    db.conn
        .execute_batch("DROP TABLE best_color_plan")
        .unwrap();
    assert!(db.plan_best_color(plan).unwrap(), "a pose, no table");
    db.set_stone_pose_choice(plan, 0, 0, 0).unwrap();
    assert!(!db.plan_best_color(plan).unwrap(), "no pose, no table");
}
