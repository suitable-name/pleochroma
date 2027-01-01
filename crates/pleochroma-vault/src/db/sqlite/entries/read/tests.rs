//! Tests of the entry reads (`read.rs`): concave counts, the numeric round trip, the lite
//! metadata read and the revision stamp.

use super::*;
use crate::model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry};

fn temp_db() -> crate::db::sqlite::tests::fixtures::TempDb {
    crate::db::sqlite::tests::fixtures::temp_db("entry_read")
}

fn add_entry_with_detail(db: &Database) -> i64 {
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Read Test".to_string(),
                url: "local://read-test.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    db.save_diagram_detail(&FacetingDiagramDetail::default(), entry_id)
        .unwrap();
    entry_id
}

/// An attachment names the design it belongs to, so a server can assemble a stored
/// design file from its row; an unknown attachment names none.
#[test]
fn an_attachment_names_the_design_it_belongs_to() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            attached_files: vec![crate::model::file::AttachedFile {
                name: "a.pdf".to_string(),
                url: String::new(),
                content: b"%PDF".to_vec(),
            }],
            ..FacetingDiagramDetail::default()
        },
        entry_id,
    )
    .unwrap();
    let meta = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
    let id = meta.attached_files[0].id;
    assert_eq!(db.attachment_entry_id(id).unwrap(), Some(entry_id));
    assert_eq!(db.attachment_entry_id(id + 1_000).unwrap(), None);
}

/// An export reads a file only by its design, id and name, and completes a stored design file.
#[test]
fn an_export_reads_only_the_designs_own_file() {
    use crate::local::{LOCAL_SOURCE_ID, import_native_design, surface_design_text};
    use crate::model::file::AttachedFile;
    use pleochroma_formats::native::design::{self, AttachmentBlob, AttachmentRole};

    let db = temp_db();
    let save = |title: &str, name: &str, content: &[u8]| {
        db.save_design(
            &FacetingDiagramEntry {
                title: title.to_owned(),
                url: format!("local://{title}.asc"),
                design_id: String::new(),
            },
            &FacetingDiagramDetail {
                attached_files: vec![AttachedFile {
                    name: name.to_owned(),
                    url: String::new(),
                    content: content.to_vec(),
                }],
                ..FacetingDiagramDetail::default()
            },
            LOCAL_SOURCE_ID,
        )
        .unwrap()
    };
    let id_of = |entry: i64, name: &str| {
        let meta = db.get_diagram_full_meta(entry).unwrap().unwrap();
        meta.attached_files
            .iter()
            .find(|file| file.name == name)
            .expect("the file is listed")
            .id
    };
    let read = |entry: i64, id: i64, name: &str| {
        Database::attachment_for_export(&db.conn, entry, id, name)
    };

    let one = save("one", "a.pdf", b"%PDF");
    let two = save("two", "b.pdf", b"%PDF-b");
    let a = id_of(one, "a.pdf");
    assert_eq!(read(one, a, "a.pdf").unwrap(), Some(b"%PDF".to_vec()));
    assert_eq!(read(one, id_of(two, "b.pdf"), "b.pdf").unwrap(), None);
    assert_eq!(read(one, a, "x.pdf").unwrap(), None);
    assert_eq!(read(one, 9999, "a.pdf").unwrap(), None);

    let text = design::to_string(
        &design::parse(&surface_design_text(false))
            .expect("parses")
            .with_attachments(&[AttachmentBlob::new(
                "big.pdf",
                AttachmentRole::Pdf,
                vec![b'%'; 4096],
            )]),
    )
    .expect("serializes");
    let imported = import_native_design("big.psdd", text.as_bytes()).expect("imports");
    let three = db
        .save_design(&imported.entry, &imported.detail, LOCAL_SOURCE_ID)
        .unwrap();
    let whole = read(three, id_of(three, "big.psdd"), "big.psdd")
        .unwrap()
        .expect("the design file");
    let (_, blobs) =
        design::parse_verified(std::str::from_utf8(&whole).expect("text")).expect("reads");
    let names: Vec<&str> = blobs.iter().map(|blob| blob.name.as_str()).collect();
    assert_eq!(names, ["big.pdf"]);

    let four = save("bad", "bad.psdd", b"x");
    db.conn
        .execute(
            "UPDATE attached_files SET content = X'FF' WHERE name = 'bad.psdd'",
            [],
        )
        .unwrap();
    let error = read(four, id_of(four, "bad.psdd"), "bad.psdd").expect_err("not text");
    assert_eq!(error.to_string(), "the stored design file is not UTF-8 text");
}

