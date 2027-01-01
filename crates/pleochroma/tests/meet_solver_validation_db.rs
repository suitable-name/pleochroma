//! The catalogue access of the `meet_solver_validation` example.

use pleochroma_example_support::meet_solver_db as db;
use rusqlite::Connection;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("pleochroma_lk2_6s_{}_{name}", std::process::id()))
}

/// A missing catalogue is an error that leaves no file behind. The default open flags
/// would create an empty `facet_diagrams.sqlite` that the next run finds first.
#[test]
fn a_missing_catalogue_is_an_error_and_creates_no_file() {
    let path = scratch("missing.sqlite");
    let text = path.to_str().expect("a UTF-8 temp path");
    assert!(db::open_read_only(text).is_err());
    assert!(!path.exists(), "opening must not create the database");
    assert!(db::find_db_path(Some(text)).is_err());
    assert!(!path.exists());
}

/// An existing catalogue opens, its rows load with their printed proportions, and the
/// connection cannot write.
#[test]
fn an_existing_catalogue_opens_read_only() {
    let path = scratch("catalogue.sqlite");
    let text = path.to_str().expect("a UTF-8 temp path");
    {
        let conn = Connection::open(&path).expect("create the scratch catalogue");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER, detail_id INTEGER, name TEXT, content BLOB);
             CREATE TABLE diagram_details (id INTEGER, cw_ratio REAL, pw_ratio REAL,
                                           volume REAL, lw_ratio REAL, hw_ratio REAL);
             INSERT INTO attached_files VALUES (1, 7, 'a.asc', x'0102');
             INSERT INTO diagram_details VALUES (7, 0.5, 0.25, 0.1, 1.5, 0.6);",
        )
        .expect("fill the scratch catalogue");
    }
    let conn = db::open_read_only(text).expect("an existing catalogue opens");
    let loaded = db::load_asc_rows(&conn);
    assert_eq!(loaded.dropped, 0);
    assert!(loaded.first_error.is_none());
    assert_eq!(loaded.rows.len(), 1);
    let row = &loaded.rows[0];
    assert_eq!(row.detail_id, 7);
    assert_eq!(row.content, vec![1, 2]);
    assert_eq!(
        [
            row.cw_ratio,
            row.pw_ratio,
            row.volume,
            row.lw_ratio,
            row.hw_ratio
        ],
        [Some(0.5), Some(0.25), Some(0.1), Some(1.5), Some(0.6)]
    );
    assert!(
        conn.execute("DELETE FROM attached_files", []).is_err(),
        "the connection must be read-only"
    );
    drop(conn);
    std::fs::remove_file(&path).expect("remove the scratch catalogue");
}
