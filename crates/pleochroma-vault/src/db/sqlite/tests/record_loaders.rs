//! The record loaders of `entries/read.rs` and the typed errors of the edits.
//!
//! `get_diagram_full`, `get_diagram_full_meta` and `get_diagram_full_meta_lite` read the same
//! row; the tests pin that they decode every shared column the same way, and that a missing
//! detail row and a missing tag are errors a caller can tell from a failing statement.

use super::super::*;
use crate::model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry};

/// A detail with a different value in every column the two record types share, so a mapping that
/// swapped two of them (the upper-girdle and the pavilion ratio, say) would read back wrong.
fn distinct_detail() -> FacetingDiagramDetail {
    FacetingDiagramDetail {
        page_url: "https://example.test/design/".to_string(),
        diagram_image_name: Some("design.svg".to_string()),
        diagram_image_data: Some(vec![7, 8, 9]),
        competition_diagram: Some("2002Masters".to_string()),
        lw_ratio: Some("1.05".to_string()),
        refractive_index: Some("2.417".to_string()),
        index_gear: Some("96".to_string()),
        volume: Some("0.42".to_string()),
        facets_count: Some("57+8".to_string()),
        shape: Some("Round".to_string()),
        designer_info: Some("Capps, Jerry; Journal, May 1994".to_string()),
        hw_ratio: Some("0.61".to_string()),
        tw_ratio: Some("0.55".to_string()),
        uw_ratio: Some("0.12".to_string()),
        pw_ratio: Some("0.44".to_string()),
        cw_ratio: Some("0.17".to_string()),
        symmetry_order: Some("8".to_string()),
        mirror_symmetry: Some(true),
        designer: Some("Capps, Jerry".to_string()),
        source_citation: Some("Journal, May 1994".to_string()),
        pdf_file: Some("paper.pdf".to_string()),
        gem_file: Some("design.gem".to_string()),
        shape_category: Some("5".to_string()),
        ..FacetingDiagramDetail::default()
    }
}

/// `value` as a JSON object without the keys only one record type has, or that differ by design
/// between the loaders (the attachments carry bytes in one and sizes in the other). `damaged`
/// is the browsing record's list of left-out rows; a full read fails on such a row instead.
fn shared_fields(value: &impl serde::Serialize, drop_image: bool) -> serde_json::Value {
    let mut object = serde_json::to_value(value).expect("the record serializes");
    let map = object.as_object_mut().expect("a record is an object");
    for key in ["attached_files", "hand_edits", "file_fields", "damaged"] {
        map.remove(key);
    }
    if drop_image {
        map.remove("diagram_image_data");
    }
    object
}

/// The two record types are decoded from one row mapping, so every column they share
/// reads the same through `get_diagram_full`, `get_diagram_full_meta` and the lite read, and each
/// holds the value that was stored (a drift of one mapping, e.g. `uw_ratio` and `pw_ratio` swapped
/// in one copy, makes the records differ).
#[test]
fn the_full_and_the_metadata_record_hold_the_same_shared_fields() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Shared".to_string(),
                url: "local://shared.asc".to_string(),
                design_id: "d-1".to_string(),
            },
            "local-import",
        )
        .expect("save entry");
    db.save_diagram_detail(&distinct_detail(), entry_id)
        .expect("save detail");

    let full = db.get_diagram_full(entry_id).unwrap().unwrap();
    let meta = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
    let (lite, has_image) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();

    assert_eq!(full.uw_ratio.as_deref(), Some("0.12"));
    assert_eq!(full.pw_ratio.as_deref(), Some("0.44"));
    assert_eq!(full.hw_ratio.as_deref(), Some("0.61"));
    assert_eq!(full.tw_ratio.as_deref(), Some("0.55"));
    assert_eq!(full.cw_ratio.as_deref(), Some("0.17"));
    assert_eq!(full.shape_category.as_deref(), Some("5"));
    assert_eq!(full.design_id.as_deref(), Some("d-1"));
    assert_eq!(full.diagram_image_data, Some(vec![7, 8, 9]));
    assert_eq!(
        shared_fields(&full, false),
        shared_fields(&meta, false),
        "the full and the metadata record read the same row"
    );
    assert_eq!(meta.damaged, [], "a sound row leaves nothing out");
    assert_eq!(lite.damaged, [], "a sound row leaves nothing out");
    assert!(has_image);
    assert_eq!(lite.diagram_image_data, None);
    assert_eq!(
        shared_fields(&full, true),
        shared_fields(&lite, true),
        "the lite read decodes every column but the image alike"
    );
}

/// A metadata edit of a design that exists but has no detail row fails with the typed
/// [`DetailRowNotFound`], which a caller tells from a database failure with `downcast_ref`; the
/// text is unchanged.
#[test]
fn an_edit_of_a_design_without_a_detail_row_fails_with_the_typed_error() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "No detail".to_string(),
                url: "local://no-detail.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("save entry");

    let error = db
        .update_diagram_metadata(entry_id, &MetadataUpdate::clear_all())
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<DetailRowNotFound>(),
        Some(&DetailRowNotFound { entry_id })
    );
    assert_eq!(
        error.to_string(),
        format!("No diagram detail row for entry_id {entry_id}.")
    );
}

/// Renaming a tag that does not exist fails with the typed [`TagNotFound`] (nothing is
/// written), not with a text a caller would have to match.
#[test]
fn renaming_an_unknown_tag_fails_with_the_typed_error() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let error = db.rename_tag(404, "Anything").unwrap_err();
    assert_eq!(
        error.downcast_ref::<TagNotFound>(),
        Some(&TagNotFound { tag_id: 404 })
    );
    assert_eq!(error.to_string(), "No tag with id 404.");
    let count: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM tags", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}
