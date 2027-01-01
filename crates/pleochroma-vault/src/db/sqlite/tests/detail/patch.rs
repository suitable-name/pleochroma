//! Tests of `apply_metadata_patch`: every field goes to its own column with its own bit, and
//! what a patch does not name stays as it is.

use super::{fully_populated_detail, read_child_rows};
use crate::{
    db::sqlite::{
        Database, DetailRowNotFound, EntryNotFound,
        tests::fixtures::{TempDbPath, temp_db_path},
    },
    model::{
        detail::FacetingDiagramDetail,
        entry::FacetingDiagramEntry,
        field_set::FieldSet,
        metadata_patch::{FieldEdit, MetadataPatch},
    },
};
use anyhow::Result;
use rusqlite::{params, types::Value};

/// A library file and its guard, which removes the file again.
fn library(name: &str) -> (TempDbPath, Database) {
    let path = temp_db_path(name);
    let db = Database::new(Some(path.to_str().unwrap())).expect("create migrated db");
    (path, db)
}

fn entry(db: &Database, url: &str) -> i64 {
    let entry = FacetingDiagramEntry {
        title: "Before".to_owned(),
        url: url.to_owned(),
        design_id: String::new(),
    };
    db.save_diagram_entry(&entry, crate::local::LOCAL_SOURCE_ID)
        .expect("save entry")
}

fn design(db: &Database, url: &str, detail: &FacetingDiagramDetail) -> i64 {
    let id = entry(db, url);
    db.save_diagram_detail(detail, id).expect("save detail");
    id
}

/// One patch in a transaction of its own; an error rolls it back.
fn apply(db: &Database, id: i64, patch: &MetadataPatch) -> Result<FieldSet> {
    let tx = db.conn.unchecked_transaction()?;
    let changed = Database::apply_metadata_patch(&tx, id, patch)?;
    tx.commit()?;
    Ok(changed)
}

fn column(db: &Database, id: i64, name: &str) -> Value {
    let sql = if name == "title" {
        "SELECT title FROM diagram_entries WHERE id = ?1".to_owned()
    } else {
        format!("SELECT {name} FROM diagram_details WHERE entry_id = ?1")
    };
    db.conn
        .query_row(&sql, params![id], |row| row.get(0))
        .expect("read the column")
}

fn hand_edits(db: &Database, id: i64) -> FieldSet {
    db.get_diagram_full(id).unwrap().unwrap().hand_edits
}

fn shape_patch(shape: &str) -> MetadataPatch {
    MetadataPatch {
        shape: FieldEdit::Set(shape.to_owned()),
        ..MetadataPatch::default()
    }
}

