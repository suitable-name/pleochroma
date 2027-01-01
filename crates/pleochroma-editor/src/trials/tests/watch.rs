//! The one-per-second gate and the edit watch of "Record Every Change".

use crate::{
    EditorSession,
    trials::{
        EditWatch, MIN_GAP_MS, RecordGate, WATCH_LIMIT, newest_done, owed_after, revisions_of,
    },
};
use pleochroma_cut_core::Edit;

// --- the one-per-second gate ----------------------------------------------------------------

#[test]
fn the_gate_lets_one_trial_through_per_second() {
    let mut gate = RecordGate::default();
    assert!(gate.allow(5_000), "the first one always passes");
    assert!(!gate.allow(5_000), "the same instant is too soon");
    assert!(
        !gate.allow(5_000 + MIN_GAP_MS - 1),
        "just under a second is too soon"
    );
    assert!(gate.allow(5_000 + MIN_GAP_MS), "a second later passes");
    assert!(
        !gate.allow(5_000 + MIN_GAP_MS + 1),
        "and the clock starts again from that one"
    );
}

#[test]
fn a_clock_that_goes_backwards_never_opens_the_gate() {
    let mut gate = RecordGate::default();
    assert!(gate.allow(10_000));
    assert!(!gate.allow(9_000));
}

// --- the edit watch -------------------------------------------------------------------------

/// A history of `done` steps with revisions 1.. and `undone` further steps on the redo side.
fn history(done: u64, undone: u64) -> Vec<(u64, bool)> {
    (1..=done)
        .map(|revision| (revision, false))
        .chain((done + 1..=done + undone).map(|revision| (revision, true)))
        .collect()
}

/// A history of `count` steps with revisions 1.. (none undone).
fn done(count: u64) -> Vec<(u64, bool)> {
    (1..=count).map(|revision| (revision, false)).collect()
}

#[test]
fn the_first_look_at_a_design_only_learns_it() {
    let mut watch = EditWatch::default();
    assert!(!watch.observe(1, &history(3, 0)));
    assert!(!watch.observe(1, &history(3, 0)), "nothing changed");
}

#[test]
fn a_new_step_is_an_edit() {
    let mut watch = EditWatch::default();
    watch.observe(1, &history(2, 0));
    assert!(watch.observe(1, &history(3, 0)));
    assert!(!watch.observe(1, &history(3, 0)), "seen once, not again");
}

#[test]
fn more_nudges_merged_into_the_newest_step_are_an_edit() {
    let mut watch = EditWatch::default();
    watch.observe(1, &history(2, 0));
    // The newest step keeps its position and gets a new revision.
    assert!(watch.observe(1, &[(1, false), (7, false)]));
}

#[test]
fn undo_and_redo_are_never_an_edit() {
    let mut watch = EditWatch::default();
    watch.observe(1, &history(3, 0));
    assert!(!watch.observe(1, &history(2, 1)), "undo");
    assert!(!watch.observe(1, &history(1, 2)), "a second undo");
    assert!(
        !watch.observe(1, &history(3, 0)),
        "a jump forward, which is a redo"
    );
    assert!(!watch.observe(1, &history(2, 1)), "undo again");
    assert!(!watch.observe(1, &history(3, 0)), "redo");
}

#[test]
fn an_edit_after_an_undo_is_an_edit() {
    let mut watch = EditWatch::default();
    watch.observe(1, &history(3, 0));
    assert!(!watch.observe(1, &history(2, 1)));
    // A new step replaces the undone one: a revision never seen, on the done side.
    assert!(watch.observe(1, &[(1, false), (2, false), (9, false)]));
}

#[test]
fn a_restore_the_cutter_made_is_absorbed() {
    let mut watch = EditWatch::default();
    watch.observe(1, &history(2, 0));
    // The restore adds a step; absorbing it makes it a change that was already seen.
    watch.absorb(1, &history(3, 0));
    assert!(!watch.observe(1, &history(3, 0)));
    assert!(
        watch.observe(1, &history(4, 0)),
        "the next real edit still counts"
    );
}

#[test]
fn another_design_starts_the_watch_again() {
    let mut watch = EditWatch::default();
    watch.observe(1, &history(5, 0));
    // Another design: its revisions count from the start, and none of them is an edit.
    assert!(!watch.observe(2, &history(1, 0)));
    assert!(watch.observe(2, &history(2, 0)));
    watch.reset();
    assert!(!watch.observe(2, &history(2, 0)), "a reset learns again");
}

#[test]
fn polling_a_history_over_the_watch_limit_twice_records_nothing_new() {
    let long = u64::try_from(WATCH_LIMIT).expect("fits") + 50;
    let mut watch = EditWatch::default();
    assert!(!watch.observe(1, &done(long)), "the first look only learns");
    assert!(
        !watch.observe(1, &done(long)),
        "a second look sees nothing new"
    );
    assert!(!watch.observe(1, &done(long)), "and a third");
    assert!(
        watch.observe(1, &done(long + 1)),
        "a real edit after that still counts"
    );
    assert!(!watch.observe(1, &done(long + 1)), "once");
}

#[test]
fn an_owed_edit_is_cancelled_by_navigation_and_kept_otherwise() {
    let edit = done(3);
    let newest = newest_done(&edit);
    assert_eq!(newest, Some(3));
    let owed = owed_after(None, true, newest);
    assert_eq!(owed, Some(3), "an edit owes its step");
    assert_eq!(owed_after(owed, false, newest), Some(3), "still owed");

    let undone = vec![(1, false), (2, false), (3, true)];
    assert_eq!(
        owed_after(owed, false, newest_done(&undone)),
        None,
        "an Undo cancels the debt"
    );
    let restored = done(4);
    assert_eq!(
        owed_after(owed, false, newest_done(&restored)),
        None,
        "a Restore (another step, not an edit) cancels it"
    );
    assert_eq!(
        owed_after(owed, true, newest_done(&restored)),
        Some(4),
        "a newer edit owes its own step instead"
    );
    assert_eq!(newest_done(&[]), None);
}

#[test]
fn the_revisions_are_read_in_order_with_their_mark() {
    let design = crate::sweep::test_support::rbc();
    let mut session = EditorSession::with_history(design, pleochroma_cut_core::History::new());
    assert_eq!(revisions_of(&session), [] as [(u64, bool); 0]);
    for girdle_mm in [5.0, 6.0, 7.0] {
        session
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(girdle_mm),
            })
            .expect("the edit applies");
    }
    assert!(session.undo().expect("the undo applies").is_some());
    let copied: Vec<(u64, bool)> = session
        .history_entries()
        .iter()
        .map(|entry| (entry.revision, entry.undone))
        .collect();
    let read = revisions_of(&session);
    assert_eq!(read, copied);
    let marks: Vec<bool> = read.iter().map(|&(_, undone)| undone).collect();
    assert_eq!(marks, [false, false, true]);
}

#[test]
fn the_watch_reads_a_sessions_history_and_sees_an_edit_but_not_an_undo() {
    let design = crate::sweep::test_support::rbc();
    let mut session = EditorSession::with_history(design, pleochroma_cut_core::History::new());
    let mut watch = EditWatch::default();
    assert!(!watch.observe(1, &revisions_of(&session)));
    session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .expect("the edit applies");
    assert!(watch.observe(1, &revisions_of(&session)));
    assert!(session.undo().expect("the undo applies").is_some());
    assert!(
        !watch.observe(1, &revisions_of(&session)),
        "an Undo is not an edit"
    );
}
