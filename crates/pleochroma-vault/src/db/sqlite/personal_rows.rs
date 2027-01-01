//! Which tables of a library hold what a user saved for himself, and how a copy loses it.
//!
//! Every table of a library is named in one of two lists, [`PERSONAL_TABLES`] or
//! [`LIBRARY_TABLES`], so a new table cannot be forgotten. [`clear_personal_rows`] is for a
//! COPY of a library that is photographed or filmed; no application turns its feature on.

use std::path::Path;

use anyhow::Context as _;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use super::register_sql_functions;

/// The tables whose rows a user saved for himself: jobs, plans, variants, materials, tags and
/// marks.
pub const PERSONAL_TABLES: &[&str] = &[
    "material_color_variants",
    "color_pattern_presets",
    "material_pattern",
    "material_zoning",
    "custom_gem_materials",
    "diagram_tag_links",
    "tags",
    "design_variants",
    "design_cut_progress",
    "design_lighting",
    "saved_rough_plans",
    "rough_colour",
    "rough_colour_photo",
    "stone_pose_choice",
    "best_color_plan",
    "diagram_planner_exclusions",
    "render_jobs",
    "render_job_zoning",
];

/// The tables that are part of the catalog, each with why its rows stay in a copy.
pub const LIBRARY_TABLES: &[(&str, &str)] = &[
    ("diagram_entries", "the designs"),
    ("diagram_details", "what belongs to a design"),
    ("angle_settings", "what belongs to a design"),
    ("attached_files", "what belongs to a design"),
    ("diagram_previews", "what belongs to a design"),
    ("diagram_tilt_curves", "what belongs to a design"),
    ("diagram_solid_extents", "what belongs to a design"),
    ("diagram_solid_hull", "what belongs to a design"),
    ("ri_ranges", "what belongs to a design"),
    ("diagram_frosting", "what belongs to a design"),
    ("diagram_surface_finish", "what belongs to a design"),
    ("diagram_edge_abrasion", "what belongs to a design"),
    ("diagram_preview_axes", "what belongs to a design"),
    ("diagram_inclusion_effects", "what belongs to a design"),
    ("library_mirror_state", "bookkeeping"),
    ("shape_vocabulary", "bookkeeping"),
    ("library_writer", "bookkeeping"),
    ("library_repairs", "bookkeeping"),
    ("library_meta", "bookkeeping"),
];

/// Removes everything a user saved for himself from the library file `file`.
///
/// Opens the file as it is, without a migration, and in one transaction deletes all rows of
/// each table of [`PERSONAL_TABLES`] that exists and clears the Ignore mark of every design.
/// A file without any of these tables is not changed. Never give it a library in use: it is
/// for a copy.
///
/// # Errors
///
/// The file cannot be opened, or a delete is refused; nothing is changed then.
pub fn clear_personal_rows(file: &Path) -> anyhow::Result<()> {
    let mut conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .with_context(|| format!("cannot open {}", file.display()))?;
    // Indexes of the library call these functions, so a delete needs them.
    register_sql_functions(&conn)?;
    let transaction = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for table in PERSONAL_TABLES {
        if table_exists(&transaction, table)? {
            transaction
                .execute(&format!("DELETE FROM \"{table}\""), [])
                .with_context(|| format!("cannot empty the table {table}"))?;
        }
    }
    if table_exists(&transaction, "diagram_entries")? {
        transaction
            .execute(
                "UPDATE diagram_entries SET ignored = 0 WHERE ignored IS NOT 0",
                [],
            )
            .context("cannot clear the Ignore marks")?;
    }
    transaction.commit()?;
    Ok(())
}

