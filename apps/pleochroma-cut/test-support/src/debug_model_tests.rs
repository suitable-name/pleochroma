//! Tests of the data of a debug run.

use crate::{app_source::source, debug_model::utc_text};

#[test]
fn a_start_time_is_written_as_the_calendar_has_it() {
    for (seconds, text) in [
        (0, "1970-01-01 00:00:00 UTC"),
        (1_709_210_096, "2024-02-29 12:34:56 UTC"),
        (1_704_067_199, "2023-12-31 23:59:59 UTC"),
        (1_735_689_600, "2025-01-01 00:00:00 UTC"),
        (u64::MAX, "292277026596-12-04 15:30:07 UTC"),
    ] {
        assert_eq!(utc_text(seconds), text, "{seconds}");
    }
}

#[test]
fn the_calendar_stands_in_one_place() {
    let file = source("test-support/src/debug_model.rs");
    let code = file.code();
    assert!(code.contains("civil_from_unix_seconds("), "{code}");
    // Built from two halves: the numbers stand nowhere in this crate's sources.
    for number in [concat!("719_", "468"), concat!("146_", "097")] {
        assert!(!code.contains(number), "{number}");
    }
}
