//! Tests of [`CancelToken`] and its mirrors.

use super::CancelToken;
use std::sync::atomic::Ordering;

#[test]
fn every_clone_sees_a_cancel() {
    let token = CancelToken::new();
    let clone = token.clone();
    assert!(!clone.is_cancelled());
    token.cancel();
    assert!(clone.is_cancelled());
}

fn mirror_count(token: &CancelToken) -> usize {
    token.0.lock().flags.len()
}

/// the flag goes up inside `cancel()` itself, no waiting.
#[test]
fn a_mirror_made_before_the_cancel_goes_up_with_it() {
    let token = CancelToken::new();
    let mirror = token.mirror();
    assert!(!mirror.flag().load(Ordering::Acquire));
    token.cancel();
    assert!(mirror.flag().load(Ordering::Acquire));
}

#[test]
fn a_mirror_made_after_the_cancel_starts_up() {
    let token = CancelToken::new();
    token.cancel();
    assert!(token.mirror().flag().load(Ordering::Acquire));
}

#[test]
fn two_mirrors_both_go_up() {
    let token = CancelToken::new();
    let (first, second) = (token.mirror(), token.mirror());
    token.cancel();
    token.cancel();
    assert!(first.flag().load(Ordering::Acquire));
    assert!(second.flag().load(Ordering::Acquire));
}

#[test]
fn a_dropped_mirror_is_removed_and_a_raised_one_stays_local() {
    let token = CancelToken::new();
    let kept = token.mirror();
    drop(token.mirror());
    assert_eq!(mirror_count(&token), 1);
    // Storing into one mirror touches neither the token nor another mirror.
    kept.flag().store(true, Ordering::Release);
    assert!(!token.is_cancelled());
    assert!(!token.mirror().flag().load(Ordering::Acquire));
    drop(kept);
    assert_eq!(mirror_count(&token), 0);
    token.cancel();
    assert!(token.is_cancelled());
}

/// A mirror the holder lowers after the cancel stays lowered for that mirror alone: the
/// token stays cancelled and another mirror stays up.
#[test]
fn a_mirror_lowered_after_the_cancel_stays_local() {
    let token = CancelToken::new();
    let (lowered, other) = (token.mirror(), token.mirror());
    token.cancel();
    assert!(
        lowered.flag().load(Ordering::Acquire),
        "the cancel raised it"
    );
    lowered.flag().store(false, Ordering::Release);
    assert!(
        !lowered.flag().load(Ordering::Acquire),
        "the holder lowered it"
    );
    assert!(token.is_cancelled(), "the token stays cancelled");
    assert!(
        other.flag().load(Ordering::Acquire),
        "the other mirror stays up"
    );
}
