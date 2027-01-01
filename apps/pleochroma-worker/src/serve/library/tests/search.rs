//! Tests for `Search`/`SearchPage` and the pure [`sort_order_from_wire`] mapping: the
//! multi-row search/paging side of the library protocol, as opposed to `tests::design`'s
//! single-record lookup tests.

use super::fixtures::populated_temp_db;
use crate::serve::library::{
    handle_request,
    handlers::{PageWindow, search_page, sort_order_from_wire},
};
use pleochroma_net::library::{
    LibraryRequest, LibraryResponse, PerformanceAggregateWire, PerformanceBoundWire,
    PerformanceFilterWire, PerformanceMetricWire, RangeFilterWire, SortOrderWire,
};
use pleochroma_vault::{
    db::sqlite::{Database, SortOrder},
    model::entry::FacetingDiagramEntry,
};

mod match_count;

#[test]
fn search_returns_the_seeded_design_with_a_version_hash() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(
        &LibraryRequest::Search {
            query: "Round".to_string(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        &db,
    );
    let LibraryResponse::SearchResults {
        items,
        excluded_for_missing_curves,
        matched_count,
    } = response
    else {
        panic!("expected SearchResults, got {response:?}");
    };
    assert_eq!(matched_count, 1);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "Round Brilliant");
    assert_ne!(items[0].version, [0u8; 32]);
    assert!(!items[0].ignored);
    assert_eq!(
        excluded_for_missing_curves, 0,
        "no performance filter was active, so nothing can have been excluded for lacking curves"
    );

    drop(db);
    std::fs::remove_file(&path).ok();
}

#[test]
fn two_designs_with_different_fields_get_different_version_hashes() {
    let path = populated_temp_db();
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    db.save_diagram_entry(
        &FacetingDiagramEntry {
            title: "Emerald Cut".to_string(),
            url: "https://example.test/diagram/2".to_string(),
            design_id: "EC-1".to_string(),
        },
        "facetdiagrams.org",
    )
    .unwrap();
    drop(db);

    let ro = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        &ro,
    );
    let LibraryResponse::SearchResults { items, .. } = response else {
        panic!("expected SearchResults, got {response:?}");
    };
    assert_eq!(items.len(), 2);
    assert_ne!(items[0].version, items[1].version);

    drop(ro);
    std::fs::remove_file(&path).ok();
}

#[test]
fn search_page_returns_no_next_cursor_when_the_page_is_not_full() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(
        &LibraryRequest::SearchPage {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            cursor: None,
            tag_filter: None,
        },
        &db,
    );
    let LibraryResponse::SearchResultsPage {
        results,
        next_cursor,
        excluded_for_missing_curves,
    } = response
    else {
        panic!("expected SearchResultsPage, got {response:?}");
    };
    assert_eq!(results.len(), 1);
    assert_eq!(
        next_cursor, None,
        "one row is far short of a full page -- there is nothing more to fetch"
    );
    assert_eq!(
        excluded_for_missing_curves, 0,
        "no performance filter was active on this request"
    );

    drop(db);
    std::fs::remove_file(&path).ok();
}

