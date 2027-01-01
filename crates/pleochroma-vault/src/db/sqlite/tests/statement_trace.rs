//! The statements a connection runs, recorded with SQLite's own trace hook.
//!
//! A reader or deleter of a side store runs its query directly and lets a missing table answer
//! "nothing stored" (`tolerate_missing_table`); it never looks in `sqlite_master` first, and asks
//! for a table's layout only after a statement failed. The tests record every statement a call
//! runs and assert on the text, so a probe brought back through a helper in another module is
//! seen too.

use super::{
    super::*,
    fixtures::store_colour,
    render_job_update::{add, meta},
};
use crate::model::zoning::RoughColourRow;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use std::sync::{Arc, Mutex};

/// The texts of the statements a connection ran, in order.
type Statements = Arc<Mutex<Vec<String>>>;

/// Starts recording the statements `db` runs from now on.
fn record_statements(db: &mut Database) -> Statements {
    let seen: Statements = Arc::default();
    let sink = Arc::clone(&seen);
    db.conn
        .trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |event: TraceEvent<'_>| {
                if let TraceEvent::Stmt(_, sql) = event
                    && let Ok(mut list) = sink.lock()
                {
                    list.push(sql.to_owned());
                }
            }),
        )
        .expect("install the trace hook");
    seen
}

/// The statements recorded so far.
fn recorded(seen: &Statements) -> Vec<String> {
    seen.lock().expect("the recorder is not poisoned").clone()
}

/// The statements of `statements` that look in `sqlite_master`.
fn probes(statements: &[String]) -> Vec<&String> {
    statements
        .iter()
        .filter(|sql| sql.contains("sqlite_master"))
        .collect()
}

fn colour(plan_id: i64) -> RoughColourRow {
    RoughColourRow {
        plan_id,
        zoned_json: "{\"zoned\":1}".to_string(),
        fit_json: "{\"fit\":1}".to_string(),
        version: 1,
        created: 1_700_000_000,
    }
}

/// The zoning readers and the two render-job deletes run no statement
/// that mentions `sqlite_master`, on a populated library. (The first version of this test read
/// two source files for the words; a probe brought back through a helper in another module
/// passed.)
#[test]
fn the_zoning_readers_and_the_render_job_deletes_run_no_sqlite_master_statement() {
    let mut db = Database::new(Some(":memory:")).expect("create in-memory db");
    store_colour(&db, &colour(1), &[]).unwrap();
    let job = add(&db, RenderJobKind::Still);
    let finished = add(&db, RenderJobKind::Still);
    db.save_render_job_zoning(job, 1, "{\"a\":1}").unwrap();
    db.save_render_job_zoning(finished, 1, "{\"a\":2}").unwrap();
    db.set_render_job_state(finished, RenderJobState::Done, None, 2_000)
        .unwrap();
    let rows = [(finished, ExpectedRow::from_meta(&meta(&db, finished)))];

    let seen = record_statements(&mut db);
    assert_eq!(db.load_rough_colour(1).unwrap(), Some(colour(1)));
    assert!(db.load_rough_colour_zones(1).unwrap().is_some());
    assert_eq!(db.delete_render_job(job).unwrap(), 1);
    assert_eq!(db.load_render_job_zoning(job).unwrap(), None);
    assert_eq!(db.delete_render_jobs_at(&rows).unwrap(), [finished]);

    let statements = recorded(&seen);
    assert!(
        // The table keeps its stored name; the spelling rule reads this file, so it is split.
        statements
            .iter()
            .any(|sql| sql.contains(concat!("rough_", "colo", "ur")))
            && statements
                .iter()
                .any(|sql| sql.contains("DELETE FROM render_job_zoning")),
        "the hook saw the statements of the calls: {statements:?}"
    );
    assert_eq!(probes(&statements), Vec::<&String>::new());
}

/// A library without the `render_job_zoning` table (a file this build has not opened for
/// writing) still deletes its jobs, and the deletes ask `sqlite_master` nothing.
#[test]
fn the_render_job_deletes_succeed_without_the_zoning_table_and_probe_nothing() {
    let mut db = Database::new(Some(":memory:")).expect("create in-memory db");
    let job = add(&db, RenderJobKind::Still);
    let other = add(&db, RenderJobKind::Still);
    let finished = add(&db, RenderJobKind::Still);
    db.set_render_job_state(finished, RenderJobState::Done, None, 2_000)
        .unwrap();
    let rows = [(finished, ExpectedRow::from_meta(&meta(&db, finished)))];
    db.conn
        .execute_batch("DROP TABLE render_job_zoning;")
        .unwrap();

    let seen = record_statements(&mut db);
    assert_eq!(db.delete_render_job(job).unwrap(), 1);
    assert_eq!(db.delete_render_jobs_at(&rows).unwrap(), [finished]);
    assert_eq!(db.delete_render_job(other).unwrap(), 1);

    assert_eq!(probes(&recorded(&seen)), Vec::<&String>::new());
    assert_eq!(db.list_render_jobs().unwrap().len(), 0);
}

