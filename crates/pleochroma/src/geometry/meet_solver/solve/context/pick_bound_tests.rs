//! Picked-facet lookup at the periodic seam and at the determinant cutoff.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2, TAU};

use super::{
    super::{
        super::{MeetPickPlane, SolvedTier},
        solve_meet_points_with_facts,
    },
    *,
};

fn tier(angle_deg: f64, indices: &[f64], constraint: MeetConstraint) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: Vec::new(),
        pick: None,
    }
}

fn row(indices: &[f64]) -> MeetTierInput {
    tier(45.0, indices, MeetConstraint::MeetExisting)
}

fn pick_of(planes: [(usize, f64); 3]) -> MeetPick {
    MeetPick {
        planes: planes.map(|(tier, index)| MeetPickPlane { tier, index }),
    }
}

/// Positions on both sides of the wrap are one position within `1e-6`, in both
/// directions. Fails when the remainder is compared one-sided or the bracket widens.
#[test]
fn an_index_matches_across_the_seam_within_the_tolerance() {
    let below = 96.0 - 5e-7;
    assert_eq!(pick_instance(&row(&[10.0, 0.0]), 96.0, below), Some(1));
    assert_eq!(pick_instance(&row(&[10.0, below]), 96.0, 0.0), Some(1));
    assert_eq!(pick_instance(&row(&[5e-7]), 96.0, 96.0 - 2e-7), Some(0));
    for centre in [0.0, 10.0] {
        for sign in [1.0, -1.0] {
            let inside = f64::mul_add(sign, 9e-7, centre);
            let outside = f64::mul_add(sign, 1.1e-6, centre);
            assert_eq!(
                pick_instance(&row(&[centre]), 96.0, inside),
                Some(0),
                "{inside}"
            );
            assert_eq!(
                pick_instance(&row(&[centre]), 96.0, outside),
                None,
                "{outside}"
            );
            assert_eq!(
                pick_instance(&row(&[inside]), 96.0, centre),
                Some(0),
                "{inside}"
            );
        }
    }
}

/// Repeated equivalent positions resolve to the first, a row without indices to its
/// only instance, and an unresolvable position to none. Fails when the last duplicate wins.
#[test]
fn equivalent_positions_resolve_to_the_first_instance() {
    assert_eq!(
        pick_instance(&row(&[12.0, 108.0, -84.0]), 96.0, 12.0),
        Some(0)
    );
    assert_eq!(pick_instance(&row(&[-84.0, 12.0]), 96.0, 12.0), Some(0));
    assert_eq!(
        pick_instance(&row(&[12.000_000_5, 12.0]), 96.0, 12.0),
        Some(0)
    );
    assert_eq!(
        pick_instance(&row(&[5.0, 108.0, 12.0]), 96.0, -84.0),
        Some(1)
    );
    for index in [3.0, f64::NAN, 1e300] {
        assert_eq!(pick_instance(&row(&[]), 96.0, index), Some(0));
    }
    assert_eq!(pick_instance(&row(&[0.0]), 96.0, f64::NAN), None);
    assert_eq!(pick_instance(&row(&[0.0]), 96.0, 1e300), None);
}

/// Three rows without indices and the picking row, with `third` as the third normal: the
/// determinant of `(X, Y, third)` is exactly `third.z`.
fn determinant_case(third: DVec3, order: [usize; 3]) -> Result<[(usize, usize); 3], &'static str> {
    let tiers = vec![row(&[]); 4];
    let normals = vec![vec![DVec3::X], vec![DVec3::Y], vec![third], vec![DVec3::Z]];
    let pick = pick_of(order.map(|tier| (tier, 0.0)));
    resolve_pick(3, &pick, &tiers, &normals, 96.0)
}

/// A corner is usable from `|det| = 0.005` on, for both orientations. Fails when the
/// signed determinant is compared (the negative cases are refused) or the cutoff moves.
#[test]
fn the_determinant_cutoff_is_on_the_magnitude() {
    let third = |det: f64| DVec3::new(det.mul_add(-det, 1.0).sqrt(), 0.0, det);
    let slots = [(0, 0), (1, 0), (2, 0)];
    let under = 5e-3_f64.next_down();
    for det in [5e-3, -5e-3] {
        assert_eq!(determinant_case(third(det), [0, 1, 2]), Ok(slots), "{det}");
        assert_eq!(
            determinant_case(third(det), [1, 0, 2]),
            Ok([(1, 0), (0, 0), (2, 0)]),
            "{det}"
        );
    }
    for det in [under, -under, 0.0] {
        assert_eq!(
            determinant_case(third(det), [0, 1, 2]),
            Err(PICK_CAUSE_PARALLEL),
            "{det}"
        );
    }
    assert_eq!(
        determinant_case(DVec3::new(f64::NAN, 0.0, 1.0), [0, 1, 2]),
        Err(PICK_CAUSE_PARALLEL)
    );
}

