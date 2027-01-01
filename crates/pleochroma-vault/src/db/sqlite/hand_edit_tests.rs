//! Tests of what is no edit by hand (hand edits and links of the storage).

use super::Database;
use crate::model::{entry::FacetingDiagramEntry, field_set::FieldSet};

fn entry(title: &str, url: &str) -> FacetingDiagramEntry {
    FacetingDiagramEntry {
        title: title.to_owned(),
        url: url.to_owned(),
        design_id: String::new(),
    }
}

/// `update_diagram_entry_url` (the "Save As" write-back) and
/// `set_derived_from_entry_id` are not hand edits: they leave the title, the hand-edit set and
/// the file-field set of the row as they were, while a rename does mark the title.
#[test]
fn the_url_write_back_and_the_derived_from_link_are_not_hand_edits() {
    let db = Database::new(Some(":memory:")).expect("an in-memory library");
    let source = db.save_diagram_entry(&entry("Source", "local://source.asc"), "local-import");
    let source = source.expect("the source is stored");
    let id = db
        .save_diagram_entry(&entry("Copy", "local://copy.asc"), "local-import")
        .expect("the copy is stored");

    db.rename_diagram_entry(id, "My copy").expect("a rename");
    let before = db.get_diagram_full(id).unwrap().unwrap();
    assert_eq!(
        before.hand_edits,
        FieldSet::TITLE,
        "a rename is a hand edit of the title"
    );

    db.update_diagram_entry_url(id, "local://saved-as.asc")
        .expect("the url write-back");
    db.set_derived_from_entry_id(id, Some(source))
        .expect("the derived-from link");

    let after = db.get_diagram_full(id).unwrap().unwrap();
    assert_eq!(after.url, "local://saved-as.asc");
    assert_eq!(after.title, "My copy", "the title is not touched");
    assert_eq!(after.hand_edits, before.hand_edits, "no hand edit is added");
    assert_eq!(after.file_fields, before.file_fields, "no file field moves");
    assert_eq!(
        db.get_derived_from_title(id).unwrap(),
        Some((source, "Source".to_owned()))
    );
}
