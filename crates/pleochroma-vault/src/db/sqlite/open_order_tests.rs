//! The connection step of `Database::new` (see `prepared`): what it sets up before the schema.

use super::{
    Database,
    prepared::{Journal, is_memory_db, prepare},
    tests::fixtures::temp_db_path,
};
use crate::local::{
    file_name_key,
    search::{fold, sort_key},
};

/// The connection the connection step returns,
/// before any table exists, answers a statement that calls `fold()`, `sort_key()` and
/// `name_key()` with the values of the Rust functions. The schema and migration step
/// (`Database::initialize`) takes only that connection type, so no schema statement or
/// migration can run before the functions exist.
#[test]
fn the_prepared_connection_has_the_sql_functions_before_any_table_exists() {
    let prepared = prepare(":memory:").expect("the connection step");
    let conn = prepared.connection();
    let tables: i64 = conn
        .query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))
        .unwrap();
    assert_eq!(tables, 0, "the connection step must not create the schema");
    let (folded, key, name): (String, String, String) = conn
        .query_row(
            "SELECT fold('Ä'), sort_key('x'), name_key('x')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("the three functions exist on the prepared connection");
    assert_eq!(folded, fold("Ä"));
    assert_eq!(key, sort_key("x"));
    assert_eq!(name, file_name_key("x"));
}

/// A freshly opened library answers a statement
/// that calls all three functions, on the handle `Database::new` returns.
#[test]
fn a_new_library_answers_statements_that_use_the_sql_functions() {
    let db = Database::new(Some(":memory:")).unwrap();
    let (folded, key, name): (String, String, String) = db
        .conn
        .query_row(
            "SELECT fold('Ab'), sort_key('Ab'), name_key('Ab')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert!(!folded.is_empty() && !key.is_empty() && !name.is_empty());
}

/// `is_memory_db` is exactly SQLite's in-memory set: `:memory:`, an empty name,
/// and a `file:` URI whose path part is `:memory:` or empty or whose query has `mode=memory`;
/// a file name is not one, also when a folder of its path is called `memory`.
#[test]
fn is_memory_db_recognises_the_forms_sqlite_keeps_in_memory() {
    for memory in [
        ":memory:",
        "",
        "file::memory:",
        "file::memory:?cache=shared",
        "file:x?mode=memory",
        "file:x?cache=shared&mode=memory",
        "file:?x",
        "file:",
    ] {
        assert!(is_memory_db(memory), "{memory:?} is in memory");
    }
    for file in [
        "file:x.db",
        "x.db",
        "memory.db",
        "C:/memory/library.sqlite",
        "/var/memory/library.sqlite",
        "file:/var/memory/library.sqlite",
        "file:x.db?mode=ro",
        "file:x.db?mode=rwc#mode=memory",
    ] {
        assert!(!is_memory_db(file), "{file:?} is a file");
    }
}

/// The connection step makes no WAL attempt for any in-memory form (a
/// `file::memory:` URI included, which once got the attempt and its misleading warning), and
/// switches a file database to WAL.
#[test]
fn the_wal_attempt_is_skipped_for_every_in_memory_form_and_made_for_a_file() {
    for memory in [":memory:", "file::memory:", "file:x?mode=memory"] {
        let prepared = prepare(memory).expect("an in-memory database opens");
        assert_eq!(prepared.journal(), Journal::InMemory, "{memory}");
    }
    let path = temp_db_path("open_order_wal");
    let prepared = prepare(path.to_str().unwrap()).expect("a file database opens");
    assert_eq!(prepared.journal(), Journal::Wal);
}
