//! Picked corners across phases: precedence over the level rules, the signed maximum over
//! the instances, and range rejection in phase one and in refinement.

use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

use glam::{DMat3, DVec3};

use super::{
    Origin, PICK_CAUSE_RANGE, Run, SolveContext,
    test_fixtures::{anchor, meet, normal, phase_one, tier},
};
use crate::geometry::meet_solver::{
    ConstructiveCause, MeetConstraint, MeetPick, MeetPickPlane, MeetTierInput, SolveControl,
    solve_meet_points_with_facts,
};

const TARGET: usize = 6;

fn pick_of(planes: [(usize, f64); 3]) -> MeetPick {
    MeetPick {
        planes: planes.map(|(tier, index)| MeetPickPlane { tier, index }),
    }
}

/// Where the planes `n . x = m` meet, by a matrix inverse (not the solver's formula).
fn corner(planes: [(DVec3, f64); 3]) -> DVec3 {
    let matrix = DMat3::from_cols(planes[0].0, planes[1].0, planes[2].0).transpose();
    matrix.inverse() * DVec3::new(planes[0].1, planes[1].1, planes[2].1)
}

fn close(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-12, "{got} vs {want}");
}

/// Box `[-1,1] x [-0.6,0.6] x [-1,1]` (gear 4) with the east wall at `east`, and a 45 degree
/// pavilion facet at azimuths 0, 225 and 45 that names culet and east and is picked at the
/// crown corner of east, north and table.
fn picked_box(east: f64, picked: bool) -> Vec<MeetTierInput> {
    let mut target = tier(-45.0, &[0.0, 2.5, 0.5], meet(&["culet", "east"]), "X");
    if picked {
        target.pick = Some(pick_of([(2, 0.0), (3, 1.0), (0, 0.0)]));
    }
    vec![
        anchor(0.0, &[], 0.6, "table"),
        anchor(-0.0, &[], 0.6, "culet"),
        anchor(90.0, &[0.0], east, "east"),
        anchor(90.0, &[1.0], 1.0, "north"),
        anchor(90.0, &[2.0], 1.0, "west"),
        anchor(90.0, &[3.0], 1.0, "south"),
        target,
    ]
}

/// The pick beats both a named level and a repair override and
/// takes the largest signed projection, which is neither the first instance's (0.283) nor the
/// largest in magnitude (-1.424), and follows a moved plane. Fails on any of those choices
/// or when a level pick is recorded.
#[test]
fn the_pick_wins_over_named_and_override_with_the_signed_maximum() {
    let control = SolveControl::default();
    let mut ran = 0;
    for east in [1.0, 0.9] {
        let corner_point = corner([
            (normal(90.0, 0.0, true), east),
            (normal(90.0, 90.0, true), 1.0),
            (normal(0.0, 0.0, true), 0.6),
        ]);
        let projections = [0.0, 225.0, 45.0].map(|az| normal(45.0, az, false).dot(corner_point));
        // By hand: (1/2)(east + 1) - 0.6 / sqrt2 at azimuth 45.
        let by_hand = 0.6_f64.mul_add(-FRAC_1_SQRT_2, f64::midpoint(east, 1.0));
        close(projections[2], by_hand);
        assert!(projections[0] > 0.0 && projections[0] < projections[2]);
        assert!(projections[1] < -projections[2]);

        let tiers = picked_box(east, true);
        let ctx = SolveContext::new(4, &tiers);
        for overrides in [BTreeMap::new(), BTreeMap::from([(TARGET, 1)])] {
            let run = phase_one(&ctx, &overrides, &BTreeMap::new(), &control);
            close(run.res.mast[TARGET], by_hand);
            assert!(run.res.origin[TARGET] == Origin::ConstructivePicked);
            assert_eq!(run.res.phase1_pick[TARGET], None);
            assert_eq!(run.res.last_pick[TARGET], None);
            let constraints = &run.res.constructive[TARGET];
            assert_eq!(constraints.cause, ConstructiveCause::PickedCorner);
            assert_eq!(constraints.picked_planes, Some([(2, 0), (3, 0), (0, 0)]));
            assert_eq!(constraints.available_named, [1, 2]);
            assert_eq!(constraints.enforced_named, [] as [usize; 0]);

            let full = ctx
                .run_pipeline(&overrides, &BTreeMap::new(), &control)
                .expect("never cancels");
            close(full.mast[TARGET], by_hand);
            assert!(full.origin[TARGET] == Origin::ConstructivePicked);
            ran += 1;
        }

        // The conflicting constraints are real: without the pick they give other masts.
        let unpicked = picked_box(east, false);
        let ctx = SolveContext::new(4, &unpicked);
        let named = phase_one(&ctx, &BTreeMap::new(), &BTreeMap::new(), &control);
        close(named.res.mast[TARGET], FRAC_1_SQRT_2 * (east + 0.6));
        assert!(named.res.origin[TARGET] == Origin::ConstructiveNamed);
        let forced = phase_one(
            &ctx,
            &BTreeMap::from([(TARGET, 1)]),
            &BTreeMap::new(),
            &control,
        );
        assert_eq!(
            forced.res.constructive[TARGET].cause,
            ConstructiveCause::RepairOverride
        );
        assert!((forced.res.mast[TARGET] - by_hand).abs() > 0.05);
    }
    assert_eq!(ran, 4);
}

