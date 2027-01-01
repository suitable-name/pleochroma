use super::*;
use std::cell::Cell;

/// A session that was replaced while it built stops instead of
/// solving the rest. A token that is already set builds nothing, one set after the first side
/// stops before the second side's solve, and one never set builds the same session as `build`.
#[test]
fn a_cancelled_build_stops_at_the_next_check_and_an_uncancelled_one_finishes() {
    let build = |cancelled: &dyn Fn() -> bool| {
        build_session_until(
            Some(input(round_brilliant(), "Before")),
            Some(input(round_brilliant_steeper_crown(), "After")),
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
    let plain = build_session(
        input(round_brilliant(), "Before"),
        input(round_brilliant_steeper_crown(), "After"),
        CompareOrigin::Optimize,
        START_POSE,
    );
    assert_eq!(finished.radius.to_bits(), plain.radius.to_bits());
    assert_eq!(
        both(&finished).0.stone.planes.len(),
        both(&plain).0.stone.planes.len()
    );
}

/// The solve asks only for the sides that are there: two checks for each.
#[test]
fn a_missing_retarget_side_is_never_solved() {
    let side = |label| Some(input(round_brilliant(), label));
    let build = |before: Option<SideInput>, after: Option<SideInput>, answer: bool| {
        let calls = Cell::new(0_u32);
        let session = build_session_until(
            before,
            after,
            CompareOrigin::Retarget,
            START_POSE,
            &|| {
                calls.set(calls.get() + 1);
                answer
            },
        );
        (
            calls.get(),
            session.map(|session| (session.before.is_some(), session.after.is_some())),
        )
    };
    assert_eq!(build(side("Before"), None, false), (2, Some((true, false))));
    assert_eq!(build(None, side("After"), false), (2, Some((false, true))));
    assert_eq!(build(None, None, false), (0, Some((false, false))));
    assert_eq!(
        build(side("Before"), side("After"), false),
        (4, Some((true, true)))
    );
    assert_eq!(build(side("Before"), None, true), (1, None));
}
