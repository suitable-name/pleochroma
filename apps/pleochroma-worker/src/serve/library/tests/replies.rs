//! What the library replies are built from and how much they hold: the tagged walk under
//! changes, the file cap under its real value, rows and records that are moved rather than
//! copied, and the two places where the handlers must not load or scan more than they need.

use super::{
    fixtures::fresh_library_path,
    search::{tagged_page, tagged_walk_db},
};
use crate::serve::library::{LIBRARY_ERROR_CODE, convert, handle_request};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile,
        filter::RangeFilter,
    },
};

/// The request handlers' source, for the two claims that a reply cannot show.
const HANDLERS: &str = include_str!("../handlers.rs");

/// A saved entry titled `title` with `detail`.
fn save(db: &Database, title: &str, detail: &FacetingDiagramDetail) -> i64 {
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("https://example.test/diagram/{title}"),
                design_id: String::new(),
            },
            "facetdiagrams.org",
        )
        .unwrap();
    db.save_diagram_detail(detail, entry_id).unwrap();
    entry_id
}

/// Designs deleted between two pages, the cursor's own among them, take nothing else
/// with them: the next page starts above the last id seen, not at a row offset. Fails when the
/// walk counts rows instead of following the ids.
#[test]
fn a_walk_that_loses_designs_between_pages_still_returns_every_other_one() {
    let (db, tagged) = tagged_walk_db("Churn", 7);
    let (first, cursor) = tagged_page(&db, "Churn", None, 3);
    assert_eq!(first, tagged[..3]);

    db.delete_diagram_entry(tagged[0]).unwrap();
    db.delete_diagram_entry(tagged[2]).unwrap();

    let (second, next) = tagged_page(&db, "Churn", cursor, 3);
    assert_eq!(second, tagged[3..6], "no tagged design was skipped");
    let (third, end) = tagged_page(&db, "Churn", next, 3);
    assert_eq!(third, tagged[6..]);
    assert_eq!(end, None);
}

/// The handlers' own cap is 64 MiB: a file of one byte more is refused by both file
/// requests with an error naming its size. Fails when a handler loads it under another limit.
#[test]
fn an_attachment_over_64_mib_is_refused_by_the_real_limit_naming_its_size() {
    let size = 64 * 1024 * 1024 + 1;
    let db = Database::new(Some(":memory:")).unwrap();
    let detail = FacetingDiagramDetail {
        attached_files: vec![AttachedFile {
            name: "big.asc".to_string(),
            url: String::new(),
            content: vec![b'a'; size],
        }],
        ..Default::default()
    };
    let entry_id = save(&db, "Huge", &detail);
    let (meta, _) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();
    let attachment_id = meta.attached_files[0].id;

    for request in [
        LibraryRequest::FetchAttachment { attachment_id },
        LibraryRequest::FetchDesignSource { entry_id },
    ] {
        let response = handle_request(&request, &db);
        let LibraryResponse::Error(error) = response else {
            panic!("expected the refusal of an oversized file");
        };
        assert_eq!(error.code, LIBRARY_ERROR_CODE);
        assert_eq!(
            error.message,
            "this file is 67108865 bytes, over the 67108864-byte limit for one library reply"
        );
    }
}

/// A listing summary takes the row's strings over, it does not copy them. Fails when
/// `to_summary` clones.
#[test]
fn a_summary_takes_the_rows_strings_without_copying_them() {
    let db = Database::new(Some(":memory:")).unwrap();
    save(&db, "Moved", &FacetingDiagramDetail::default());
    let item = db
        .search_diagrams_page("", None, None, &RangeFilter::default(), None, 10)
        .unwrap()
        .remove(0);
    let (title, url) = (item.title.as_ptr(), item.url.as_ptr());

    let summary = convert::to_summary(item);

    assert_eq!(summary.title.as_ptr(), title, "the title was copied");
    assert_eq!(summary.url.as_ptr(), url, "the url was copied");
}

/// A design record takes the image bytes over, so the reply holds them once. Fails
/// when `to_record` clones them.
#[test]
fn a_record_takes_the_image_bytes_without_copying_them() {
    let db = Database::new(Some(":memory:")).unwrap();
    let detail = FacetingDiagramDetail {
        diagram_image_name: Some("stone.png".to_string()),
        diagram_image_data: Some(vec![9; 4096]),
        ..Default::default()
    };
    let entry_id = save(&db, "Pictured", &detail);
    let snapshot = db.read_design_snapshot(entry_id).unwrap().unwrap();
    let held = snapshot.meta.diagram_image_data.as_ref().unwrap().as_ptr();

    let record = convert::to_record(snapshot);

    let sent = record.diagram_image_data.unwrap();
    assert_eq!(sent.len(), 4096);
    assert_eq!(sent.as_ptr(), held, "the image bytes were copied");
}

/// The design-source and native-design fetches look the file name up without the
/// record's image. Fails when either loads the whole record.
#[test]
fn the_design_file_fetches_look_up_names_without_the_whole_record() {
    assert_eq!(
        HANDLERS
            .matches("db.get_diagram_full_meta_lite(entry_id)")
            .count(),
        2
    );
    assert!(!HANDLERS.contains("get_diagram_full_meta(entry_id)"));
}

/// A tagged page is cut by the keyset statement (cursor and limit in SQL), not by
/// filtering every matching id in the handler. Fails when the id list comes back.
#[test]
fn the_tagged_page_is_cut_by_the_keyset_statement() {
    assert!(HANDLERS.contains("db.search_diagrams_keyset("));
    assert!(!HANDLERS.contains("matching_entry_ids"));
}

/// Each test library has a folder of its own, gone with every database file once the
/// test drops it. Fails when two share a folder or a `-wal` file outlives the guard.
#[test]
fn a_test_library_folder_is_unique_and_leaves_no_file_behind() {
    let first = fresh_library_path("fixture-cleanup");
    let second = fresh_library_path("fixture-cleanup");
    assert_ne!(*first, *second);
    let text = first.to_str().unwrap();
    let db = Database::new(Some(text)).unwrap();
    let reader = Database::open_read_only(text).unwrap();
    drop(db);
    drop(reader);
    let folder = first.parent().unwrap().to_path_buf();
    assert!(folder.is_dir(), "the folder exists while the guard lives");

    drop(first);

    assert!(!folder.exists(), "the folder and its files are removed");
}
