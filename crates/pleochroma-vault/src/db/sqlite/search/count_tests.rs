//! Tests of the counting queries of the search module.

use super::{
    super::{Database, tilt_curves::CurveStamp},
    DisplayFilters, percentile_of_sorted,
    predicate::{COUNT_COLUMNS, LIST_COLUMNS, build_count_predicate, build_search_predicate},
    stats::integral_f64_to_i64,
};
use crate::model::{
    entry::FacetingDiagramEntry,
    filter::RangeFilter,
    performance::{PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric},
};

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

fn windowing_at_most(limit: f32) -> RangeFilter {
    RangeFilter {
        performance: vec![PerformanceFilter {
            metric: PerformanceMetric::Windowing,
            bound: PerformanceBound::AtMost(limit),
            tilt_radius_deg: 45.0,
            aggregate: PerformanceAggregate::Worst,
        }],
        ..RangeFilter::default()
    }
}

/// The counting queries select one constant under the shared predicate, not the
/// 15 list columns, and the predicate (the `WHERE` clause and its parameters) is the list
/// query's own, so the counts equal the number of rows the list query returns.
#[test]
fn the_counting_queries_select_one_constant_under_the_same_predicate() {
    let range = RangeFilter::default();
    let filters = DisplayFilters::default();
    let stamp = Some(CurveStamp::Column);
    let (count_sql, count_params) =
        build_count_predicate("alpha", None, None, &range, stamp, filters);
    let (list_sql, list_params) =
        build_search_predicate("alpha", None, None, &range, stamp, filters);
    assert_eq!(COUNT_COLUMNS, "1");
    assert_eq!(count_sql.lines().next(), Some("SELECT 1"), "{count_sql}");
    assert_ne!(list_sql.lines().next(), Some("SELECT 1"));
    assert!(list_sql.contains(LIST_COLUMNS));
    let after_select = |sql: &str, columns: &str| sql.replacen(columns, "", 1);
    assert_eq!(
        after_select(&count_sql, COUNT_COLUMNS),
        after_select(&list_sql, LIST_COLUMNS),
        "only the select list differs"
    );
    assert_eq!(count_params.len(), list_params.len());

    let db = Database::new(Some(":memory:")).expect("db");
    for name in ["alpha one", "alpha two", "beta"] {
        save(&db, name);
    }
    let listed = db
        .search_diagrams("alpha", None, None, &range)
        .unwrap()
        .len();
    assert_eq!(listed, 2);
    assert_eq!(
        db.count_matching_diagrams("alpha", None, None, &range, filters)
            .unwrap(),
        listed
    );
    assert_eq!(
        db.count_matching_diagrams("", None, None, &range, filters)
            .unwrap(),
        3
    );
}

/// The count of designs excluded for missing curves (the second counting query)
/// still counts exactly the designs without curves, now over the one-constant select list.
#[test]
fn the_missing_curve_count_is_exact_over_the_one_constant_select() {
    let db = Database::new(Some(":memory:")).expect("db");
    let with_curves = save(&db, "has curves");
    db.save_tilt_curves(
        with_curves,
        &crate::db::sqlite::tilt_curves::flat_tilt_curves(10.0),
        1,
        "fingerprint",
        crate::model::tilt_curves::TILT_FIGURE_MODEL,
        db.entry_updated_at(with_curves).unwrap(),
    )
    .unwrap();
    save(&db, "none one");
    save(&db, "none two");
    let result = db
        .search_diagrams_with_performance_exclusions("", None, None, &windowing_at_most(20.0))
        .unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.excluded_for_missing_curves, 2);
}