#[test]
fn search_page_cursor_excludes_rows_already_returned_by_an_earlier_page() {
    let path = populated_temp_db();
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    let second_entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Emerald Cut".to_string(),
                url: "https://example.test/diagram/2".to_string(),
                design_id: "EC-1".to_string(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    drop(db);

    let ro = Database::open_read_only(path.to_str().unwrap()).unwrap();

    // First page with no cursor sees both designs.
    let first = handle_request(
        &LibraryRequest::SearchPage {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            cursor: None,
            tag_filter: None,
        },
        &ro,
    );
    let LibraryResponse::SearchResultsPage {
        results: first_results,
        ..
    } = first
    else {
        panic!("expected SearchResultsPage, got {first:?}");
    };
    assert_eq!(first_results.len(), 2);
    let first_id = first_results[0].entry_id;

    // Re-requesting with that row's id as cursor must see only what came after it.
    let second = handle_request(
        &LibraryRequest::SearchPage {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            cursor: Some(first_id),
            tag_filter: None,
        },
        &ro,
    );
    let LibraryResponse::SearchResultsPage {
        results: second_results,
        next_cursor,
        ..
    } = second
    else {
        panic!("expected SearchResultsPage, got {second:?}");
    };
    assert_eq!(second_results.len(), 1);
    assert_eq!(second_results[0].entry_id, second_entry_id);
    assert_eq!(next_cursor, None);

    drop(ro);
    std::fs::remove_file(&path).ok();
}

#[test]
fn search_with_an_out_of_range_tilt_radius_is_rejected_without_touching_the_database() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire {
                performance: vec![PerformanceFilterWire {
                    metric: PerformanceMetricWire::Windowing,
                    bound: PerformanceBoundWire::AtMost(20.0),
                    tilt_radius_deg: 91.0, // out of range
                    aggregate: PerformanceAggregateWire::Worst,
                }],
                ..RangeFilterWire::default()
            },
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        &db,
    );
    let LibraryResponse::Error(err) = response else {
        panic!("expected Error, got {response:?}");
    };
    assert_eq!(
        err.code,
        crate::serve::library::LIBRARY_VALIDATION_ERROR_CODE
    );

    drop(db);
    std::fs::remove_file(&path).ok();
}

#[test]
fn search_with_a_valid_performance_filter_reaches_the_database() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    // A valid-but-unsatisfiable filter must reach the database, not be rejected.
    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire {
                performance: vec![PerformanceFilterWire {
                    metric: PerformanceMetricWire::Brilliance,
                    bound: PerformanceBoundWire::AtLeast(0.0),
                    tilt_radius_deg: 45.0,
                    aggregate: PerformanceAggregateWire::Worst,
                }],
                ..RangeFilterWire::default()
            },
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        &db,
    );
    let LibraryResponse::SearchResults {
        items,
        excluded_for_missing_curves,
        matched_count,
    } = response
    else {
        panic!("expected SearchResults, got {response:?}");
    };
    assert_eq!(matched_count, 0);
    assert!(
        items.is_empty(),
        "the seeded design has no tilt curves, so it can never satisfy an active \
         performance filter"
    );
    // The design matched the otherwise-unfiltered search but was excluded for
    // lacking tilt curves; a remote caller must be told so, not just see "no match".
    assert_eq!(
        excluded_for_missing_curves, 1,
        "the seeded design was excluded specifically for lacking tilt curves"
    );

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// A design marked ignored locally must come back from a `Search` reply with
/// `DesignSummary::ignored == true`.
#[test]
fn search_reports_an_ignored_design_as_ignored_when_include_ignored_is_set() {
    let path = populated_temp_db();
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    db.set_diagram_ignored(1, true).unwrap();
    drop(db);

    let ro = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire {
                include_ignored: true,
                ..RangeFilterWire::default()
            },
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        &ro,
    );
    let LibraryResponse::SearchResults { items, .. } = response else {
        panic!("expected SearchResults, got {response:?}");
    };
    assert_eq!(items.len(), 1);
    assert!(items[0].ignored, "the design was just marked ignored");

    drop(ro);
    std::fs::remove_file(&path).ok();
}

/// A request over a text limit is refused with the validation code before any database
/// work (a limit other than the tilt radius).
#[test]
fn a_search_text_over_the_request_limit_is_refused_with_the_validation_code() {
    let db = Database::new(Some(":memory:")).unwrap();
    let response = handle_request(
        &LibraryRequest::Search {
            query: "q".repeat(pleochroma_net::library::MAX_REQUEST_TEXT_BYTES + 1),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::Title,
            tag_filter: None,
        },
        &db,
    );
    let LibraryResponse::Error(error) = response else {
        panic!("expected Error, got {response:?}");
    };
    assert_eq!(
        error.code,
        crate::serve::library::LIBRARY_VALIDATION_ERROR_CODE
    );
    assert!(error.message.contains("query"), "{}", error.message);
}

