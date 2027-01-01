//! The state of a tier row after a solve, and the sentence that says it.

use crate::view_model::{
    TierRow, TierRowKind, TierSolveState,
    rows::{
        LastSolve, tier_items, tier_items_from_result, tier_items_from_solved, tier_items_stale,
        tier_items_stale_with_last_solved,
    },
};
use pleochroma::{
    color::metrics::WorkerSpawnError,
    geometry::meet_solver::{MeetConstraint, SolveStrategy},
};
use pleochroma_cut_core::{Design, DesignSolveError, Edit};
use std::collections::BTreeSet;

const OTHER_BLOCK: &str = "Another block of this design has no anchor.";

/// A tier marked `Failed` keeps the "FAILED (untrusted)" label and the uncertain flag even
/// when it still carries a mast.
#[test]
fn a_failed_tier_row_reads_failed_untrusted() {
    let design = Design::concave_fixture();
    let mut solved = design.solve().expect("the fixture pins every mast");
    solved[2].strategy = pleochroma::geometry::meet_solver::SolveStrategy::Failed;
    let rows = tier_items_from_solved(&design, &solved, design.effective_refractive_index());
    assert_eq!(rows[2].strategy, "FAILED (untrusted)");
    assert!(rows[2].strategy_is_uncertain);
}

#[test]
fn every_state_has_its_own_sentence() {
    use TierSolveState::{
        Blocked, Estimated, Failed, NeedsAnchor, NotSolved, Solved, Stale, ToolCut,
    };
    let no_corner = "The solver could not place this tier: no corner.";
    let rows = [
        (NotSolved, "", "Not solved yet."),
        (
            Stale,
            "x",
            "Not solved yet since the last change. The depth shown is from the solve before it.",
        ),
        (
            Blocked,
            OTHER_BLOCK,
            "Not solved. Another block of this design has no anchor.",
        ),
        (
            NeedsAnchor,
            "Crown has no anchor: ...",
            "Needs an anchor. Crown has no anchor: ...",
        ),
        (Failed, "no corner", no_corner),
        (Failed, "no corner.", no_corner),
        (Failed, "", "The solver could not place this tier."),
        (
            Failed,
            "The solver could not place this tier. Check its depth rule.",
            "The solver could not place this tier. Check its depth rule.",
        ),
        (
            Estimated,
            "x",
            "No meet point was found, so the depth is an estimate. Check what this tier meets.",
        ),
        (Solved, "", "Solved"),
        (ToolCut, "", "Cut with a tool. There is no depth to solve."),
    ];
    for (state, detail, sentence) in rows {
        let settled = matches!(state, Solved | ToolCut);
        let mut row = TierRow {
            solve_state: state,
            strategy_detail: detail.to_owned(),
            ..TierRow::default()
        };
        assert_eq!(row.state_text(), sentence, "{state:?} {detail:?}");
        assert_eq!(row.needs_look(), !settled, "{state:?}");
        assert_eq!(
            state.is_problem(),
            matches!(state, NeedsAnchor | Blocked | Failed),
            "{state:?}"
        );
        "Small facet.".clone_into(&mut row.warning_text);
        let warned = if settled {
            "Small facet.".to_owned()
        } else {
            format!("{sentence}\nSmall facet.")
        };
        assert_eq!(row.state_text(), warned, "{state:?} with a warning");
        assert!(row.needs_look(), "{state:?} with a warning");
    }

    let states = [
        NotSolved,
        Stale,
        Blocked,
        NeedsAnchor,
        Failed,
        Estimated,
        Solved,
        ToolCut,
    ];
    let sentences: BTreeSet<String> = states
        .into_iter()
        .map(|solve_state| {
            TierRow {
                solve_state,
                ..TierRow::default()
            }
            .state_text()
        })
        .collect();
    assert_eq!(sentences.len(), states.len());
}

/// The states of the flat rows. Every concave row is cut with a tool, and only a settled row is
/// certain.
fn flat_states(rows: &[TierRow]) -> Vec<TierSolveState> {
    for row in rows {
        let settled = matches!(
            row.solve_state,
            TierSolveState::Solved | TierSolveState::ToolCut
        );
        assert_eq!(row.strategy_is_uncertain, !settled, "{row:?}");
        assert_eq!(
            row.solve_state == TierSolveState::ToolCut,
            row.kind == TierRowKind::Concave,
            "{row:?}"
        );
    }
    rows.iter()
        .filter(|row| row.kind == TierRowKind::Flat)
        .map(|row| row.solve_state)
        .collect()
}

#[test]
fn the_rows_carry_the_state_of_the_solve() {
    use TierSolveState::{Blocked, Estimated, Failed, NeedsAnchor, NotSolved, Solved, Stale};
    let design = Design::concave_fixture();
    let n = design.effective_refractive_index();
    let solved = design.solve().expect("the fixture's flat tiers solve");

    assert_eq!(flat_states(&tier_items_stale(&design, n)), [NotSolved; 5]);
    let fresh = tier_items_from_solved(&design, &solved, n);
    assert_eq!(flat_states(&fresh), [Solved; 5]);

    let mut longer = design.clone();
    let mut tier = design.tiers[4].clone();
    "Extra".clone_into(&mut tier.name);
    longer
        .apply_edit(Edit::AddTier { index: 5, tier })
        .expect("a sixth tier");
    let last = LastSolve::new(&design, solved.clone()).expect("one reading per tier");
    let dirty = BTreeSet::from([1]);
    let kept = tier_items_stale_with_last_solved(&longer, n, Some(&last), &dirty);
    assert_eq!(
        flat_states(&kept),
        [Stale, NotSolved, Stale, Stale, Stale, NotSolved]
    );
    let unknown = tier_items_stale_with_last_solved(&longer, n, None, &dirty);
    assert_eq!(flat_states(&unknown), [NotSolved; 6]);

    let mut unanchored = design.clone();
    for index in [3, 4] {
        unanchored
            .apply_edit(Edit::SetConstraint {
                index,
                constraint: MeetConstraint::MeetExisting,
            })
            .expect("the crown loses its anchors");
    }
    let rows = tier_items(&unanchored, n);
    assert_eq!(
        flat_states(&rows),
        [Blocked, Blocked, Blocked, NeedsAnchor, NeedsAnchor]
    );
    for row in &rows[..3] {
        assert_eq!(row.strategy_detail, OTHER_BLOCK);
    }

    let mut doubtful = solved.clone();
    doubtful[2].strategy = SolveStrategy::Failed;
    doubtful[1].strategy = SolveStrategy::LeastSquaresFallback;
    let rows = tier_items_from_solved(&design, &doubtful, n);
    assert_eq!(
        flat_states(&rows),
        [Solved, Estimated, Failed, Solved, Solved]
    );

    let short = tier_items_from_solved(&design, &solved[..4], n);
    assert_eq!(flat_states(&short), [NotSolved; 5]);

    let error = DesignSolveError::from(WorkerSpawnError::from(std::io::Error::other("no thread")));
    let reason = error.to_string();
    let rows = tier_items_from_result(&design, &Err(error), n);
    assert_eq!(flat_states(&rows), [Blocked; 5]);
    for row in &rows[..5] {
        assert_eq!(row.strategy_detail, reason);
    }
}
