//! Tests of the roster, the guard that counts a lane thread out, and the containment of
//! caller code.

use super::{Contained, Roster};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A roster of `active` lanes with a containment of its own.
fn roster(active: usize) -> Roster {
    Roster::new(active, Arc::new(Contained::new()))
}

/// a lane that retires counts itself out first; the other lane's removal check
/// then sees itself as the last one and stays.
#[test]
fn a_retiring_lane_is_counted_out_before_the_other_lane_is_checked() {
    let roster = roster(2);
    roster.leave();
    assert!(!roster.leave_unless_last(), "the remaining lane stays");
    assert!(!roster.is_closed());
}

/// The other order, for contrast: with the retiring lane still counted, the other one
/// would have been removed and the roster closed.
#[test]
fn two_lanes_still_counted_let_one_of_them_go() {
    let roster = roster(2);
    assert!(roster.leave_unless_last());
    roster.leave();
    assert!(roster.is_closed());
}

/// a guard counts its lane out when dropped (as a panic unwind would), and not
/// when it was disarmed. It marks the lane as left either way.
#[test]
fn a_dropped_guard_counts_its_lane_out_unless_disarmed() {
    let roster = roster(2);
    let left = AtomicBool::new(false);
    drop(roster.guard(&left));
    assert!(left.load(Ordering::Relaxed));
    assert!(!roster.is_closed());
    let mut disarmed = roster.guard(&left);
    disarmed.disarm();
    drop(disarmed);
    assert!(!roster.is_closed(), "a disarmed guard changes nothing");
    drop(roster.guard(&left));
    assert!(roster.is_closed());
}

/// the guard also runs when the lane's thread unwinds.
#[test]
fn a_panicking_lane_thread_still_leaves_the_roster() {
    let roster = roster(1);
    let left = AtomicBool::new(false);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = roster.guard(&left);
        panic!("a lane panics outside its catch");
    }));
    assert!(unwound.is_err());
    assert!(roster.is_closed());
    assert!(left.load(Ordering::Relaxed));
}

/// once the last lane has left, the roster is closed and refuses a late lane
/// (the refusal the feed relies on to drop a lane offered after the run); an empty
/// roster is closed from the start.
#[test]
fn a_closed_roster_refuses_a_late_lane() {
    let roster = roster(1);
    assert!(!roster.is_closed());
    roster.leave();
    assert!(roster.is_closed());
    assert!(!roster.try_join(), "no lane joins a finished run");
    let empty = self::roster(0);
    assert!(empty.is_closed());
    assert!(!empty.try_join());
}

/// a lane that joins an open roster is counted, and keeps the roster open until
/// it leaves too.
#[test]
fn a_lane_that_joined_keeps_the_roster_open() {
    let roster = roster(1);
    assert!(roster.try_join());
    roster.leave();
    assert!(!roster.is_closed());
    roster.leave();
    assert!(roster.is_closed());
}

/// `leave_unless_last` counts a lane out from two lanes on and never from one.
#[test]
fn the_last_lane_is_not_counted_out_by_leave_unless_last() {
    let roster = roster(2);
    assert!(roster.leave_unless_last());
    assert!(!roster.leave_unless_last(), "the last lane stays");
    assert!(!roster.is_closed());
}

/// the signal the feed waits on is raised when the last lane leaves, and not
/// before.
#[test]
fn the_run_over_signal_is_raised_with_the_last_lane() {
    let roster = roster(2);
    roster.leave();
    assert!(!roster.over().is_over());
    roster.leave();
    assert!(roster.over().is_over());
    assert!(
        self::roster(0).over().is_over(),
        "an empty run is over at once"
    );
}

/// Caller code that panics is contained and reported once per run, whatever mix of calls
/// panics: the first report is the only one.
#[test]
fn a_panic_of_caller_code_is_contained_and_reported_once() {
    let contained = Contained::new();
    assert_eq!(contained.reports(), 0);
    assert_eq!(
        contained.call(|| 7),
        Some(7),
        "a call that returns is passed on"
    );
    assert_eq!(contained.reports(), 0, "nothing panicked yet");
    assert_eq!(contained.call(|| -> u8 { panic!("the first") }), None);
    assert_eq!(contained.call(|| -> u8 { panic!("the second") }), None);
    assert_eq!(contained.reports(), 1, "reported once per run");
}