#[test]
fn entry_concave_counts_reads_the_stored_tiers_and_facets() {
    let db = temp_db();
    let planar = add_entry_with_detail(&db);
    assert_eq!(db.entry_concave_counts(planar).unwrap(), (0, 0));

    let scooped = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Scooped".to_string(),
                url: "local://scooped.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    assert_eq!(
        db.entry_concave_counts(scooped).unwrap(),
        (0, 0),
        "no detail row"
    );
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            concave_tiers: 2,
            concave_facets: 12,
            ..Default::default()
        },
        scooped,
    )
    .unwrap();
    assert_eq!(db.entry_concave_counts(scooped).unwrap(), (2, 12));
    assert_eq!(db.entry_concave_counts(planar).unwrap(), (0, 0));
    drop(db);
}

/// A double that needs all 17 significant digits to be told apart from its
/// neighbours: `0.1 + 0.2`, which is `0.30000000000000004`.
fn seventeen_digit_value() -> f64 {
    0.1 + 0.2
}

#[test]
fn a_stored_double_with_seventeen_significant_digits_reads_back_bit_for_bit() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    let value = seventeen_digit_value();
    assert_ne!(
        format!("{value:.14}").parse::<f64>().unwrap().to_bits(),
        value.to_bits(),
        "the fixture must not survive 15 significant digits"
    );
    // Bound as a double, so SQLite stores exactly these bits (a TEXT bind would go
    // through SQLite's own decimal parser instead).
    db.conn
        .execute(
            "UPDATE diagram_details SET refractive_index = ?1, lw_ratio = ?1, volume = ?1,
                 hw_ratio = ?1, tw_ratio = ?1, uw_ratio = ?1, pw_ratio = ?1, cw_ratio = ?1
             WHERE entry_id = ?2",
            params![value, entry_id],
        )
        .unwrap();

    let full = db.get_diagram_full(entry_id).unwrap().unwrap();
    let meta = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
    let read_back = |text: Option<&str>| text.unwrap().parse::<f64>().unwrap().to_bits();
    for (name, full_text, meta_text) in [
        (
            "refractive_index",
            &full.refractive_index,
            &meta.refractive_index,
        ),
        ("lw_ratio", &full.lw_ratio, &meta.lw_ratio),
        ("volume", &full.volume, &meta.volume),
        ("hw_ratio", &full.hw_ratio, &meta.hw_ratio),
        ("tw_ratio", &full.tw_ratio, &meta.tw_ratio),
        ("uw_ratio", &full.uw_ratio, &meta.uw_ratio),
        ("pw_ratio", &full.pw_ratio, &meta.pw_ratio),
        ("cw_ratio", &full.cw_ratio, &meta.cw_ratio),
    ] {
        assert_eq!(read_back(full_text.as_deref()), value.to_bits(), "{name}");
        assert_eq!(read_back(meta_text.as_deref()), value.to_bits(), "{name}");
    }

    drop(db);
}

#[test]
fn an_integral_double_keeps_its_point_zero_and_a_null_stays_none() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    db.conn
        .execute(
            "UPDATE diagram_details SET hw_ratio = 1.0, refractive_index = 2.417
             WHERE entry_id = ?1",
            params![entry_id],
        )
        .unwrap();

    let full = db.get_diagram_full(entry_id).unwrap().unwrap();
    assert_eq!(full.hw_ratio.as_deref(), Some("1.0"));
    assert_eq!(full.refractive_index.as_deref(), Some("2.417"));
    assert_eq!(full.cw_ratio, None);

    drop(db);
}

#[test]
fn a_non_numeric_text_value_in_a_real_column_passes_through_unchanged() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    db.conn
        .execute(
            "UPDATE diagram_details SET lw_ratio = 'v2-updated' WHERE entry_id = ?1",
            params![entry_id],
        )
        .unwrap();

    let full = db.get_diagram_full(entry_id).unwrap().unwrap();
    assert_eq!(full.lw_ratio.as_deref(), Some("v2-updated"));

    drop(db);
}