/// `RecentlyEdited` end to end. The design edited last comes first, and the
/// row's `design_version` is the token `FetchDesign` carries, taken from the same row.
#[test]
fn recently_edited_order_puts_the_last_edited_design_first_with_its_token() {
    let db = Database::new(Some(":memory:")).unwrap();
    let mut ids = Vec::new();
    for title in ["Alpha", "Beta", "Gamma"] {
        ids.push(
            db.save_diagram_entry(
                &FacetingDiagramEntry {
                    title: title.to_string(),
                    url: format!("https://example.test/diagram/{title}"),
                    design_id: String::new(),
                },
                "facetdiagrams.org",
            )
            .unwrap(),
        );
    }
    // The first design is edited last: its stamp moves strictly above the other two.
    db.rename_diagram_entry(ids[0], "Alpha edited").unwrap();

    let LibraryResponse::SearchResults { items, .. } = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::RecentlyEdited,
            tag_filter: None,
        },
        &db,
    ) else {
        panic!("expected SearchResults");
    };
    assert_eq!(items[0].entry_id, ids[0]);
    assert_eq!(items[0].title, "Alpha edited");

    let LibraryResponse::Design(record) =
        handle_request(&LibraryRequest::FetchDesign { entry_id: ids[0] }, &db)
    else {
        panic!("expected Design");
    };
    assert_eq!(items[0].design_version, record.version);
    assert_ne!(items[0].design_version, [0u8; 32]);
    assert_ne!(items[0].design_version, items[1].design_version);
}

/// A `Search` with `order: Title` must return results sorted by title, not in the
/// catalogue's insertion order. `populated_temp_db` seeds "Round Brilliant" first, so the two
/// extra titles are inserted out of alphabetical order to make the sort observable.
#[test]
fn search_with_title_order_returns_titles_sorted() {
    let path = populated_temp_db();
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    for (title, design_id) in [("Zircon Cut", "ZC-1"), ("Asscher Cut", "AC-1")] {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("https://example.test/diagram/{design_id}"),
                design_id: design_id.to_string(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    }
    drop(db);

    let ro = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::Title,
            tag_filter: None,
        },
        &ro,
    );
    let LibraryResponse::SearchResults { items, .. } = response else {
        panic!("expected SearchResults, got {response:?}");
    };
    let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Asscher Cut", "Round Brilliant", "Zircon Cut"],
        "results must come back alphabetically by title, not insertion order"
    );

    drop(ro);
    std::fs::remove_file(&path).ok();
}

/// A `Search` whose `tag_filter` names a tag one seeded design carries
/// (and the other does not) must restrict the results to that design only.
#[test]
fn search_with_tag_filter_restricts_to_designs_carrying_that_tag() {
    let path = populated_temp_db();
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    let tagged_entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Emerald Cut".to_string(),
                url: "https://example.test/diagram/2".to_string(),
                design_id: "EC-1".to_string(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    db.add_tag_to_entry(tagged_entry_id, "Favorites").unwrap();
    drop(db);

    let ro = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::default(),
            tag_filter: Some("Favorites".to_string()),
        },
        &ro,
    );
    let LibraryResponse::SearchResults { items, .. } = response else {
        panic!("expected SearchResults, got {response:?}");
    };
    assert_eq!(
        items.len(),
        1,
        "only the tagged design should match, not the seeded untagged one too"
    );
    assert_eq!(items[0].entry_id, tagged_entry_id);
    assert_eq!(items[0].title, "Emerald Cut");

    drop(ro);
    std::fs::remove_file(&path).ok();
}