/// Every slot resolves to its own instance, and a missing tier, the picking tier, an
/// absent position or a row without that normal is "missing" in every slot.
#[test]
fn all_three_slots_resolve_or_report_a_missing_facet() {
    let tiers = vec![
        row(&[0.0, 1.0]),
        row(&[2.0, 3.0]),
        row(&[4.0, 5.0]),
        row(&[]),
    ];
    let mut normals = vec![
        vec![DVec3::Y, DVec3::X],
        vec![DVec3::Z, DVec3::Y],
        vec![DVec3::Z, DVec3::X],
        vec![DVec3::X],
    ];
    let good = [(0, 1.0), (1, 3.0), (2, 4.0)];
    assert_eq!(
        resolve_pick(3, &pick_of(good), &tiers, &normals, 96.0),
        Ok([(0, 1), (1, 1), (2, 0)])
    );
    for slot in 0..3 {
        for bad in [(9, 0.0), (3, 0.0), (good[slot].0, 77.0)] {
            let mut planes = good;
            planes[slot] = bad;
            assert_eq!(
                resolve_pick(3, &pick_of(planes), &tiers, &normals, 96.0),
                Err(PICK_CAUSE_MISSING),
                "slot {slot}: {bad:?}"
            );
        }
    }
    normals[1].truncate(1);
    assert_eq!(
        resolve_pick(3, &pick_of(good), &tiers, &normals, 96.0),
        Err(PICK_CAUSE_MISSING),
        "a row without the instance's normal"
    );
}

/// The tooth position (gear 4) of a 45 degree crown facet whose normal has `z = det`.
fn skew_index(det: f64) -> f64 {
    (det * SQRT_2).asin() * 4.0 / TAU
}

/// A box of half-width 1 and half-height 0.6 with a third facet anchored through
/// `(1, 0.6, 0.5)` and the picking facet `P` (45 degrees, tooth 0.5, row 4). Girdle tooth 0
/// is `x = 1`, the table `y = 0.6`, and the third normal `n` has `n.z = det`, so those three
/// planes have determinant `det` and meet in `(1, 0.6, 0.5)`.
fn skew_box(det: f64) -> Vec<MeetTierInput> {
    use MeetConstraint::ScaleReference;
    let phi = TAU * skew_index(det) / 4.0;
    let normal = DVec3::new(
        FRAC_1_SQRT_2 * phi.cos(),
        FRAC_1_SQRT_2,
        FRAC_1_SQRT_2 * phi.sin(),
    );
    let through = normal.dot(DVec3::new(1.0, 0.6, 0.5));
    vec![
        tier(90.0, &[0.0, 1.0, 2.0, 3.0], ScaleReference(1.0)),
        tier(0.0, &[], ScaleReference(0.6)),
        tier(-0.0, &[], ScaleReference(0.6)),
        tier(45.0, &[skew_index(det)], ScaleReference(through)),
        row(&[0.5]),
    ]
}

fn solve(tiers: &[MeetTierInput]) -> (Vec<SolvedTier>, Option<&'static str>) {
    let context = SolveContext::new(4, tiers);
    let cause = context.pick_cause[4];
    let (solved, _) =
        solve_meet_points_with_facts(4, tiers, &SolveControl::default()).expect("a small box");
    (solved, cause)
}

/// Just above the cutoff, on both signs and both orientations, the picked facet goes
/// through the substituted corner `(1, 0.6, 0.5)`; just below it solves as unpicked and says
/// why.
#[test]
fn a_skew_corner_is_used_above_the_cutoff_and_refused_below_it() {
    // n_P = (1/2, 1/sqrt 2, 1/2) at the corner (1, 0.6, 0.5).
    let expected = 0.6_f64.mul_add(FRAC_1_SQRT_2, 0.75);
    for det in [5.1e-3, -5.1e-3] {
        let index = skew_index(det);
        for planes in [
            [(0, 0.0), (1, 0.0), (3, index)],
            [(1, 0.0), (0, 0.0), (3, index)],
            [(0, 4.0), (1, 0.0), (3, index + 4.0)],
            [(0, -4.0), (1, 0.0), (3, index - 4.0)],
        ] {
            let mut tiers = skew_box(det);
            tiers[4].pick = Some(pick_of(planes));
            let (solved, cause) = solve(&tiers);
            assert_eq!(cause, None, "{det} {planes:?}");
            assert!(
                (solved[4].mast - expected).abs() <= 1e-10,
                "{det}: {} vs {expected}",
                solved[4].mast
            );
            assert!(solved[4].detail.starts_with("picked corner"));
        }
    }
    for det in [4.9e-3, -4.9e-3] {
        let mut tiers = skew_box(det);
        let (unpicked, _) = solve(&tiers);
        tiers[4].pick = Some(pick_of([(0, 0.0), (1, 0.0), (3, skew_index(det))]));
        let (refused, cause) = solve(&tiers);
        assert_eq!(cause, Some(PICK_CAUSE_PARALLEL), "{det}");
        assert_eq!(refused[4].mast.to_bits(), unpicked[4].mast.to_bits());
        assert_eq!(refused[4].strategy, unpicked[4].strategy);
        assert!(refused[4].detail.contains(PICK_CAUSE_PARALLEL));
    }
}

/// A stated anchor wins over a usable pick; the pick is neither resolved nor reported.
#[test]
fn an_anchor_is_never_driven_by_its_pick() {
    let mut tiers = skew_box(5.1e-3);
    tiers[4].constraint = MeetConstraint::ScaleReference(0.9);
    tiers[4].pick = Some(pick_of([(0, 0.0), (1, 0.0), (3, skew_index(5.1e-3))]));
    let context = SolveContext::new(4, &tiers);
    assert_eq!(context.picks[4], None);
    assert_eq!(context.pick_cause[4], None);
    let (solved, _) = solve(&tiers);
    assert_eq!(solved[4], SolvedTier::given(0.9));
}
