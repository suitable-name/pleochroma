//! Checks that were removed because they could not fail, or repeated another test, stay removed.

/// The two cancellation tests that proved nothing of their own are not back: a repeat of the
/// mid-stream `CANCEL` test against a peer whose capacity was never reached, and two unrelated
/// connections presented as a stale frame.
///
/// Fails when one of them is written again under its old name.
#[test]
fn the_duplicate_cancel_tests_stay_removed() {
    let source = include_str!("cancellation.rs");
    assert!(!source.contains("cancel_still_completes_cleanly"));
    assert!(!source.contains("stale_request_id_frames_are_identifiable"));
    assert!(source.contains("fn every_event_of_a_reply_carries_the_id_of_its_request"));
}

/// The analysis handlers, and the coordinator's relays of the same requests and of a live pass, put
/// no read timeout back after their `CANCEL` poll: the request loop arms its own before every wait
/// (`next_message::wait_for_message`).
///
/// Fails when a handler, a relay or their shared scaffolding restores a blocking read.
#[test]
fn the_analysis_handlers_restore_no_read_timeout() {
    for source in [
        include_str!("../analysis.rs"),
        include_str!("../ri_range.rs"),
        include_str!("../tilt.rs"),
        include_str!("../pattern_score.rs"),
        include_str!("../../coordinator/ri_range.rs"),
        include_str!("../../coordinator/tilt.rs"),
        include_str!("../../coordinator/pattern_score.rs"),
        include_str!("../../coordinator/live_pass.rs"),
    ] {
        assert!(!source.contains("set_read_timeout(None)"));
        assert!(!source.contains("with_blocking_reads"));
    }
}

/// The pattern-score figures are compared whole, once: no formatted second comparison of a value
/// the equality already covers.
///
/// Fails when the formatted comparison is written again.
#[test]
fn the_pattern_score_figures_are_compared_once() {
    let source = include_str!("pattern_score.rs");
    assert!(source.contains("assert_eq!(*result, local"));
    // Joined here so that the searched text is not read as a format string.
    assert!(!source.contains(concat!("{", ":.2}")));
}

/// A clean shutdown report already says every step ended inside its deadline, so no lifecycle
/// test times it by the wall clock as well.
///
/// Fails when an elapsed-time assertion is added to the lifecycle tests.
#[test]
fn no_lifecycle_test_times_a_shutdown_by_the_wall_clock() {
    let source = include_str!("lifecycle.rs");
    assert!(source.contains("is_clean()"));
    assert!(!source.contains(".elapsed()"));
}