/// A `SearchPage` with a `tag_filter` walks only the designs carrying that tag: the untagged
/// seeded design is not in any page, and a cursor above the tagged design ends the walk.
#[test]
fn search_page_with_tag_filter_walks_only_the_tagged_designs() {
    let path = populated_temp_db();
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    let tagged_entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Emerald Cut".to_string(),
                url: "https://example.test/diagram/2".to_string(),
                design_id: "EC-1".to_string(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    db.add_tag_to_entry(tagged_entry_id, "Favorites").unwrap();
    drop(db);

    let ro = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let page = |cursor: Option<i64>| {
        handle_request(
            &LibraryRequest::SearchPage {
                query: String::new(),
                shape_filter: "All".to_string(),
                gear_filter: "All".to_string(),
                range: RangeFilterWire::default(),
                cursor,
                tag_filter: Some("Favorites".to_string()),
            },
            &ro,
        )
    };
    let LibraryResponse::SearchResultsPage {
        results,
        next_cursor,
        ..
    } = page(None)
    else {
        panic!("expected SearchResultsPage");
    };
    assert_eq!(results.len(), 1, "only the tagged design is in the walk");
    assert_eq!(results[0].entry_id, tagged_entry_id);
    assert_eq!(next_cursor, None);

    let LibraryResponse::SearchResultsPage { results, .. } = page(Some(tagged_entry_id)) else {
        panic!("expected SearchResultsPage");
    };
    assert!(results.is_empty(), "nothing tagged lies above the cursor");

    drop(ro);
    std::fs::remove_file(&path).ok();
}

/// A page of `limit` tagged designs from `cursor`, through the handler the dispatcher calls with
/// the page cap (a small `limit` stands in for the 1000 of production, so a walk needs a few rows,
/// not a thousand).
pub(super) fn tagged_page(
    db: &Database,
    tag: &str,
    cursor: Option<i64>,
    limit: i64,
) -> (Vec<i64>, Option<i64>) {
    let response = search_page(
        db,
        "",
        "All",
        "All",
        &RangeFilterWire::default(),
        PageWindow { cursor, limit },
        Some(tag),
    );
    let LibraryResponse::SearchResultsPage {
        results,
        next_cursor,
        ..
    } = response
    else {
        panic!("expected SearchResultsPage, got {response:?}");
    };
    (
        results.iter().map(|summary| summary.entry_id).collect(),
        next_cursor,
    )
}

/// `count` tagged designs with an untagged one after every second of them, in id order.
pub(super) fn tagged_walk_db(tag: &str, count: i64) -> (Database, Vec<i64>) {
    let db = Database::new(Some(":memory:")).unwrap();
    let mut tagged = Vec::new();
    for n in 0..count {
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: format!("Tagged {n}"),
                    url: format!("https://example.test/tagged/{n}"),
                    design_id: format!("T-{n}"),
                },
                "facetdiagrams.org",
            )
            .unwrap();
        db.add_tag_to_entry(entry_id, tag).unwrap();
        tagged.push(entry_id);
        if n % 2 == 0 {
            db.save_diagram_entry(
                &FacetingDiagramEntry {
                    title: format!("Plain {n}"),
                    url: format!("https://example.test/plain/{n}"),
                    design_id: format!("P-{n}"),
                },
                "facetdiagrams.org",
            )
            .unwrap();
        }
    }
    (db, tagged)
}

