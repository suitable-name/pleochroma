//! Tests of `save_diagram_detail`, `update_diagram_metadata` and `get_derived_from_title`.
//!
//! They cover a design's
//! full detail row round-tripping its designer-split/competition fields, and the trap
//! `update_diagram_metadata` exists to avoid (a narrow edit must never zero a column
//! outside `MetadataUpdate` or disturb child rows).

use super::{super::*, fixtures::temp_db_path};

mod patch;

/// The designer, citation, file and category fields must survive a `save_diagram_detail`
/// round trip into their typed columns. `shape_category` is an `Option<String>` bound into
/// an INTEGER column, so this pins down that it lands as a number, not text.
#[test]
fn save_diagram_detail_persists_the_designer_split_and_competition_fields() {
    let path = temp_db_path("designer_split_roundtrip");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let entry = FacetingDiagramEntry {
        title: "Utopia".to_string(),
        url: "https://facetdiagrams.org/diagramus/utopia/".to_string(),
        design_id: String::new(),
    };
    let entry_id = db
        .save_diagram_entry(&entry, LEGACY_SOURCE_ID)
        .expect("save entry");
    let detail = FacetingDiagramDetail {
        designer_info: Some("Capps, Jerry; Lapidary Journal, May 1994, p95".to_string()),
        designer: Some("Capps, Jerry".to_string()),
        source_citation: Some("Lapidary Journal, May 1994, p95".to_string()),
        pdf_file: Some("2002SSCMasters.pdf".to_string()),
        gem_file: None,
        shape_category: Some("5".to_string()),
        ..Default::default()
    };
    db.save_diagram_detail(&detail, entry_id)
        .expect("save detail");

    let (designer, citation, pdf, gem, category) = db
        .conn
        .query_row(
            "SELECT designer, source_citation, pdf_file, gem_file, shape_category
                 FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            },
        )
        .expect("read back detail");

    assert_eq!(designer.as_deref(), Some("Capps, Jerry"));
    assert_eq!(citation.as_deref(), Some("Lapidary Journal, May 1994, p95"));
    assert_eq!(pdf.as_deref(), Some("2002SSCMasters.pdf"));
    assert_eq!(gem, None);
    // Read back as an integer, not the "5" string that went in.
    assert_eq!(category, Some(5));
}

/// `get_derived_from_title` resolves the recorded source row's id and title, returns `None`
/// when nothing is recorded, and returns `None` (not an error) when the source row has
/// been deleted. No `FOREIGN KEY` backs this column; see `migrate_diagram_entries_provenance`.
#[test]
fn get_derived_from_title_resolves_the_source_rows_id_and_title() {
    let path = temp_db_path("derived_from_title");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");

    let source = FacetingDiagramEntry {
        title: "Original Round Brilliant".to_string(),
        url: "local://original.asc".to_string(),
        design_id: String::new(),
    };
    let source_id = db
        .save_diagram_entry(&source, LEGACY_SOURCE_ID)
        .expect("save source entry");

    let derived = FacetingDiagramEntry {
        title: "Original Round Brilliant (edited)".to_string(),
        url: "local://original-edited.asc".to_string(),
        design_id: String::new(),
    };
    let derived_id = db
        .save_diagram_entry(&derived, LEGACY_SOURCE_ID)
        .expect("save derived entry");

    // Nothing recorded yet.
    assert_eq!(db.get_derived_from_title(derived_id).unwrap(), None);

    db.set_derived_from_entry_id(derived_id, Some(source_id))
        .expect("record provenance");
    assert_eq!(
        db.get_derived_from_title(derived_id).unwrap(),
        Some((source_id, "Original Round Brilliant".to_string()))
    );

    // A dangling reference (source since deleted) must read back as `None`.
    db.conn
        .execute(
            "DELETE FROM diagram_entries WHERE id = ?1",
            params![source_id],
        )
        .expect("delete source row");
    assert_eq!(db.get_derived_from_title(derived_id).unwrap(), None);
}

