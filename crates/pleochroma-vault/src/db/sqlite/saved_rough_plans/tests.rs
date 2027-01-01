use super::*;
use crate::model::entry::FacetingDiagramEntry;

use crate::db::sqlite::tests::fixtures::{TempDb, temp_db_path};

fn temp_db() -> TempDb {
    crate::db::sqlite::tests::fixtures::temp_db("saved_plans")
}

fn add_entry(db: &Database, title: &str) -> i64 {
    db.save_diagram_entry(
        &FacetingDiagramEntry {
            title: title.to_string(),
            url: format!("local://{title}.asc"),
            design_id: String::new(),
        },
        "local-import",
    )
    .unwrap()
}

#[test]
fn crud_round_trip() {
    let db = temp_db();

    let id = db
        .save_rough_plan(
            "Plan Alpha",
            1,
            "payload_alpha",
            "Block · Quartz · 2 results",
            1_000,
        )
        .unwrap();

    let loaded = db.get_saved_rough_plan(id).unwrap().expect("plan exists");
    assert_eq!(loaded.meta.plan_id, id);
    assert_eq!(loaded.meta.name, "Plan Alpha");
    assert_eq!(loaded.meta.created_at, 1_000);
    assert_eq!(loaded.meta.updated_at, 1_000);
    assert_eq!(
        loaded.meta.summary.as_deref(),
        Some("Block · Quartz · 2 results")
    );
    assert_eq!(loaded.payload_version, 1);
    assert_eq!(loaded.payload, "payload_alpha");

    assert_eq!(db.delete_saved_rough_plan(id).unwrap(), 1);
    assert_eq!(db.get_saved_rough_plan(id).unwrap(), None);
}

#[test]
fn newest_first_ordering_follows_the_creation_date() {
    let db = temp_db();

    let id1 = db.save_rough_plan("Oldest", 1, "p1", "s", 100).unwrap();
    let id2 = db.save_rough_plan("Middle", 1, "p2", "s", 200).unwrap();
    let id3 = db.save_rough_plan("Newest", 1, "p3", "s", 300).unwrap();

    let list = db.list_saved_rough_plans().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].plan_id, id3);
    assert_eq!(list[1].plan_id, id2);
    assert_eq!(list[2].plan_id, id1);

    // Same timestamp orders by plan_id DESC
    let id4 = db.save_rough_plan("Same Time", 1, "p4", "s", 200).unwrap();
    let list2 = db.list_saved_rough_plans().unwrap();
    assert_eq!(list2.len(), 4);
    assert_eq!(list2[0].plan_id, id3);
    assert_eq!(list2[1].plan_id, id4);
    assert_eq!(list2[2].plan_id, id2);
    assert_eq!(list2[3].plan_id, id1);

    // A rename does not move a plan: the list shows the creation date.
    db.rename_saved_rough_plan(id1, "Oldest, renamed", None, 900)
        .unwrap();
    let list3 = db.list_saved_rough_plans().unwrap();
    assert_eq!(list3[3].plan_id, id1);
}

#[test]
fn rename_updates_name_payload_and_updated_at_and_keeps_the_summary() {
    let db = temp_db();

    let id = db.save_rough_plan("Initial", 1, "p", "kept", 100).unwrap();
    assert_eq!(
        db.rename_saved_rough_plan(id, "Renamed", Some("p2"), 500)
            .unwrap(),
        1
    );

    let loaded = db.get_saved_rough_plan(id).unwrap().unwrap();
    assert_eq!(loaded.meta.name, "Renamed");
    assert_eq!(loaded.payload, "p2");
    assert_eq!(loaded.meta.summary.as_deref(), Some("kept"));
    assert_eq!(loaded.meta.created_at, 100);
    assert_eq!(loaded.meta.updated_at, 500);

    // No payload given: the stored one stays.
    db.rename_saved_rough_plan(id, "Again", None, 600).unwrap();
    let loaded = db.get_saved_rough_plan(id).unwrap().unwrap();
    assert_eq!(
        (loaded.meta.name.as_str(), loaded.payload.as_str()),
        ("Again", "p2")
    );

    let list = db.list_saved_rough_plans().unwrap();
    assert_eq!(list[0].plan_id, id);
    assert_eq!(list[0].updated_at, 600);
}

#[test]
fn a_name_is_matched_exactly() {
    let db = temp_db();
    db.save_rough_plan("Other", 1, "other", "s", 100).unwrap();
    let first = db.save_rough_plan("Plan", 1, "old", "s", 100).unwrap();
    // A different case is a different name: the list shows names verbatim.
    db.save_rough_plan("plan", 1, "lower", "s", 100).unwrap();
    assert_eq!(db.saved_rough_plan_ids_named("Plan").unwrap(), vec![first]);
}

#[test]
fn a_missing_row_reports_zero_rows_changed() {
    let db = temp_db();
    assert_eq!(db.delete_saved_rough_plan(99_999).unwrap(), 0);
    assert_eq!(db.rename_saved_rough_plan(99_999, "x", None, 1).unwrap(), 0);
    assert_eq!(db.set_saved_rough_plan_summary(99_999, "s").unwrap(), 0);
}

