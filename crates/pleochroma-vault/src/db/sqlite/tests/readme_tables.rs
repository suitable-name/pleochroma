//! The README's table list against the tables a library really has.

use super::super::{Database, prepared::is_memory_db};

/// A `file:` URI is parsed as a URI (rusqlite's default open flags include
/// `SQLITE_OPEN_URI`), as the doc comment of `is_memory_db` states: `file::memory:` opens a
/// memory database and creates no file of that name, and `is_memory_db` knows it.
#[test]
fn a_file_uri_is_opened_as_a_uri() {
    assert!(is_memory_db("file::memory:"));
    let db = Database::new(Some("file::memory:")).expect("a URI opens");
    assert_eq!(db.get_total_count().unwrap(), 0);
    assert!(
        !std::path::Path::new("file::memory:").exists(),
        "the URI was taken as a file name"
    );
}

/// Every table a fresh library holds has a row in the README's table list (the list once
/// omitted fifteen of them), and the list names no table the library lacks.
#[test]
fn the_readme_table_list_is_the_set_of_tables_a_library_has() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let mut stmt = db
        .conn
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .expect("prepare");
    let mut created: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .expect("list the tables")
        .collect::<rusqlite::Result<_>>()
        .expect("read the names");
    created.sort();

    // The first cell of each row of the README's table list: the table names in backticks.
    let readme = include_str!("../../../../README.md");
    let list = readme
        .split("Tables:")
        .nth(1)
        .and_then(|rest| rest.split("### Per-design side data").next())
        .expect("the README has its table list");
    let mut listed: Vec<String> = list
        .lines()
        .filter(|line| line.starts_with("| `"))
        .filter_map(|line| line.split('|').nth(1))
        .flat_map(|cell| {
            cell.split('`')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    listed.sort();
    listed.dedup();
    assert_eq!(listed, created);
}