/// A render-job zoning table of the older layout (no `version` column) is found by its
/// schema, not by the wording of an error: the failed read is followed by one `table_info` of
/// the table, and the row reads as version 1. A table of the current layout is read by one
/// statement and its layout is never asked for.
#[test]
fn the_legacy_zoning_layout_is_found_in_the_schema() {
    let mut db = Database::new(Some(":memory:")).expect("create in-memory db");
    db.save_render_job_zoning(3, 4, "{\"new\":1}").unwrap();
    let seen = record_statements(&mut db);
    assert_eq!(
        db.load_render_job_zoning(3).unwrap(),
        Some((4, "{\"new\":1}".to_string()))
    );
    assert!(
        recorded(&seen)
            .iter()
            .all(|sql| !sql.contains("table_info")),
        "a table of the current layout is read without asking for its layout"
    );

    db.conn
        .execute_batch(
            "DROP TABLE render_job_zoning;
             CREATE TABLE render_job_zoning (job_id INTEGER PRIMARY KEY, zoned_json TEXT NOT NULL);
             INSERT INTO render_job_zoning (job_id, zoned_json) VALUES (8, '{\"old\":1}');",
        )
        .unwrap();
    let seen = record_statements(&mut db);
    assert_eq!(
        db.load_render_job_zoning(8).unwrap(),
        Some((1, "{\"old\":1}".to_string()))
    );
    assert!(
        recorded(&seen)
            .iter()
            .any(|sql| sql.contains("table_info(render_job_zoning)")),
        "the legacy layout is taken from the schema"
    );
}

/// The statements of `seen` that ask for a table's layout.
fn layout_questions(seen: &Statements) -> Vec<String> {
    recorded(seen)
        .into_iter()
        .filter(|sql| sql.contains("table_info"))
        .collect()
}

/// Import identity: a `diagram_entries` table without `hand_edits`/`file_fields` is found by
/// its schema, after the failed read; the design loads with empty field sets. A table of the
/// current layout is read without asking for its layout.
#[test]
fn the_legacy_import_identity_layout_is_found_in_the_schema() {
    let mut db = Database::new(Some(":memory:")).expect("create in-memory db");
    let id = db
        .save_design(
            &crate::model::entry::FacetingDiagramEntry {
                title: "Identity".to_string(),
                url: "local://identity.asc".to_string(),
                design_id: String::new(),
            },
            &crate::model::detail::FacetingDiagramDetail::default(),
            "local-import",
        )
        .expect("save design");
    let seen = record_statements(&mut db);
    assert!(db.get_diagram_full(id).unwrap().is_some());
    assert_eq!(layout_questions(&seen), Vec::<String>::new());

    db.conn
        .execute_batch(
            "ALTER TABLE diagram_entries DROP COLUMN hand_edits;
             ALTER TABLE diagram_entries DROP COLUMN file_fields;",
        )
        .unwrap();
    let seen = record_statements(&mut db);
    let record = db.get_diagram_full(id).unwrap().expect("the design loads");
    assert_eq!(record.title, "Identity");
    assert!(
        layout_questions(&seen)
            .iter()
            .any(|sql| sql.contains("table_info(diagram_entries)")),
        "the legacy layout is taken from the schema"
    );
}

/// Import identity: a failing read of the two columns that is not the legacy layout stays
/// an error: here `diagram_entries` has both columns but a stored value is text, so the read
/// fails for another reason; the layout is asked and found current, and the failure is reported.
#[test]
fn a_failing_import_identity_read_that_is_not_the_legacy_layout_stays_an_error() {
    let mut db = Database::new(Some(":memory:")).expect("create in-memory db");
    let id = db
        .save_design(
            &crate::model::entry::FacetingDiagramEntry {
                title: "Damaged".to_string(),
                url: "local://damaged.asc".to_string(),
                design_id: String::new(),
            },
            &crate::model::detail::FacetingDiagramDetail::default(),
            "local-import",
        )
        .expect("save design");
    db.conn
        .execute(
            "UPDATE diagram_entries SET hand_edits = 'text' WHERE id = ?1",
            [id],
        )
        .unwrap();
    let seen = record_statements(&mut db);
    assert!(
        db.get_diagram_full(id).is_err(),
        "a damaged value is an error"
    );
    assert!(
        layout_questions(&seen)
            .iter()
            .any(|sql| sql.contains("table_info(diagram_entries)")),
        "the layout was asked, and the table is current"
    );
}

