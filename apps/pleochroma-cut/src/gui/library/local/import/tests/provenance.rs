//! The provenance stamp of an imported file: catalogue identity and design identity checked
//! against the row it names, and a parse failure of the measuring
//! step reaching the import summary.

use super::super::{
    foreign::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem},
    pipeline::import_path,
};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma_vault::{
    db::sqlite::Database,
    local::{SourceStamp, format_source_entry_footnote, format_source_stamp},
};
use std::{
    fmt::Write as _,
    sync::{Arc, Mutex},
};

/// `VALID_ASC` with `lines` as footnotes (the `F` records an editor save writes).
fn asc_with_footnotes(lines: &[String]) -> String {
    let mut text = VALID_ASC.to_owned();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    for line in lines {
        let _ = writeln!(text, "F {line}");
    }
    text
}

/// Imports `source.asc` and returns its row id: the row a later file names as its source.
fn import_source_row(db: &Arc<Mutex<Database>>, label: &str) -> i64 {
    let dir = temp_dir_for_test(label);
    std::fs::write(dir.join("source.asc"), VALID_ASC).expect("write source.asc");
    let outcome = import_path(db, &dir, false, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    outcome.report.imported_ids()[0]
}

/// Imports a `derived.asc` carrying `lines` and returns the outcome and the new row id.
fn import_derived(
    db: &Arc<Mutex<Database>>,
    label: &str,
    lines: &[String],
) -> (super::super::pipeline::RunOutcome, i64) {
    let dir = temp_dir_for_test(label);
    std::fs::write(dir.join("derived.asc"), asc_with_footnotes(lines)).expect("write derived.asc");
    let outcome = import_path(db, &dir, false, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    let id = outcome.report.imported_ids()[0];
    (outcome, id)
}

fn derived_from(db: &Arc<Mutex<Database>>, id: i64) -> Option<i64> {
    db.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_derived_from_title(id)
        .expect("reads")
        .map(|(source, _)| source)
}

fn link_is_verified(db: &Arc<Mutex<Database>>, id: i64) -> bool {
    db.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .derived_from_is_verified(id)
        .expect("reads")
}

/// The stamp the editor writes (`source_stamp_for_entry`, then the
/// footnote lines) links the re-imported file to its source row through the whole path:
/// footnote text, import, verdict, stored link.
#[test]
fn a_stamp_written_by_a_save_links_the_import_to_its_source_row() {
    let db = open_temp_db(temp_db_path_for_test("stamp_round_trip"));
    let source = import_source_row(&db, "stamp_round_trip_src");
    let stamp = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .source_stamp_for_entry(source)
        .expect("stamp");
    assert!(stamp.catalogue_id.is_some() && stamp.design_uuid.is_some());

    let (outcome, id) = import_derived(&db, "stamp_round_trip_dst", &format_source_stamp(&stamp));
    assert_eq!(derived_from(&db, id), Some(source), "{}", outcome.report.summary());
    assert!(
        !outcome.report.summary().contains("without proof"),
        "{}",
        outcome.report.summary()
    );
    assert!(
        link_is_verified(&db, id),
        "a proved link is stored as verified"
    );
}

/// A stamp of another catalogue (or design) that names a row number of this one is refused
/// with a sentence in the summary, and no link is stored.
#[test]
fn a_stamp_of_another_catalogue_is_refused_with_a_sentence() {
    let db = open_temp_db(temp_db_path_for_test("stamp_mismatch"));
    let source = import_source_row(&db, "stamp_mismatch_src");
    let foreign = SourceStamp {
        entry_id: source,
        catalogue_id: Some("another-catalogue".to_owned()),
        design_uuid: Some("another-design".to_owned()),
    };

    let (outcome, id) = import_derived(&db, "stamp_mismatch_dst", &format_source_stamp(&foreign));
    assert_eq!(derived_from(&db, id), None);
    assert!(
        outcome.report.summary().contains(
            "derived.asc: not linked to a source, because the design it names belongs to \
             another library or is another design now"
        ),
        "{}",
        outcome.report.summary()
    );
    assert!(outcome.report.had_notes());
}

/// An old footnote (the entry id alone) still loads: the link is
/// recorded and the summary says it is unverified.
#[test]
fn an_old_footnote_is_recorded_as_unverified() {
    let db = open_temp_db(temp_db_path_for_test("stamp_old"));
    let source = import_source_row(&db, "stamp_old_src");

    let (outcome, id) = import_derived(
        &db,
        "stamp_old_dst",
        &[format_source_entry_footnote(source)],
    );
    assert_eq!(derived_from(&db, id), Some(source));
    let (_, title) = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_derived_from_title(id)
        .expect("reads")
        .expect("linked");
    let said = format!(
        "derived.asc: linked to \"{title}\" without proof, because the file names its source \
         only by number"
    );
    assert!(
        outcome.report.summary().contains(&said),
        "{}",
        outcome.report.summary()
    );
    assert!(
        !link_is_verified(&db, id),
        "the unverified link is stored as unverified"
    );
}

/// A design file that does not parse is more than a log line: the measuring step's failure
/// travels through `import_bytes` and shows in the import summary.
#[test]
fn a_design_file_that_does_not_parse_is_named_in_the_import_summary() {
    let db = open_temp_db(temp_db_path_for_test("measure_error"));
    let dir = temp_dir_for_test("measure_error_dir");
    std::fs::write(dir.join("bad.asc"), VALID_ASC).expect("write bad.asc");
    // A header that names a design file, and nothing else: it is attached, and it cannot parse.
    std::fs::write(
        dir.join("bad.psdd"),
        "format = \"pleochroma-design\"\nversion = 1\n",
    )
    .expect("write bad.psdd");

    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    assert!(
        outcome.report.summary().contains("does not parse"),
        "{}",
        outcome.report.summary()
    );
    assert!(outcome.report.had_notes());
}

/// The same for a converted schedule, whose design file is attached after the parse.
#[test]
fn a_broken_design_file_beside_a_gem_is_named_in_the_summary() {
    let db = open_temp_db(temp_db_path_for_test("measure_error_gem"));
    let dir = temp_dir_for_test("measure_error_gem_dir");
    std::fs::write(
        dir.join("ring.gem"),
        encode_gem(SYNTHETIC_GEM_TIERS, 96, "Ring"),
    )
    .expect("write ring.gem");
    std::fs::write(
        dir.join("ring.psdd"),
        "format = \"pleochroma-design\"\nversion = 1\n",
    )
    .expect("write ring.psdd");

    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    assert!(outcome.report.had_notes());
    assert!(outcome.report.summary().contains("ring.gem"), "{}", outcome.report.summary());
    assert!(
        outcome
            .report.summary()
            .contains("does not parse; no concave tiers recorded"),
        "{}",
        outcome.report.summary()
    );
}
