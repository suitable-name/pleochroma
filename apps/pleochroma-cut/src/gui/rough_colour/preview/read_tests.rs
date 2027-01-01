//! What the read of a saved plan's color answers.

use super::{PreviewInputs, StoredColor, cannot_be_used, read_plan_color, stone_colour};
use crate::gui::rough_colour::{
    store::PoseChoices,
    test_store::{
        LibraryFile, memory_library, save_colour, save_rows, save_wizard_poses, stone_at,
        watermelon,
    },
};
use pleochroma_cut_core::rough_plan::zoned_plan::{
    DesignPlacement, FaceUpPredictor, RoughColour, ZONING_FORMAT_VERSION,
};
use pleochroma_vault::{db::sqlite::Database, model::zoning::RoughColourRow};
use std::sync::Arc;

fn colour() -> RoughColour {
    RoughColour {
        zoned: watermelon(),
        fit_json: "{}".to_string(),
        version: ZONING_FORMAT_VERSION,
        created: 0,
    }
}

/// The color of plan `plan_id`, which has a usable one.
fn ready(db: &Database, plan_id: i64) -> Arc<PreviewInputs> {
    match read_plan_color(db, plan_id).expect("read").color {
        StoredColor::Ready(inputs) => inputs,
        other => panic!("no usable color: {other:?}"),
    }
}

#[test]
fn a_plan_keeps_its_color_when_its_material_is_gone() {
    let db = memory_library();
    assert_eq!(read_plan_color(&db, 3).unwrap().color, StoredColor::Absent);

    // No custom material is in the library: the color is loaded all the same.
    save_colour(&db, 3, &colour(), &[]);
    save_wizard_poses(&db, 3, 0, &[1]);
    let loaded = ready(&db, 3);
    assert_eq!(loaded.plan_id, 3);
    assert_eq!(loaded.rough_zoned, watermelon());
    assert_eq!(
        read_plan_color(&db, 3).unwrap().poses,
        PoseChoices::from([((0, 0), 1)])
    );
    let stone = stone_at([0.0; 3]);
    let predictor = FaceUpPredictor::new(&loaded.rough_zoned);
    assert!(
        stone_colour(&loaded, &predictor, &stone, DesignPlacement::IDENTITY, None).is_some()
    );

    save_rows(
        &db,
        &RoughColourRow {
            plan_id: 3,
            zoned_json: "{ not json".to_string(),
            fit_json: "{}".to_string(),
            version: ZONING_FORMAT_VERSION,
            created: 0,
        },
        &[],
    );
    let StoredColor::Unusable(message) = read_plan_color(&db, 3).unwrap().color else {
        panic!("damaged zones are not usable");
    };
    assert!(message.contains("saved plan 3"), "{message}");

    // A library without the table of the pose choices has none.
    let library = LibraryFile::new();
    let db = library.open();
    save_colour(&db, library.plan, &colour(), &[]);
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch("DROP TABLE stone_pose_choice")
        .expect("dropped");
    let loaded = read_plan_color(&db, library.plan).unwrap();
    assert!(loaded.poses.is_empty());
    assert!(matches!(loaded.color, StoredColor::Ready(_)));
}

#[test]
fn a_color_that_cannot_be_used_says_why_and_keeps_the_poses() {
    const START: &str = "The plan's rough color cannot be used: ";
    let poses = PoseChoices::from([((0, 0), 1)]);
    let stored = |change: fn(&mut RoughColourRow)| {
        let db = memory_library();
        save_wizard_poses(&db, 3, 0, &[1]);
        save_colour(&db, 3, &colour(), &[]);
        let mut row = db.load_rough_colour(3).expect("read").expect("stored");
        change(&mut row);
        save_rows(&db, &row, &[]);
        read_plan_color(&db, 3).expect("the poses are read")
    };
    let damaged = stored(|row| row.zoned_json = "{".to_owned());
    let newer = stored(|row| row.version = ZONING_FORMAT_VERSION + 1);
    for read in [&damaged, &newer] {
        assert_eq!(read.poses, poses);
        let StoredColor::Unusable(text) = &read.color else {
            panic!("not usable: {:?}", read.color);
        };
        assert!(text.starts_with(START), "{text}");
        assert!(text.ends_with('.') && !text.ends_with(".."), "{text}");
    }
    assert!(
        matches!(&newer.color, StoredColor::Unusable(text) if text.contains("newer")),
        "{:?}",
        newer.color
    );
    let untouched = stored(|_| {});
    assert!(matches!(untouched.color, StoredColor::Ready(_)));
    assert_eq!(untouched.poses, poses);

    let db = memory_library();
    save_wizard_poses(&db, 3, 0, &[1]);
    let none = read_plan_color(&db, 3).expect("the poses are read");
    assert_eq!(none.color, StoredColor::Absent);
    assert_eq!(none.poses, poses);

    let rows = [
        (anyhow::anyhow!("no."), format!("{START}no.")),
        (anyhow::anyhow!("no"), format!("{START}no.")),
        (
            anyhow::anyhow!(""),
            "The plan's rough color cannot be used.".to_owned(),
        ),
        (
            anyhow::anyhow!("inner").context("outer"),
            format!("{START}outer: inner."),
        ),
    ];
    for (error, expected) in rows {
        assert_eq!(cannot_be_used(&error), expected);
    }
}

#[test]
fn the_read_of_a_plans_color_names_each_outcome() {
    let library = LibraryFile::new();
    let db = library.open();
    let turned = PoseChoices::from([((0, 1), 2)]);
    let read = || read_plan_color(&db, 3).expect("the poses are read");

    db.set_stone_pose_choice(3, 0, 1, 2).expect("stored");
    let none = read();
    assert_eq!(none.color, StoredColor::Absent);
    assert_eq!(none.poses, turned);

    save_colour(&db, 3, &colour(), &[]);
    let stored = read();
    assert_eq!(stored.poses, turned);
    let StoredColor::Ready(inputs) = stored.color else {
        panic!("a usable color: {:?}", stored.color);
    };
    assert_eq!(inputs.plan_id, 3);
    assert_eq!(inputs.rough_zoned.zones.len(), 1);

    let mut row = db.load_rough_colour(3).expect("read").expect("stored");
    row.zoned_json = "{".to_owned();
    save_rows(&db, &row, &[]);
    let damaged = read();
    assert!(matches!(damaged.color, StoredColor::Unusable(_)));
    assert_eq!(damaged.poses, turned);

    // A table without the columns the poses are read from; a missing table is no poses.
    rusqlite::Connection::open(&library.path)
        .expect("a second handle")
        .execute_batch(
            "DROP TABLE stone_pose_choice; CREATE TABLE stone_pose_choice (plan_id INTEGER);",
        )
        .expect("replaced");
    assert!(read_plan_color(&db, 3).is_err());
}
