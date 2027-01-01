//! The small per-call costs of the read paths: what each one does per call is pinned by its
//! mechanism (a count of scans, the shape of the SQL, the kind of statement), never by a timing.

use super::super::*;
use rusqlite::functions::FunctionFlags;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Saves one entry (a `https://` url made from `name`) with a detail row holding `ri`.
fn save_with_ri(db: &Database, name: &str, ri: &str) {
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: name.to_string(),
                url: format!("https://example.test/{name}"),
                design_id: String::new(),
            },
            LEGACY_SOURCE_ID,
        )
        .expect("save entry");
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            refractive_index: Some(ri.to_string()),
            ..Default::default()
        },
        entry_id,
    )
    .expect("save detail");
}

/// The slider bounds come from ONE scan of `diagram_details` (four columns read together),
/// not one scan and sort per bound. A temp view of the same name counts the rows the statement
/// reads: three designs read three rows, where one scan per bound would read at least twelve.
#[test]
fn the_attribute_ranges_scan_the_details_once() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    save_with_ri(&db, "a", "1.50");
    save_with_ri(&db, "b", "1.60");
    save_with_ri(&db, "c", "1.70");

    let scanned = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&scanned);
    db.conn
        .create_scalar_function(
            "count_scanned_row",
            0,
            FunctionFlags::SQLITE_UTF8,
            move |_ctx| {
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(1_i64)
            },
        )
        .expect("register the counter");
    // A temp object shadows the main table of the same name for every statement that follows.
    db.conn
        .execute_batch(
            "CREATE TEMP VIEW diagram_details AS
             SELECT * FROM main.diagram_details WHERE count_scanned_row() = 1;",
        )
        .expect("create the counting view");

    let ranges = db.get_attribute_ranges().expect("attribute ranges");
    assert_eq!(scanned.load(Ordering::Relaxed), 3, "one scan, three rows");
    assert!((ranges.ri.0 - 1.50).abs() < 1e-12, "{:?}", ranges.ri);
    assert!(
        ranges.ri.1 >= 1.50 && ranges.ri.1 <= 1.70,
        "{:?}",
        ranges.ri
    );
}

/// The "My designs" restriction is a `GLOB` on the `url` (case-sensitive like the column's
/// BINARY collation, so the unique index can answer it), not a case-insensitive `LIKE`, which
/// cannot use that index. The SQL says `GLOB`, and a url that differs only in the case of the
/// scheme is not a local design.
#[test]
fn the_local_only_restriction_is_a_glob_on_the_url() {
    let filters = DisplayFilters {
        local_only: true,
        ..DisplayFilters::default()
    };
    let range = RangeFilter::default();
    let stamp = Some(super::super::tilt_curves::CurveStamp::Column);
    let (sql, _params) =
        super::super::search::build_search_predicate("", None, None, &range, stamp, filters);
    assert!(sql.contains("de.url GLOB 'local://*'"), "{sql}");
    assert!(
        !sql.to_ascii_lowercase().contains("like 'local://"),
        "{sql}"
    );

    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    for (title, url) in [
        ("mine", "local://mine.asc"),
        ("upper", "LOCAL://upper.asc"),
        ("page", "https://example.test/page"),
    ] {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: url.to_string(),
                design_id: String::new(),
            },
            LEGACY_SOURCE_ID,
        )
        .expect("save entry");
    }
    let ids = db
        .matching_entry_ids("", None, None, &range, filters)
        .expect("local-only ids");
    assert_eq!(ids.len(), 1, "only the lower-case local:// url is local");
}

/// The text of `source` with every run of whitespace removed, so a call split over lines
/// matches the same pattern as one on a single line.
fn squeezed(source: &str) -> String {
    source.split_whitespace().collect()
}

