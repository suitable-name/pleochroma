use super::RunTokens;

/// A crown rebuild queued before the dialog closed is dropped.
/// Rebuilding the proposal anyway would revive the cancelled dialog's state.
#[test]
fn a_crown_rebuild_queued_before_close_is_not_run_after_it() {
    let mut tokens = RunTokens::default();
    tokens.post_crown();
    tokens.dialog_changed();
    assert!(!tokens.take_crown());
}

/// A rebuild queued in the open dialog runs exactly once.
#[test]
fn a_crown_rebuild_queued_in_the_open_dialog_runs_once() {
    let mut tokens = RunTokens::default();
    tokens.post_crown();
    assert!(tokens.take_crown());
    assert!(!tokens.take_crown());
}

/// A rebuild from a closed session does not run in a reopened one.
#[test]
fn a_crown_rebuild_of_a_closed_session_is_not_run_in_the_reopened_dialog() {
    let mut tokens = RunTokens::default();
    tokens.post_crown();
    tokens.dialog_changed();
    tokens.dialog_changed();
    assert!(!tokens.take_crown());
}

/// A finished run clears busy only while it owns it. Without the check a stale run would
/// switch off a newer search's busy.
#[test]
fn a_superseded_run_does_not_clear_the_newer_runs_busy_flag() {
    let mut tokens = RunTokens::default();
    tokens.claim_busy(1);
    tokens.claim_busy(2);
    assert!(!tokens.release_busy(1));
    assert!(tokens.is_busy());
    assert!(tokens.release_busy(2));
    assert!(!tokens.is_busy());
}

/// A cancelled run no longer owns busy, so its late finish is a
/// no-op, and a crown drain reads busy from the owner instead of forcing it off.
#[test]
fn a_cancelled_run_releases_nothing_when_it_finishes_late() {
    let mut tokens = RunTokens::default();
    tokens.claim_busy(3);
    tokens.drop_busy();
    assert!(!tokens.is_busy());
    assert!(!tokens.release_busy(3));
}

/// Closing the dialog ends the busy claim of its session.
#[test]
fn closing_the_dialog_drops_the_busy_claim() {
    let mut tokens = RunTokens::default();
    tokens.claim_busy(4);
    tokens.dialog_changed();
    assert!(!tokens.is_busy());
}
