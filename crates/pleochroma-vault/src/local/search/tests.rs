//! Tests of the in-memory search engine ([`super`]). The comparison with the SQLite search is in
//! [`super::parity_tests`].

use super::*;
use crate::model::performance::{
    PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric,
};

fn record(id: i64, title: &str) -> SearchRecord {
    SearchRecord {
        id,
        title: title.to_owned(),
        url: format!("https://example.test/{id}"),
        ..SearchRecord::default()
    }
}

fn ids(outcome: &SearchOutcome<'_>) -> Vec<i64> {
    outcome.items.iter().map(|r| r.id).collect()
}

fn run(records: &[SearchRecord], query: &str) -> Vec<i64> {
    ids(&search(
        records,
        query,
        "All",
        "All",
        &RangeFilter::default(),
        SearchOptions::default(),
    ))
}

fn with_range(records: &[SearchRecord], range: &RangeFilter) -> Vec<i64> {
    ids(&search(
        records,
        "",
        "All",
        "All",
        range,
        SearchOptions::default(),
    ))
}

#[test]
fn fold_lowercases_unicode_and_maps_curly_punctuation() {
    assert_eq!(fold("TORBJ\u{d6}RN"), "torbj\u{f6}rn");
    assert_eq!(fold("Cam\u{2019}s"), "cam's");
    assert_eq!(fold("\u{201c}Q\u{201d}"), "\"q\"");
    assert_eq!(fold("a\u{2013}b\u{2014}c"), "a-b-c");
    assert_eq!(fold("50%_\\"), "50%_\\");
}

#[test]
fn the_sort_key_is_the_folded_text_without_latin_accents() {
    assert_eq!(sort_key("\u{c9}meraude"), "emeraude");
    assert_eq!(
        sort_key("Cam\u{2019}s \u{c5}ngstr\u{f6}m"),
        "cam's angstrom"
    );
    assert_eq!(sort_key("Zircon"), "zircon");
    // A letter outside the table keeps its folded code point.
    assert_eq!(sort_key("\u{3a9}"), "\u{3c9}");
}

#[test]
fn free_text_matches_title_designer_and_split_designer_folded() {
    let mut a = record(1, "Plain");
    a.designer_info = Some("Torbj\u{f6}rn \u{c5}kesson; JGD".to_owned());
    let mut b = record(2, "Other");
    b.designer = Some("Cam\u{2019}s Designs".to_owned());
    let records = [a, b, record(3, "TORBJ\u{d6}RN Star")];
    assert_eq!(run(&records, "torbj\u{f6}rn"), vec![1, 3]);
    assert_eq!(run(&records, "CAM'S"), vec![2]);
    assert_eq!(run(&records, "  \u{e5}kesson "), vec![1]);
    assert_eq!(run(&records, "nobody"), Vec::<i64>::new());
}

#[test]
fn like_wildcards_are_literal() {
    let records = [
        record(1, "Round_Brilliant"),
        record(2, "Round Brilliant"),
        record(3, "50% Off"),
        record(4, "back\\slash"),
    ];
    assert_eq!(run(&records, "_"), vec![1]);
    assert_eq!(run(&records, "%"), vec![3]);
    assert_eq!(run(&records, "50%"), vec![3]);
    assert_eq!(run(&records, "\\"), vec![4]);
}

#[test]
fn design_id_and_notes_match_ascii_case_insensitively_but_not_folded() {
    let mut a = record(1, "A");
    a.design_id = Some("FD-0042".to_owned());
    let mut b = record(2, "B");
    b.notes = vec![String::new(), "Client HEIRLOOM spec".to_owned()];
    let mut c = record(3, "C");
    c.notes = vec!["Caf\u{c9}".to_owned()];
    let records = [a, b, c];
    assert_eq!(run(&records, "fd-0042"), vec![1]);
    assert_eq!(run(&records, "heirloom"), vec![2]);
    // Notes are not folded: a non-ASCII capital does not match its lowercase.
    assert_eq!(run(&records, "caf\u{e9}"), Vec::<i64>::new());
    assert_eq!(run(&records, "Caf\u{c9}"), vec![3]);
}

