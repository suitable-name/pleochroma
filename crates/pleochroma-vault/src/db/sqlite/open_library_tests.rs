//! Tests of opening a library and of rows that do not decode.

use super::{
    Database,
    search::percentile_of_sorted,
    tests::fixtures::{temp_db, temp_db_path},
};
use crate::model::{
    entry::FacetingDiagramEntry,
    surface_finish::{StoredEdgeAbrasion, StoredSurfaceFinish},
};
use rusqlite::Connection;

fn save(db: &Database, name: &str) -> i64 {
    db.save_diagram_entry(
        &FacetingDiagramEntry {
            title: name.to_string(),
            url: format!("local://{name}.asc"),
            design_id: String::new(),
        },
        "local-import",
    )
    .expect("saves")
}

/// No migration of the side tables (frosting, zoning, pattern, color variants and
/// the rest) writes when the library is complete: `Database::new` opens it while another
/// connection holds the write lock. `CREATE TABLE IF NOT EXISTS` over an existing table is a
/// no-op, so the DDL that runs on every open takes no lock.
#[test]
fn opening_a_complete_library_runs_no_side_table_write() {
    let path = temp_db_path("side_migrations");
    let text = path.to_str().unwrap();
    drop(Database::new(Some(text)).expect("create the library"));

    let holder = Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE;").unwrap();
    // The control: the lock is really held, a second writer cannot take it.
    let probe = Connection::open(&path).unwrap();
    probe.busy_timeout(std::time::Duration::ZERO).unwrap();
    assert!(probe.execute_batch("BEGIN IMMEDIATE;").is_err());
    drop(probe);

    let reopened = Database::new(Some(text));
    holder.execute_batch("ROLLBACK;").unwrap();
    drop(holder);
    let db = reopened.expect("a complete library opens while the write lock is held elsewhere");
    drop(db);
}

/// A shape or gear value that does not decode fails the list instead of leaving a
/// hole in it (a damaged file is reported); sound values are listed.
#[test]
fn an_undecodable_shape_or_gear_fails_the_list() {
    let db = Database::new(Some(":memory:")).expect("db");
    let entry = save(&db, "shape-gear");
    db.conn
        .execute(
            "INSERT INTO diagram_details (entry_id, page_url, shape, index_gear)
             VALUES (?1, '', 'Round', 96)",
            [entry],
        )
        .unwrap();
    assert!(
        db.get_unique_shapes()
            .unwrap()
            .iter()
            .any(|shape| shape == "Round")
    );
    assert_eq!(db.get_unique_gears().unwrap(), ["96"]);

    db.conn
        .execute("UPDATE diagram_details SET shape = X'ff'", [])
        .unwrap();
    assert!(
        db.get_unique_shapes().is_err(),
        "a shape that does not decode"
    );
    db.conn
        .execute(
            "UPDATE diagram_details SET shape = 'Round', index_gear = X'ff'",
            [],
        )
        .unwrap();
    assert!(db.get_unique_shapes().is_ok());
    assert!(
        db.get_unique_gears().is_err(),
        "a gear that does not decode"
    );
}

/// A tag row that does not decode fails `tags_by_entry`, `tags_for_entries`,
/// `tags_in_use` and `tags_for_entry`; they no longer return the rows around it as if it did not
/// exist. Sound tags are listed.
#[test]
fn an_undecodable_tag_row_fails_every_tag_reader() {
    let db = Database::new(Some(":memory:")).expect("db");
    let entry = save(&db, "tagged");
    db.add_tag_to_entry(entry, "ok").unwrap();
    assert_eq!(db.tags_in_use().unwrap().len(), 1);
    assert_eq!(db.tags_for_entry(entry).unwrap().len(), 1);
    assert_eq!(db.tags_by_entry().unwrap()[&entry], ["ok"]);
    assert_eq!(db.tags_for_entries(&[entry]).unwrap()[&entry], ["ok"]);

    db.conn
        .execute("INSERT INTO tags (name) VALUES (X'ff')", [])
        .unwrap();
    let bad = db.conn.last_insert_rowid();
    db.conn
        .execute(
            "INSERT INTO diagram_tag_links (entry_id, tag_id) VALUES (?1, ?2)",
            [entry, bad],
        )
        .unwrap();
    assert!(db.tags_in_use().is_err(), "tags_in_use");
    assert!(db.tags_for_entry(entry).is_err(), "tags_for_entry");
    assert!(db.tags_by_entry().is_err(), "tags_by_entry");
    assert!(db.tags_for_entries(&[entry]).is_err(), "tags_for_entries");
}

/// The percentile of the range-filter bounds keeps its values (the floor of the
/// fractional index is taken without a cast): linear interpolation, the ends, one value.
#[test]
fn the_percentile_interpolates_linearly_between_the_bracketing_values() {
    let values = [1.0, 2.0, 3.0, 4.0];
    assert!((percentile_of_sorted(&values, 99.0) - 3.97).abs() < 1e-12);
    assert!((percentile_of_sorted(&values, 50.0) - 2.5).abs() < 1e-12);
    assert_eq!(percentile_of_sorted(&values, 100.0), 4.0);
    assert_eq!(percentile_of_sorted(&values, 0.0), 1.0);
    assert_eq!(percentile_of_sorted(&[7.0], 99.0), 7.0);
}