/// A tagged `SearchPage` walk is the same keyset walk as an untagged one: a full page
/// hands out its last id as the cursor, the next page continues above it, and the walk ends with
/// the first page that is not full. Untagged designs between the tagged ones are never in a page.
#[test]
fn a_tagged_search_page_walk_returns_every_tagged_design_across_pages() {
    let (db, tagged) = tagged_walk_db("Walk", 7);

    let mut seen = Vec::new();
    let mut cursors = Vec::new();
    let mut cursor = None;
    loop {
        let (ids, next_cursor) = tagged_page(&db, "Walk", cursor, 3);
        seen.extend(ids);
        cursors.push(next_cursor);
        match next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(
        cursors,
        [Some(tagged[2]), Some(tagged[5]), None],
        "pages of 3, 3, then 1"
    );
    assert_eq!(seen, tagged, "every tagged design, once, in id order");
}

/// A full page carries the last row's id as `next_cursor`, whether or not anything follows: a
/// walk over an exact multiple of the page size ends with one empty page (documented on
/// `search_page`; cheaper than a COUNT query).
#[test]
fn a_full_page_hands_out_its_last_id_and_an_exact_multiple_ends_with_an_empty_page() {
    let (db, tagged) = tagged_walk_db("Exact", 4);

    let (first, first_cursor) = tagged_page(&db, "Exact", None, 4);
    assert_eq!(first, tagged);
    assert_eq!(
        first_cursor,
        Some(tagged[3]),
        "a full page names its last row"
    );

    let (rest, rest_cursor) = tagged_page(&db, "Exact", first_cursor, 4);
    assert_eq!(rest, Vec::<i64>::new());
    assert_eq!(rest_cursor, None, "the empty page ends the walk");

    let (short, short_cursor) = tagged_page(&db, "Exact", None, 5);
    assert_eq!(short, tagged);
    assert_eq!(short_cursor, None, "a page under its limit is the last one");
}

/// A `tag_filter` naming a tag this worker's catalogue has never seen
/// must resolve to no restriction (every design matches), the same tolerance
/// `apps/pleochroma-cut`'s own tag-chip lookup has for an unknown tag -- not an
/// error, and not "match nothing".
#[test]
fn search_with_an_unknown_tag_name_applies_no_restriction() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();

    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::default(),
            tag_filter: Some("Nonexistent Tag".to_string()),
        },
        &db,
    );
    let LibraryResponse::SearchResults { items, .. } = response else {
        panic!("expected SearchResults, got {response:?}");
    };
    assert_eq!(
        items.len(),
        1,
        "an unknown tag name must not exclude the seeded design"
    );

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// The titles a `Search` of every design returns in `order`.
fn titles_in_order(db: &Database, order: SortOrderWire) -> Vec<String> {
    let response = handle_request(
        &LibraryRequest::Search {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order,
            tag_filter: None,
        },
        db,
    );
    let LibraryResponse::SearchResults { items, .. } = response else {
        panic!("expected SearchResults, got {response:?}");
    };
    items.into_iter().map(|item| item.title).collect()
}

/// `Newest` orders by when a design was added, newest first, through the real query: the design
/// saved last leads, which the alphabetical `Title` order (the same designs) does not give.
#[test]
fn search_in_newest_order_lists_the_last_saved_design_first() {
    let db = Database::new(Some(":memory:")).unwrap();
    for title in ["Alpha", "Zircon"] {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("https://example.test/diagram/{title}"),
                design_id: String::new(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    }

    assert_eq!(
        titles_in_order(&db, SortOrderWire::Newest),
        ["Zircon", "Alpha"]
    );
    assert_eq!(
        titles_in_order(&db, SortOrderWire::Title),
        ["Alpha", "Zircon"],
        "the two orders differ on these designs, so `Newest` is not a title sort"
    );
}

/// [`sort_order_from_wire`] maps all four [`SortOrderWire`] variants to the matching
/// [`SortOrder`]. A pure function, so unlike the sibling `search_with_*`
/// tests above (which additionally prove `Title` drives a real sorted query) this
/// needs no database fixture -- it just pins the mapping itself, including the two
/// variants (`Newest`, `RecentlyEdited`) no integration test above exercises.
#[test]
fn sort_order_from_wire_maps_every_variant() {
    assert_eq!(
        sort_order_from_wire(SortOrderWire::CatalogueOrder),
        SortOrder::CatalogueOrder
    );
    assert_eq!(sort_order_from_wire(SortOrderWire::Title), SortOrder::Title);
    assert_eq!(
        sort_order_from_wire(SortOrderWire::Newest),
        SortOrder::Newest
    );
    assert_eq!(
        sort_order_from_wire(SortOrderWire::RecentlyEdited),
        SortOrder::RecentlyEdited
    );
}
