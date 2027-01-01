//! Search tests over bulk-seeded entries, the local-only filter, damaged rows and the sort.

use super::*;
use rusqlite::functions::FunctionFlags;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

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

/// Replaces `fold` on `db`'s connection with one that counts the calls that fold a title
/// seeded by [`seed_bulk_entries`] (text starting with `D`; the bound `%D%` pattern does not).
/// A text search for `D` matches on the title, so the OR chain stops there and the counter
/// equals the number of row evaluations of the predicate.
fn count_title_folds(db: &Database) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    db.conn
        .create_scalar_function(
            "fold",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            move |ctx| {
                let text = ctx.get_raw(0).as_str_or_null()?;
                if text.is_some_and(|t| t.starts_with('D')) {
                    seen.fetch_add(1, Ordering::Relaxed);
                }
                Ok(text.map(crate::local::search::fold))
            },
        )
        .expect("replace fold with a counting one");
    calls
}

/// The uncapped id walk is one statement, so the predicate is evaluated once per design.
/// The old `LIMIT 1000 OFFSET k` loop re-evaluated the skipped rows of every page again (more
/// than 2,500 evaluations for 2,500 designs) and read each page from its own snapshot.
#[test]
fn the_uncapped_id_walk_evaluates_the_predicate_once_per_design() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 2_500);
    let calls = count_title_folds(&db);

    let ids = db
        .matching_entry_ids(
            "D",
            None,
            None,
            &RangeFilter::default(),
            DisplayFilters::default(),
        )
        .expect("matching ids");
    assert_eq!(ids.len(), 2_500);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        2_500,
        "one row evaluation per design, no page re-reading its skipped rows"
    );
}

/// The exact walk behind a performance-filtered count is one statement too: every design
/// is read once, however many pages of the cap the match set spans.
#[test]
fn the_performance_walk_evaluates_the_predicate_once_per_design() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 1_100);
    for id in 1..=1_100_i64 {
        db.save_tilt_curves(
            id,
            &super::super::performance::flat_tilt_curves(10.0),
            1,
            "test-fingerprint",
            crate::model::tilt_curves::TILT_FIGURE_MODEL,
            db.entry_updated_at(id).expect("stamp"),
        )
        .expect("save curves");
    }
    let filter = RangeFilter {
        performance: vec![crate::model::performance::PerformanceFilter {
            metric: crate::model::performance::PerformanceMetric::Windowing,
            bound: crate::model::performance::PerformanceBound::AtMost(20.0),
            tilt_radius_deg: 45.0,
            aggregate: crate::model::performance::PerformanceAggregate::Worst,
        }],
        ..RangeFilter::default()
    };
    let calls = count_title_folds(&db);

    let total = db
        .count_matching_diagrams("D", None, None, &filter, DisplayFilters::default())
        .expect("count");
    assert_eq!(total, 1_100);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1_100,
        "one row evaluation per design across the page cap"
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

/// Tags every entry that exists now with a new tag `name` and returns its id.
fn tag_every_entry(db: &Database, name: &str) -> i64 {
    db.conn
        .execute("INSERT INTO tags (name) VALUES (?1)", params![name])
        .expect("insert the tag");
    let tag_id = db.conn.last_insert_rowid();
    db.conn
        .execute(
            "INSERT INTO diagram_tag_links (entry_id, tag_id) SELECT id, ?1 FROM diagram_entries",
            params![tag_id],
        )
        .expect("link the tag");
    tag_id
}

/// A walk over one tag is a keyset walk like an untagged one: pages of the cap, ids ascending, a
/// page shorter than the cap only at the very end, so the walk never stops with tagged designs
/// left.
#[test]
fn a_tagged_keyset_walk_returns_every_tagged_design_across_the_page_cap() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 2_500);
    let tag_id = tag_every_entry(&db, "Walk");
    let range = RangeFilter::default();

    let mut seen: Vec<i64> = Vec::new();
    let mut page_lengths = Vec::new();
    let mut after_id = None;
    loop {
        let page = db
            .search_diagrams_keyset(
                "",
                None,
                None,
                &range,
                KeysetPage {
                    after_id,
                    limit: SEARCH_RESULT_CAP,
                    tag_filter: Some(tag_id),
                },
            )
            .expect("a tagged page");
        page_lengths.push(page.len());
        seen.extend(page.iter().map(|item| item.id));
        if page.len() < 1_000 {
            break;
        }
        after_id = page.last().map(|item| item.id);
    }
    assert_eq!(page_lengths, [1_000, 1_000, 500]);
    assert_eq!(seen, (1..=2_500).collect::<Vec<i64>>());
}