const RANGE_TARGET: usize = 7;
const SHALLOW: usize = 6;

/// A box (gear 360) with a wall at azimuth 1 degree, `shallow` out from the axis. It meets
/// the east wall at `z = (shallow - cos 1) / sin 1`, so a crown facet picked at that corner
/// (with the table) has a small mast near 1.05, one above the limit at 1.3 and a negative
/// one at 0.7.
fn shallow_box(shallow: f64, picked: bool) -> Vec<MeetTierInput> {
    let mut target = tier(45.0, &[45.0], MeetConstraint::MeetExisting, "X");
    if picked {
        target.pick = Some(pick_of([(2, 0.0), (SHALLOW, 1.0), (0, 0.0)]));
    }
    vec![
        anchor(0.0, &[], 0.6, "table"),
        anchor(-0.0, &[], 0.6, "culet"),
        anchor(90.0, &[0.0], 1.0, "east"),
        anchor(90.0, &[90.0], 1.0, "north"),
        anchor(90.0, &[180.0], 1.0, "west"),
        anchor(90.0, &[270.0], 1.0, "south"),
        anchor(90.0, &[1.0], shallow, "shallow"),
        target,
    ]
}

/// The mast the picked corner of [`shallow_box`] gives, from the plane equations.
fn shallow_value(shallow: f64) -> f64 {
    let point = corner([
        (normal(90.0, 0.0, true), 1.0),
        (normal(90.0, 1.0, true), shallow),
        (normal(0.0, 0.0, true), 0.6),
    ]);
    normal(45.0, 45.0, true).dot(point)
}

/// A pick whose mast is nonpositive or above the domination limit leaves phase one
/// exactly as without a pick, with the range reason. Fails when the value is clamped or used.
#[test]
fn an_out_of_range_pick_reproduces_the_unpicked_phase_one() {
    assert!(shallow_value(0.7) < 0.0);
    assert!(shallow_value(1.3) > 4.0 * 1.3);
    let control = SolveControl::default();
    let mut ran = 0;
    for shallow in [0.7, 1.3] {
        let with = shallow_box(shallow, true);
        let without = shallow_box(shallow, false);
        let picked = phase_one(
            &SolveContext::new(360, &with),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &control,
        );
        let plain = phase_one(
            &SolveContext::new(360, &without),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &control,
        );
        assert_eq!(picked.res.pick_cause[RANGE_TARGET], Some(PICK_CAUSE_RANGE));
        assert_eq!(plain.res.pick_cause[RANGE_TARGET], None);
        assert_eq!(
            picked.res.mast[RANGE_TARGET].to_bits(),
            plain.res.mast[RANGE_TARGET].to_bits()
        );
        assert_eq!(
            picked.res.phase1_pick[RANGE_TARGET],
            plain.res.phase1_pick[RANGE_TARGET]
        );
        assert!(picked.res.phase1_pick[RANGE_TARGET].is_some());
        assert!(picked.res.origin[RANGE_TARGET] == plain.res.origin[RANGE_TARGET]);

        // The whole solve agrees too, and its report names the reason.
        let (solved, _) = solve_meet_points_with_facts(360, &with, &control).expect("solve");
        let (bare, _) = solve_meet_points_with_facts(360, &without, &control).expect("solve");
        assert_eq!(
            solved[RANGE_TARGET].mast.to_bits(),
            bare[RANGE_TARGET].mast.to_bits()
        );
        assert!(
            solved[RANGE_TARGET]
                .detail
                .contains("(picked corner not usable: the picked point is out of range)"),
            "{}",
            solved[RANGE_TARGET].detail
        );
        ran += 1;
    }
    assert_eq!(ran, 2);
}

