//! Unit tests of [`crate::library_verdicts`].

use crate::library_verdicts::{
    DetailSource, ExpectedPage, LibraryEntry, LibraryFilter, detail_committed, expected_page,
    page_shown,
};
use pleochroma_vault::local::search::SEARCH_RESULT_CAP;

/// A detail is committed only for the requested id, url, revision and source epoch: another
/// source holds other records under the same numbers.
#[test]
fn a_detail_of_another_row_or_source_is_not_committed() {
    let wanted = DetailSource {
        id: 7,
        url: "local://seven.asc",
        revision: "rev",
        source_epoch: 1,
    };
    assert!(detail_committed(wanted, wanted));
    for other in [
        DetailSource { id: -1, ..wanted },
        DetailSource { id: 8, ..wanted },
        DetailSource {
            revision: "",
            ..wanted
        },
        DetailSource {
            revision: "old",
            ..wanted
        },
        DetailSource {
            url: "https://example.test/7",
            ..wanted
        },
        DetailSource {
            source_epoch: 0,
            ..wanted
        },
    ] {
        assert!(!detail_committed(wanted, other), "{other:?}");
    }
}

/// 1,200 entries: ids 1..=1200, repeated titles, every third one by "Alpha Works" (only the
/// designer says so), creation times rising with the id in pairs.
fn library() -> Vec<LibraryEntry> {
    (1..=1200_i64)
        .map(|id| LibraryEntry {
            id,
            title: format!("Round {}", id % 4),
            designer_info: if id % 3 == 0 {
                "Alpha Works".to_owned()
            } else {
                "Zed".to_owned()
            },
            shape: Some(if id % 2 == 0 { "Round" } else { "Oval" }.to_owned()),
            ri: Some(if id <= 600 { 1.54 } else { 2.417 }),
            created_at: Some((id + 1) / 2),
            ..LibraryEntry::default()
        })
        .collect()
}

fn shown(ids: impl IntoIterator<Item = i64>) -> Vec<i32> {
    ids.into_iter()
        .map(|id| i32::try_from(id).unwrap())
        .collect()
}

/// A capped page is compared row by row: a page with the same count and first row, another
/// descending subset and a wrong order are all rejected.
#[test]
fn only_the_exact_page_of_a_query_is_accepted() {
    let entries = library();
    let newest = LibraryFilter {
        newest_first: true,
        ..LibraryFilter::default()
    };
    let expected = expected_page(&entries, &newest);
    assert_eq!(expected.matched, 1200);
    assert_eq!(expected.total, 1200);
    let cap = i64::try_from(SEARCH_RESULT_CAP).unwrap();
    let first = 1200 - cap + 1;
    // Ids 1200 down to `first`, independently of the code under test.
    let right = shown((first..=1200).rev());
    assert_eq!(right.len(), SEARCH_RESULT_CAP);
    assert!(page_shown(&expected, &right, 1200, 1200));

    // Another sorted subset with the same first row, count and length.
    let other = shown(std::iter::once(1200).chain((first - 1..=1198).rev()));
    assert_eq!(other.len(), SEARCH_RESULT_CAP);
    assert!(!page_shown(&expected, &other, 1200, 1200));
    // The page of the catalogue order (the query before this one).
    assert!(!page_shown(&expected, &shown(1..=cap), 1200, 1200));
    assert!(!page_shown(&expected, &right, 1199, 1200));
    assert!(!page_shown(&expected, &right[..SEARCH_RESULT_CAP - 1], 1200, 1200));
}

#[test]
fn a_page_ends_at_the_page_size_of_the_vault() {
    let cap = SEARCH_RESULT_CAP;
    for count in [0, cap - 1, cap, cap + 1] {
        let entries: Vec<LibraryEntry> = (1..=i64::try_from(count).unwrap())
            .map(|id| LibraryEntry {
                id,
                ..LibraryEntry::default()
            })
            .collect();
        let page = expected_page(&entries, &LibraryFilter::default());
        assert_eq!(page.ids.len(), count.min(cap), "{count}");
        assert_eq!(page.matched, count, "{count}");
        assert_eq!(page.total, count, "{count}");
        assert_eq!(
            page.ids.last().copied(),
            (count > 0).then(|| i64::try_from(count.min(cap)).unwrap()),
            "{count}"
        );
    }
}

/// Designer-only matches count, filters narrow the set, and ties of the
/// creation time order by id.
#[test]
fn the_expected_page_applies_search_filters_and_order() {
    let entries = library();
    let by_designer = LibraryFilter {
        search: "alpha w".to_owned(),
        shape: Some("Round".to_owned()),
        ri_max: Some(2.0),
        newest_first: true,
        ..LibraryFilter::default()
    };
    // Multiples of six up to 600: designer match, Round, low index.
    let wanted: Vec<i64> = (1..=100).rev().map(|n| n * 6).collect();
    assert_eq!(expected_page(&entries, &by_designer).ids, wanted);

    let ties = [
        (2, Some(20)),
        (5, Some(20)),
        (1, None),
        (4, None),
        (3, Some(30)),
    ]
    .map(|(id, created_at)| LibraryEntry {
        id,
        created_at,
        ..LibraryEntry::default()
    });
    let newest = LibraryFilter {
        newest_first: true,
        ..LibraryFilter::default()
    };
    assert_eq!(expected_page(&ties, &newest).ids, [3, 5, 2, 4, 1]);
    assert_eq!(
        expected_page(&ties, &LibraryFilter::default()).ids,
        [1, 2, 3, 4, 5]
    );
}

/// An empty result is its own page; a list that still shows rows (or another
/// count) is not it, and ignored designs stay out.
#[test]
fn an_empty_result_is_accepted_only_when_nothing_is_listed() {
    let mut entries = library();
    entries[0].title = "Rare".to_owned();
    entries[0].ignored = true;
    let filter = LibraryFilter {
        search: "rare".to_owned(),
        ..LibraryFilter::default()
    };
    let expected = expected_page(&entries, &filter);
    assert_eq!(
        expected,
        ExpectedPage {
            ids: Vec::new(),
            matched: 0,
            total: 1200
        }
    );
    assert!(page_shown(&expected, &[], 0, 1200));
    assert!(!page_shown(&expected, &[1], 1, 1200));
    assert!(!page_shown(&expected, &[], 1200, 1200));
    let with_ignored = LibraryFilter {
        include_ignored: true,
        ..filter
    };
    assert_eq!(expected_page(&entries, &with_ignored).ids, [1]);
}