/// Every `diagram_details` column that [`MetadataUpdate`] does not cover (the concave
/// columns included, at non-zero values). Each must survive
/// a metadata edit byte for byte, including fields `FullDiagramRecord` does not expose.
/// See `update_diagram_metadata`'s doc comment for the trap this guards against.
type UntouchedDetailColumnsRow = (
    String,          // page_url
    Option<String>,  // diagram_image_name
    Option<Vec<u8>>, // diagram_image_data
    Option<String>,  // competition_diagram
    Option<f64>,     // tw_ratio
    Option<f64>,     // uw_ratio
    Option<String>,  // designer
    Option<String>,  // source_citation
    Option<String>,  // pdf_file
    Option<String>,  // gem_file
    Option<i64>,     // shape_category
    (i64, i64),      // concave_tiers, concave_facets (a pair: a tuple holds 12 at most to compare)
);

/// `(hw_ratio, cw_ratio, pw_ratio, symmetry_order, mirror_symmetry)` spot-check row.
type RatioAndSymmetrySpotCheckRow = (
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<i64>,
    Option<bool>,
);

fn read_untouched_detail_columns(db: &Database, entry_id: i64) -> UntouchedDetailColumnsRow {
    db.conn
        .query_row(
            "SELECT page_url, diagram_image_name, diagram_image_data, competition_diagram,
                    tw_ratio, uw_ratio, designer, source_citation, pdf_file, gem_file, shape_category,
                    concave_tiers, concave_facets
             FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    (r.get(11)?, r.get(12)?),
                ))
            },
        )
        .expect("read untouched diagram_details columns")
}

/// A detail with every field set, one angle row and one attached file, the concave counts
/// non-zero so a narrow edit that reset them to their default 0 would be seen.
fn fully_populated_detail() -> FacetingDiagramDetail {
    FacetingDiagramDetail {
        page_url: "https://facetdiagrams.org/diagramus/utopia-narrow/".to_string(),
        diagram_image_name: Some("utopia.svg".to_string()),
        diagram_image_data: Some(vec![1, 2, 3, 4]),
        angle_settings_table: vec![crate::model::angle::AngleSetting {
            order_index: 0,
            facet: "T".to_string(),
            angle: "0".to_string(),
            index: "-".to_string(),
            notes: String::new(),
            ..Default::default()
        }],
        attached_files: vec![crate::model::file::AttachedFile {
            name: "utopia.asc".to_string(),
            url: String::new(),
            content: b"original bytes, must survive untouched".to_vec(),
        }],
        competition_diagram: Some("2002SSCMasters".to_string()),
        lw_ratio: Some("1.05".to_string()),
        refractive_index: Some("2.417".to_string()),
        index_gear: Some("96".to_string()),
        volume: Some("0.42".to_string()),
        facets_count: Some("57+8".to_string()),
        shape: Some("Round".to_string()),
        designer_info: Some("Capps, Jerry; Lapidary Journal, May 1994, p95".to_string()),
        hw_ratio: Some("0.61".to_string()),
        tw_ratio: Some("0.55".to_string()),
        uw_ratio: Some("0.12".to_string()),
        pw_ratio: Some("0.44".to_string()),
        cw_ratio: Some("0.17".to_string()),
        symmetry_order: Some("8".to_string()),
        mirror_symmetry: Some(true),
        designer: Some("Capps, Jerry".to_string()),
        source_citation: Some("Lapidary Journal, May 1994, p95".to_string()),
        pdf_file: Some("2002SSCMasters.pdf".to_string()),
        gem_file: Some("utopia.gem".to_string()),
        shape_category: Some("5".to_string()),
        concave_tiers: 2,
        concave_facets: 14,
    }
}

