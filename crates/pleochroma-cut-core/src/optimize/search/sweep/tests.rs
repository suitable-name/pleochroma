//! How many decisions of a sweep are worked out at once. That the result does not depend on
//! the number is tested on whole runs, in `optimize::tests::sweep`.

use super::{Width, seam};

/// A width that may grow to `most` decisions, whatever the tests' default is.
fn width(most: usize) -> Width {
    seam::force(Some(most));
    let width = Width::new(2 * most);
    seam::force(None);
    width
}

/// The sweep's decisions (the axial line search first) are not all taken one after the other:
/// a quiet sweep works more and more of them out at once, up to the thread limit.
#[test]
fn a_width_starts_at_one_and_doubles_while_nothing_changes() {
    let mut width = width(8);
    let mut seen = Vec::new();
    for _ in 0..5 {
        seen.push(width.of(100));
        width.learn(false);
    }
    assert_eq!(seen, [1, 2, 4, 8, 8], "it stops at the most it may take");
}

/// A decision worked out ahead that the state change makes stale is thrown away, so a
/// decision never reads the state it was not started from.
#[test]
fn a_width_halves_when_a_decision_changed_the_state() {
    let mut width = width(8);
    for _ in 0..3 {
        width.learn(false);
    }
    assert_eq!(width.of(100), 8);
    width.learn(true);
    assert_eq!(
        width.of(100),
        4,
        "what came after the change was thrown away"
    );
    width.learn(true);
    width.learn(true);
    width.learn(true);
    assert_eq!(width.of(100), 1, "never below one decision");
}

#[test]
fn a_batch_never_holds_more_than_the_sweep_has_left() {
    let mut width = width(8);
    for _ in 0..3 {
        width.learn(false);
    }
    assert_eq!(width.of(3), 3);
    assert_eq!(width.of(1), 1);
}

#[test]
fn the_tests_default_is_one_decision_at_a_time() {
    let mut width = Width::new(64);
    width.learn(false);
    width.learn(false);
    assert_eq!(width.of(100), 1, "the search as it was");
}
