//! Which stored rows count for a performance filter: a damaged record and a row of another
//! figure model are designs without curves, for every reader, in a library of any age that
//! is opened read-only too.

use super::*;
use crate::{
    db::sqlite::DisplayFilters,
    model::{
        performance::{
            PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric,
        },
        tilt_curves::TILT_FIGURE_MODEL,
    },
};

/// The stored curves of the current fingerprint.
const FINGERPRINT: &str = "test-fingerprint";

fn entry(db: &Database, title: &str) -> i64 {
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

/// Stores flat curves of `windowing` percent for `id` under the figure model `model`.
fn save_flat(db: &Database, id: i64, windowing: f32, model: u32) {
    let revision = db.entry_updated_at(id).unwrap();
    assert!(
        db.save_tilt_curves(
            id,
            &flat_tilt_curves(windowing),
            1,
            FINGERPRINT,
            model,
            revision
        )
        .unwrap()
    );
}

/// Takes the stamp off `id`'s row, as a row written before the column had none.
fn unstamp(db: &Database, id: i64) {
    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET figure_model = NULL WHERE entry_id = ?1",
            [id],
        )
        .unwrap();
}

/// Windowing at most 20 % over 45 degrees, `aggregate`.
fn windowing_filter(aggregate: PerformanceAggregate) -> RangeFilter {
    RangeFilter {
        performance: vec![PerformanceFilter {
            metric: PerformanceMetric::Windowing,
            bound: PerformanceBound::AtMost(20.0),
            tilt_radius_deg: 45.0,
            aggregate,
        }],
        ..Default::default()
    }
}

fn ids_of(items: &[crate::model::entry::DiagramListItem]) -> Vec<i64> {
    items.iter().map(|item| item.id).collect()
}

fn stale_ids(db: &Database) -> Vec<i64> {
    db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
        .unwrap()
}

/// Every search and count of `db` under `range`, restricted to titles holding `query`: they
/// must all name `matching` and count `excluded` designs without curves.
fn assert_readers(
    db: &Database,
    query: &str,
    range: &RangeFilter,
    matching: &[i64],
    excluded: usize,
) {
    let filters = DisplayFilters::default();
    let listed = db
        .search_diagrams_with_performance_exclusions(query, None, None, range)
        .unwrap();
    assert_eq!(ids_of(&listed.items), matching, "search");
    assert_eq!(listed.excluded_for_missing_curves, excluded, "search");
    let shown = db
        .search_diagrams_display(query, None, None, range, filters)
        .unwrap();
    assert_eq!(ids_of(&shown.items), matching, "display");
    assert_eq!(shown.excluded_for_missing_curves, excluded, "display");
    let (shown, total) = db
        .search_diagrams_display_with_count(query, None, None, range, filters)
        .unwrap();
    assert_eq!(ids_of(&shown.items), matching, "display with count");
    assert_eq!(shown.excluded_for_missing_curves, excluded, "with count");
    assert_eq!(total, matching.len(), "display with count");
    assert_eq!(
        db.count_matching_diagrams(query, None, None, range, filters)
            .unwrap(),
        matching.len()
    );
    assert_eq!(
        db.matching_entry_ids(query, None, None, range, filters)
            .unwrap(),
        matching
    );
    let page = db
        .search_diagrams_page(query, None, None, range, None, 10)
        .unwrap();
    assert_eq!(ids_of(&page), matching, "keyset page");
}

/// A row with no figure model whose numbers would pass the filter matches nothing and is
/// counted with the designs excluded for missing curves; a save with the current model makes
/// it match. Fails when the search reads the columns whatever the stamp says.
#[test]
fn a_row_of_an_older_figure_model_matches_no_filter_and_is_counted() {
    let db = Database::new(Some(":memory:")).unwrap();
    let id = entry(&db, "older");
    save_flat(&db, id, 10.0, TILT_FIGURE_MODEL);
    unstamp(&db, id);
    for aggregate in [PerformanceAggregate::Worst, PerformanceAggregate::Mean] {
        assert_readers(&db, "", &windowing_filter(aggregate), &[], 1);
    }
    save_flat(&db, id, 10.0, TILT_FIGURE_MODEL);
    for aggregate in [PerformanceAggregate::Worst, PerformanceAggregate::Mean] {
        assert_readers(&db, "", &windowing_filter(aggregate), &[id], 0);
    }
}