#[test]
fn shape_and_gear_filters() {
    let mut a = record(1, "A");
    a.shape = Some("Round".to_owned());
    a.index_gear = Some(96);
    let mut b = record(2, "B");
    b.shape = Some("round".to_owned());
    b.index_gear = Some(64);
    let records = [a, b, record(3, "C")];
    let go = |shape: &str, gear: &str| {
        ids(&search(
            &records,
            "",
            shape,
            gear,
            &RangeFilter::default(),
            SearchOptions::default(),
        ))
    };
    assert_eq!(go("Round", "All"), vec![1]);
    assert_eq!(go("All", "96"), vec![1]);
    assert_eq!(go("", " 64 "), vec![2]);
    assert_eq!(go("", "96.0"), vec![1]);
    assert_eq!(go("", "abc"), Vec::<i64>::new());
    assert_eq!(go("", ""), vec![1, 2, 3]);
}

#[test]
fn numeric_ranges_exclude_records_without_the_attribute() {
    let mut a = record(1, "A");
    a.refractive_index = Some(1.54);
    a.lw_ratio = Some(1.0);
    a.volume = Some(0.4);
    a.facets = Some(57);
    let mut b = record(2, "B");
    b.refractive_index = Some(1.76);
    b.lw_ratio = Some(1.5);
    b.volume = Some(0.9);
    b.facets = Some(80);
    let records = [a, b, record(3, "C")];
    let none = RangeFilter::default();
    assert_eq!(with_range(&records, &none), vec![1, 2, 3]);
    let ri = RangeFilter {
        ri_min: Some(1.54),
        ri_max: Some(1.6),
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &ri), vec![1]);
    let lw = RangeFilter {
        lw_min: Some(1.2),
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &lw), vec![2]);
    let volume = RangeFilter {
        volume_max: Some(0.5),
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &volume), vec![1]);
    let facets = RangeFilter {
        facets_min: Some(60),
        facets_max: Some(80),
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &facets), vec![2]);
    let tolerance = RangeFilter {
        ri_tolerance: Some((1.75, 0.02)),
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &tolerance), vec![2]);
    let both = RangeFilter {
        ri_min: Some(1.7),
        ri_tolerance: Some((1.54, 0.01)),
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &both), Vec::<i64>::new());
}

#[test]
fn concave_filter_counts_a_missing_detail_as_planar() {
    let mut a = record(1, "A");
    a.concave_tiers = 2;
    let records = [a, record(2, "B")];
    let concave = RangeFilter {
        has_concave: Some(true),
        ..RangeFilter::default()
    };
    let planar = RangeFilter {
        has_concave: Some(false),
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &concave), vec![1]);
    assert_eq!(with_range(&records, &planar), vec![2]);
}

#[test]
fn ignored_designs_are_hidden_unless_opted_in() {
    let records = [record(1, "A").with_ignored(true), record(2, "B")];
    assert_eq!(with_range(&records, &RangeFilter::default()), vec![2]);
    let all = RangeFilter {
        include_ignored: true,
        ..RangeFilter::default()
    };
    assert_eq!(with_range(&records, &all), vec![1, 2]);
}

#[test]
fn mine_tag_and_id_restrictions() {
    let mut a = record(1, "A").with_tags(&["Competition"]);
    a.url = "local://a.asc".to_owned();
    let mut b = record(2, "B").with_tags(&["favorite", " competition "]);
    b.url = "local://b.asc".to_owned();
    let c = record(3, "C");
    let records = [a, b, c];
    let go = |options: SearchOptions<'_>| {
        ids(&search(
            &records,
            "",
            "All",
            "All",
            &RangeFilter::default(),
            options,
        ))
    };
    assert_eq!(
        go(SearchOptions {
            local_only: true,
            ..SearchOptions::default()
        }),
        vec![1, 2]
    );
    assert_eq!(
        go(SearchOptions {
            tag_filter: Some("COMPETITION"),
            ..SearchOptions::default()
        }),
        vec![1, 2]
    );
    assert_eq!(
        go(SearchOptions {
            tag_filter: Some("nothing"),
            ..SearchOptions::default()
        }),
        Vec::<i64>::new()
    );
    assert_eq!(
        go(SearchOptions {
            id_filter: Some(&[3, 1]),
            ..SearchOptions::default()
        }),
        vec![1, 3]
    );
    assert_eq!(
        go(SearchOptions {
            id_filter: Some(&[]),
            ..SearchOptions::default()
        }),
        vec![1, 2, 3]
    );
}