#[test]
fn format_real_writes_the_shortest_round_trip_text() {
    assert_eq!(format_real(1.762), "1.762");
    assert_eq!(format_real(2.0), "2.0");
    assert_eq!(format_real(-0.5), "-0.5");
    assert_eq!(format_real(seventeen_digit_value()), "0.30000000000000004");
    assert_eq!(format_real(1.0e-7), "0.0000001");
}

/// A design with an image BLOB, a ratio, one angle row and one attachment.
fn add_entry_with_image(db: &Database) -> i64 {
    let entry_id = add_entry_with_detail(db);
    db.conn
        .execute(
            "UPDATE diagram_details SET diagram_image_name = 'figure.png',
                 diagram_image_data = ?1, hw_ratio = 1.25, refractive_index = 1.762
             WHERE entry_id = ?2",
            params![vec![7_u8; 4096], entry_id],
        )
        .unwrap();
    let detail_id: i64 = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |row| row.get(0),
        )
        .unwrap();
    db.conn
        .execute(
            "INSERT INTO angle_settings
                 (order_idx, detail_id, facet, angle, index_val, notes)
             VALUES (0, ?1, 'P1', '43.00', '96', 'first')",
            params![detail_id],
        )
        .unwrap();
    db.conn
        .execute(
            "INSERT INTO attached_files (detail_id, name, url, content)
             VALUES (?1, 'design.psdd', 'local://design.psdd', ?2)",
            params![detail_id, vec![1_u8; 300]],
        )
        .unwrap();
    entry_id
}

#[test]
fn the_lite_metadata_read_reports_the_image_without_loading_it() {
    let db = temp_db();
    let entry_id = add_entry_with_image(&db);

    let full = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
    assert_eq!(full.diagram_image_data.as_ref().map(Vec::len), Some(4096));
    let (lite, has_image) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();
    assert!(has_image);
    assert!(lite.diagram_image_data.is_none());

    // Every other field is the same record: compare the whole Debug form with the
    // image zeroed on the full side.
    let mut full_without_image = full;
    full_without_image.diagram_image_data = None;
    assert_eq!(format!("{lite:?}"), format!("{full_without_image:?}"));
    assert_eq!(lite.attached_files.len(), 1);
    assert_eq!(lite.attached_files[0].size, 300);
    assert_eq!(lite.angle_settings.len(), 1);

    drop(db);
}

#[test]
fn the_lite_metadata_read_says_no_image_when_there_is_none_or_no_detail_row() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    let (lite, has_image) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();
    assert!(!has_image);
    assert!(lite.diagram_image_data.is_none());

    let bare = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "No detail".to_string(),
                url: "local://no-detail.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    let (_, bare_has_image) = db.get_diagram_full_meta_lite(bare).unwrap().unwrap();
    assert!(!bare_has_image);
    assert!(
        db.get_diagram_full_meta_lite(bare + 1000)
            .unwrap()
            .is_none()
    );

    drop(db);
}

#[test]
fn the_lite_sql_differs_from_the_full_sql_only_in_the_image_column() {
    assert_eq!(
        RECORD_ROW_SQL.replace(
            "dd.diagram_image_data",
            "(dd.diagram_image_data IS NOT NULL)"
        ),
        RECORD_ROW_LITE_SQL
    );
}

#[test]
fn entry_updated_at_reads_the_stamp_and_errors_for_a_missing_entry() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    assert!(db.entry_updated_at(entry_id).unwrap().is_some());

    db.conn
        .execute(
            "UPDATE diagram_entries SET updated_at = NULL WHERE id = ?1",
            params![entry_id],
        )
        .unwrap();
    assert_eq!(db.entry_updated_at(entry_id).unwrap(), None);
    assert!(db.entry_updated_at(entry_id + 1000).is_err());

    drop(db);
}

#[test]
fn two_edits_in_the_same_second_strictly_advance_the_revision_stamp() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    db.rename_diagram_entry(entry_id, "First").unwrap();
    let first = db.entry_updated_at(entry_id).unwrap().unwrap();
    db.rename_diagram_entry(entry_id, "Second").unwrap();
    let second = db.entry_updated_at(entry_id).unwrap().unwrap();
    assert!(second > first);

    drop(db);
}

