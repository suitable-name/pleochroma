//! The number of matches a `Search` reply states, beside the rows it carries.

use crate::serve::library::handle_request;
use pleochroma_net::library::{
    LibraryRequest, LibraryResponse, RangeFilterWire, SortOrderWire,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry},
};

/// The rows of a search of `query` and `shape`, and the number of matches the reply states.
fn rows_and_matches(db: &Database, query: &str, shape: &str) -> (usize, u32) {
    let response = handle_request(
        &LibraryRequest::Search {
            query: query.to_string(),
            shape_filter: shape.to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            order: SortOrderWire::default(),
            tag_filter: None,
        },
        db,
    );
    let LibraryResponse::SearchResults {
        items,
        matched_count,
        ..
    } = response
    else {
        panic!("expected SearchResults, got {response:?}");
    };
    (items.len(), matched_count)
}

#[test]
fn a_search_reply_counts_the_matches_beyond_its_rows() {
    let db = Database::new(Some(":memory:")).unwrap();
    for number in 0..1001 {
        let id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: format!("Design {number}"),
                    url: format!("https://example.test/diagram/{number}"),
                    design_id: String::new(),
                },
                "facetdiagrams.org",
            )
            .unwrap();
        if number < 3 {
            let detail = FacetingDiagramDetail {
                shape: Some("Heart".to_string()),
                ..FacetingDiagramDetail::default()
            };
            db.save_diagram_detail(&detail, id).unwrap();
        }
    }

    assert_eq!(rows_and_matches(&db, "", "All"), (1000, 1001));
    assert_eq!(rows_and_matches(&db, "", "Heart"), (3, 3));
    assert_eq!(rows_and_matches(&db, "nothing has this", "All"), (0, 0));
}