#[test]
fn a_summary_can_be_filled_in_later_without_touching_the_dates() {
    let db = temp_db();
    let id = db.save_rough_plan("Legacy", 1, "p", "first", 100).unwrap();
    // A row saved before summaries existed reads NULL.
    db.conn
        .execute(
            "UPDATE saved_rough_plans SET summary = NULL WHERE plan_id = ?1",
            params![id],
        )
        .unwrap();
    assert_eq!(db.list_saved_rough_plans().unwrap()[0].summary, None);

    assert_eq!(db.set_saved_rough_plan_summary(id, "later").unwrap(), 1);
    let meta = &db.list_saved_rough_plans().unwrap()[0];
    assert_eq!(meta.summary.as_deref(), Some("later"));
    assert_eq!(meta.updated_at, 100);
}

#[test]
fn the_library_stamp_is_created_once_and_survives_reopening() {
    let path = temp_db_path("saved_plans_stamp");
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    let stamp = db.library_stamp().unwrap();
    assert!((1..=0x7FFF_FFFE).contains(&stamp), "stamp {stamp}");
    assert_eq!(db.library_stamp().unwrap(), stamp);
    drop(db);
    let reopened = Database::new(Some(path.to_str().unwrap())).unwrap();
    assert_eq!(reopened.library_stamp().unwrap(), stamp);
}

#[test]
fn titles_are_looked_up_by_id_and_by_name_including_ignored_designs() {
    let db = temp_db();
    let a = add_entry(&db, "Barion Oval");
    let b = add_entry(&db, "  barion oval ");
    let c = add_entry(&db, "Emerald");
    db.set_diagram_ignored(c, true).unwrap();

    let titles = db.entry_titles_for(&[a, c, 9_999]).unwrap();
    assert_eq!(titles.get(&a).map(String::as_str), Some("Barion Oval"));
    assert_eq!(titles.get(&c).map(String::as_str), Some("Emerald"));
    assert!(!titles.contains_key(&9_999));

    let found = db
        .entry_ids_titled(&[
            " BARION oval".to_string(),
            "emerald".to_string(),
            "none".to_string(),
        ])
        .unwrap();
    assert_eq!(found.get("barion oval"), Some(&vec![a, b]));
    assert_eq!(
        found.get("emerald"),
        Some(&vec![c]),
        "ignored designs count"
    );
    assert!(!found.contains_key("none"));
}

/// A title with a tab or a no-break space at its ends is trimmed as Rust trims it, and a
/// title asked for twice returns each id once.
#[test]
fn titles_are_trimmed_by_every_white_space_character_and_ids_are_not_repeated() {
    let db = temp_db();
    let tab = add_entry(&db, "\tGem Oval");
    let nbsp = add_entry(&db, "Gem Oval\u{a0}");
    let plain = add_entry(&db, "Gem Oval");

    let found = db
        .entry_ids_titled(&[
            "gem oval".to_string(),
            " GEM OVAL ".to_string(),
            "Gem Oval\t".to_string(),
        ])
        .unwrap();
    assert_eq!(found.get("gem oval"), Some(&vec![tab, nbsp, plain]));
    assert_eq!(found.len(), 1);
    assert!(db.entry_ids_titled(&[]).unwrap().is_empty());
}

/// Deleting a plan with its children takes its stone choices with it; another plan's stay, and
/// the second delete finds nothing.
#[test]
fn deleting_a_plan_twice_removes_it_once() {
    use crate::model::zoning::StoneChoiceRow;

    let db = temp_db();
    let choice = StoneChoiceRow {
        layout_index: 0,
        stone_index: 1,
        pose: 2,
        free_pose_json: None,
        locked: true,
        reason: String::new(),
    };
    let old = db.save_rough_plan("Plan", 1, "old", "old", 100).unwrap();
    let other = db.save_rough_plan("Other", 1, "other", "o", 100).unwrap();
    db.set_stone_choice(old, &choice).unwrap();
    db.set_stone_choice(other, &choice).unwrap();

    assert_eq!(db.delete_saved_rough_plan_with_children(old).unwrap(), 1);
    assert!(db.get_saved_rough_plan(old).unwrap().is_none());
    assert!(
        db.stone_choices(old).unwrap().is_empty(),
        "the deleted plan keeps no stone choice"
    );
    assert_eq!(db.stone_choices(other).unwrap(), [choice]);
    assert_eq!(db.delete_saved_rough_plan_with_children(old).unwrap(), 0);
}

/// Two connections on one new file read the same stamp (the stamp is created under
/// `BEGIN IMMEDIATE`, re-reading `user_version` first).
#[test]
fn two_connections_on_a_new_file_share_one_stamp() {
    let first = temp_db();
    let second = Database::new(first.path()).unwrap();
    let stamp = first.library_stamp().unwrap();
    assert_eq!(second.library_stamp().unwrap(), stamp);
}

/// Another connection writes a stamp after this one read none and before it took the
/// write lock; this one re-reads under the lock and returns that stamp instead of writing a
/// second one (without the re-read the two connections would hold different stamps).
#[test]
fn a_stamp_written_by_another_connection_in_between_is_kept() {
    let db = temp_db();
    let other = Connection::open(db.path().unwrap()).unwrap();
    let stamp = db
        .library_stamp_with(|| {
            other.execute_batch("PRAGMA user_version = 777;").unwrap();
        })
        .unwrap();
    assert_eq!(stamp, 777);
    assert_eq!(db.library_stamp().unwrap(), 777);
}
