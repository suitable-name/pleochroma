//! Tests of [`SampleCursor::set_end`]: raising and lowering the stopping target never
//! reissues a sample that was already claimed, and a claim racing a change follows the
//! in-flight rule.

use super::{SampleCursor, tests::range};

#[test]
fn raising_a_finished_target_continues_at_the_next_unused_index() {
    let cursor = SampleCursor::new(0, 128);
    assert_eq!(cursor.claim(256), Some(range(0, 128)));
    assert_eq!(cursor.claim(1), None);
    cursor.set_end(1024);
    assert_eq!(cursor.claim(16), Some(range(128, 16)));
}

#[test]
fn lowering_and_raising_a_target_never_reissues_in_flight_samples() {
    let cursor = SampleCursor::new(0, 128);
    assert_eq!(cursor.claim(96), Some(range(0, 96)));
    cursor.set_end(64);
    assert_eq!(cursor.claim(1), None);
    cursor.set_end(128);
    assert_eq!(cursor.claim(64), Some(range(96, 32)));
}

#[test]
fn a_reduced_target_defers_retry_tails_without_losing_them() {
    let cursor = SampleCursor::new(0, 128);
    assert_eq!(cursor.claim(128), Some(range(0, 128)));
    cursor.return_to_local(range(32, 96));
    cursor.set_end(64);
    assert_eq!(cursor.claim_local_bounded(128), Some(range(32, 32)));
    assert_eq!(cursor.claim_local_bounded(1), None);
    assert!(cursor.fully_claimed());
    cursor.set_end(128);
    assert!(!cursor.fully_claimed());
    assert_eq!(cursor.claim_local_bounded(128), Some(range(64, 64)));
}

#[test]
fn local_retries_respect_a_paused_target_and_resume_exactly_once() {
    let cursor = SampleCursor::new(0, 128);
    assert_eq!(cursor.claim(128), Some(range(0, 128)));
    cursor.return_to_local(range(32, 96));
    cursor.set_end(0);
    assert_eq!(cursor.claim_local_bounded(128), None);
    assert!(cursor.fully_claimed());

    cursor.set_end(64);
    assert_eq!(cursor.claim_local_bounded(128), Some(range(32, 32)));
    assert_eq!(cursor.claim_local_bounded(128), None);
    assert!(cursor.fully_claimed());

    cursor.set_end(128);
    assert!(!cursor.fully_claimed());
    assert_eq!(cursor.claim_local_bounded(128), Some(range(64, 64)));
    assert_eq!(cursor.claim_local_bounded(128), None);
    assert_eq!(cursor.claim(1), None);
    assert!(cursor.fully_claimed());
}

#[test]
fn out_of_order_retries_below_the_current_target_are_still_claimable() {
    let cursor = SampleCursor::new(0, 128);
    assert_eq!(cursor.claim(128), Some(range(0, 128)));
    cursor.requeue(range(96, 32));
    cursor.requeue(range(16, 16));
    cursor.set_end(64);
    assert_eq!(cursor.claim_any(64), Some(range(16, 16)));
    assert_eq!(cursor.claim_any(64), None);
    cursor.set_end(128);
    assert_eq!(cursor.claim_any(64), Some(range(96, 32)));
}
