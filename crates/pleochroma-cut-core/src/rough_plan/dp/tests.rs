//! The plain-block DP stages' quiet piece-table builder reports a refused lane thread.

use super::build_piece_table_quiet;
use crate::rough_plan::{
    PlanProgress, choose_grid,
    parallel::refuse_lanes_from,
    pareto_front,
    tests::{Lcg, cube, random_designs, settings_with},
};

/// `build_piece_table_quiet` relabels the per-plane `Grid` events of the plain-block DP
/// stages as the stage's own label, but a refused lane thread must reach the caller's callback
/// as `LaneSpawnFailed` unchanged. Replaced with the label (`Alternatives`) it
/// would leave `CallbackHooks::lane_spawn_failed` false, and the application would report a
/// spawn failure in those stages as a user cancel.
#[test]
fn a_refused_lane_in_the_quiet_piece_table_is_reported_not_relabelled() {
    let designs = random_designs(&mut Lcg(41), 12);
    let rough = cube(14.0);
    let settings = settings_with(4, 0.3, 0.2, 1.0);
    let front = pareto_front(&designs);
    let grid = choose_grid(&rough, &settings);
    assert!(!front.is_empty(), "premise: a non-empty front");
    assert!(grid.cells()[0] >= 2, "premise: two planes make two lanes");
    let label = PlanProgress::Alternatives { done: 0, total: 1 };

    let mut working = Vec::new();
    let table = build_piece_table_quiet(
        &grid,
        &front,
        2,
        &mut |event| {
            working.push(event);
            true
        },
        label,
    );
    assert!(table.is_some(), "premise: two lanes build the table");
    assert!(
        !working.is_empty() && working.iter().all(|event| *event == label),
        "premise: the per-plane progress carries the stage label: {working:?}"
    );

    let mut seen = Vec::new();
    refuse_lanes_from(Some(0));
    let refused = build_piece_table_quiet(
        &grid,
        &front,
        2,
        &mut |event| {
            seen.push(event);
            true
        },
        label,
    );
    refuse_lanes_from(None);
    assert!(refused.is_none(), "no lane thread, no table");
    assert!(
        seen.contains(&PlanProgress::LaneSpawnFailed),
        "the callback hears the refused lane thread: {seen:?}"
    );
}
