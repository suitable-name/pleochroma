//! Tests for the shared search predicate builders.

use super::*;
use crate::db::sqlite::{Database, tilt_curves::CurveStamp};

fn filters() -> DisplayFilters<'static> {
    DisplayFilters::default()
}

/// The text after the first `FROM`: the part a count and a list query must share.
fn after_select_list(sql: &str) -> &str {
    sql.split_once("FROM").map_or("", |(_, rest)| rest)
}

/// A counting predicate selects one constant, not the 15 list columns,
/// and filters exactly as the list predicate does (same `WHERE` text, same parameters), with
/// and without the performance narrowing and with a text query and range filters.
#[test]
fn the_count_predicate_selects_one_constant_and_filters_like_the_list_predicate() {
    let range = RangeFilter {
        ri_min: Some(1.5),
        facets_max: Some(80),
        ..RangeFilter::default()
    };
    for include_performance in [None, Some(CurveStamp::Column)] {
        for query in ["", "brilliant"] {
            let (count_sql, count_params) = build_count_predicate(
                query,
                Some("round"),
                None,
                &range,
                include_performance,
                filters(),
            );
            let (list_sql, list_params) = build_search_predicate(
                query,
                Some("round"),
                None,
                &range,
                include_performance,
                filters(),
            );
            let select_list = count_sql.split_once("FROM").map(|(head, _)| head.trim());
            assert_eq!(select_list, Some("SELECT 1"), "{count_sql}");
            assert!(!count_sql.contains("de.title,"), "{count_sql}");
            assert_eq!(
                after_select_list(&count_sql),
                after_select_list(&list_sql),
                "performance {include_performance:?}, query {query:?}"
            );
            assert_eq!(count_params.len(), list_params.len());
        }
    }
}

/// Both counting queries of the display module run over the count
/// predicate and answer on a schema without rows (the assembled `COUNT` statements prepare).
#[test]
fn the_counting_queries_run_over_the_count_predicate() {
    let db = Database::new(Some(":memory:")).unwrap();
    let range = RangeFilter::default();
    assert_eq!(
        db.count_matching_diagrams("", None, None, &range, filters())
            .unwrap(),
        0
    );
    let narrowed = RangeFilter {
        ri_min: Some(1.4),
        ..RangeFilter::default()
    };
    assert_eq!(
        db.count_matching_diagrams("x", Some("round"), None, &narrowed, filters())
            .unwrap(),
        0
    );
}