/// The entry reads build their statements once and reuse them (`prepare_cached`): the
/// record loader runs several fixed statements per design opened. The only `prepare` left in
/// `entries/read.rs` is the schema probe of `check_serving_schema`, which runs once per library.
#[test]
fn the_entry_reads_reuse_their_prepared_statements() {
    let source = include_str!("../entries/read.rs");
    let plain: Vec<&str> = source
        .lines()
        .filter(|line| line.contains(".prepare("))
        .collect();
    assert_eq!(plain.len(), 1, "{plain:?}");
    assert!(plain[0].contains("prepare(sql)"), "{plain:?}");
    assert!(source.matches(".prepare_cached(").count() >= 8);
}

/// An error message is built only when the call fails (`with_context`), not on every
/// success: `.context(format!(..))` formats a `String` per angle row and per attachment saved.
#[test]
fn the_entry_code_builds_error_text_only_on_failure() {
    for (name, source) in [
        ("detail.rs", include_str!("../entries/detail.rs")),
        ("edit.rs", include_str!("../entries/edit.rs")),
        ("import.rs", include_str!("../entries/import.rs")),
        ("lookups.rs", include_str!("../entries/lookups.rs")),
        ("mod.rs", include_str!("../entries/mod.rs")),
        ("read.rs", include_str!("../entries/read.rs")),
        ("snapshot.rs", include_str!("../entries/snapshot.rs")),
    ] {
        assert!(
            !squeezed(source).contains(".context(format!("),
            "entries/{name} builds its error text on the success path"
        );
    }
}

/// The attachments of a design are read `ORDER BY id` (the backfills define "the first
/// `.psdd`" by attachment order) and its angle rows `ORDER BY order_idx, id` (`order_idx` is not
/// unique). The two record loaders share the one attachment query. Without an `ORDER BY` the order
/// is whatever plan SQLite picks.
#[test]
fn attachments_and_angle_rows_are_read_in_a_defined_order() {
    let source = squeezed(include_str!("../entries/read.rs"));
    assert_eq!(
        source
            .matches("FROMattached_filesWHEREdetail_id=?1ORDERBYid")
            .count(),
        1,
        "the one attachment query of the record loaders orders by id"
    );
    assert!(
        source.contains("FROMangle_settingsWHEREdetail_id=?1ORDERBYorder_idxASC,idASC"),
        "the angle rows break an order_idx tie by id"
    );
}

/// The crate re-exports no rusqlite item; the functions on a caller's transaction take
/// the `Connection` of the workspace's rusqlite. The `diagram_details` column list is written
/// once (the rebuilds take it from `base_schema`), and the migrations file stays under the
/// 800-line limit.
#[test]
fn the_crate_publishes_no_rusqlite_type_and_writes_the_details_columns_once() {
    assert!(
        !squeezed(include_str!("../mod.rs")).contains("pubuserusqlite"),
        "db::sqlite re-exports a rusqlite item"
    );
    assert_eq!(
        include_str!("../base_schema.rs")
            .matches("diagram_image_data BLOB")
            .count(),
        1
    );
    assert_eq!(
        include_str!("../migrations/blob_order.rs")
            .matches("diagram_image_data BLOB")
            .count(),
        0,
        "the blob rebuild must take the column list from base_schema"
    );
    assert!(include_str!("../migrations/tables.rs").lines().count() <= 800);
}

/// The columns (name, type, not-null, default, pk) and the index list of `table`, as text.
fn table_shape(db: &Database, table: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut columns = db
        .conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    for row in columns
        .query_map([], |r| {
            Ok(format!(
                "{}|{}|{}|{:?}|{}",
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, i64>(5)?
            ))
        })
        .unwrap()
    {
        out.push(row.unwrap());
    }
    let mut indexes = db
        .conn
        .prepare(&format!("PRAGMA index_list({table})"))
        .unwrap();
    for row in indexes
        .query_map([], |r| {
            Ok(format!(
                "index {}|{}|{}|{}",
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?
            ))
        })
        .unwrap()
    {
        out.push(row.unwrap());
    }
    out
}