type Case = (fn(&mut MetadataPatch), &'static str, Value, FieldSet);

/// One row per field and per way to change it.
fn cases() -> Vec<Case> {
    let mut cases = text_cases();
    cases.extend(whole_number_cases());
    cases.extend(ratio_cases());
    cases
}

/// The rows of the fields that hold a text.
fn text_cases() -> Vec<Case> {
    let text = |value: &str| Value::Text(value.to_owned());
    let designer = FieldSet::DESIGNER_INFO
        .with(FieldSet::DESIGNER)
        .with(FieldSet::SOURCE_CITATION);
    vec![
        (
            |p| p.designer_info = FieldEdit::Set("Grace".to_owned()),
            "designer_info",
            text("Grace"),
            designer,
        ),
        (
            |p| p.designer_info = FieldEdit::Clear,
            "designer_info",
            Value::Null,
            designer,
        ),
        (
            |p| p.shape = FieldEdit::Set("Oval".to_owned()),
            "shape",
            text("Oval"),
            FieldSet::SHAPE,
        ),
        (
            |p| p.shape = FieldEdit::Clear,
            "shape",
            Value::Null,
            FieldSet::SHAPE,
        ),
        (
            |p| p.facets_count = FieldEdit::Set("61+8".to_owned()),
            "facets_count",
            text("61+8"),
            FieldSet::FACETS_COUNT,
        ),
        (
            |p| p.facets_count = FieldEdit::Clear,
            "facets_count",
            Value::Null,
            FieldSet::FACETS_COUNT,
        ),
        (
            |p| p.title = Some("After".to_owned()),
            "title",
            text("After"),
            FieldSet::TITLE,
        ),
    ]
}

/// The rows of the numbers that are not ratios, and of the symmetry flag.
fn whole_number_cases() -> Vec<Case> {
    vec![
        (
            |p| p.refractive_index = FieldEdit::Set(1.76),
            "refractive_index",
            Value::Real(1.76),
            FieldSet::REFRACTIVE_INDEX,
        ),
        (
            |p| p.refractive_index = FieldEdit::Clear,
            "refractive_index",
            Value::Null,
            FieldSet::REFRACTIVE_INDEX,
        ),
        (
            |p| p.index_gear = FieldEdit::Set(80),
            "index_gear",
            Value::Integer(80),
            FieldSet::INDEX_GEAR,
        ),
        (
            |p| p.index_gear = FieldEdit::Clear,
            "index_gear",
            Value::Null,
            FieldSet::INDEX_GEAR,
        ),
        (
            |p| p.symmetry_order = FieldEdit::Set(6),
            "symmetry_order",
            Value::Integer(6),
            FieldSet::SYMMETRY_ORDER,
        ),
        (
            |p| p.symmetry_order = FieldEdit::Clear,
            "symmetry_order",
            Value::Null,
            FieldSet::SYMMETRY_ORDER,
        ),
        (
            |p| p.mirror_symmetry = FieldEdit::Set(false),
            "mirror_symmetry",
            Value::Integer(0),
            FieldSet::MIRROR_SYMMETRY,
        ),
        (
            |p| p.mirror_symmetry = FieldEdit::Clear,
            "mirror_symmetry",
            Value::Null,
            FieldSet::MIRROR_SYMMETRY,
        ),
    ]
}

/// The rows of the proportions and the volume.
fn ratio_cases() -> Vec<Case> {
    vec![
        (
            |p| p.lw_ratio = FieldEdit::Set(1.3),
            "lw_ratio",
            Value::Real(1.3),
            FieldSet::LW_RATIO,
        ),
        (
            |p| p.lw_ratio = FieldEdit::Clear,
            "lw_ratio",
            Value::Null,
            FieldSet::LW_RATIO,
        ),
        (
            |p| p.hw_ratio = FieldEdit::Set(0.7),
            "hw_ratio",
            Value::Real(0.7),
            FieldSet::HW_RATIO,
        ),
        (
            |p| p.hw_ratio = FieldEdit::Clear,
            "hw_ratio",
            Value::Null,
            FieldSet::HW_RATIO,
        ),
        (
            |p| p.cw_ratio = FieldEdit::Set(0.2),
            "cw_ratio",
            Value::Real(0.2),
            FieldSet::CW_RATIO,
        ),
        (
            |p| p.cw_ratio = FieldEdit::Clear,
            "cw_ratio",
            Value::Null,
            FieldSet::CW_RATIO,
        ),
        (
            |p| p.pw_ratio = FieldEdit::Set(0.5),
            "pw_ratio",
            Value::Real(0.5),
            FieldSet::PW_RATIO,
        ),
        (
            |p| p.pw_ratio = FieldEdit::Clear,
            "pw_ratio",
            Value::Null,
            FieldSet::PW_RATIO,
        ),
        (
            |p| p.volume = FieldEdit::Set(0.5),
            "volume",
            Value::Real(0.5),
            FieldSet::VOLUME,
        ),
        (
            |p| p.volume = FieldEdit::Clear,
            "volume",
            Value::Null,
            FieldSet::VOLUME,
        ),
    ]
}

#[test]
fn each_field_of_a_patch_is_written_cleared_or_kept() {
    for (index, (change, name, stored, bits)) in cases().into_iter().enumerate() {
        let (_path, db) = library(&format!("patch_field_{index}"));
        let id = design(&db, "local://field.asc", &fully_populated_detail());
        let before = db.entry_updated_at(id).unwrap();
        let mut patch = MetadataPatch::default();
        change(&mut patch);

        let changed = apply(&db, id, &patch).expect("the patch is written");

        assert_eq!(column(&db, id, name), stored, "{index} {name}");
        assert_eq!(changed, bits, "{index} {name}");
        assert_eq!(hand_edits(&db, id), bits, "{index} {name}");
        assert!(db.entry_updated_at(id).unwrap() > before, "{index} {name}");
        if name == "facets_count" {
            let split = (column(&db, id, "facets"), column(&db, id, "girdle_facets"));
            let expected = if stored == Value::Null {
                (Value::Null, Value::Null)
            } else {
                (Value::Integer(61), Value::Integer(8))
            };
            assert_eq!(split, expected);
        }
    }
}

/// `(typeof, quote)` of every column of the detail row.
fn dump(db: &Database, id: i64) -> Vec<(String, String)> {
    let mut statement = db
        .conn
        .prepare("SELECT name FROM pragma_table_info('diagram_details')")
        .unwrap();
    let columns: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    columns
        .iter()
        .map(|name| {
            db.conn
                .query_row(
                    &format!(
                        "SELECT typeof({name}), quote({name}) FROM diagram_details \
                         WHERE entry_id = ?1"
                    ),
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap()
        })
        .collect()
}

#[test]
fn a_patch_of_one_field_leaves_every_other_column() {
    let (_path, db) = library("patch_one_field");
    let id = design(&db, "local://one.asc", &fully_populated_detail());
    db.conn
        .execute(
            "UPDATE diagram_details SET lw_ratio = '1,76' WHERE entry_id = ?1",
            params![id],
        )
        .unwrap();
    let detail_id: i64 = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            params![id],
            |row| row.get(0),
        )
        .unwrap();
    let before = dump(&db, id);
    let children = read_child_rows(&db, detail_id);

    let title = MetadataPatch {
        title: Some("After".to_owned()),
        ..MetadataPatch::default()
    };
    assert_eq!(apply(&db, id, &title).unwrap(), FieldSet::TITLE);
    assert_eq!(dump(&db, id), before);
    assert_eq!(read_child_rows(&db, detail_id), children);

    let stamp = db.entry_updated_at(id).unwrap();
    assert_eq!(
        apply(&db, id, &MetadataPatch::default()).unwrap(),
        FieldSet::EMPTY
    );
    assert_eq!(db.entry_updated_at(id).unwrap(), stamp);
    assert_eq!(dump(&db, id), before);
}

#[test]
fn a_patch_of_the_designer_marks_only_what_it_clears() {
    let info = FieldSet::DESIGNER_INFO;
    for (index, (designer, citation, bits)) in [
        (None, None, info),
        (Some("Ada"), None, info.with(FieldSet::DESIGNER)),
        (None, Some("Journal"), info.with(FieldSet::SOURCE_CITATION)),
    ]
    .into_iter()
    .enumerate()
    {
        let (_path, db) = library(&format!("patch_designer_{index}"));
        let detail = FacetingDiagramDetail {
            designer: designer.map(str::to_owned),
            source_citation: citation.map(str::to_owned),
            ..FacetingDiagramDetail::default()
        };
        let id = design(&db, "local://designer.asc", &detail);
        let patch = MetadataPatch {
            designer_info: FieldEdit::Set("Grace".to_owned()),
            ..MetadataPatch::default()
        };

        assert_eq!(apply(&db, id, &patch).unwrap(), bits, "{index}");
        assert_eq!(column(&db, id, "designer"), Value::Null);
        assert_eq!(column(&db, id, "source_citation"), Value::Null);
    }
}

#[test]
fn a_patch_that_cannot_be_written_is_a_named_error() {
    let (_path, db) = library("patch_errors");
    let title = |title: &str| MetadataPatch {
        title: Some(title.to_owned()),
        ..MetadataPatch::default()
    };

    let error = apply(&db, 999, &shape_patch("Oval")).unwrap_err();
    assert!(error.downcast_ref::<DetailRowNotFound>().is_some());
    let error = apply(&db, 999, &title("Other")).unwrap_err();
    assert!(error.downcast_ref::<EntryNotFound>().is_some());
    let bare = entry(&db, "local://bare.asc");
    let error = apply(&db, bare, &shape_patch("Oval")).unwrap_err();
    assert!(error.downcast_ref::<DetailRowNotFound>().is_some());

    let detail = FacetingDiagramDetail {
        shape: Some("Round".to_owned()),
        ..FacetingDiagramDetail::default()
    };
    let good = design(&db, "local://good.asc", &detail);
    let stamp = db.entry_updated_at(good).unwrap();
    assert!(apply(&db, good, &title("   ")).is_err());
    assert_eq!(
        column(&db, good, "title"),
        Value::Text("Before".to_owned())
    );
    assert_eq!(db.entry_updated_at(good).unwrap(), stamp);

    db.conn
        .execute_batch(
            "CREATE TEMP TRIGGER refuse_stamp BEFORE UPDATE OF updated_at ON diagram_entries
             BEGIN SELECT RAISE(ABORT, 'stamp refused'); END;",
        )
        .expect("create the trigger");
    assert!(apply(&db, good, &shape_patch("Oval")).is_err());
    assert_eq!(
        column(&db, good, "shape"),
        Value::Text("Round".to_owned())
    );
}
