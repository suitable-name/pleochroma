//! The sentences of the manual about how an Optimize run ends, beside the outcomes that prove
//! them.

use super::*;
use pleochroma_cut_core::MissingAnchor;
use pleochroma_cut_test_support::markdown::Page;

/// A design that does not solve gives an error and no result; a cancelled search gives its
/// partial result.
#[test]
fn the_manual_says_what_a_failed_and_a_cancelled_optimize_leave() {
    let error = DesignSolveError::MissingAnchor(MissingAnchor {
        blocks: vec![pleochroma::geometry::meet_solver::Block::Crown],
    });
    let page = Page::topic("05-solving");
    for cancelled in [true, false] {
        let outcome = run_outcome_for(cancelled, Err(RunFailure::Solve(error.clone())));
        assert!(matches!(outcome, OptimizeRunOutcome::Failed { .. }));
    }
    assert!(page.contains("fails and the search never starts"));

    let searched = SearchedRun {
        result: tests::dummy_result(true),
        lanes: 1,
    };
    let OptimizeRunOutcome::Cancelled { run } = run_outcome_for(true, Ok(searched)) else {
        panic!("expected Cancelled with the partial result");
    };
    assert_eq!(run.result.outcome.changes.len(), 1);
    assert!(page.contains("a cancelled Optimize hands back the partial result"));
}
