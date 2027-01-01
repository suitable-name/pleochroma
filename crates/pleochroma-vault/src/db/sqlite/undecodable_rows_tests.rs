//! A row that does not decode is an error, never a silently shorter list.

use super::Database;
use crate::model::{
    damaged::{DamagedItem, DamagedRow},
    entry::FacetingDiagramEntry,
};

/// An in-memory library with one entry; its id comes back with it.
fn library_with_one_entry() -> (Database, i64) {
    let db = Database::new(Some(":memory:")).unwrap();
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Damaged".to_string(),
                url: "local://damaged.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    (db, entry_id)
}

/// `get_unique_shapes` and `get_unique_gears` report a stored value that
/// is not valid text instead of leaving it out of the list.
#[test]
fn unique_shapes_and_gears_report_an_undecodable_row() {
    let (db, entry_id) = library_with_one_entry();
    assert!(db.get_unique_shapes().is_ok());
    assert!(db.get_unique_gears().is_ok());

    db.conn
        .execute(
            "INSERT INTO diagram_details (entry_id, page_url, shape, index_gear)
             VALUES (?1, 'p', 'round', CAST(X'FF' AS TEXT))",
            [entry_id],
        )
        .unwrap();
    assert!(db.get_unique_gears().is_err());
    assert!(db.get_unique_shapes().is_ok());

    db.conn
        .execute(
            "INSERT INTO shape_vocabulary (name, sort_order) VALUES (CAST(X'FF' AS TEXT), 999)",
            [],
        )
        .unwrap();
    assert!(db.get_unique_shapes().is_err());
}

/// `tags_by_entry`, `tags_for_entries`, `tags_in_use` and `tags_for_entry`
/// report a tag name that is not valid text instead of listing the others without it.
#[test]
fn tag_lists_report_an_undecodable_row() {
    let (db, entry_id) = library_with_one_entry();
    db.add_tag_to_entry(entry_id, "fine").unwrap();
    assert_eq!(db.tags_in_use().unwrap().len(), 1);
    assert_eq!(db.tags_by_entry().unwrap()[&entry_id].len(), 1);

    db.conn
        .execute("INSERT INTO tags (name) VALUES (CAST(X'FF' AS TEXT))", [])
        .unwrap();
    db.conn
        .execute(
            "INSERT INTO diagram_tag_links (entry_id, tag_id) VALUES (?1, last_insert_rowid())",
            [entry_id],
        )
        .unwrap();

    assert!(db.tags_in_use().is_err());
    assert!(db.tags_by_entry().is_err());
    assert!(db.tags_for_entries(&[entry_id]).is_err());
    assert!(db.tags_for_entry(entry_id).is_err());
}

/// A legacy TEXT value in a numeric column is left out of the
/// range-filter bounds and named in the public result (one entry per value, with its design and
/// column), not skipped silently; a NULL is no value and is not reported. The sound design alone
/// sets the bounds. Fails when the public result of `get_attribute_ranges` omits the values.
#[test]
fn a_text_value_in_a_numeric_column_is_left_out_of_the_ranges_and_reported() {
    let (db, sound) = library_with_one_entry();
    let damaged = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Legacy".to_string(),
                url: "local://legacy.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    db.conn
        .execute(
            "INSERT INTO diagram_details (entry_id, page_url, refractive_index, lw_ratio, volume, facets)
             VALUES (?1, '', 1.5, 1.1, 0.3, 57)",
            [sound],
        )
        .unwrap();
    assert_eq!(
        db.get_attribute_ranges().unwrap().left_out,
        [] as [DamagedRow; 0],
        "the control: sound values are complete"
    );
    db.conn
        .execute(
            "INSERT INTO diagram_details (entry_id, page_url, refractive_index, lw_ratio, volume, facets)
             VALUES (?1, '', 'about 1.6', NULL, 0.9, 'many')",
            [damaged],
        )
        .unwrap();

    let ranges = db.get_attribute_ranges().unwrap();
    let value = |column: &str| DamagedRow {
        entry_id: damaged,
        item: DamagedItem::Value {
            column: column.to_string(),
        },
    };
    assert_eq!(
        ranges.left_out,
        [value("refractive_index"), value("facets")]
    );
    assert_eq!(ranges.ri, (1.5, 1.5));
    assert_eq!(ranges.facets, (57, 57));
    assert_eq!(ranges.volume.0, 0.3);
}
