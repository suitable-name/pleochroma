use std::panic::{AssertUnwindSafe, catch_unwind};

use super::PassTimingScope;
use crate::renderer::gpu::{merge_tests::renderer_or_skip, timing};

/// The request's counters leave the renderer when the scope ends,
/// also when the turn inside it panics, so a later request cannot book into a finished one.
#[test]
fn a_panicking_turn_still_takes_the_requests_counters_off_the_renderer() {
    let name = "a_panicking_turn_still_takes_the_requests_counters_off_the_renderer";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let pass = timing::test_pass();
    {
        let scope = PassTimingScope::begin(&mut renderer, Some(&pass));
        assert!(
            scope.has_pass_timing(),
            "the scope must hand the renderer the counters"
        );
    }
    assert!(
        !renderer.has_pass_timing(),
        "a normal end leaves the counters on the renderer"
    );

    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _scope = PassTimingScope::begin(&mut renderer, Some(&pass));
        panic!("a turn that fails");
    }));
    assert!(unwound.is_err());
    assert!(
        !renderer.has_pass_timing(),
        "an unwind leaves the counters on the renderer"
    );
}
