use super::*;
use crate::compare_view::session::{CompareOrigin, CompareSession};
use std::cell::Cell;

/// A session that was replaced while it built stops instead of solving the rest.
///
/// A token that is already set builds nothing, one set after the first side stops before
/// the second side's solve, and one never set builds the same session as `build`.
#[test]
fn a_cancelled_build_stops_at_the_next_check_and_an_uncancelled_one_finishes() {
    let build = |cancelled: &dyn Fn() -> bool| {
        CompareSession::build_until(
            input(round_brilliant(), "Before"),
            input(round_brilliant_steeper_crown(), "After"),
            CompareOrigin::Optimize,
            START_POSE,
            cancelled,
        )
    };
    assert!(build(&|| true).is_none(), "a set token builds nothing");

    // The checks come per side: before the solve and after it. Cancelling on the third check
    // (the second side's pre-solve check) leaves the second side unsolved.
    let checks = Cell::new(0_u32);
    let stopped = build(&|| {
        checks.set(checks.get() + 1);
        checks.get() >= 3
    });
    assert!(stopped.is_none());
    assert_eq!(checks.get(), 3, "the build stopped at the first set token");

    let finished = build(&|| false).expect("a token never set finishes");
    let plain = CompareSession::build(
        input(round_brilliant(), "Before"),
        input(round_brilliant_steeper_crown(), "After"),
        CompareOrigin::Optimize,
        START_POSE,
    );
    assert_eq!(finished.radius.to_bits(), plain.radius.to_bits());
    assert_eq!(
        pair(&finished).0.stone.planes.len(),
        pair(&plain).0.stone.planes.len()
    );
}
