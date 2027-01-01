//! The provenance stamp of an imported file is checked against this library with the desktop
//! importer's verdict.

use pleochroma_vault::local::{SourceStamp, format_source_entry_footnote, format_source_stamp};

use super::tests::{Fixture, picked, template_files};

/// The bytes of `asc` with `lines` appended as footnotes (the `F` records a save writes).
fn with_footnotes(asc: &[u8], lines: &[String]) -> Vec<u8> {
    let mut bytes = asc.to_vec();
    if !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    for line in lines {
        bytes.extend_from_slice(format!("F {line}\n").as_bytes());
    }
    bytes
}

/// The id of the row stored for `file_name`.
fn row_of(fx: &Fixture, file_name: &str) -> i64 {
    fx.h()
        .lock()
        .local_entry_id_for_file_name(file_name)
        .expect("reads")
        .expect("the row exists")
}

/// What the library records as the source of `id`: the source row and whether it is proved.
fn recorded_source(fx: &Fixture, id: i64) -> (Option<i64>, bool) {
    let database = fx.h().lock();
    let source = database
        .get_derived_from_title(id)
        .expect("reads")
        .map(|(source, _)| source);
    (
        source,
        database.derived_from_is_verified(id).expect("reads"),
    )
}

/// Imports a source file, then a second file carrying `stamp_lines(source row)`, and returns
/// the fixture, the second file's row and the second import's report.
fn import_with_stamp(
    stamp_lines: impl FnOnce(&Fixture, i64) -> Vec<String>,
) -> (Fixture, i64, super::ImportReport) {
    let fx = Fixture::new();
    let (_, asc) = template_files(1);
    assert_eq!(
        fx.h().import(vec![picked("source.asc", &asc.bytes)]).added,
        1
    );
    let source = row_of(&fx, "source.asc");
    let lines = stamp_lines(&fx, source);
    let derived = with_footnotes(&asc.bytes, &lines);
    let report = fx.h().import(vec![picked("derived.asc", &derived)]);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let id = row_of(&fx, "derived.asc");
    (fx, id, report)
}

/// A stamp this library wrote links the import to its source row as a
/// verified link, with no sentence.
#[test]
fn a_stamp_of_this_library_links_the_import_as_verified() {
    let (fx, id, report) = import_with_stamp(|fx, source| {
        let stamp = fx.h().lock().source_stamp_for_entry(source).expect("stamp");
        format_source_stamp(&stamp)
    });
    let source = row_of(&fx, "source.asc");
    assert_eq!(recorded_source(&fx, id), (Some(source), true));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

/// A stamp of another library that names a row number of this one is
/// refused with a sentence; no link is stored. Before, any existing numeric row was linked.
#[test]
fn a_stamp_of_another_library_is_refused_with_a_sentence() {
    let (fx, id, report) = import_with_stamp(|_, source| {
        format_source_stamp(&SourceStamp {
            entry_id: source,
            catalogue_id: Some("another-library".to_owned()),
            design_uuid: Some("another-design".to_owned()),
        })
    });
    assert_eq!(recorded_source(&fx, id), (None, false));
    assert_eq!(
        report.warnings,
        [(
            "derived.asc".to_owned(),
            "Not linked to a source, because the design it names belongs to another library or is another design now.".to_owned(),
        )]
    );
}

/// An older stamp (the entry number alone) is linked as unverified,
/// stored as such, and the report says so.
#[test]
fn an_import_names_its_source_by_title() {
    let (fx, id, report) = import_with_stamp(|fx, source| {
        fx.h().lock().rename_diagram_entry(source, "Round").expect("rename the source");
        vec![format_source_entry_footnote(source)]
    });
    let source = row_of(&fx, "source.asc");
    assert_eq!(recorded_source(&fx, id), (Some(source), false));
    assert_eq!(
        fx.h().lock().get_derived_from_title(id).expect("read source title"),
        Some((source, "Round".to_owned()))
    );
    assert_eq!(
        report.warnings,
        [(
            "derived.asc".to_owned(),
            "Linked to \"Round\" without proof, because the file names its source only by number.".to_owned(),
        )]
    );
}
