//! The table of angle ranges lists what the search can turn.

use super::*;
use crate::{
    design_state::{begin_solve, install, run_solve},
    optimization::plan_tests::{brilliant, state_of, unsolvable},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::Edit;
use std::{sync::atomic::AtomicBool, time::Duration};

/// Solves the state's design and installs the answer.
fn solve(state: &mut AppState) {
    let job = begin_solve(state).expect("a job");
    let response = run_solve(&job, &AtomicBool::new(false));
    install(state, job.generation, response, Duration::ZERO);
}

/// Each row's tier with the ends of its range.
fn ends(rows: &[RangeRow]) -> Vec<(usize, f64, f64)> {
    rows.iter()
        .map(|row| (row.tier, row.min_deg, row.max_deg))
        .collect()
}

#[test]
fn a_pinned_tier_is_listed_with_its_range() {
    let design = brilliant();
    let solved = design.solve().expect("the design solves");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    measure_anchor_hinges(&mut options, &design, &solved, None).expect("hinges");
    let expected = range_rows(&design, &options).expect("the rows");

    let mut state = state_of(design);
    let unsolved = RangesJob::capture(&state, true).rows();
    solve(&mut state);
    let generation = state.session.current_generation();
    assert!(state.solve.current_tiers(generation).is_some(), "premise");
    let installed = RangesJob::capture(&state, true).rows();

    assert_eq!(unsolved, Ok(expected.clone()));
    assert_eq!(installed, Ok(expected.clone()));
    let listed = ends(&expected);
    assert!(listed.contains(&(0, -46.0, -36.0)), "{listed:?}");
    assert!(listed.contains(&(5, 29.5, 39.5)), "{listed:?}");
    assert!(expected.iter().all(|row| !row.driven));
    for tier in [1, 3, 7] {
        assert!(listed.iter().all(|row| row.0 != tier), "tier {tier}");
    }
}

#[test]
fn the_ranges_use_a_current_solve_and_no_other() {
    let design = unsolvable();
    let mut pinned = design.clone();
    pinned.tiers[0].constraint = MeetConstraint::ScaleReference(0.6);
    let mut other = state_of(pinned);
    let response = run_solve(
        &begin_solve(&mut other).expect("a job"),
        &AtomicBool::new(false),
    );
    let mut state = state_of(design.clone());
    let generation = begin_solve(&mut state).expect("a job").generation;
    install(&mut state, generation, response, Duration::ZERO);

    let masts = state
        .solve
        .current_tiers(generation)
        .expect("premise: the answer is installed")
        .to_vec();
    measure_anchor_hinges(&mut OptimizeOptions::default(), &design, &masts, None)
        .expect("premise: the tiers give hinges");

    let before = RangesJob::capture(&state, true);
    assert_eq!(
        before.key(),
        RangesKey {
            generation,
            vary_anchored: true
        }
    );
    let rows = before.rows().expect("the installed answer is used");
    assert_eq!(rows.iter().map(|row| row.tier).collect::<Vec<_>>(), [0]);

    let mut tier = state.session.design.tiers[0].clone();
    tier.name = "B".to_owned();
    state
        .session
        .try_apply(Edit::ModifyTier { index: 0, tier })
        .expect("the rename applies");
    let after = RangesJob::capture(&state, true);
    assert!(after.key().generation > generation);
    assert!(after.key().vary_anchored);
    let error = after.rows().expect_err("the old answer is left");
    assert!(
        error.starts_with("The angle ranges need a solved design: "),
        "{error}"
    );
}

#[test]
fn a_free_tier_is_listed_without_a_solve() {
    let state = state_of(unsolvable());
    let rows = RangesJob::capture(&state, false)
        .rows()
        .expect("no solve is needed");
    assert_eq!(ends(&rows), [(0, 25.0, 35.0)]);
    let error = RangesJob::capture(&state, true)
        .rows()
        .expect_err("the hinges need a solve");
    assert!(
        error.starts_with("The angle ranges need a solved design: "),
        "{error}"
    );
}