/// A tagged page is one statement that fails on a damaged row, like the untagged page: a row
/// dropped from it would shorten the page and a mirror would take that for the end of the walk.
#[test]
fn a_damaged_tagged_row_fails_the_keyset_page_instead_of_shortening_it() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 3);
    db.conn
        .execute(
            "INSERT INTO diagram_entries (title, url, design_id, source_id, created_at, updated_at)
             VALUES (x'C328', 'local://damaged.asc', '', 'local-import', 9, 9)",
            [],
        )
        .expect("insert a row whose title is a BLOB");
    let tag_id = tag_every_entry(&db, "Damaged");
    let range = RangeFilter::default();
    let page = |tag_filter| KeysetPage {
        after_id: None,
        limit: SEARCH_RESULT_CAP,
        tag_filter,
    };

    assert!(
        db.search_diagrams_keyset("", None, None, &range, page(Some(tag_id)))
            .is_err(),
        "the tagged page must not silently drop the damaged row"
    );
    // The same walk above the damaged row's id is whole again.
    let above = db
        .search_diagrams_keyset(
            "",
            None,
            None,
            &range,
            KeysetPage {
                after_id: Some(4),
                ..page(Some(tag_id))
            },
        )
        .expect("a page past the damaged row");
    assert!(above.is_empty());
}

/// The untagged page is the tagged page without a tag: `search_diagrams_page` answers what
/// `search_diagrams_keyset` does for the same arguments.
#[test]
fn the_plain_keyset_page_is_the_tagged_page_without_a_tag() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 7);
    let range = RangeFilter::default();
    let plain = db
        .search_diagrams_page("", None, None, &range, Some(2), 3)
        .expect("plain page");
    let keyset = db
        .search_diagrams_keyset(
            "",
            None,
            None,
            &range,
            KeysetPage {
                after_id: Some(2),
                limit: 3,
                tag_filter: None,
            },
        )
        .expect("keyset page");
    let ids = |items: &[crate::model::entry::DiagramListItem]| -> Vec<i64> {
        items.iter().map(|item| item.id).collect()
    };
    assert_eq!(ids(&plain), ids(&keyset));
    assert_eq!(ids(&plain), [3, 4, 5]);
}

/// A list row carries the revision stamp and the concave tier count of the SAME
/// statement, equal to what the per-entry reads answer, with no row left to a second query. A
/// design without a detail row counts as planar.
#[test]
fn a_list_row_carries_its_stamp_and_concave_tiers() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_bulk_entries(&db, 2);
    let concave_id = db
        .save_design(
            &FacetingDiagramEntry {
                title: "Concave".to_string(),
                url: "local://concave.asc".to_string(),
                design_id: String::new(),
            },
            &FacetingDiagramDetail::default(),
            "local-import",
        )
        .expect("save design");
    db.conn
        .execute(
            "UPDATE diagram_details SET concave_tiers = 2 WHERE entry_id = ?1",
            params![concave_id],
        )
        .expect("mark two concave tiers");

    let items = db
        .search_diagrams_page("", None, None, &RangeFilter::default(), None, 10)
        .expect("page");
    assert_eq!(items.len(), 3);
    for item in &items {
        assert_eq!(
            item.updated_at,
            db.entry_updated_at(item.id).expect("stamp"),
            "the row's stamp is the stored one"
        );
        assert_eq!(
            item.concave_tiers,
            db.entry_concave_tiers(item.id).expect("tiers"),
            "the row's concave count is the stored one"
        );
    }
    let concave = items.iter().find(|item| item.id == concave_id).unwrap();
    assert_eq!(concave.concave_tiers, 2);
    let planar = items.iter().find(|item| item.id != concave_id).unwrap();
    assert_eq!(planar.concave_tiers, 0, "no detail row reads as planar");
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