/// A design whose stored tilt-curve bytes are not a record of the current shape
/// (the wrong length) is left out of a performance-filtered search and counted as not matching,
/// as `item_satisfies_performance_filters` documents; it fails neither the search nor the count,
/// and the design with sound curves still matches.
#[test]
fn a_design_with_unreadable_curve_bytes_is_left_out_not_an_error() {
    let db = Database::new(Some(":memory:")).expect("db");
    let sound = save(&db, "sound");
    let damaged = save(&db, "damaged");
    for id in [sound, damaged] {
        db.save_tilt_curves(
            id,
            &crate::db::sqlite::tilt_curves::flat_tilt_curves(10.0),
            1,
            "fingerprint",
            crate::model::tilt_curves::TILT_FIGURE_MODEL,
            db.entry_updated_at(id).unwrap(),
        )
        .unwrap();
    }
    // Writing `curves` clears the stamp; the damaged record is one of the current model.
    db.conn
        .execute_batch(&format!(
            "UPDATE diagram_tilt_curves SET curves = X'00000000' WHERE entry_id = {damaged};
             UPDATE diagram_tilt_curves SET figure_model = {} WHERE entry_id = {damaged};",
            crate::model::tilt_curves::TILT_FIGURE_MODEL
        ))
        .unwrap();
    assert!(
        db.tilt_curves_match(damaged, &windowing_at_most(90.0).performance)
            .is_err(),
        "the damaged bytes are refused by tilt_curves_match"
    );
    let range = windowing_at_most(90.0);
    let found = db.search_diagrams("", None, None, &range).unwrap();
    assert_eq!(
        found.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![sound]
    );
    assert_eq!(
        db.count_matching_diagrams("", None, None, &range, DisplayFilters::default())
            .unwrap(),
        1
    );
}

/// `integral_f64_to_i64` truncates toward zero, saturates at the ends of the
/// `i64` range and reads NaN as `0`, pinned with literal values (not against the `as` cast
/// it stands for).
#[test]
fn integral_f64_to_i64_truncates_saturates_and_reads_nan_as_zero() {
    let cases: [(f64, i64); 24] = [
        (f64::NAN, 0),
        (f64::INFINITY, i64::MAX),
        (f64::NEG_INFINITY, i64::MIN),
        (0.0, 0),
        (-0.0, 0),
        (0.5, 0),
        (-0.5, 0),
        (1.0, 1),
        (-1.0, -1),
        (3.97, 3),
        (-3.97, -3),
        (2_251_799_813_685_248.5, 2_251_799_813_685_248),
        (-2_251_799_813_685_248.5, -2_251_799_813_685_248),
        (4_503_599_627_370_496.0, 4_503_599_627_370_496),
        (4_503_599_627_370_497.0, 4_503_599_627_370_497),
        (9_007_199_254_740_992.0, 9_007_199_254_740_992),
        (4_611_686_018_427_387_904.0, 4_611_686_018_427_387_904),
        (-4_611_686_018_427_387_904.0, -4_611_686_018_427_387_904),
        (9_223_372_036_854_775_808.0, i64::MAX),
        (-9_223_372_036_854_775_808.0, i64::MIN),
        (-9_223_372_036_854_777_856.0, i64::MIN),
        (1e300, i64::MAX),
        (-1e300, i64::MIN),
        (f64::MIN_POSITIVE, 0),
    ];
    for (x, expected) in cases {
        assert_eq!(integral_f64_to_i64(x), expected, "{x:e}");
    }
}

/// The floor of `percentile_of_sorted` is exact at the top of the range (p99
/// of 101 values is the value at 99), clamps to the last value past the end, and still
/// interpolates between the bracketing values.
#[test]
fn the_percentile_floor_is_exact_and_clamps_to_the_last_value() {
    let values: Vec<f64> = (0..=100_u32).map(f64::from).collect();
    assert!((percentile_of_sorted(&values, 99.0) - 99.0).abs() < 1e-9);
    assert!((percentile_of_sorted(&values, 100.0) - 100.0).abs() < 1e-9);
    assert!((percentile_of_sorted(&values, 250.0) - 100.0).abs() < 1e-9);
    assert!((percentile_of_sorted(&values, 12.5) - 12.5).abs() < 1e-9);
    assert!(percentile_of_sorted(&values, f64::NAN).is_nan());
}