/// The tables that have no migration of their own: their one CREATE is in
/// `create_tables_if_not_exist`.
const CREATE_ONLY_TABLES: [&str; 9] = [
    "diagram_solid_extents",
    "diagram_solid_hull",
    "diagram_planner_exclusions",
    "diagram_frosting",
    "design_variants",
    "design_cut_progress",
    "design_lighting",
    "tags",
    "diagram_tag_links",
];

/// A library that lacks one of the create-only tables gets the current one back on open,
/// with the columns and indexes a fresh library has, and so do the search indexes.
#[test]
fn a_database_missing_a_table_gets_the_current_one_on_open() {
    use super::fixtures::temp_db_path;
    let path = temp_db_path("missing_tables");
    let path_str = path.to_str().unwrap();
    let index_names = |db: &Database| -> Vec<String> {
        let mut stmt = db
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' ORDER BY name")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };

    let db = Database::new(Some(path_str)).expect("create");
    let recorded: Vec<Vec<String>> = CREATE_ONLY_TABLES
        .iter()
        .map(|table| table_shape(&db, table))
        .collect();
    assert!(recorded.iter().all(|shape| !shape.is_empty()));
    let indexes_before = index_names(&db);
    // The links reference the tags, so they go first.
    for table in CREATE_ONLY_TABLES.iter().rev() {
        db.conn
            .execute_batch(&format!("DROP TABLE {table};"))
            .unwrap();
    }
    db.conn
        .execute_batch("DROP INDEX idx_attached_files_detail_id;")
        .unwrap();
    drop(db);

    let db = Database::new(Some(path_str)).expect("reopen");
    for (table, shape) in CREATE_ONLY_TABLES.iter().zip(&recorded) {
        assert_eq!(&table_shape(&db, table), shape, "{table}");
    }
    assert_eq!(index_names(&db), indexes_before);
}

/// Each create-only table is created in exactly one `CREATE TABLE IF NOT EXISTS`
/// statement of the crate, and none of them has a `migrate_*` function (a second copy of the
/// text could only do nothing, or hide a column that drifted).
#[test]
fn every_table_is_created_in_one_place() {
    let sources = [
        include_str!("../migrations/schema.rs"),
        include_str!("../migrations/mod.rs"),
        include_str!("../migrations/tables.rs"),
        include_str!("../migrations/blob_order.rs"),
        include_str!("../base_schema.rs"),
        include_str!("../mod.rs"),
        include_str!("../frosting.rs"),
        include_str!("../tags.rs"),
        include_str!("../variants.rs"),
        include_str!("../cut_progress.rs"),
        include_str!("../design_lighting.rs"),
        include_str!("../solid_extents.rs"),
        include_str!("../solid_hull.rs"),
        include_str!("../planner_exclusions.rs"),
    ];
    for table in CREATE_ONLY_TABLES {
        let statement = format!("CREATE TABLE IF NOT EXISTS {table} (");
        let count: usize = sources
            .iter()
            .map(|source| source.matches(&statement).count())
            .sum();
        assert_eq!(count, 1, "{table} must be created in exactly one place");
    }
    for source in sources {
        for gone in [
            "fn migrate_diagram_solid_extents_table",
            "fn migrate_diagram_solid_hull_table",
            "fn migrate_planner_exclusion_table",
            "fn migrate_diagram_frosting_table",
            "fn migrate_design_variants_table",
            "fn migrate_design_cut_progress_table",
            "fn migrate_design_lighting_table",
            "fn migrate_tag_tables",
            "fn migrate_search_indexes",
        ] {
            assert!(!source.contains(gone), "`{gone}` is back");
        }
    }
}

/// Opening a read connection is logged at `debug`, not `info`: every list fetch and every
/// row click opens one, so an `info` line per open floods the log.
#[test]
fn opening_a_read_connection_is_logged_at_debug() {
    let source = include_str!("../mod.rs");
    let line = source
        .lines()
        .find(|line| line.contains("Connecting to database (read-only)"))
        .expect("the read-only open logs its path");
    assert!(line.trim_start().starts_with("debug!("), "{line}");
}