/// Whether the file has the table `name`.
fn table_exists(conn: &Connection, name: &str) -> anyhow::Result<bool> {
    let found: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |row| row.get(0),
    )?;
    Ok(found > 0)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rusqlite::Connection;

    use super::*;
    use crate::db::sqlite::{
        Database,
        tests::fixtures::{temp_db, temp_db_path},
    };

    /// The names of the tables of `conn`.
    fn table_names(conn: &Connection) -> Vec<String> {
        let mut statement = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE \
                 'sqlite\\_%' ESCAPE '\\'",
            )
            .expect("prepare the table list");
        statement
            .query_map([], |row| row.get(0))
            .expect("read the table list")
            .collect::<Result<_, _>>()
            .expect("read a table name")
    }

    fn rows(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |row| {
            row.get(0)
        })
        .expect("count the rows")
    }

    /// One row in `table` when it has none, with a value for every column but the integer key.
    fn fill(conn: &Connection, table: &str) {
        if rows(conn, table) > 0 {
            return;
        }
        let columns: Vec<(String, String, i64)> = conn
            .prepare(&format!("PRAGMA table_info(\"{table}\")"))
            .expect("prepare the column list")
            .query_map([], |row| Ok((row.get(1)?, row.get(2)?, row.get(5)?)))
            .expect("read the column list")
            .collect::<Result<_, _>>()
            .expect("read a column");
        let keys = columns.iter().filter(|column| column.2 > 0).count();
        let mut names = Vec::new();
        let mut values = Vec::new();
        for (name, kind, key) in &columns {
            let kind = kind.to_ascii_uppercase();
            if *key > 0 && keys == 1 && kind == "INTEGER" {
                continue;
            }
            names.push(format!("\"{name}\""));
            values.push(match name.as_str() {
                "kind" => "'still'",
                "state" => "'queued'",
                _ if kind.contains("INT") || kind.contains("BOOL") => "1",
                _ if kind.contains("REAL") => "1.0",
                _ if kind.contains("BLOB") => "x'00'",
                _ => "'x'",
            });
        }
        let statement = if names.is_empty() {
            format!("INSERT INTO \"{table}\" DEFAULT VALUES")
        } else {
            format!(
                "INSERT INTO \"{table}\" ({}) VALUES ({})",
                names.join(", "),
                values.join(", ")
            )
        };
        conn.execute(&statement, [])
            .unwrap_or_else(|error| panic!("{table}: {error}"));
    }

    /// A plain connection with the SQL functions the indexes of a library call.
    fn open_library(path: &Path) -> Connection {
        let conn = Connection::open(path).expect("open");
        register_sql_functions(&conn).expect("the SQL functions");
        conn
    }

    /// Title, url and Ignore mark of the one design.
    fn entry(conn: &Connection) -> (String, String, i64) {
        conn.query_row(
            "SELECT title, url, ignored FROM diagram_entries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("read the design")
    }

    #[test]
    fn every_table_of_the_library_is_personal_or_not() {
        let db = temp_db("personal-tables");
        let tables: BTreeSet<String> = table_names(&db.conn).into_iter().collect();
        let listed: Vec<&str> = PERSONAL_TABLES
            .iter()
            .copied()
            .chain(LIBRARY_TABLES.iter().map(|(name, _)| *name))
            .collect();
        let mut seen = BTreeSet::new();
        for name in &listed {
            assert!(seen.insert((*name).to_owned()), "listed twice: {name}");
        }
        let missing: Vec<_> = tables.difference(&seen).collect();
        assert_eq!(missing, [] as [&String; 0], "tables in neither list");
        let unknown: Vec<_> = seen.difference(&tables).collect();
        assert_eq!(unknown, [] as [&String; 0], "listed tables the library has not");
    }

    #[test]
    fn a_cleared_library_keeps_its_designs_and_nothing_personal() {
        let path = temp_db_path("personal-rows");
        drop(Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("create"));
        let conn = open_library(&path);
        conn.execute_batch("PRAGMA foreign_keys = OFF")
            .expect("foreign keys off");
        let tables = table_names(&conn);
        for table in &tables {
            fill(&conn, table);
        }
        for table in &tables {
            assert!(rows(&conn, table) > 0, "{table} has no row");
        }
        let kept: Vec<(&str, i64)> = LIBRARY_TABLES
            .iter()
            .map(|(table, _)| (*table, rows(&conn, table)))
            .collect();
        let (title, url, ignored) = entry(&conn);
        assert_eq!(ignored, 1);
        drop(conn);

        clear_personal_rows(&path).expect("clear");

        let conn = open_library(&path);
        for table in PERSONAL_TABLES {
            assert_eq!(rows(&conn, table), 0, "{table}");
        }
        for (table, count) in kept {
            assert_eq!(rows(&conn, table), count, "{table}");
        }
        assert_eq!(entry(&conn), (title.clone(), url.clone(), 0));
        drop(conn);
        clear_personal_rows(&path).expect("clear a second time");
        let conn = open_library(&path);
        assert_eq!(entry(&conn), (title, url, 0));
    }

    #[test]
    fn a_file_without_library_tables_is_left_alone() {
        let other = temp_db_path("personal-other");
        let conn = Connection::open(&*other).expect("open");
        conn.execute_batch("CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (1),(2),(3);")
            .expect("fill");
        drop(conn);
        let before = std::fs::read(&*other).expect("read");
        clear_personal_rows(&other).expect("nothing to clear");
        assert_eq!(std::fs::read(&*other).expect("read again"), before);

        let tags = temp_db_path("personal-tags");
        let conn = Connection::open(&*tags).expect("open");
        conn.execute_batch(
            "CREATE TABLE tags(id INTEGER, name TEXT); INSERT INTO tags VALUES (1, 'a');",
        )
        .expect("fill");
        drop(conn);
        clear_personal_rows(&tags).expect("clear the one table");
        let conn = Connection::open(&*tags).expect("open again");
        assert_eq!(rows(&conn, "tags"), 0);
        drop(conn);

        let refused = temp_db_path("personal-refused");
        drop(Database::new(Some(refused.to_str().expect("a UTF-8 path"))).expect("create"));
        let conn = Connection::open(&*refused).expect("open");
        conn.execute_batch("PRAGMA foreign_keys = OFF")
            .expect("foreign keys off");
        fill(&conn, "tags");
        fill(&conn, "design_variants");
        conn.execute_batch(
            "CREATE TRIGGER refuse BEFORE DELETE ON design_variants \
             BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .expect("the trigger");
        drop(conn);
        assert!(clear_personal_rows(&refused).is_err());
        let conn = Connection::open(&*refused).expect("open again");
        assert_eq!(rows(&conn, "tags"), 1);
        assert_eq!(rows(&conn, "design_variants"), 1);
        drop(conn);

        let nowhere = other.with_extension("missing").join("library.sqlite");
        assert!(clear_personal_rows(&nowhere).is_err());
    }
}