/// The angle row count of `detail_id`, and the id and bytes of its one attached file.
fn read_child_rows(db: &Database, detail_id: i64) -> (i64, i64, Vec<u8>) {
    let angles: i64 = db
        .conn
        .query_row(
            "SELECT COUNT(*) FROM angle_settings WHERE detail_id = ?1",
            params![detail_id],
            |r| r.get(0),
        )
        .unwrap();
    let (file_id, content): (i64, Vec<u8>) = db
        .conn
        .query_row(
            "SELECT id, content FROM attached_files WHERE detail_id = ?1",
            params![detail_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    (angles, file_id, content)
}

/// Pins down the trap `update_diagram_metadata` exists to avoid: a fully-populated
/// detail row gets one narrow call that changes exactly two fields (`shape`,
/// `refractive_index`) and resubmits every other `MetadataUpdate` field unchanged,
/// as a pre-filled editor form would. Every column outside `MetadataUpdate` --
/// and `angle_settings`/`attached_files` entirely -- must come back byte-for-byte
/// identical; a regression to delete-and-reinsert would zero those columns or
/// change child rows' ids, either of which this test catches.
#[test]
fn update_diagram_metadata_touches_only_its_own_fields_and_nothing_else() {
    let path = temp_db_path("metadata_update_narrow");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let entry = FacetingDiagramEntry {
        title: "Utopia".to_string(),
        url: "https://facetdiagrams.org/diagramus/utopia-narrow/".to_string(),
        design_id: String::new(),
    };
    let entry_id = db
        .save_diagram_entry(&entry, LEGACY_SOURCE_ID)
        .expect("save entry");

    let original = fully_populated_detail();
    db.save_diagram_detail(&original, entry_id)
        .expect("save original detail");

    let before = read_untouched_detail_columns(&db, entry_id);
    assert_eq!(before.11, (2, 14), "the concave counts are stored");
    let detail_id: i64 = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    let (angle_count_before, attachment_id_before, attachment_content_before) =
        read_child_rows(&db, detail_id);

    let update = MetadataUpdate {
        designer_info: original.designer_info.clone(),
        shape: Some("Oval".to_string()),            // the actual edit
        refractive_index: Some("1.76".to_string()), // the actual edit
        index_gear: original.index_gear.clone(),
        facets_count: original.facets_count.clone(),
        symmetry_order: original.symmetry_order.clone(),
        mirror_symmetry: original.mirror_symmetry,
        lw_ratio: original.lw_ratio.clone(),
        hw_ratio: original.hw_ratio.clone(),
        cw_ratio: original.cw_ratio.clone(),
        pw_ratio: original.pw_ratio.clone(),
        volume: original.volume.clone(),
    };
    db.update_diagram_metadata(entry_id, &update)
        .expect("update metadata");

    let full = db.get_diagram_full(entry_id).unwrap().unwrap();
    assert_eq!(full.shape.as_deref(), Some("Oval"));
    assert_eq!(full.refractive_index.as_deref(), Some("1.76"));

    // Resubmitted MetadataUpdate fields must still read back unchanged.
    assert_eq!(full.designer_info, original.designer_info);
    assert_eq!(full.index_gear, original.index_gear);
    assert_eq!(full.facets_count, original.facets_count);
    assert_eq!(full.lw_ratio, original.lw_ratio);
    let (hw, cw, pw, sym, mirror): RatioAndSymmetrySpotCheckRow = db
        .conn
        .query_row(
            "SELECT hw_ratio, cw_ratio, pw_ratio, symmetry_order, mirror_symmetry
             FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert!((hw.unwrap() - 0.61).abs() < 1e-9);
    assert!((cw.unwrap() - 0.17).abs() < 1e-9);
    assert!((pw.unwrap() - 0.44).abs() < 1e-9);
    assert_eq!(sym, Some(8));
    assert_eq!(mirror, Some(true));

    // Every column outside MetadataUpdate must be byte-for-byte identical to before.
    assert_eq!(
        read_untouched_detail_columns(&db, entry_id),
        before,
        "update_diagram_metadata must not touch any diagram_details column outside MetadataUpdate"
    );

    // Never a delete-and-reinsert of children: same row count, same attachment id/bytes.
    let (angle_count_after, attachment_id_after, attachment_content_after) =
        read_child_rows(&db, detail_id);
    assert_eq!(angle_count_after, angle_count_before);
    assert_eq!(
        attachment_id_after, attachment_id_before,
        "attached_files row must not be deleted and reinserted (its id would change)"
    );
    assert_eq!(attachment_content_after, attachment_content_before);
}

#[test]
fn update_diagram_metadata_rejects_unknown_entry_id() {
    let path = temp_db_path("metadata_update_unknown");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let error = db
        .update_diagram_metadata(999_999, &MetadataUpdate::clear_all())
        .unwrap_err();
    assert!(error.downcast_ref::<DetailRowNotFound>().is_some());
}

/// A comma decimal (`1,76`) must be a hard error naming the field. It must never be stored
/// as TEXT in the REAL `refractive_index` column, and nothing is written.
#[test]
fn update_diagram_metadata_rejects_unparsable_numeric_text_naming_the_field() {
    let path = temp_db_path("metadata_update_bad_numeric");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Bad RI".to_string(),
                url: "local://bad-ri.asc".to_string(),
                design_id: String::new(),
            },
            LEGACY_SOURCE_ID,
        )
        .expect("save entry");
    db.save_diagram_detail(&FacetingDiagramDetail::default(), entry_id)
        .expect("save detail");

    let update = MetadataUpdate {
        refractive_index: Some("1,76".to_string()),
        ..MetadataUpdate::clear_all()
    };
    let err = db
        .update_diagram_metadata(entry_id, &update)
        .expect_err("a comma-decimal RI must be rejected, never silently stored as TEXT");
    assert!(
        format!("{err:#}").contains("refractive_index"),
        "error must name the offending field: {err:#}"
    );

    let stored: Option<f64> = db
        .conn
        .query_row(
            "SELECT refractive_index FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored, None,
        "the rejected edit must write nothing, not the raw text"
    );
}

/// `save_diagram_detail` binds the numeric fields as numbers: text that is not a plain
/// number becomes NULL, never a TEXT value (which would compare greater than every number
/// and pass every `>=` range filter), while a whole number written as `96.0` still lands as
/// the integer 96.
#[test]
fn save_diagram_detail_stores_unparsable_numeric_text_as_null() {
    let path = temp_db_path("detail_lenient_numeric");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Messy numbers".to_string(),
                url: "local://messy-numbers.asc".to_string(),
                design_id: String::new(),
            },
            LEGACY_SOURCE_ID,
        )
        .expect("save entry");
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            lw_ratio: Some("1,76".to_string()),
            refractive_index: Some("n/a".to_string()),
            volume: Some(String::new()),
            hw_ratio: Some(" 0.61 ".to_string()),
            index_gear: Some("96.0".to_string()),
            symmetry_order: Some("eight".to_string()),
            // A whole number far outside the i64 range: NULL, not a wrapped or saturated value.
            shape_category: Some("1e30".to_string()),
            ..Default::default()
        },
        entry_id,
    )
    .expect("save detail");

    let types: Vec<String> = db
        .conn
        .query_row(
            "SELECT typeof(lw_ratio), typeof(refractive_index), typeof(volume),
                    typeof(hw_ratio), typeof(index_gear), typeof(symmetry_order),
                    typeof(shape_category)
             FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| (0..7).map(|i| r.get(i)).collect(),
        )
        .expect("read column types");
    assert_eq!(
        types,
        ["null", "null", "null", "real", "integer", "null", "null"]
    );
    let stored_gear: i64 = db
        .conn
        .query_row(
            "SELECT index_gear FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored_gear, 96);
}

