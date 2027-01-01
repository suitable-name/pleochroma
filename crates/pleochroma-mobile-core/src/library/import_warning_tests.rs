//! The reader's warnings about an imported file reach the import result the phone shows.

use super::tests::{Fixture, picked, template_files};

/// An `.asc` with a line the reader skipped is stored, and the import report names the
/// file and the warning; a clean file adds none.
#[test]
fn an_import_carries_the_readers_warnings_and_a_clean_file_has_none() {
    let fx = Fixture::new();
    let (_, asc) = template_files(1);
    let mut noisy = asc.bytes.clone();
    noisy.extend_from_slice(b"this line is not a record\n");
    let report = fx.h().import(vec![picked("noisy.asc", &noisy)]);
    assert_eq!(report.added, 1);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(!report.warnings.is_empty(), "the skipped line is reported");
    assert!(report.warnings.iter().all(|(name, _)| name == "noisy.asc"));

    let clean = fx.h().import(vec![picked("clean.asc", &asc.bytes)]);
    assert_eq!(clean.added, 1);
    assert!(clean.warnings.is_empty(), "{:?}", clean.warnings);
}