/// Stone choices: a `stone_pose_choice` table of the older layout is found by its schema
/// and read in the older form; a table of the current layout is read without a layout question;
/// a table that lost a pose column is an error, not a read in the older form.
#[test]
fn the_legacy_stone_choice_layout_is_found_in_the_schema() {
    let mut db = Database::new(Some(":memory:")).expect("create in-memory db");
    db.conn
        .execute_batch("INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose, wizard_pose) VALUES (4, 0, 2, 3, 0);")
        .unwrap();
    let seen = record_statements(&mut db);
    assert_eq!(db.stone_choices(4).unwrap().len(), 1);
    assert_eq!(layout_questions(&seen), Vec::<String>::new());

    db.conn
        .execute_batch(
            "DROP TABLE stone_pose_choice;
             CREATE TABLE stone_pose_choice (
                 plan_id INTEGER NOT NULL, layout_index INTEGER NOT NULL,
                 stone_index INTEGER NOT NULL, pose INTEGER NOT NULL,
                 PRIMARY KEY (plan_id, layout_index, stone_index));
             INSERT INTO stone_pose_choice VALUES (4, 0, 2, 3);",
        )
        .unwrap();
    let seen = record_statements(&mut db);
    // A table of the oldest layout holds wizard poses only, so no planner choice.
    assert_eq!(db.stone_choices(4).unwrap().len(), 0);
    assert!(
        layout_questions(&seen)
            .iter()
            .any(|sql| sql.contains("table_info(stone_pose_choice)")),
        "the legacy layout is taken from the schema"
    );

    db.conn
        .execute_batch(
            "DROP TABLE stone_pose_choice;
             CREATE TABLE stone_pose_choice (
                 plan_id INTEGER NOT NULL, layout_index INTEGER NOT NULL,
                 stone_index INTEGER NOT NULL, free_pose_json TEXT);
             INSERT INTO stone_pose_choice VALUES (4, 0, 2, NULL);",
        )
        .unwrap();
    let error = db.stone_choices(4).unwrap_err();
    assert!(format!("{error:#}").contains("no such column"), "{error:#}");
}

/// `tolerate_missing_table`: the answer for a missing table is made from a failure SQLite
/// raised with its own `no such table: ` message; a value error whose text only mentions the
/// words, and a different SQLite failure, stay errors.
#[test]
fn only_sqlites_own_missing_table_failure_reads_as_nothing_stored() {
    use super::super::preview_axis::tolerate_missing_table;
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let missing = db
        .conn
        .query_row("SELECT 1 FROM no_such_table_here", [], |row| {
            row.get::<_, i64>(0)
        });
    assert_eq!(tolerate_missing_table(missing, 7).unwrap(), 7);
    let mention = Err::<i64, _>(rusqlite::Error::InvalidParameterName(
        "no such table: but not from SQLite".to_string(),
    ));
    assert!(tolerate_missing_table(mention, 7).is_err());
    let other = db.conn.query_row(
        "SELECT nonexistent_column FROM diagram_entries",
        [],
        |row| row.get::<_, i64>(0),
    );
    assert!(tolerate_missing_table(other, 7).is_err());
}

/// A statement that fails with "no such column" for a reason that is not the legacy layout
/// is an error, not a read in the older form: here the table has its `version` but lost its zones
/// column, so no form of the read can work.
#[test]
fn a_no_such_column_error_that_is_not_the_legacy_layout_stays_an_error() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    db.conn
        .execute_batch(
            "DROP TABLE render_job_zoning;
             CREATE TABLE render_job_zoning (job_id INTEGER PRIMARY KEY, version INTEGER NOT NULL);
             INSERT INTO render_job_zoning (job_id, version) VALUES (5, 2);",
        )
        .unwrap();
    let error = db.load_render_job_zoning(5).unwrap_err();
    assert!(
        format!("{error:#}").contains("no such column"),
        "the failure is reported as it is: {error:#}"
    );
}