/// Changing `designer_info` clears the machine split of it (`designer`,
/// `source_citation`), so the search no longer finds the design under the old name; an edit
/// that leaves `designer_info` alone keeps the split.
#[test]
fn changing_the_designer_info_clears_the_split_designer_and_the_old_name_stops_matching() {
    let path = temp_db_path("metadata_update_designer");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Mirrored".to_string(),
                url: "https://example.test/mirrored".to_string(),
                design_id: String::new(),
            },
            LEGACY_SOURCE_ID,
        )
        .expect("save entry");
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            designer_info: Some("Smith, Jo; Gems Quarterly, 1994".to_string()),
            designer: Some("Smith, Jo".to_string()),
            source_citation: Some("Gems Quarterly, 1994".to_string()),
            ..Default::default()
        },
        entry_id,
    )
    .expect("save detail");
    let found = |term: &str| {
        db.search_diagrams(term, None, None, &RangeFilter::default())
            .expect("search")
            .len()
    };
    assert_eq!(found("Smith"), 1);

    // Same designer_info: the split stays.
    db.update_diagram_metadata(
        entry_id,
        &MetadataUpdate {
            designer_info: Some("Smith, Jo; Gems Quarterly, 1994".to_string()),
            shape: Some("Round".to_string()),
            ..MetadataUpdate::clear_all()
        },
    )
    .expect("update with the same designer_info");
    assert_eq!(found("Smith"), 1);

    db.update_diagram_metadata(
        entry_id,
        &MetadataUpdate {
            designer_info: Some("Smyth, Jo; Gems Quarterly, 1994".to_string()),
            ..MetadataUpdate::clear_all()
        },
    )
    .expect("correct the designer");
    assert_eq!(found("Smith"), 0, "the old name must not match any more");
    assert_eq!(found("Smyth"), 1);
    let (designer, citation): (Option<String>, Option<String>) = db
        .conn
        .query_row(
            "SELECT designer, source_citation FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((designer, citation), (None, None));
}

