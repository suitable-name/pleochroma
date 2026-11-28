//! Tests of the shared solids: every call that walks the stone cut so far builds each position's
//! solid once between them, gives the answer it gives on its own, and never reads a solid of a
//! stone that is not its own.
//!
//! The crate's own tests keep one store of solids per thread (see `solids`), and the counters of
//! `timing_support` are per thread too, so another test that runs at the same time can neither
//! warm nor evict the store of a test here, nor add to its counts. Each test empties its store
//! first. The designs are the 8-tier brilliant and the 9-tier Pentalume: a few solids each, so
//! every test runs in well under a second.

use super::{
    DEFAULT_SNAP_MAX_MOVE_FRACTION,
    tests::{PENTALUME_FREED, design_from_asc, units},
};
use crate::{
    design::{
        ConstraintTier, Design, ScheduleMeta,
        timing_support::{clear_solid_store, reset_walk_counts, take_walk_counts},
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};

/// The brilliant's girdle, pavilion mains and lower girdle (as in `pick_tests`).
const GIRDLE: usize = 4;
/// The pavilion mains.
const PAVILION_MAIN: usize = 5;
/// The lower girdle, which the picked design cuts to a corner.
const LOWER_GIRDLE: usize = 6;
/// The Pentalume tier (the third) whose mast the third test changes.
const PENTALUME_P3: usize = 2;

/// The standard round brilliant, every tier pinned.
fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The brilliant with its lower girdle cut to a corner of the girdle and the mains, and its solve.
fn picked() -> (Design, Vec<SolvedTier>) {
    let mut design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let corner = design
        .pick_corners(&solved, LOWER_GIRDLE)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.tiers == [GIRDLE, PAVILION_MAIN])
        .expect("the girdle and the pavilion mains form a corner");
    let edit = design
        .meet_pick_edit(LOWER_GIRDLE, &corner)
        .expect("every tier at the corner is named");
    design.apply_edit(edit).expect("the batch applies");
    let solved = design.solve().expect("the picked design solves");
    (design, solved)
}

/// The four calls of an editor refresh, one after the other from an empty store, build each
/// position's solid once in all (as many as `cut_meets` alone builds) and give what each gives
/// from an empty store on its own.
#[test]
fn the_calls_of_a_refresh_build_each_solid_once_and_agree_with_their_cold_answers() {
    let (design, solved) = picked();

    clear_solid_store();
    reset_walk_counts();
    let meets = design.cut_meets(&solved);
    let targets = design.meet_targets(&solved);
    let states = design.meet_pick_states(&solved);
    let corners = design.pick_corners(&solved, LOWER_GIRDLE);
    let shared = take_walk_counts();
    assert_eq!(shared.walks, 4, "each call makes its own walk");

    clear_solid_store();
    reset_walk_counts();
    assert_eq!(design.cut_meets(&solved), meets);
    let alone = take_walk_counts();
    assert!(
        !alone.positions.is_empty(),
        "cut_meets builds a solid for every tier after the first"
    );
    assert_eq!(
        shared.positions.len(),
        alone.positions.len(),
        "the other three calls build nothing the first did not"
    );
    let mut distinct = shared.positions.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        shared.positions.len(),
        "no position was built twice: {:?}",
        shared.positions
    );

    clear_solid_store();
    assert_eq!(design.meet_targets(&solved), targets);
    clear_solid_store();
    assert_eq!(design.meet_pick_states(&solved), states);
    clear_solid_store();
    assert_eq!(design.pick_corners(&solved, LOWER_GIRDLE), corners);
    assert!(targets.is_some_and(|found| !found.is_empty()));
    assert!(!states.is_empty(), "the stored pick has a state");
    assert!(corners.is_some_and(|found| !found.is_empty()));
}

/// A snap that moves tiers gives the same report from an empty store and from a store warmed by
/// `cut_meets` on the unmoved design, and `cut_meets` of the moved design equals its answer from
/// an empty store: the walk after a move reads the solids of the moved stone.
#[test]
fn a_snap_reads_no_solid_of_the_stone_before_the_move() {
    let design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    let max_move = units(0.3);

    clear_solid_store();
    let mut cold = design.clone();
    let cold_report = cold
        .snap_depths_to_meets(&solved, max_move)
        .expect("the stone closes");

    clear_solid_store();
    design.cut_meets(&solved).expect("the stone closes");
    let mut warm = design;
    let warm_report = warm
        .snap_depths_to_meets(&solved, max_move)
        .expect("the stone closes");

    assert!(!cold_report.moved.is_empty(), "the snap moves a tier");
    assert_eq!(warm_report, cold_report);
    assert_eq!(warm.tiers, cold.tiers);

    let resolved = warm.solve().expect("the snapped design solves");
    let after = warm.cut_meets(&resolved).expect("the stone closes");
    let size = after.size;
    clear_solid_store();
    assert_eq!(warm.cut_meets(&resolved), Some(after));
    // A second snap on the warmed store and on an empty one agree as well.
    let mut fresh = warm.clone();
    let again = warm
        .snap_depths_to_meets(&resolved, DEFAULT_SNAP_MAX_MOVE_FRACTION * size)
        .expect("the stone closes");
    clear_solid_store();
    assert_eq!(
        fresh.snap_depths_to_meets(&resolved, DEFAULT_SNAP_MAX_MOVE_FRACTION * size),
        Some(again)
    );
}

/// Two designs that differ in one mast do not share a position's targets: the second builds every
/// solid it needs, as many as it builds from an empty store, and gives its own answer.
#[test]
fn designs_that_differ_in_one_mast_share_no_solid() {
    let first = design_from_asc(PENTALUME_FREED);
    let solved = first.solve().expect("every imported tier is pinned");
    let mut second = first.clone();
    second.tiers[PENTALUME_P3].constraint =
        MeetConstraint::ScaleReference(solved[PENTALUME_P3].mast * 0.995);
    let second_solved = second.solve().expect("the changed design solves");

    clear_solid_store();
    reset_walk_counts();
    let cold = second.cut_meets(&second_solved);
    let cold_counts = take_walk_counts();
    assert!(
        !cold_counts.positions.is_empty(),
        "the changed design builds solids"
    );

    clear_solid_store();
    first.cut_meets(&solved).expect("the stone closes");
    reset_walk_counts();
    let warm = second.cut_meets(&second_solved);
    let warm_counts = take_walk_counts();
    assert_eq!(warm_counts.positions, cold_counts.positions);
    assert_eq!(warm, cold);
}
