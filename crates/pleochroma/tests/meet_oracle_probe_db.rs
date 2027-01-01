//! The catalogue access of the `meet_oracle_probe` example.

use pleochroma_example_support::meet_oracle_db as db;
use rusqlite::Connection;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("pleochroma_lk2_6_{}_{name}", std::process::id()))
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

/// An existing catalogue opens, its rows load, and the connection cannot write.
#[test]
fn an_existing_catalogue_opens_read_only() {
    let path = scratch("catalogue.sqlite");
    let text = path.to_str().expect("a UTF-8 temp path");
    {
        let conn = Connection::open(&path).expect("create the scratch catalogue");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER, detail_id INTEGER, name TEXT, content BLOB);
             INSERT INTO attached_files VALUES (1, 7, 'a.asc', x'0102');",
        )
        .expect("fill the scratch catalogue");
    }
    let conn = db::open_read_only(text).expect("an existing catalogue opens");
    let loaded = db::load_asc_rows(&conn);
    assert_eq!(loaded.dropped, 0);
    assert!(loaded.first_error.is_none());
    assert_eq!(loaded.rows.len(), 1);
    assert_eq!(loaded.rows[0].detail_id, 7);
    assert_eq!(loaded.rows[0].content, vec![1, 2]);
    assert!(
        conn.execute("DELETE FROM attached_files", []).is_err(),
        "the connection must be read-only"
    );
    drop(conn);
    std::fs::remove_file(&path).expect("remove the scratch catalogue");
}
