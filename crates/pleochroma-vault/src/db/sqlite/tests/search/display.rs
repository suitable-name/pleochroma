//! Search tests of the combined display query, the search indexes and the concave filter.

use super::{super::performance::flat_tilt_curves, *};

/// [`Database::search_diagrams_display_with_count`] must agree, item-for-item and
/// count-for-count, with calling [`Database::search_diagrams_display`] and
/// [`Database::count_matching_diagrams`] separately. The check uses an active performance
/// filter, the case the combined method exists to serve in a single pass.
#[test]
fn search_diagrams_display_with_count_agrees_with_the_two_separate_calls() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");

    // Five designs: three pass a `Windowing <= 20` filter, two don't; one has no
    // curves at all and can never pass.
    for (i, windowing) in [10.0, 15.0, 18.0, 55.0, 90.0].iter().enumerate() {
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: format!("Design {i}"),
                    url: format!("local://design-{i}.asc"),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        db.save_tilt_curves(
            entry_id,
            &flat_tilt_curves(*windowing),
            1,
            "test-fingerprint",
            db.entry_updated_at(entry_id).unwrap(),
        )
        .unwrap();
    }
    db.save_diagram_entry(
        &FacetingDiagramEntry {
            title: "No Curves".to_string(),
            url: "local://no-curves.asc".to_string(),
            design_id: String::new(),
        },
        "local-import",
    )
    .unwrap();

    let filter = RangeFilter {
        performance: vec![crate::model::performance::PerformanceFilter {
            metric: crate::model::performance::PerformanceMetric::Windowing,
            bound: crate::model::performance::PerformanceBound::AtMost(20.0),
            tilt_radius_deg: 45.0,
            aggregate: crate::model::performance::PerformanceAggregate::Worst,
        }],
        ..Default::default()
    };

    let separate_display = db
        .search_diagrams_display("", None, None, &filter, DisplayFilters::default())
        .unwrap();
    let separate_count = db
        .count_matching_diagrams("", None, None, &filter, DisplayFilters::default())
        .unwrap();

    let (combined_display, combined_count) = db
        .search_diagrams_display_with_count("", None, None, &filter, DisplayFilters::default())
        .unwrap();

    assert_eq!(
        separate_count, 3,
        "exactly the three windowing<=20 designs match"
    );
    assert_eq!(combined_count, separate_count);
    assert_eq!(
        combined_display
            .items
            .iter()
            .map(|i| i.id)
            .collect::<Vec<_>>(),
        separate_display
            .items
            .iter()
            .map(|i| i.id)
            .collect::<Vec<_>>(),
    );
    assert_eq!(
        combined_display.excluded_for_missing_curves,
        separate_display.excluded_for_missing_curves
    );
}

/// The search predicate's supporting indexes must exist on a fresh database, and the query
/// planner must use the `angle_settings` one. Without it the notes `EXISTS` subquery scans
/// a table with one row per tier. See `migrations::SEARCH_INDEXES_SQL`'s doc comment for the
/// measurements.
#[test]
fn search_indexes_exist_and_the_planner_uses_them() {
    let path = temp_db_path("search_indexes");
    let db = Database::new(Some(path.to_str().unwrap())).expect("fresh database opens");

    for index in [
        "idx_angle_settings_detail_id",
        "idx_angle_settings_detail_notes",
        "idx_diagram_tag_links_tag_id",
    ] {
        let found: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                [index],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(found, 1, "{index} must exist on a fresh database");
    }

    // An index the planner never uses does nothing. `SEARCH ... USING INDEX` is the plan
    // line an index lookup produces, where a full scan shows `SCAN a`.
    let plan: Vec<String> = db
        .conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT 1 FROM angle_settings a WHERE a.detail_id = 1 AND a.notes LIKE '%x%'",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        plan.iter()
            .any(|line| line.contains("idx_angle_settings_detail_id")),
        "the planner must use the detail_id index, got {plan:?}"
    );

    // Reopening runs the migration a second time: `CREATE INDEX IF NOT EXISTS` must be
    // a no-op, not an error.
    drop(db);
    let db2 = Database::new(Some(path.to_str().unwrap())).expect("second open is idempotent");
    drop(db2);
}

/// `has_concave` keys off `diagram_details.concave_tiers`: `Some(true)` keeps only
/// designs with at least one concave tier, `Some(false)` only planar ones, `None`
/// both. The tier's tool columns also round-trip through the angle table.
#[test]
fn has_concave_filter_matches_only_designs_with_concave_tiers() {
    let path = temp_db_path("search_has_concave");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let mut ids = Vec::new();
    for (title, concave_tiers, concave_facets) in [("Planar", 0, 0), ("Scooped", 2, 12)] {
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: title.to_string(),
                    url: format!("https://example.test/{title}"),
                    design_id: String::new(),
                },
                LEGACY_SOURCE_ID,
            )
            .expect("save entry");
        let concave = concave_tiers > 0;
        db.save_diagram_detail(
            &FacetingDiagramDetail {
                concave_tiers,
                concave_facets,
                angle_settings_table: vec![crate::model::angle::AngleSetting {
                    facet: "C1".to_string(),
                    tool: concave.then(|| "Ball 6mm".to_string()),
                    tool_line: concave.then(|| "depth 0.40".to_string()),
                    ..Default::default()
                }],
                ..Default::default()
            },
            entry_id,
        )
        .expect("save detail");
        ids.push(entry_id);
    }

    let titles = |has_concave: Option<bool>| -> Vec<String> {
        let range = RangeFilter {
            has_concave,
            ..Default::default()
        };
        let mut titles: Vec<String> = db
            .search_diagrams("", None, None, &range)
            .expect("search must succeed")
            .into_iter()
            .map(|r| r.title)
            .collect();
        titles.sort();
        titles
    };
    assert_eq!(titles(Some(true)), vec!["Scooped"]);
    assert_eq!(titles(Some(false)), vec!["Planar"]);
    assert_eq!(titles(None), vec!["Planar", "Scooped"]);

    let record = db
        .get_diagram_full(ids[1])
        .expect("read back")
        .expect("record exists");
    assert_eq!(
        record.angle_settings[0].tool.as_deref(),
        Some("Ball 6mm"),
        "the tool column must round-trip"
    );
    assert_eq!(
        record.angle_settings[0].tool_line.as_deref(),
        Some("depth 0.40")
    );

    let _ = std::fs::remove_file(&path);
}