#[test]
fn is_local_url_is_a_case_sensitive_prefix() {
    assert!(is_local_url("local://x.asc"));
    assert!(!is_local_url("Local://x.asc"));
    assert!(!is_local_url("https://local://"));
    assert!(!is_local_url("loc"));
    assert!(!is_local_url(""));
}

#[test]
fn sort_orders() {
    let records = [
        record(1, "b").with_timestamps(Some(10), Some(50)),
        record(2, "A").with_timestamps(None, None),
        record(3, "B").with_timestamps(Some(30), Some(50)),
        record(4, "\u{c9}clat").with_timestamps(Some(30), Some(70)),
        record(5, "a").with_timestamps(Some(20), None),
    ];
    let go = |order: SortOrder| {
        ids(&search(
            &records,
            "",
            "All",
            "All",
            &RangeFilter::default(),
            SearchOptions {
                order,
                ..SearchOptions::default()
            },
        ))
    };
    assert_eq!(go(SortOrder::CatalogueOrder), vec![1, 2, 3, 4, 5]);
    // Case is ignored and "Eclat" sorts as "eclat", after "a" and "b"; ties go by id.
    assert_eq!(go(SortOrder::Title), vec![2, 5, 1, 3, 4]);
    assert_eq!(go(SortOrder::Newest), vec![4, 3, 5, 1, 2]);
    assert_eq!(go(SortOrder::RecentlyEdited), vec![4, 3, 1, 5, 2]);
}

/// The title sort places an accented title by its base letter, like the SQL `sort_key()`.
///
/// The in-memory title sort is accent-aware, so
/// the accented "Emeraude" sorts between "Diamond" and "Fancy", not after "Zircon".
#[test]
fn the_title_sort_places_an_accented_title_by_its_base_letter() {
    let records = [
        record(1, "Zircon"),
        record(2, "\u{c9}meraude"),
        record(3, "Diamond"),
        record(4, "Fancy"),
    ];
    let sorted = search(
        &records,
        "",
        "All",
        "All",
        &RangeFilter::default(),
        SearchOptions {
            order: SortOrder::Title,
            ..SearchOptions::default()
        },
    );
    assert_eq!(ids(&sorted), vec![3, 2, 4, 1]);
}

#[test]
fn results_are_capped_but_the_total_and_id_walk_are_not() {
    let records: Vec<SearchRecord> = (1..=1203).map(|i| record(i, "Same")).collect();
    let outcome = search(
        &records,
        "",
        "All",
        "All",
        &RangeFilter::default(),
        SearchOptions::default(),
    );
    assert_eq!(outcome.items.len(), SEARCH_RESULT_CAP);
    assert_eq!(outcome.total, 1203);
    assert_eq!(outcome.items[0].id, 1);
    let all = matching_ids(
        &records,
        "",
        "All",
        "All",
        &RangeFilter::default(),
        SearchOptions::default(),
    );
    assert_eq!(all.len(), 1203);
}

