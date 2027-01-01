use super::{Approval, SaveResult, provenance_sentence, same_angle_table, write_over};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test,
};
use pleochroma_vault::{
    db::sqlite::{ImportEffect, ImportWrite, ProvenanceOutcome},
    local,
    model::{angle::AngleSetting, field_set::FieldSet},
};
use std::collections::HashMap;

fn row(facet: &str) -> AngleSetting {
    AngleSetting {
        facet: facet.to_owned(),
        angle: "41\u{b0}".to_owned(),
        index: "0, 24".to_owned(),
        notes: String::new(),
        tool: Some("CYL".to_owned()),
        tool_line: Some("D 3.0".to_owned()),
        order_index: 0,
    }
}

#[test]
fn two_angle_tables_are_equal_only_field_by_field() {
    let base = vec![row("P1"), row("C1")];
    assert!(same_angle_table(&base, &base.clone()));
    assert!(same_angle_table(&[], &[]));
    let changes: [fn(&mut AngleSetting); 6] = [
        |a| a.facet.push('x'),
        |a| a.angle.push('x'),
        |a| a.index.push('x'),
        |a| a.notes.push('x'),
        |a| a.tool = None,
        |a| a.tool_line = None,
    ];
    for (number, change) in changes.into_iter().enumerate() {
        let mut other = base.clone();
        change(&mut other[0]);
        assert!(!same_angle_table(&base, &other), "field {number}");
    }
    let mut renumbered = base.clone();
    renumbered[0].order_index = 7;
    assert!(same_angle_table(&base, &renumbered));
    assert!(!same_angle_table(&base, &[row("C1"), row("P1")]));
    assert!(!same_angle_table(&base, &base[..1]));
    assert!(!same_angle_table(&base[..1], &base));
}

#[test]
fn a_write_over_rows_that_moved_on_is_a_conflict() {
    let db = open_temp_db(temp_db_path_for_test("write_over"));
    let db = db.lock().expect("lock");
    let first = local::import_asc("a.asc", VALID_ASC, None).expect("parses");
    let id = db
        .save_design_with_extras(
            &first.entry,
            &first.detail,
            &first.extras,
            FieldSet::EMPTY,
            local::LOCAL_SOURCE_ID,
        )
        .expect("saves");
    let seen = db.local_family_revisions("a.asc").expect("rows");
    db.rename_diagram_entry(id, "Renamed").expect("renames");
    let edited = local::import_asc("a.asc", &VALID_ASC.replace("I 1.72", "I 1.74"), None)
        .expect("parses");
    let write = ImportWrite {
        entry: &edited.entry,
        detail: &edited.detail,
        extras: &edited.extras,
        file_fields: FieldSet::EMPTY,
        source_id: local::LOCAL_SOURCE_ID,
        effect: ImportEffect::NewDesign,
    };
    let written = HashMap::new();
    let approval = Approval {
        vault: None,
        approved: Some(&seen),
        written: &written,
    };
    let refused = write_over(&db, "a.asc", &approval, &seen, &write).expect("no error");
    let Err(SaveResult::Conflict { current, change }) = refused else {
        panic!("the moved row must refuse the write");
    };
    assert_eq!(change, "1 design edited");
    assert_eq!(current, db.local_family_revisions("a.asc").expect("rows"));
    assert_eq!(
        db.get_diagram_full(id).expect("reads").expect("exists").title,
        "Renamed"
    );
    let stored = write_over(&db, "a.asc", &approval, &current, &write).expect("no error");
    drop(db);
    assert!(matches!(stored, Ok(stored) if stored.id == id));
}

#[test]
fn the_link_sentences_name_the_source_by_its_title() {
    let said = |outcome, title| provenance_sentence(outcome, "copy.asc", title);
    let refused = "copy.asc: not linked to a source, because the design it names belongs to \
                   another library or is another design now";
    let titled = "copy.asc: linked to \"Round\" without proof, because the file names its \
                  source only by number";
    let untitled = "copy.asc: linked without proof, because the file names its source only by \
                    number";
    for title in [Some("Round"), None] {
        assert_eq!(said(ProvenanceOutcome::Linked, title), None);
        assert_eq!(said(ProvenanceOutcome::SourceGone, title), None);
        assert_eq!(
            said(ProvenanceOutcome::Refused, title).as_deref(),
            Some(refused)
        );
    }
    assert_eq!(
        said(ProvenanceOutcome::LinkedUnverified, Some("Round")).as_deref(),
        Some(titled)
    );
    assert_eq!(
        said(ProvenanceOutcome::LinkedUnverified, None).as_deref(),
        Some(untitled)
    );
    for text in [refused, titled, untitled] {
        assert!(!text.contains('#'), "{text}");
    }
}