/// A new save replaces the six derived columns of the earlier one, so the SQL narrowing
/// never answers from the replaced numbers.
#[test]
fn the_extreme_columns_follow_a_resaved_curve() {
    let db = Database::new(Some(":memory:")).unwrap();
    let id = entry(&db, "resaved");
    let range = windowing_filter(PerformanceAggregate::Worst);
    let maximum = || -> f64 {
        db.conn
            .query_row(
                "SELECT perf_windowing_global_max FROM diagram_tilt_curves WHERE entry_id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
    };
    save_flat(&db, id, 90.0, TILT_FIGURE_MODEL);
    assert_eq!(maximum(), 90.0);
    assert_readers(&db, "", &range, &[], 0);
    save_flat(&db, id, 10.0, TILT_FIGURE_MODEL);
    assert_eq!(maximum(), 10.0);
    assert_readers(&db, "", &range, &[id], 0);
}

/// No row, no stamp, the old model, the current one and a future number, all with the
/// same fingerprint and passing numbers, plus a stale design the text query leaves out.
/// Every reader takes the current row alone, counts the other four (not the one the query
/// excludes), and the scan lists all stale designs; one resave moves each by one. Fails when a
/// reader accepts a second stamp, or the count filters a missing row away.
#[test]
fn every_reader_rejects_the_same_stale_set() {
    let db = Database::new(Some(":memory:")).unwrap();
    let absent = entry(&db, "kept absent");
    let no_stamp = entry(&db, "kept null");
    let old = entry(&db, "kept one");
    let current = entry(&db, "kept two");
    let future = entry(&db, "kept three");
    let other = entry(&db, "left out");
    save_flat(&db, no_stamp, 10.0, TILT_FIGURE_MODEL);
    unstamp(&db, no_stamp);
    save_flat(&db, old, 10.0, 1);
    save_flat(&db, current, 10.0, TILT_FIGURE_MODEL);
    save_flat(&db, future, 10.0, TILT_FIGURE_MODEL + 1);
    save_flat(&db, other, 10.0, 1);
    let range = windowing_filter(PerformanceAggregate::Worst);

    assert_readers(&db, "kept", &range, &[current], 4);
    assert_eq!(stale_ids(&db), [absent, no_stamp, old, future, other]);
    for id in [absent, no_stamp, old, future] {
        assert_eq!(db.get_tilt_curves(id).unwrap(), None, "{id}");
    }
    assert_eq!(
        db.get_tilt_curves(current).unwrap(),
        Some(flat_tilt_curves(10.0))
    );
    // A keyset cursor after the current row finds none of the later, stale ones.
    let after = db
        .search_diagrams_page("kept", None, None, &range, Some(current), 10)
        .unwrap();
    assert_eq!(ids_of(&after), [] as [i64; 0]);
    // Without a performance filter every design is listed, whatever its curves.
    assert_eq!(
        db.search_diagrams("kept", None, None, &RangeFilter::default())
            .unwrap()
            .len(),
        5
    );

    save_flat(&db, no_stamp, 10.0, TILT_FIGURE_MODEL);
    assert_readers(&db, "kept", &range, &[no_stamp, current], 3);
    assert_eq!(stale_ids(&db), [absent, old, future, other]);
}

/// A library without the `figure_model` column, opened read-only as a worker serving it
/// does, passes the serving check, lists and searches; every row counts as no curves and the
/// file stays as it is. Once another program adds the column and saves, the same handle finds
/// the row. Fails when a read names the column although the file has none.
#[test]
fn a_library_without_the_stamp_column_opens_read_only_and_searches() {
    let path = temp_db_path("performance_old_shape");
    let path = path.to_str().unwrap();
    let range = windowing_filter(PerformanceAggregate::Worst);
    let (first, second) = {
        let db = Database::new(Some(path)).unwrap();
        let first = entry(&db, "first");
        let second = entry(&db, "second");
        save_flat(&db, first, 10.0, TILT_FIGURE_MODEL);
        save_flat(&db, second, 10.0, TILT_FIGURE_MODEL);
        (first, second)
    };
    let reads_both = Database::open_read_only(path).unwrap();
    assert_readers(&reads_both, "", &range, &[first, second], 0);
    drop(reads_both);
    // The shape before the column, made on a handle that has the schema's SQL functions.
    Database::new(Some(path))
        .unwrap()
        .conn
        .execute_batch(
            "DROP TRIGGER clear_tilt_figure_model;
             ALTER TABLE diagram_tilt_curves DROP COLUMN figure_model;",
        )
        .unwrap();

    let reader = Database::open_read_only(path).unwrap();
    reader.check_serving_schema().unwrap();
    assert_readers(&reader, "", &range, &[], 2);
    assert_eq!(
        reader
            .search_diagrams("", None, None, &RangeFilter::default())
            .unwrap()
            .len(),
        2
    );
    assert_eq!(reader.get_tilt_curves(first).unwrap(), None);
    assert_eq!(
        reader.tilt_curves_match(first, &range.performance).unwrap(),
        None
    );
    assert_eq!(stale_ids(&reader), [first, second]);
    assert!(!Database::column_exists(&reader.conn, "diagram_tilt_curves", "figure_model").unwrap());

    let writer = Database::new(Some(path)).unwrap();
    save_flat(&writer, second, 10.0, TILT_FIGURE_MODEL);
    assert_readers(&reader, "", &range, &[second], 1);
}

#[test]
fn a_corrupt_tilt_curve_blob_is_excluded_rather_than_failing_the_whole_search() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");

    let good_id = entry(&db, "Good Curves");
    save_flat(&db, good_id, 10.0, TILT_FIGURE_MODEL);

    let corrupt_id = entry(&db, "Corrupt Curves");
    // Written directly, bypassing `save_tilt_curves`, with a `curves` BLOB of the
    // wrong length. The 6 global-extreme columns are set permissively (0..=100) so
    // this row survives SQL-level narrowing and reaches the Rust-side decode this test
    // targets, rather than being pruned out before `get_tilt_curves` is ever called.
    let mut columns: Vec<String> = ["entry_id", "curves", "generated_at", "figure_model"]
        .map(String::from)
        .to_vec();
    let mut values: Vec<Box<dyn rusqlite::ToSql>> = vec![
        Box::new(corrupt_id),
        Box::new(vec![0u8; 4]),
        Box::new(1i64),
        Box::new(TILT_FIGURE_MODEL),
    ];
    for (metric, extreme) in crate::model::performance::all_global_extreme_columns() {
        columns.push(crate::model::performance::global_extreme_column_name(
            metric, extreme,
        ));
        let bound = match extreme {
            crate::model::performance::Extreme::Min => 0.0_f64,
            crate::model::performance::Extreme::Max => 100.0_f64,
        };
        values.push(Box::new(bound));
    }
    let placeholders: Vec<String> = (1..=columns.len()).map(|i| format!("?{i}")).collect();
    let insert_sql = format!(
        "INSERT INTO diagram_tilt_curves ({}) VALUES ({})",
        columns.join(", "),
        placeholders.join(", ")
    );
    let bound: Vec<&dyn rusqlite::ToSql> = values.iter().map(std::convert::AsRef::as_ref).collect();
    db.conn
        .prepare(&insert_sql)
        .unwrap()
        .execute(bound.as_slice())
        .unwrap();

    let filter = RangeFilter {
        performance: vec![PerformanceFilter {
            metric: PerformanceMetric::Windowing,
            bound: PerformanceBound::AtMost(90.0),
            tilt_radius_deg: 45.0,
            aggregate: PerformanceAggregate::Worst,
        }],
        ..Default::default()
    };

    let results = db
        .search_diagrams("", None, None, &filter)
        .expect("a corrupt curve BLOB must not fail the whole search");
    assert_eq!(
        results.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
        vec!["Good Curves"],
        "the corrupt row must be silently excluded, not crash the query nor false-match"
    );
}
