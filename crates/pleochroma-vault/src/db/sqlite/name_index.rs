//! The index over `name_key(url)`, which every lookup of a local file name searches.
//!
//! The index stores results of a Rust function, so the library records which key it was built
//! with and the next open rebuilds it when that differs.

use super::Database;
use crate::local::NAME_KEY_VERSION;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

/// The name of the index.
const INDEX_NAME: &str = "idx_diagram_entries_name_key";

/// Creates the index over the name keys.
const INDEX_SQL: &str = "CREATE INDEX IF NOT EXISTS idx_diagram_entries_name_key \
     ON diagram_entries (name_key(url))";

/// The key of the row of `library_meta` that records the edition of the index.
const EDITION_KEY: &str = "name_key_index";

/// What the stored keys were made with: our rule and the Unicode tables behind it.
fn key_edition() -> String {
    let (major, minor, patch) = char::UNICODE_VERSION;
    format!("{NAME_KEY_VERSION}-{major}.{minor}.{patch}")
}

impl Database {
    /// Creates the index over the name keys, or builds it again when it is gone or was made
    /// with another edition of the key. A library whose index is current is not written to, so
    /// it opens while another program holds the write lock.
    ///
    /// # Errors
    ///
    /// Returns an error, with the index and its edition as they were, if a read or a write
    /// fails.
    pub(super) fn migrate_name_key_index(&self) -> Result<()> {
        let edition = key_edition();
        let stored: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM library_meta WHERE key = ?1",
                [EDITION_KEY],
                |row| row.get(0),
            )
            .optional()
            .context("Failed to read the edition of the name index")?;
        let indexed: bool = self
            .conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = ?1)",
                [INDEX_NAME],
                |row| row.get(0),
            )
            .context("Failed to look for the name index")?;
        if indexed && stored.as_deref() == Some(edition.as_str()) {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the name index transaction")?;
        tx.execute_batch(&format!("DROP INDEX IF EXISTS {INDEX_NAME}; {INDEX_SQL};"))
            .context("Failed to build the name index")?;
        tx.execute(
            "INSERT INTO library_meta (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![EDITION_KEY, edition],
        )
        .context("Failed to record the edition of the name index")?;
        tx.commit().context("Failed to commit the name index")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::sqlite::{
            entries::{FAMILY_SQL, NAME_SQL},
            register_sql_functions,
            tests::fixtures::{temp_db, temp_db_path},
        },
        local::{LOCAL_SOURCE_ID, family_place},
        model::entry::FacetingDiagramEntry,
    };
    use rusqlite::{Connection, types::ToSql};

    fn add(db: &Database, url: &str) -> i64 {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: url.to_owned(),
                url: url.to_owned(),
                design_id: String::new(),
            },
            LOCAL_SOURCE_ID,
        )
        .unwrap()
    }

    /// The `detail` column of the plan of `sql`.
    fn plan(db: &Database, sql: &str, params: &[&dyn ToSql]) -> String {
        let mut statement = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        statement
            .query_map(params, |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join("\n")
    }

    #[test]
    fn a_file_name_is_looked_up_through_the_index() {
        let db = temp_db("name_index_plan");
        let family = plan(
            &db,
            FAMILY_SQL,
            &[&"local://round", &"local://round\u{10ffff}"],
        );
        let exact = plan(&db, NAME_SQL, &[&"local://round.asc"]);
        for found in [family, exact] {
            assert!(found.contains(INDEX_NAME), "{found}");
            assert!(!found.contains("SCAN diagram_entries"), "{found}");
        }
    }

    #[test]
    fn the_index_finds_the_same_family_as_a_full_scan() {
        let db = temp_db("name_index_family");
        let names = [
            "round.asc",
            "Round (2).ASC",
            "round (3).psdd",
            "rounder.asc",
            "caf\u{e9}.asc",
            "100%_\\.asc",
            "noext",
        ];
        let ids: Vec<i64> = names
            .iter()
            .map(|name| add(&db, &format!("local://{name}")))
            .collect();
        add(&db, "https://example.org/round.asc");
        for name in names.iter().copied().chain(["zebra.asc", "cafe\u{301}.asc"]) {
            let mut scanned: Vec<_> = names
                .iter()
                .zip(&ids)
                .filter_map(|(candidate, &id)| Some((family_place(name, candidate)?, id)))
                .collect();
            scanned.sort_unstable();
            let expected: Vec<i64> = scanned.into_iter().map(|(_, id)| id).collect();
            assert_eq!(
                db.local_family_for_file_name(name).unwrap(),
                expected,
                "{name}"
            );
        }
        assert_eq!(
            db.local_family_for_file_name("zebra.asc").unwrap(),
            [] as [i64; 0]
        );
        assert_eq!(
            db.local_entry_id_for_file_name("CAF\u{c9}.asc").unwrap(),
            Some(ids[4])
        );
    }

    fn edition(path: &str) -> Option<String> {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT value FROM library_meta WHERE key = 'name_key_index'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap()
    }

    fn has_index(path: &str) -> bool {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = ?1)",
                [INDEX_NAME],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// Runs `sql` over a second connection that knows the library's functions.
    fn alter(path: &str, sql: &str) {
        let conn = Connection::open(path).unwrap();
        register_sql_functions(&conn).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    #[test]
    fn another_key_edition_rebuilds_the_index_once() {
        let file = temp_db_path("name_index_edition");
        let path = file.to_str().unwrap();
        let open = || drop(Database::new(Some(path)).expect("open"));
        let current = key_edition();
        let (major, minor, update) = char::UNICODE_VERSION;
        assert!(current.starts_with("1-"), "{current}");
        assert!(current.ends_with(&format!("{major}.{minor}.{update}")), "{current}");

        open();
        let states = [
            "UPDATE library_meta SET value = '0-1.0.0' WHERE key = 'name_key_index'",
            "DROP INDEX idx_diagram_entries_name_key",
            "DELETE FROM library_meta WHERE key = 'name_key_index'",
        ];
        for state in states {
            alter(path, state);
            open();
            assert_eq!(edition(path), Some(current.clone()), "{state}");
            assert!(has_index(path), "{state}");
        }

        // An equal edition writes nothing: the open succeeds under another writer's lock.
        let holder = Connection::open(path).unwrap();
        holder.execute_batch("BEGIN IMMEDIATE;").unwrap();
        open();
        holder.execute_batch("ROLLBACK;").unwrap();
    }

    #[test]
    fn a_failed_rebuild_leaves_no_edition_behind() {
        let file = temp_db_path("name_index_failed");
        let path = file.to_str().unwrap();
        drop(Database::new(Some(path)).expect("create"));
        alter(
            path,
            "DELETE FROM library_meta WHERE key = 'name_key_index';
             CREATE TRIGGER refuse_edition BEFORE INSERT ON library_meta
             WHEN NEW.key = 'name_key_index' BEGIN SELECT RAISE(ABORT, 'refused'); END;
             DROP INDEX idx_diagram_entries_name_key;",
        );
        let Err(error) = Database::new(Some(path)) else {
            panic!("the refused edition fails the open");
        };
        assert!(format!("{error:#}").contains("refused"), "{error:#}");
        assert!(!has_index(path));
        assert_eq!(edition(path), None);

        alter(path, "DROP TRIGGER refuse_edition;");
        drop(Database::new(Some(path)).expect("open"));
        assert!(has_index(path));
        assert_eq!(edition(path), Some(key_edition()));
    }

    #[test]
    fn a_library_is_copied_and_altered_only_with_the_functions() {
        let file = temp_db_path("name_index_copy");
        let path = file.to_str().unwrap();
        {
            let db = Database::new(Some(path)).expect("create");
            add(&db, "local://round.asc");
        }
        let first = temp_db_path("name_index_copy_bare");
        let second = temp_db_path("name_index_copy_known");
        let conn = Connection::open(path).unwrap();
        let copy = |target: &str| conn.execute("VACUUM INTO ?1", [target]);
        let write = || {
            conn.execute(
                "INSERT INTO diagram_entries (title, url) VALUES ('t', 'local://bare.asc')",
                [],
            )
        };
        // A copy builds the index anew, a write adds a key to it.
        for (refused, message) in [
            (copy(first.to_str().unwrap()), "no such function: name_key"),
            (write(), "unknown function: name_key"),
        ] {
            let error = refused.expect_err("the functions are missing");
            assert!(error.to_string().contains(message), "{error}");
        }
        let designs: i64 = conn
            .query_row("SELECT COUNT(*) FROM diagram_entries", [], |row| row.get(0))
            .unwrap();
        assert_eq!(designs, 1, "the refused write left no row");
        // Renaming a table computes no key, so SQLite lets it pass.
        conn.execute_batch(
            "ALTER TABLE tags RENAME TO tags_away; ALTER TABLE tags_away RENAME TO tags;",
        )
        .unwrap();

        register_sql_functions(&conn).unwrap();
        assert_eq!(write().unwrap(), 1);
        copy(second.to_str().unwrap()).unwrap();
        let copied = Database::new(second.to_str()).expect("the copy opens");
        for name in ["ROUND.asc", "BARE.asc"] {
            assert!(
                copied
                    .local_entry_id_for_file_name(name)
                    .unwrap()
                    .is_some(),
                "{name}"
            );
        }
    }
}