/// The record with design files holds only the design files of the row; the bytes of its PDFs
/// and pictures are never read, and everything else is the full record.
#[test]
fn the_design_files_loader_never_selects_other_content() {
    let db = temp_db();
    let entry_id = add_entry_with_image(&db);
    let detail_id: i64 = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |row| row.get(0),
        )
        .unwrap();
    for (name, content) in [("paper.pdf", vec![9_u8; 5000]), ("a.ASC", vec![2_u8; 40])] {
        db.conn
            .execute(
                "INSERT INTO attached_files (detail_id, name, url, content)
                 VALUES (?1, ?2, '', ?3)",
                params![detail_id, name, content],
            )
            .unwrap();
    }

    let full = db.get_diagram_full(entry_id).unwrap().unwrap();
    let slim = db.get_diagram_with_design_files(entry_id).unwrap().unwrap();
    let names = |record: &crate::model::entry::FullDiagramRecord| -> Vec<String> {
        record
            .attached_files
            .iter()
            .map(|f| f.name.clone())
            .collect()
    };
    assert_eq!(names(&full), ["design.psdd", "paper.pdf", "a.ASC"]);
    assert_eq!(
        names(&slim),
        ["design.psdd", "a.ASC"],
        "the PDF is left out"
    );
    assert_eq!(slim.attached_files[0].content, vec![1_u8; 300]);
    assert_eq!(slim.attached_files[1].content, vec![2_u8; 40]);

    let mut rest = full;
    rest.attached_files = slim.attached_files.clone();
    assert_eq!(format!("{rest:?}"), format!("{slim:?}"));

    assert!(
        db.get_diagram_with_design_files(entry_id + 1000)
            .unwrap()
            .is_none()
    );

    drop(db);
}