/// The facet bound is the percentile rounded up, as an integer, over the stored
/// counts (the conversion has no cast): 1..=4 facets give 4 at the 99th percentile.
#[test]
fn the_facet_bound_is_the_percentile_rounded_up() {
    let db = Database::new(Some(":memory:")).expect("db");
    for (i, facets) in [10_i64, 20, 30, 41].into_iter().enumerate() {
        let entry = save(&db, &format!("facets-{i}"));
        db.conn
            .execute(
                "INSERT INTO diagram_details (entry_id, page_url, facets) VALUES (?1, '', ?2)",
                [entry, facets],
            )
            .unwrap();
    }
    // idx = 0.99 * 3 = 2.97; 30 + 0.97 * 11 = 40.67; rounded up is 41.
    assert_eq!(db.get_attribute_ranges().unwrap().facets, (10, 41));
}

/// An edge abrasion with a number that is not finite is not stored (the vault
/// guards the write, so the importer's copy of `edge_abrasion_*` needs no check of its own), and
/// a finite one is stored as given.
#[test]
fn an_edge_abrasion_with_a_non_finite_number_is_not_stored() {
    let db = Database::new(Some(":memory:")).expect("db");
    let entry = save(&db, "abraded");
    let finish = |width: f64, alpha: f64, halo_rq_nm: f64| StoredSurfaceFinish {
        tiers: Vec::new(),
        edge: Some(StoredEdgeAbrasion {
            width,
            alpha,
            halo_rq_nm,
        }),
    };
    for bad in [
        finish(f64::NAN, 0.3, 4.0),
        finish(0.02, f64::INFINITY, 4.0),
        finish(0.02, 0.3, f64::NEG_INFINITY),
    ] {
        db.set_diagram_surface_finish(entry, &bad)
            .expect("a non-finite edge does not fail the write");
        assert_eq!(db.diagram_surface_finish(entry).unwrap().edge, None);
    }
    db.set_diagram_surface_finish(entry, &finish(0.02, 0.3, 4.0))
        .unwrap();
    assert_eq!(
        db.diagram_surface_finish(entry).unwrap().edge,
        Some(StoredEdgeAbrasion {
            width: 0.02,
            alpha: 0.3,
            halo_rq_nm: 4.0
        })
    );
}

/// Not a defect, `db` is never built for wasm32.
/// `random_stamp` reads `SystemTime`, which panics on `wasm32-unknown-unknown`, but
/// it lives in `db`, which that target never builds: `db` exists only with the `sqlite` feature,
/// and both browser crates take this crate with `default-features = false`. The stamp it draws
/// is in `1..=0x7FFF_FFFE` and the same for every connection to the file.
#[test]
fn the_library_stamp_is_in_range_and_only_native_builds_have_it() {
    let lib = include_str!("../../lib.rs");
    assert!(
        lib.contains("#[cfg(feature = \"sqlite\")]\npub mod db;")
            || lib.contains("#[cfg(feature = \"sqlite\")]\r\npub mod db;"),
        "db is gated by the sqlite feature"
    );
    for manifest in [
        include_str!("../../../../../apps/pleochroma-web/Cargo.toml"),
        include_str!("../../../../pleochroma-web-core/Cargo.toml"),
    ] {
        assert!(
            manifest
                .lines()
                .any(|line| line.starts_with("pleochroma-vault")
                    && line.contains("default-features = false")),
            "a browser crate takes the vault without its sqlite feature"
        );
    }

    let path = temp_db_path("wasm_stamp");
    let text = path.to_str().unwrap();
    let db = Database::new(Some(text)).expect("db");
    let stamp = db.library_stamp().unwrap();
    assert!((1..=0x7FFF_FFFE).contains(&stamp), "{stamp}");
    drop(db);
    let again = Database::new(Some(text)).expect("reopen");
    assert_eq!(again.library_stamp().unwrap(), stamp);
    drop(again);
}

/// The zoning readers still answer "nothing stored" when the tables are gone
/// (`tolerate_missing_table`). That they run their query directly, with no look at
/// `sqlite_master` first, is pinned by the statement trace of
/// `tests::statement_trace::the_zoning_readers_and_the_render_job_deletes_run_no_sqlite_master_statement`,
/// which sees a probe wherever it is written.
#[test]
fn the_zoning_readers_tolerate_missing_tables() {
    let db = Database::new(Some(":memory:")).expect("db");
    db.conn
        .execute_batch(
            "DROP TABLE rough_colour; DROP TABLE rough_colour_photo;
             DROP TABLE stone_pose_choice; DROP TABLE material_zoning;
             DROP TABLE render_job_zoning;",
        )
        .unwrap();
    assert_eq!(db.load_rough_colour(1).unwrap(), None);
    assert_eq!(db.load_rough_colour_zones(1).unwrap(), None);
}

/// The in-memory library the editor falls back to when the library file does not
/// open reports no path, so the path the application remembers for read-only connections is
/// never the real file's: a handle on a file knows that file, a handle in memory knows none.
/// (The application seam, `remember_library_path` in `apps/pleochroma-cut`, is held.)
#[test]
fn the_in_memory_fallback_handle_has_no_path_and_a_file_handle_has_its_own() {
    let memory = Database::new(Some(":memory:")).expect("an in-memory library");
    assert_eq!(memory.path(), None);

    let db = temp_db("memory_fallback");
    assert!(
        db.path().is_some_and(|path| path.ends_with(".sqlite")),
        "{:?}",
        db.path()
    );
}

/// `file::memory:` is recognised as in memory (it gets no WAL attempt, see
/// `open_order_tests`), and the library that opens is a working in-memory one: it has no path,
/// creates no file of that name and answers queries.
#[test]
fn a_file_memory_uri_still_opens_a_working_in_memory_library() {
    let db = Database::new(Some("file::memory:")).expect("a URI opens");
    assert_eq!(db.path(), None);
    assert_eq!(db.get_total_count().unwrap(), 0);
    assert!(
        !std::path::Path::new("file::memory:").exists(),
        "the URI was taken as a file name"
    );
}
