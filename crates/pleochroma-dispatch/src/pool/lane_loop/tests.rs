//! Tests of the pieces of a lane's loop: the deferral run and the panic text.

use super::*;
use crate::pool::DEFAULT_MAX_DEFERRALS;

#[test]
fn a_run_counts_at_one_frontier_and_restarts_on_another() {
    let mut run = DeferralRun::default();
    assert_eq!(run.note(7), 1);
    assert_eq!(run.note(7), 2);
    assert_eq!(run.note(9), 1, "a moved frontier starts a new run");
    assert_eq!(run.note(9), 2);
}

#[test]
fn a_run_reaches_the_cap_only_without_progress() {
    let mut run = DeferralRun::default();
    let reached = (1..=DEFAULT_MAX_DEFERRALS).map(|_| run.note(3)).last();
    assert_eq!(reached, Some(DEFAULT_MAX_DEFERRALS));
    let mut moving = DeferralRun::default();
    assert!(
        (0..DEFAULT_MAX_DEFERRALS * 2).all(|n| moving.note(n) < DEFAULT_MAX_DEFERRALS),
        "a frontier that keeps moving never hits the cap"
    );
}

#[test]
fn deferrals_are_reported_first_and_then_periodically() {
    assert!(report_deferral(1));
    assert!(!report_deferral(2));
    assert!(!report_deferral(DEFERRAL_LOG_EVERY - 1));
    assert!(report_deferral(DEFERRAL_LOG_EVERY));
    assert!(!report_deferral(DEFERRAL_LOG_EVERY + 1));
    assert!(report_deferral(DEFERRAL_LOG_EVERY * 2));
}

/// the text of a caught panic, from a `&str` or a formatted `String` payload.
#[test]
fn a_panic_message_is_read_from_both_payload_kinds() {
    let literal = catch_unwind(|| {
        panic!("a literal");
    })
    .unwrap_err();
    assert_eq!(panic_message(&*literal), "a literal");
    let number = 7;
    let formatted = catch_unwind(|| {
        panic!("formatted {number}");
    })
    .unwrap_err();
    assert_eq!(panic_message(&*formatted), "formatted 7");
    let other = catch_unwind(|| {
        std::panic::panic_any(5u8);
    })
    .unwrap_err();
    assert_eq!(panic_message(&*other), "a panic without a text");
}