/// The kept thousand are the first thousand of the requested order, in that order, whichever
/// order separates them from the rest.
#[test]
fn the_capped_page_is_the_head_of_the_full_order_for_every_sort() {
    let mut records: Vec<SearchRecord> = (1..=1203)
        .map(|i| {
            let mut r = record(i, &format!("T{:04}", (i * 7919) % 1203));
            r.created_at = Some((i * 31) % 1203);
            r.updated_at = Some((i * 17) % 1203);
            r
        })
        .collect();
    records[5].created_at = None;
    for order in [
        SortOrder::CatalogueOrder,
        SortOrder::Title,
        SortOrder::Newest,
        SortOrder::RecentlyEdited,
    ] {
        let options = SearchOptions {
            order,
            ..SearchOptions::default()
        };
        let page = search(&records, "", "All", "All", &RangeFilter::default(), options);
        let mut everything: Vec<&SearchRecord> = records.iter().collect();
        everything.sort_by(|a, b| compare(order, a, b));
        let expected: Vec<i64> = everything
            .iter()
            .take(SEARCH_RESULT_CAP)
            .map(|r| r.id)
            .collect();
        assert_eq!(ids(&page), expected, "{order:?}");
        assert_eq!(page.total, 1203);
    }
}

#[test]
fn the_text_match_without_a_copy_agrees_with_lowercasing() {
    let mut a = record(1, "A");
    a.notes = vec!["Gr\u{c4}\u{df}e CUT Angle".to_owned()];
    let records = [a];
    assert_eq!(run(&records, "cut ang"), vec![1]);
    assert_eq!(run(&records, "GR\u{c4}"), vec![1]);
    assert_eq!(run(&records, "gr\u{e4}"), Vec::<i64>::new());
}

/// A record that fails a cheap predicate (shape, ignored, id) never reaches the text
/// test, which is the only step that writes the scratch buffer.
#[test]
fn the_text_test_runs_after_the_cheap_predicates() {
    let mut hit = record(1, "Emerald cut");
    hit.shape = Some("Round".to_owned());
    let mut wrong_shape = hit.clone();
    wrong_shape.shape = Some("Oval".to_owned());
    let mut ignored = hit.clone();
    ignored.ignored = true;
    let range = RangeFilter::default();
    let filter = Filter::new("emerald", "Round", "All", &range, SearchOptions::default());

    let mut scratch = String::from("SENTINEL");
    assert!(!filter.accepts(&wrong_shape, &mut scratch));
    assert!(!filter.accepts(&ignored, &mut scratch));
    assert_eq!(scratch, "SENTINEL", "the text test must not have run");

    assert!(filter.accepts(&hit, &mut scratch));
    assert_eq!(
        scratch, "emerald cut",
        "the accepted record was folded in the scratch"
    );
}

/// The text test builds every folded field in one reused buffer, so a walk over many
/// records allocates nothing per record once the buffer is large enough.
#[test]
fn the_text_test_reuses_one_scratch_buffer_for_every_record() {
    let records: Vec<SearchRecord> = (0..200)
        .map(|id| {
            let mut r = record(id, "Some Long Title Of A Design");
            r.designer_info = Some("A Designer; A Citation".to_owned());
            r.notes = vec!["note one".to_owned(), "note two".to_owned()];
            r
        })
        .collect();
    let range = RangeFilter::default();
    let filter = Filter::new("zzz", "All", "All", &range, SearchOptions::default());
    let mut scratch = String::with_capacity(256);
    let (pointer, capacity) = (scratch.as_ptr(), scratch.capacity());
    for r in &records {
        assert!(!filter.accepts(r, &mut scratch));
    }
    assert_eq!(scratch.as_ptr(), pointer, "the buffer was reallocated");
    assert_eq!(scratch.capacity(), capacity);
}

#[test]
fn a_performance_filter_matches_nothing_and_counts_the_exclusions() {
    let records = [
        record(1, "Round A"),
        record(2, "Round B"),
        record(3, "Oval"),
    ];
    let filter = PerformanceFilter::new(
        PerformanceMetric::Brilliance,
        PerformanceBound::AtLeast(50.0),
        30.0,
        PerformanceAggregate::Worst,
    )
    .expect("a valid radius");
    let range = RangeFilter {
        performance: vec![filter],
        ..RangeFilter::default()
    };
    let outcome = search(
        &records,
        "round",
        "All",
        "All",
        &range,
        SearchOptions::default(),
    );
    assert_eq!(outcome.items, [] as [&SearchRecord; 0]);
    assert_eq!(outcome.total, 0);
    assert_eq!(outcome.excluded_for_missing_curves, 2);
    assert_eq!(
        matching_ids(
            &records,
            "round",
            "All",
            "All",
            &range,
            SearchOptions::default()
        ),
        [] as [i64; 0]
    );
}

