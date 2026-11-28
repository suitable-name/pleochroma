//! Search tests over bulk-seeded entries, the local-only filter, damaged rows and the sort.

use super::*;

/// Inserts `count` bare entries titled `D1`..`D<count>` with `local://d<i>.asc` urls, in
/// id order, without a detail row.
fn seed_bulk_entries(db: &Database, count: i64) {
    db.conn
        .execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO diagram_entries (title, url, design_id, source_id, created_at, updated_at)
             SELECT 'D' || i, 'local://d' || i || '.asc', '', 'local-import', i, i FROM n",
            params![count],
        )
        .expect("seed bulk entries");
}

/// The "show these N" filter is one JSON parameter, not one SQL variable per id, so a set
/// larger than SQLite's 32,766-variable limit (a first import of a big folder) still
/// searches, counts and lists.
#[test]
fn an_id_filter_larger_than_the_sql_variable_limit_still_searches() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 40);
    let range = RangeFilter::default();

    let all_ids: Vec<i64> = (1..=40_000).collect();
    let filters = DisplayFilters {
        id_filter: Some(&all_ids),
        ..DisplayFilters::default()
    };
    assert_eq!(
        db.count_matching_diagrams("", None, None, &range, filters)
            .expect("count with a 40,000-id filter"),
        40
    );
    assert_eq!(
        db.matching_entry_ids("", None, None, &range, filters)
            .expect("ids with a 40,000-id filter")
            .len(),
        40
    );
    assert_eq!(
        db.search_diagrams_display("", None, None, &range, filters)
            .expect("display with a 40,000-id filter")
            .items
            .len(),
        40
    );

    let few = [3_i64, 5, 99_999];
    let filters = DisplayFilters {
        id_filter: Some(&few),
        ..DisplayFilters::default()
    };
    assert_eq!(
        db.matching_entry_ids("", None, None, &range, filters)
            .expect("ids with a three-id filter"),
        vec![3, 5]
    );
}

/// The uncapped walks stream one statement, so a match set larger than the page cap comes
/// back whole, in order, with no row repeated or missing at a page boundary.
#[test]
fn the_uncapped_walks_return_every_match_across_the_page_cap() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 2_500);
    let range = RangeFilter::default();

    let ids = db
        .matching_entry_ids("", None, None, &range, DisplayFilters::default())
        .expect("matching ids");
    assert_eq!(ids, (1..=2_500).collect::<Vec<i64>>());

    let (display, total) = db
        .search_diagrams_display_with_count("", None, None, &range, DisplayFilters::default())
        .expect("display with count");
    assert_eq!(display.items.len(), 1_000);
    assert_eq!(total, 2_500);
    assert_eq!(
        db.count_matching_diagrams("", None, None, &range, DisplayFilters::default())
            .expect("count"),
        2_500
    );
}

/// "My designs" keeps the `local://` urls and drops the scraped ones.
#[test]
fn local_only_keeps_the_local_urls_and_drops_scraped_ones() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 2);
    db.save_diagram_entry(
        &FacetingDiagramEntry {
            title: "Scraped".to_string(),
            url: "https://example.test/scraped".to_string(),
            design_id: String::new(),
        },
        LEGACY_SOURCE_ID,
    )
    .expect("save scraped entry");

    let filters = DisplayFilters {
        local_only: true,
        ..DisplayFilters::default()
    };
    let items = db
        .search_diagrams_display("", None, None, &RangeFilter::default(), filters)
        .expect("display")
        .items;
    assert_eq!(
        items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
        vec!["D1", "D2"]
    );
}

/// A row that fails to decode is left out of the display page and the walks that decode
/// rows, with the rest still returned; the id-only walk does not decode it at all. The
/// keyset page a mirror walks stays strict, because a short page would end that walk.
#[test]
fn a_damaged_row_is_skipped_by_the_display_search_and_fails_the_keyset_page() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 3);
    db.conn
        .execute(
            "INSERT INTO diagram_entries (title, url, design_id, source_id, created_at, updated_at)
             VALUES (x'C328', 'local://damaged.asc', '', 'local-import', 9, 9)",
            [],
        )
        .expect("insert a row whose title is a BLOB");
    let range = RangeFilter::default();

    let shown = db
        .search_diagrams_display("", None, None, &range, DisplayFilters::default())
        .expect("display search must survive a damaged row")
        .items;
    assert_eq!(shown.len(), 3);
    assert_eq!(
        db.matching_entry_ids("", None, None, &range, DisplayFilters::default())
            .expect("ids")
            .len(),
        4
    );
    assert!(
        db.search_diagrams("", None, None, &range).is_err(),
        "the keyset page must not silently drop a row"
    );
}

/// The title sort ignores case and the accents of Latin letters, as the search's own
/// folding does: "Émeraude" sorts as "Emeraude", not after "Zircon".
#[test]
fn the_title_sort_places_accented_titles_by_their_base_letter() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    for title in ["Zircon", "Émeraude", "diamond", "Fancy"] {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("local://{title}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("save entry");
    }
    let filters = DisplayFilters {
        order: SortOrder::Title,
        ..DisplayFilters::default()
    };
    let titles: Vec<String> = db
        .search_diagrams_display("", None, None, &RangeFilter::default(), filters)
        .expect("display")
        .items
        .into_iter()
        .map(|i| i.title)
        .collect();
    assert_eq!(titles, ["diamond", "Émeraude", "Fancy", "Zircon"]);
}

/// A front end's empty text and its literal "All" mean "no filter"; any other text restricts.
#[test]
fn filter_text_maps_the_front_end_conventions_to_no_filter() {
    assert_eq!(filter_text(""), None);
    assert_eq!(filter_text("All"), None);
    assert_eq!(filter_text("Round"), Some("Round"));
    assert_eq!(filter_text("all"), Some("all"));
}

/// Inside the vault `None` is the only "no filter", so a shape that is itself named "All"
/// is filtered by `Some("All")` like any other shape.
#[test]
fn a_shape_named_all_is_filtered_by_some_all_and_none_means_no_filter() {
    let db = seeded_db(&[
        ("Named All", "All", "1.54", "1.0", "1", "10"),
        ("Plain Round", "Round", "1.54", "1.0", "1", "10"),
    ]);
    let titles = |shape: Option<&str>| -> Vec<String> {
        db.search_diagrams("", shape, None, &RangeFilter::default())
            .expect("search")
            .into_iter()
            .map(|item| item.title)
            .collect()
    };
    assert_eq!(titles(Some("All")), ["Named All"]);
    assert_eq!(titles(Some("Round")), ["Plain Round"]);
    assert_eq!(titles(None), ["Named All", "Plain Round"]);
}