/// Phase one on [`shallow_box`] at an in-range wall, then the wall moved for one sweep. The
/// unpicked run starts the sweep from the picked run's target mast, so both apply the level
/// rules to the same state.
fn swept(moved: f64) -> (Run, Run, f64) {
    let control = SolveControl::default();
    let none = BTreeMap::new();
    let with = shallow_box(1.05, true);
    let without = shallow_box(1.05, false);
    let with_ctx = SolveContext::new(360, &with);
    let without_ctx = SolveContext::new(360, &without);
    let anchors = BTreeMap::new();
    let mut picked = phase_one(&with_ctx, &none, &anchors, &control);
    assert!(picked.res.origin[RANGE_TARGET] == Origin::ConstructivePicked);
    let start = picked.res.mast[RANGE_TARGET];
    close(start, shallow_value(1.05));
    let mut plain = phase_one(&without_ctx, &none, &anchors, &control);
    plain.res.mast[RANGE_TARGET] = start;
    picked.res.mast[SHALLOW] = moved;
    plain.res.mast[SHALLOW] = moved;
    with_ctx
        .refine_sweep(&mut picked, &none, &control)
        .expect("sweep");
    without_ctx
        .refine_sweep(&mut plain, &none, &control)
        .expect("sweep");
    (picked, plain, start)
}

/// In refinement, a corner that left the range falls back to the level rules with the
/// range reason and the tier no longer counts as picked. Fails when the stale or the
/// out-of-range corner value is written.
#[test]
fn an_out_of_range_pick_falls_back_in_refinement() {
    let mut ran = 0;
    for moved in [0.7, 1.3] {
        let (picked, plain, start) = swept(moved);
        assert_eq!(picked.res.pick_cause[RANGE_TARGET], Some(PICK_CAUSE_RANGE));
        assert_eq!(plain.res.pick_cause[RANGE_TARGET], None);
        assert!(picked.res.origin[RANGE_TARGET] == Origin::Refined);
        assert_eq!(
            picked.res.mast[RANGE_TARGET].to_bits(),
            plain.res.mast[RANGE_TARGET].to_bits()
        );
        assert_eq!(
            picked.res.last_pick[RANGE_TARGET],
            plain.res.last_pick[RANGE_TARGET]
        );
        assert!((picked.res.mast[RANGE_TARGET] - start).abs() > 0.5);
        ran += 1;
    }
    assert_eq!(ran, 2);
    // The wall at 1.3 cuts nothing, so the nearest level below the old mast is first touch.
    let (picked, _, _) = swept(1.3);
    close(
        picked.res.mast[RANGE_TARGET],
        0.6_f64.mul_add(FRAC_1_SQRT_2, 1.0),
    );
}

/// A table facet picked at a corner of the table and two walls has exactly the table's
/// mast, so the minimum (strict) and the limit (inclusive) of a picked corner are bracketed
/// to the bit. Fails when either comparison in the picked mast moves.
#[test]
fn a_picked_mast_is_bracketed_at_both_limits() {
    let mut target = tier(0.0, &[], MeetConstraint::MeetExisting, "X");
    target.pick = Some(pick_of([(0, 0.0), (1, 0.0), (2, 90.0)]));
    let tiers = vec![
        anchor(0.0, &[], 0.6, "table"),
        anchor(90.0, &[0.0], 1.0, "east"),
        anchor(90.0, &[90.0], 1.0, "north"),
        target,
    ];
    let ctx = SolveContext::new(360, &tiers);
    let cases = [
        (1e-9_f64, false),
        (1e-9_f64.next_up(), true),
        (4.0, true),
        (4.0_f64.next_up(), false),
    ];
    let mut ran = 0;
    for (value, usable) in cases {
        let anchors = BTreeMap::from([(0, value)]);
        let run = phase_one(&ctx, &BTreeMap::new(), &anchors, &SolveControl::default());
        if usable {
            assert!(run.res.origin[3] == Origin::ConstructivePicked, "{value:e}");
            assert_eq!(run.res.mast[3].to_bits(), value.to_bits(), "{value:e}");
            assert_eq!(run.res.pick_cause[3], None, "{value:e}");
        } else {
            assert!(run.res.origin[3] != Origin::ConstructivePicked, "{value:e}");
            assert_eq!(run.res.pick_cause[3], Some(PICK_CAUSE_RANGE), "{value:e}");
        }
        ran += 1;
    }
    assert_eq!(ran, 4);
}
