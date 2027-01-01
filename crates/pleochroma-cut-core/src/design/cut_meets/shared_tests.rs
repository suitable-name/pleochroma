//! Tests of the solids a walk holds: one `StoneWalk` builds each position's solid once for all
//! the calls asked of it, every `Design` method gives the answer the walk gives, and a walk never
//! reads a solid of a stone that is not its own (the solids belong to the walk; there is no
//! store beyond it).
//!
//! The counters of `timing_support` are per thread, so another test that runs at the same time
//! cannot add to the counts of a test here. The designs are the 8-tier brilliant and the 9-tier
//! Pentalume: a few solids each, so every test runs in well under a second.

use super::{
    DEFAULT_SNAP_MAX_MOVE_FRACTION,
    tests::{PENTALUME_FREED, design_from_asc, units},
};
use crate::{
    design::{
        ConstraintTier, Design, ScheduleMeta,
        timing_support::{reset_walk_counts, take_walk_counts},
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

/// The four `Design` calls of an editor refresh each make a walk of their own and
/// build their own solids (nothing is kept between them), and each gives the answer the one
/// walk gives.
#[test]
fn the_design_calls_of_a_refresh_each_walk_and_agree_with_one_walk() {
    let (design, solved) = picked();

    reset_walk_counts();
    let meets = design.cut_meets(&solved);
    let targets = design.meet_targets(&solved);
    let states = design.meet_pick_states(&solved);
    let corners = design.pick_corners(&solved, LOWER_GIRDLE);
    let separate = take_walk_counts();
    assert_eq!(separate.walks, 4, "each call makes its own walk");
    let mut distinct = separate.positions.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(
        distinct.len() < separate.positions.len(),
        "a solid is built again by the call that needs it (no store between walks): {:?}",
        separate.positions
    );

    let walk = design.stone_walk(&solved).expect("the stone closes");
    assert_eq!(Some(walk.cut_meets()), meets);
    assert_eq!(Some(walk.meet_targets()), targets);
    assert_eq!(walk.meet_pick_states(), states);
    assert_eq!(walk.pick_corners(LOWER_GIRDLE), corners);
    assert!(targets.is_some_and(|found| !found.is_empty()));
    assert!(!states.is_empty(), "the stored pick has a state");
    assert!(corners.is_some_and(|found| !found.is_empty()));
}

/// `meet_pick_states` builds the finished stone's solid with its walk and one solid per
/// picked tier (k picked tiers, k + 1 solids), and none when no tier has a pick.
#[test]
fn the_pick_states_build_the_finished_stone_and_one_solid_per_picked_tier() {
    let (design, solved) = picked();
    let picked_tiers = design.tier_meet_picks.len();
    assert!(picked_tiers > 0, "the fixture stores a pick");

    reset_walk_counts();
    let states = design.meet_pick_states(&solved);
    let counts = take_walk_counts();
    assert!(!states.is_empty(), "the stored pick has a state");
    assert_eq!(counts.walks, 1, "the finished stone is built once");
    assert_eq!(
        counts.positions.len(),
        picked_tiers,
        "one solid per picked tier: {:?}",
        counts.positions
    );

    let mut bare = design;
    bare.tier_meet_picks.clear();
    reset_walk_counts();
    assert_eq!(bare.meet_pick_states(&solved).len(), 0);
    let none = take_walk_counts();
    assert_eq!((none.walks, none.positions.len()), (0, 0));
}

/// Two different designs asked in turn in one process never share a stale walk: every
/// answer equals the answer of a fresh, never-used design of the same content, and two calls of
/// the same design agree.
#[test]
fn alternating_two_designs_never_reads_a_stale_walk() {
    let first = design_from_asc(PENTALUME_FREED);
    let first_solved = first.solve().expect("every imported tier is pinned");
    let mut second = first.clone();
    second.tiers[PENTALUME_P3].constraint =
        MeetConstraint::ScaleReference(first_solved[PENTALUME_P3].mast * 0.995);
    let second_solved = second.solve().expect("the changed design solves");

    let fresh_first = first.cut_meets(&first_solved);
    let fresh_second = second.cut_meets(&second_solved);
    assert_ne!(fresh_first, fresh_second, "the two stones differ");
    for _ in 0..2 {
        assert_eq!(first.cut_meets(&first_solved), fresh_first);
        assert_eq!(second.cut_meets(&second_solved), fresh_second);
    }
}

/// A snap that moves tiers gives the same report whether or not `cut_meets` ran on the unmoved
/// design first, and `cut_meets` of the moved design equals a fresh answer: the walk after a
/// move reads the solids of the moved stone.
#[test]
fn a_snap_reads_no_solid_of_the_stone_before_the_move() {
    let design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    let max_move = units(0.3);

    let mut cold = design.clone();
    let cold_report = cold
        .snap_depths_to_meets(&solved, max_move)
        .expect("the stone closes");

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
    assert_eq!(warm.cut_meets(&resolved), Some(after));
    // A second snap after those calls and on a fresh clone agree as well.
    let mut fresh = warm.clone();
    let again = warm
        .snap_depths_to_meets(&resolved, DEFAULT_SNAP_MAX_MOVE_FRACTION * size)
        .expect("the stone closes");
    assert_eq!(
        fresh.snap_depths_to_meets(&resolved, DEFAULT_SNAP_MAX_MOVE_FRACTION * size),
        Some(again)
    );
}

/// Two designs that differ in one mast do not share a position's targets: the second builds every
/// solid it needs, as many as it builds on its own, and gives its own answer.
#[test]
fn designs_that_differ_in_one_mast_share_no_solid() {
    let first = design_from_asc(PENTALUME_FREED);
    let solved = first.solve().expect("every imported tier is pinned");
    let mut second = first.clone();
    second.tiers[PENTALUME_P3].constraint =
        MeetConstraint::ScaleReference(solved[PENTALUME_P3].mast * 0.995);
    let second_solved = second.solve().expect("the changed design solves");

    reset_walk_counts();
    let cold = second.cut_meets(&second_solved);
    let cold_counts = take_walk_counts();
    assert!(
        !cold_counts.positions.is_empty(),
        "the changed design builds solids"
    );

    first.cut_meets(&solved).expect("the stone closes");
    reset_walk_counts();
    let warm = second.cut_meets(&second_solved);
    let warm_counts = take_walk_counts();
    assert_eq!(warm_counts.positions, cold_counts.positions);
    assert_eq!(warm, cold);
}

/// One `StoneWalk` answers the calls of an editor refresh with one walk over the stone
/// (the `Design` methods make one each, four above), builds no position's solid twice, and gives
/// what each `Design` method gives on its own.
#[test]
fn one_stone_walk_serves_the_calls_of_a_refresh_and_gives_their_cold_answers() {
    let (design, solved) = picked();

    reset_walk_counts();
    let walk = design.stone_walk(&solved).expect("the stone closes");
    let meets = walk.cut_meets();
    let targets = walk.meet_targets();
    let states = walk.meet_pick_states();
    let corners = walk.pick_corners(LOWER_GIRDLE);
    let by_tier = walk.pick_corners_by_tier();
    let size = walk.size();
    let shared = take_walk_counts();
    assert_eq!(shared.walks, 1, "the handle is the one walk of the refresh");
    let mut distinct = shared.positions.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        shared.positions.len(),
        "no position was built twice: {:?}",
        shared.positions
    );
    assert!(
        !shared.positions.is_empty(),
        "the stone has solids to build"
    );

    assert_eq!(design.cut_meets(&solved).as_ref(), Some(&meets));
    assert_eq!(size.to_bits(), meets.size.to_bits());
    assert_eq!(design.meet_targets(&solved), Some(targets.clone()));
    assert_eq!(design.meet_pick_states(&solved), states);
    assert_eq!(design.pick_corners(&solved, LOWER_GIRDLE), corners);
    assert_eq!(design.pick_corners_by_tier(&solved), Some(by_tier));
    assert_ne!(targets, [] as [super::reanchor::MeetTarget; 0]);
    assert!(!states.is_empty(), "the stored pick has a state");
    assert!(corners.is_some_and(|found| !found.is_empty()));
}

/// A stone that cannot be walked has no handle, exactly where the `Design` calls answer
/// `None`: masts that are not one per tier.
#[test]
fn a_stone_that_cannot_be_walked_has_no_walk() {
    let (design, solved) = picked();
    assert!(design.stone_walk(&solved[..3]).is_none());
    assert!(design.stone_walk(&[]).is_none());
    assert_eq!(design.cut_meets(&solved[..3]), None);
    assert_eq!(design.meet_targets(&solved[..3]), None);
    assert_eq!(design.pick_corners_by_tier(&solved[..3]), None);
    assert!(design.stone_walk(&solved).is_some());
}