#[test]
fn from_parts_parses_the_text_fields_like_the_sql_columns() {
    let entry = FacetingDiagramEntry {
        title: "Heart".to_owned(),
        url: "local://heart.asc".to_owned(),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail {
        shape: Some("Heart".to_owned()),
        refractive_index: Some(" 1.76 ".to_owned()),
        lw_ratio: Some("1,2".to_owned()),
        volume: Some(String::new()),
        index_gear: Some("96.0".to_owned()),
        facets_count: Some("55+6".to_owned()),
        angle_settings_table: vec![
            AngleSetting {
                notes: "first".to_owned(),
                ..AngleSetting::default()
            },
            AngleSetting {
                notes: "second".to_owned(),
                tool: Some("Ball".to_owned()),
                ..AngleSetting::default()
            },
        ],
        concave_tiers: 1,
        ..FacetingDiagramDetail::default()
    };
    let record = SearchRecord::from_parts(7, &entry, &detail)
        .with_ignored(true)
        .with_tags(&["x"])
        .with_timestamps(Some(1), Some(2));
    assert_eq!(record.id, 7);
    assert_eq!(record.design_id, None);
    assert_eq!(record.refractive_index, Some(1.76));
    assert_eq!(record.lw_ratio, None);
    assert_eq!(record.volume, None);
    assert_eq!(record.index_gear, Some(96));
    assert_eq!(record.facets, Some(55));
    assert_eq!(record.notes, vec!["first", "second"]);
    assert_eq!(record.concave_tiers, 1);
    assert!(record.ignored);
    assert_eq!(record.tags, vec!["x"]);
    assert_eq!((record.created_at, record.updated_at), (Some(1), Some(2)));
}

#[test]
fn a_full_record_converts_with_its_tool_tiers_as_the_concave_count() {
    let full = FullDiagramRecord {
        entry_id: 9,
        title: "Full".to_owned(),
        url: "local://full.asc".to_owned(),
        design_id: Some("FD-1".to_owned()),
        page_url: String::new(),
        diagram_image_name: None,
        diagram_image_data: None,
        competition_diagram: None,
        lw_ratio: Some("1.1".to_owned()),
        refractive_index: Some("1.5".to_owned()),
        index_gear: Some("64".to_owned()),
        volume: None,
        facets_count: Some("40".to_owned()),
        shape: Some("Oval".to_owned()),
        designer_info: Some("Someone".to_owned()),
        hw_ratio: None,
        tw_ratio: None,
        uw_ratio: None,
        pw_ratio: None,
        cw_ratio: None,
        symmetry_order: None,
        mirror_symmetry: None,
        designer: None,
        source_citation: None,
        pdf_file: None,
        gem_file: None,
        shape_category: None,
        angle_settings: vec![
            AngleSetting::default(),
            AngleSetting {
                tool: Some("Ball".to_owned()),
                ..AngleSetting::default()
            },
        ],
        attached_files: Vec::new(),
        frosting: Vec::new(),
        hand_edits: crate::model::FieldSet::EMPTY,
        file_fields: crate::model::FieldSet::EMPTY,
    };
    let record = SearchRecord::from(&full);
    assert_eq!(record.id, 9);
    assert_eq!(record.design_id.as_deref(), Some("FD-1"));
    assert_eq!(record.facets, Some(40));
    assert_eq!(record.index_gear, Some(64));
    assert_eq!(record.concave_tiers, 1);
    assert_eq!(record.shape.as_deref(), Some("Oval"));
}
