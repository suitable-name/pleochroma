//! The expected page of the video harness against the search the app itself runs.

use super::{LibraryRow, library_rows};
use pleochroma_cut_test_support::library_verdicts::{LibraryEntry, LibraryFilter, expected_page};
use pleochroma_vault::{
    db::sqlite::{Database, DisplayFilters, LEGACY_SOURCE_ID, SortOrder, filter_text},
    local::{LOCAL_SOURCE_ID, search::SEARCH_RESULT_CAP},
    model::{
        angle::AngleSetting, detail::FacetingDiagramDetail, entry::FacetingDiagramEntry,
        filter::RangeFilter,
    },
};
use std::path::Path;

/// Title, designer, design id, tier note, shape, gear, refractive index.
type Seed = [&'static str; 7];

const SEEDS: [Seed; 5] = [
    [
        "Cutter\u{2019}s Round",
        "Capps, Jerry",
        "PC 01",
        "",
        "Round",
        "96",
        "1.54",
    ],
    [
        "Oval \u{2013} Step",
        "Doe, Jane",
        "PC 02",
        "heirloom",
        "Oval",
        "96",
        "1.76",
    ],
    [
        "Plain Cushion",
        "Roe, Rick",
        "XY 9",
        "",
        "Cushion",
        "80",
        "2.41",
    ],
    [
        "Hidden Round",
        "Capps, Jerry",
        "PC 04",
        "",
        "Round",
        "64",
        "1.62",
    ],
    ["Late Oval", "Poe, Ed", "PC 05", "", "Oval", "80", "1.54"],
];

fn entry(row: LibraryRow) -> LibraryEntry {
    LibraryEntry {
        id: row.id,
        title: row.title,
        designer_info: row.designer_info,
        designer: row.designer,
        design_id: row.design_id,
        notes: row.notes,
        shape: row.shape,
        gear: row.gear,
        ri: row.ri,
        created_at: row.created_at,
        ignored: row.ignored,
    }
}

fn seed(db: &Database) -> Vec<i64> {
    SEEDS
        .iter()
        .map(|&[title, designer, design_id, note, shape, gear, ri]| {
            let id = db
                .save_diagram_entry(
                    &FacetingDiagramEntry {
                        title: title.to_owned(),
                        url: format!("local://{design_id}.asc"),
                        design_id: design_id.to_owned(),
                    },
                    LEGACY_SOURCE_ID,
                )
                .expect("save the entry");
            let detail = FacetingDiagramDetail {
                designer_info: Some(designer.to_owned()),
                designer: Some(designer.to_owned()),
                shape: Some(shape.to_owned()),
                index_gear: Some(gear.to_owned()),
                refractive_index: Some(ri.to_owned()),
                angle_settings_table: vec![AngleSetting {
                    order_index: 0,
                    facet: "P1".to_owned(),
                    angle: "41".to_owned(),
                    index: "0".to_owned(),
                    notes: note.to_owned(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            db.save_diagram_detail(&detail, id)
                .expect("save the detail");
            id
        })
        .collect()
}

fn read_entries(path: &Path) -> Vec<LibraryEntry> {
    library_rows(path)
        .expect("the library file reads")
        .into_iter()
        .map(entry)
        .collect()
}

/// Writes the creation time of each entry over a connection of its own.
fn set_created(path: &Path, times: [Option<i64>; 5], ids: &[i64]) {
    let connection = rusqlite::Connection::open(path).expect("a connection to the library");
    for (time, &id) in times.into_iter().zip(ids) {
        let changed = connection
            .execute(
                "UPDATE diagram_entries SET created_at = ?1 WHERE id = ?2",
                rusqlite::params![time, id],
            )
            .expect("set the creation time");
        assert_eq!(changed, 1, "entry {id}");
    }
}

/// The ids the app's search shows for `filter`, after comparing them and both counts with the
/// expected page.
fn shown_order(db: &Database, entries: &[LibraryEntry], filter: &LibraryFilter) -> Vec<i64> {
    let expected = expected_page(entries, filter);
    let range = RangeFilter {
        ri_min: filter.ri_min,
        ri_max: filter.ri_max,
        include_ignored: filter.include_ignored,
        ..RangeFilter::default()
    };
    let order = if filter.newest_first {
        SortOrder::Newest
    } else {
        SortOrder::CatalogueOrder
    };
    let (found, matched) = db
        .search_diagrams_display_with_count(
            &filter.search,
            filter.shape.as_deref().and_then(filter_text),
            filter.gear.as_deref().and_then(filter_text),
            &range,
            DisplayFilters {
                order,
                ..DisplayFilters::default()
            },
        )
        .expect("the app's search");
    let shown: Vec<i64> = found.items.iter().map(|item| item.id).collect();
    assert_eq!(shown, expected.ids, "{filter:?}");
    assert_eq!(matched, expected.matched, "{filter:?}");
    assert_eq!(
        db.get_total_count().expect("the total"),
        expected.total,
        "{filter:?}"
    );
    shown
}

/// Both searches sort by the creation time, a tie by the higher id and a missing time last.
#[test]
fn newest_first_follows_the_creation_time_and_not_the_id() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a library");
    let ids = seed(&db);
    db.set_diagram_ignored(ids[3], true).expect("ignore one");
    set_created(
        &path,
        [None, Some(200), Some(300), Some(400), Some(200)],
        &ids,
    );
    let entries = read_entries(&path);
    let created = |id: i64| {
        entries
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.created_at)
    };
    assert_eq!(created(ids[0]), Some(None));
    assert_eq!(created(ids[2]), Some(Some(300)));

    let newest = LibraryFilter {
        newest_first: true,
        ..LibraryFilter::default()
    };
    assert_eq!(
        shown_order(&db, &entries, &newest),
        [ids[2], ids[4], ids[1], ids[0]]
    );
    let newest_of_gear = LibraryFilter {
        gear: Some("80".to_owned()),
        ..newest.clone()
    };
    assert_eq!(
        shown_order(&db, &entries, &newest_of_gear),
        [ids[2], ids[4]]
    );
    let newest_with_ignored = LibraryFilter {
        include_ignored: true,
        ..newest
    };
    assert_eq!(
        shown_order(&db, &entries, &newest_with_ignored),
        [ids[3], ids[2], ids[4], ids[1], ids[0]]
    );
    assert_eq!(
        shown_order(&db, &entries, &LibraryFilter::default()),
        [ids[0], ids[1], ids[2], ids[4]]
    );
}

#[test]
fn a_library_larger_than_a_page_gives_the_page_the_search_returns() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a library");
    let ids: Vec<i64> = (1..=SEARCH_RESULT_CAP + 12)
        .map(|n| {
            db.save_design(
                &FacetingDiagramEntry {
                    title: format!("Design {n}"),
                    url: format!("local://design-{n}.asc"),
                    design_id: String::new(),
                },
                &FacetingDiagramDetail::default(),
                LOCAL_SOURCE_ID,
            )
            .expect("save the design")
        })
        .collect();
    let entries = read_entries(&path);
    let catalogue = LibraryFilter::default();
    let newest = LibraryFilter {
        newest_first: true,
        ..LibraryFilter::default()
    };

    for (filter, first) in [(&catalogue, ids.first()), (&newest, ids.last())] {
        let shown = shown_order(&db, &entries, filter);
        assert_eq!(shown.len(), SEARCH_RESULT_CAP, "{filter:?}");
        assert_eq!(shown.first(), first, "{filter:?}");
        assert_eq!(
            expected_page(&entries, filter).matched,
            SEARCH_RESULT_CAP + 12,
            "{filter:?}"
        );
    }
}

/// For every filter, the page derived from the library file is the one the app's search returns.
///
/// Rows and counts: it fails when the harness's copy of the search rule or its file reader
/// drifts from the vault.
#[test]
fn the_expected_page_is_the_page_the_apps_search_returns() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a library");
    let ids = seed(&db);
    db.set_diagram_ignored(ids[3], true).expect("ignore one");
    let entries = read_entries(&path);
    let text = |search: &str| LibraryFilter {
        search: search.to_owned(),
        ..LibraryFilter::default()
    };
    // Each filter with how many of the five seeds it keeps.
    let cases = [
        (LibraryFilter::default(), 4),
        (text("cutter's"), 1),
        (text("oval - step"), 1),
        (text("capps"), 1),
        (text("HEIRLOOM"), 1),
        (text("xy 9"), 1),
        (text("no such design"), 0),
        (
            LibraryFilter {
                shape: Some("Oval".to_owned()),
                ..LibraryFilter::default()
            },
            2,
        ),
        (
            LibraryFilter {
                gear: Some("80".to_owned()),
                ..LibraryFilter::default()
            },
            2,
        ),
        (
            LibraryFilter {
                ri_min: Some(1.6),
                ri_max: Some(2.0),
                include_ignored: true,
                ..LibraryFilter::default()
            },
            2,
        ),
    ];
    for (filter, kept) in cases {
        assert_eq!(
            shown_order(&db, &entries, &filter).len(),
            kept,
            "{filter:?}"
        );
    }
}
