use super::*;

fn full() -> SourceStamp {
    SourceStamp {
        entry_id: 7,
        catalogue_id: Some("cat-1".to_owned()),
        design_uuid: Some("design-1".to_owned()),
    }
}

/// A stamp written with identity reads back whole, and its first line
/// is still the old entry-id footnote that the older reader understands.
#[test]
fn a_stamp_round_trips_and_keeps_the_old_entry_line_first() {
    let lines = format_source_stamp(&full());
    assert_eq!(lines[0], format_source_entry_footnote(7));
    assert_eq!(parse_source_stamp(&lines), Some(full()));
    assert_eq!(parse_source_entry_footnote(&lines), Some(7));
}

/// An old footnote (entry id only) still parses, as unverified.
#[test]
fn an_old_footnote_parses_and_is_unverified_never_a_match() {
    let old = vec![format_source_entry_footnote(7)];
    let stamp = parse_source_stamp(&old).expect("the old stamp reads");
    assert_eq!(stamp.catalogue_id, None);
    assert_eq!(stamp.verdict("cat-1", "design-1"), StampVerdict::Unverified);
}

/// Another catalogue or another design is a mismatch, not a link.
#[test]
fn another_catalogue_or_design_is_a_mismatch() {
    assert_eq!(full().verdict("cat-1", "design-1"), StampVerdict::Verified);
    assert_eq!(full().verdict("cat-2", "design-1"), StampVerdict::Mismatch);
    assert_eq!(full().verdict("cat-1", "design-2"), StampVerdict::Mismatch);
}

/// Every stamp line is recognised so a re-stamp replaces all of them.
#[test]
fn every_stamp_line_is_recognised_for_replacement() {
    for line in format_source_stamp(&full()) {
        assert!(is_source_stamp_footnote(&line), "{line}");
    }
    assert!(!is_source_stamp_footnote("Cut to TCP"));
}