/// The detail edit and the revision-stamp bump are one transaction: when the bump cannot be
/// written the edit is rolled back and the error is returned.
#[test]
fn update_diagram_metadata_rolls_back_when_the_revision_stamp_cannot_advance() {
    let path = temp_db_path("metadata_update_atomic");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Atomic".to_string(),
                url: "local://atomic.asc".to_string(),
                design_id: String::new(),
            },
            LEGACY_SOURCE_ID,
        )
        .expect("save entry");
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            shape: Some("Round".to_string()),
            ..Default::default()
        },
        entry_id,
    )
    .expect("save detail");
    db.conn
        .execute_batch(
            "CREATE TEMP TRIGGER refuse_stamp BEFORE UPDATE OF updated_at ON diagram_entries
             BEGIN SELECT RAISE(ABORT, 'stamp refused'); END;",
        )
        .expect("create the trigger");

    let result = db.update_diagram_metadata(
        entry_id,
        &MetadataUpdate {
            shape: Some("Oval".to_string()),
            ..MetadataUpdate::clear_all()
        },
    );
    assert!(result.is_err(), "a refused stamp must fail the edit");
    let shape: Option<String> = db
        .conn
        .query_row(
            "SELECT shape FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        shape.as_deref(),
        Some("Round"),
        "the detail edit must roll back with the stamp"
    );
}

/// `save_diagram_entry` is one transaction. The upsert branch (the url is taken) updates the
/// row and then reads its id back; here a trigger moves the row's url when the update lands, so the
/// read-back finds nothing and the call fails after the update has run. The update must be rolled
/// back with it: on the autocommit code the new title, `design_id` and source were already
/// committed.
#[test]
fn save_diagram_entry_rolls_back_the_update_when_the_id_cannot_be_read_back() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let entry = |title: &str, design_id: &str| FacetingDiagramEntry {
        title: title.to_string(),
        url: "local://upsert.asc".to_string(),
        design_id: design_id.to_string(),
    };
    let id = db
        .save_diagram_entry(&entry("First", "d-1"), "source-a")
        .expect("save entry");
    db.conn
        .execute_batch(
            "CREATE TEMP TRIGGER move_url AFTER UPDATE OF title ON diagram_entries
             BEGIN UPDATE diagram_entries SET url = 'local://moved.asc' WHERE id = NEW.id; END;",
        )
        .expect("create the trigger");

    let result = db.save_diagram_entry(&entry("Second", "d-2"), "source-b");
    assert!(result.is_err(), "the id cannot be read back by the url");
    let (title, url, design_id, source_id): (String, String, String, String) = db
        .conn
        .query_row(
            "SELECT title, url, design_id, source_id FROM diagram_entries WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (
            title.as_str(),
            url.as_str(),
            design_id.as_str(),
            source_id.as_str()
        ),
        ("First", "local://upsert.asc", "d-1", "source-a"),
        "the update must roll back with the failed call"
    );
}

/// A blank hand-typed numeric field is a valid edit (clears the value) -- must not be
/// confused with unparsable garbage.
#[test]
fn update_diagram_metadata_treats_blank_numeric_text_as_clearing_the_value() {
    let path = temp_db_path("metadata_update_blank_numeric");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Blank RI".to_string(),
                url: "local://blank-ri.asc".to_string(),
                design_id: String::new(),
            },
            LEGACY_SOURCE_ID,
        )
        .expect("save entry");
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            refractive_index: Some("1.62".to_string()),
            ..Default::default()
        },
        entry_id,
    )
    .expect("save detail");

    let update = MetadataUpdate {
        refractive_index: Some(String::new()),
        ..MetadataUpdate::clear_all()
    };
    db.update_diagram_metadata(entry_id, &update)
        .expect("a blank field must clear the value, not error");

    let stored: Option<f64> = db
        .conn
        .query_row(
            "SELECT refractive_index FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, None);
}