/// Every stored attachment row of `detail_id` as raw values: what a refused write must leave.
fn stored_files(db: &Database, detail_id: i64) -> Vec<(i64, Vec<u8>, Vec<u8>)> {
    let mut stmt = db
        .conn
        .prepare(
            "SELECT id, CAST(name AS BLOB), CAST(content AS BLOB) FROM attached_files
             WHERE detail_id = ?1 ORDER BY id",
        )
        .unwrap();
    stmt.query_map(params![detail_id], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// The damaged rows an error carries; panics for any other failure.
fn damaged_of(error: &anyhow::Error) -> Vec<DamagedRow> {
    error
        .downcast_ref::<DamagedRows>()
        .unwrap_or_else(|| panic!("not a damaged-rows error: {error:#}"))
        .rows
        .clone()
}

/// With one sound and one damaged attachment (and one of each angle
/// row), browsing returns the sound rows and names the damaged ones, while every full read and
/// every rewrite fails and leaves the stored bytes as they were. A sound design is the control.
/// Fails when the metadata read leaves a row out without naming it, or a full read or save drops
/// it.
#[test]
fn a_damaged_row_marks_browsing_incomplete_and_stops_full_reads_and_rewrites() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    let detail_id: i64 = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |row| row.get(0),
        )
        .unwrap();
    db.conn
        .execute_batch(&format!(
            "INSERT INTO attached_files (id, detail_id, name, url, content)
                 VALUES (11, {detail_id}, 'ok.asc', '', X'01');
             INSERT INTO angle_settings (id, detail_id, order_idx, facet, angle, index_val, notes)
                 VALUES (21, {detail_id}, 0, 'P1', '41', '0', '');"
        ))
        .unwrap();

    // Control: the sound design is complete and every full read works.
    let sound = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
    assert_eq!(sound.damaged, [] as [DamagedRow; 0]);
    assert!(db.get_diagram_full(entry_id).unwrap().is_some());
    assert!(
        db.get_diagram_with_design_files(entry_id)
            .unwrap()
            .is_some()
    );

    // A damaged name, a damaged content of a file a re-import does not load, and a damaged
    // angle row.
    db.conn
        .execute_batch(&format!(
            "INSERT INTO attached_files (id, detail_id, name, url, content)
                 VALUES (12, {detail_id}, X'ff', '', X'02'), (13, {detail_id}, 'b.pdf', '', 'text');
             INSERT INTO angle_settings (id, detail_id, order_idx, facet, angle, index_val, notes)
                 VALUES (22, {detail_id}, 1, X'ff', '41', '0', '');"
        ))
        .unwrap();
    let expected = [
        DamagedItem::AngleSetting { id: 22 },
        DamagedItem::Attachment { id: 12, name: None },
        DamagedItem::Attachment {
            id: 13,
            name: Some("b.pdf".to_string()),
        },
    ]
    .map(|item| DamagedRow { entry_id, item });
    let before = stored_files(&db, detail_id);

    let meta = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
    assert_eq!(meta.damaged, expected);
    assert_eq!(meta.attached_files.len(), 1);
    assert_eq!(meta.attached_files[0].name, "ok.asc");
    assert_eq!(meta.angle_settings.len(), 1);
    let (lite, _) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();
    assert_eq!(lite.damaged, expected);

    assert_eq!(
        damaged_of(&db.get_diagram_full(entry_id).unwrap_err()),
        expected
    );
    assert_eq!(
        damaged_of(&db.get_diagram_with_design_files(entry_id).unwrap_err()),
        expected
    );
    let replacement = FacetingDiagramDetail::default();
    assert_eq!(
        damaged_of(&db.save_diagram_detail(&replacement, entry_id).unwrap_err()),
        expected
    );
    let entry = FacetingDiagramEntry {
        title: "Replaced".to_string(),
        url: "local://read-test.asc".to_string(),
        design_id: String::new(),
    };
    assert!(
        db.save_design(&entry, &replacement, "local-import")
            .is_err()
    );
    assert_eq!(stored_files(&db, detail_id), before, "the bytes survive");
    let title: String = db
        .conn
        .query_row("SELECT title FROM diagram_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(title, "Read Test", "the whole save rolled back");

    drop(db);
}

/// One attachment row, as stored.
#[derive(Debug, PartialEq, Eq)]
struct RawFile {
    id: i64,
    name_type: String,
    name: Vec<u8>,
    content_type: String,
    content: Vec<u8>,
}

/// What a refused write must leave of a design: its title, its attachment rows and the ids of
/// its angle rows, read without any loader of the library.
#[derive(Debug, PartialEq, Eq)]
struct RawDesign {
    title: String,
    files: Vec<RawFile>,
    angles: Vec<i64>,
}

fn raw_design(db: &Database, entry_id: i64) -> RawDesign {
    let title = db
        .conn
        .query_row(
            "SELECT title FROM diagram_entries WHERE id = ?1",
            params![entry_id],
            |row| row.get(0),
        )
        .unwrap();
    let mut stmt = db
        .conn
        .prepare(
            "SELECT id, typeof(name), CAST(name AS BLOB), typeof(content), CAST(content AS BLOB)
             FROM attached_files ORDER BY id",
        )
        .unwrap();
    let files = stmt
        .query_map([], |row| {
            Ok(RawFile {
                id: row.get(0)?,
                name_type: row.get(1)?,
                name: row.get(2)?,
                content_type: row.get(3)?,
                content: row.get(4)?,
            })
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut stmt = db
        .conn
        .prepare("SELECT id FROM angle_settings ORDER BY id")
        .unwrap();
    let angles = stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    RawDesign {
        title,
        files,
        angles,
    }
}

/// A design with the sound angle row 21 and the sound attachment 11, plus the attachment row
/// `extra` (the values after `id, detail_id`), if any.
fn attachment_case(extra: Option<&str>) -> (crate::db::sqlite::tests::fixtures::TempDb, i64) {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    let detail_id: i64 = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |row| row.get(0),
        )
        .unwrap();
    db.conn
        .execute_batch(&format!(
            "INSERT INTO attached_files (id, detail_id, name, url, content)
                 VALUES (11, {detail_id}, 'ok.asc', '', X'01');
             INSERT INTO angle_settings (id, detail_id, order_idx, facet, angle, index_val, notes)
                 VALUES (21, {detail_id}, 0, 'P1', '41', '0', '');"
        ))
        .unwrap();
    if let Some(values) = extra {
        db.conn
            .execute_batch(&format!(
                "INSERT INTO attached_files (id, detail_id, name, url, content)
                     VALUES ({values});",
                values = values.replace("DETAIL", &detail_id.to_string())
            ))
            .unwrap();
    }
    (db, entry_id)
}

/// The two damaged attachments, each alone: the extra row and how the library names it.
fn lone_damaged_attachments() -> [(&'static str, DamagedItem); 2] {
    [
        (
            "12, DETAIL, X'ff', '', X'02'",
            DamagedItem::Attachment { id: 12, name: None },
        ),
        (
            "13, DETAIL, 'b.pdf', '', 'text'",
            DamagedItem::Attachment {
                id: 13,
                name: Some("b.pdf".to_string()),
            },
        ),
    ]
}

/// One damaged attachment beside sound angles is named by both metadata reads and stops both
/// strict reads, also the one that would leave a PDF out. Fails when damage only counts beside a
/// damaged angle row.
#[test]
fn one_damaged_attachment_is_named_and_stops_the_strict_reads() {
    for (values, item) in lone_damaged_attachments() {
        let (db, entry_id) = attachment_case(Some(values));
        let before = raw_design(&db, entry_id);
        let expected = [DamagedRow { entry_id, item }];

        let meta = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
        let (lite, _) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();
        for listed in [&meta, &lite] {
            assert_eq!(listed.damaged, expected, "{values}");
            assert_eq!(listed.attached_files.len(), 1, "{values}");
            assert_eq!(listed.attached_files[0].name, "ok.asc", "{values}");
            assert_eq!(listed.angle_settings.len(), 1, "{values}");
        }
        assert_eq!(
            damaged_of(&db.get_diagram_full(entry_id).unwrap_err()),
            expected,
            "{values}"
        );
        assert_eq!(
            damaged_of(&db.get_diagram_with_design_files(entry_id).unwrap_err()),
            expected,
            "{values}"
        );
        assert_eq!(raw_design(&db, entry_id), before, "{values}");
    }

    let (db, entry_id) = attachment_case(None);
    let meta = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
    assert_eq!(meta.damaged, [] as [DamagedRow; 0]);
    assert!(db.get_diagram_full(entry_id).unwrap().is_some());
    assert!(
        db.get_diagram_with_design_files(entry_id)
            .unwrap()
            .is_some()
    );
}

/// Both replacing writes refuse a design with one damaged attachment and leave every stored
/// value; the sound twin takes the same writes. Fails when a write only looks at angle rows.
#[test]
fn one_damaged_attachment_stops_both_replacing_writes() {
    let replacement = FacetingDiagramDetail::default();
    let renamed = FacetingDiagramEntry {
        title: "Replaced".to_string(),
        url: "local://read-test.asc".to_string(),
        design_id: String::new(),
    };
    for (values, item) in lone_damaged_attachments() {
        let (db, entry_id) = attachment_case(Some(values));
        let before = raw_design(&db, entry_id);
        let expected = [DamagedRow { entry_id, item }];

        let error = db
            .save_diagram_detail(&replacement, entry_id)
            .unwrap_err();
        assert_eq!(damaged_of(&error), expected, "{values}");
        assert_eq!(raw_design(&db, entry_id), before, "{values}");

        let error = db
            .save_design(&renamed, &replacement, "local-import")
            .unwrap_err();
        assert_eq!(damaged_of(&error), expected, "{values}");
        assert_eq!(raw_design(&db, entry_id), before, "{values}");
    }

    let (db, entry_id) = attachment_case(None);
    db.save_diagram_detail(&replacement, entry_id).unwrap();
    assert_eq!(raw_design(&db, entry_id).files, [] as [RawFile; 0]);

    let (db, entry_id) = attachment_case(None);
    let saved = db
        .save_design(&renamed, &replacement, "local-import")
        .unwrap();
    assert_eq!(saved, entry_id);
    assert_eq!(raw_design(&db, entry_id).title, "Replaced");
}

/// The batch stamp read equals the per-entry read, and an id with
/// no row is absent from the map.
#[test]
fn the_batch_stamp_read_matches_the_single_read() {
    let db = temp_db();
    let entry_id = add_entry_with_detail(&db);
    let batch = db.entries_updated_at(&[entry_id, entry_id + 1000]).unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[&entry_id], db.entry_updated_at(entry_id).unwrap());
    assert!(db.entries_updated_at(&[]).unwrap().is_empty());
}
