//! Phase one's level rule: rank choice, forced levels, range rejection and named incidence,
//! against projections of a capped box worked out by hand.

use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

use super::{
    Origin, Run, SolveContext,
    test_fixtures::{anchor, meet, phase_one, tier},
};
use crate::geometry::meet_solver::{
    ConstructiveCause, MeetConstraint, MeetTierInput, NamedFallback, SolveControl,
};

/// Index of the facet under test in [`split_box`].
const TARGET: usize = 6;
const EAST: usize = 2;
/// Index of the third wall of [`split_box`].
const THIRD: usize = 4;

/// Height of the table and culet of every box here over `sqrt(2)`.
const HALF_DIAGONAL: f64 = 0.6 * FRAC_1_SQRT_2;

/// The box `[-1,1] x [-0.6,0.6] x [-1,1]` (gear 4) with a 45 degree facet at azimuth 45.
/// Its corners project onto the facet's normal `(1/2, 1/sqrt2, 1/2)` with the positive
/// levels `1 + h`, `1 - h` and `h`, where `h = 0.6 / sqrt2`.
fn capped_box() -> Vec<MeetTierInput> {
    vec![
        anchor(90.0, &[0.0, 1.0, 2.0, 3.0], 1.0, "girdle"),
        anchor(0.0, &[], 0.6, "table"),
        anchor(-0.0, &[], 0.6, "culet"),
        tier(45.0, &[0.5], MeetConstraint::MeetExisting, "X"),
    ]
}

/// The same box with each wall (or pair of walls) a tier of its own, so that references can
/// name them: `walls` are `(name, gear indices)`, followed by the target facet.
fn split_box(
    walls: [(&str, &[f64]); 3],
    target: MeetConstraint,
    extra: Option<MeetTierInput>,
) -> Vec<MeetTierInput> {
    let mut tiers = vec![
        anchor(0.0, &[], 0.6, "table"),
        anchor(-0.0, &[], 0.6, "culet"),
    ];
    for (name, indices) in walls {
        tiers.push(anchor(90.0, indices, 1.0, name));
    }
    // The four walls again, which close the box where `walls` leaves a side open.
    tiers.push(anchor(90.0, &[0.0, 1.0, 2.0, 3.0], 1.0, "girdle"));
    tiers.push(tier(45.0, &[0.5], target, "X"));
    tiers.extend(extra);
    tiers
}

fn run_box(tiers: &[MeetTierInput], overrides: &BTreeMap<usize, usize>) -> Run {
    let ctx = SolveContext::new(4, tiers);
    phase_one(&ctx, overrides, &BTreeMap::new(), &SolveControl::default())
}

fn close(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-12, "{got} vs {want}");
}

/// The default pick is the second level, a forced index picks that
/// level and an excessive one is clamped to the last. Fails when first touch becomes the
/// default, when an oversized index wraps (99 % 3 is 0) or when it is not forced.
#[test]
fn default_and_forced_indices_pick_the_hand_computed_levels() {
    let tiers = capped_box();
    let cases = [
        (None, 1, 1.0 - HALF_DIAGONAL, ConstructiveCause::RankOne),
        (
            Some(0),
            0,
            1.0 + HALF_DIAGONAL,
            ConstructiveCause::RepairOverride,
        ),
        (
            Some(1),
            1,
            1.0 - HALF_DIAGONAL,
            ConstructiveCause::RepairOverride,
        ),
        (
            Some(99),
            2,
            HALF_DIAGONAL,
            ConstructiveCause::RepairOverride,
        ),
    ];
    let mut ran = 0;
    for (forced, level, mast, cause) in cases {
        let overrides = forced.map(|index| (3, index)).into_iter().collect();
        let run = run_box(&tiers, &overrides);
        close(run.res.mast[3], mast);
        assert_eq!(run.res.phase1_pick[3], Some((level, 3)), "{forced:?}");
        assert_eq!(run.res.last_pick[3], Some((level, 3)), "{forced:?}");
        assert!(run.res.origin[3] == Origin::ConstructiveRank1, "{forced:?}");
        assert_eq!(run.res.constructive[3].cause, cause, "{forced:?}");
        assert!(run.settled[3], "{forced:?}");
        ran += 1;
    }
    assert_eq!(ran, 4);
}

/// A table and two walls meet in the single corner `(1, t, 1)`, plus one facet to solve.
fn one_corner(angle_deg: f64, indices: &[f64], scale: f64) -> Vec<MeetTierInput> {
    vec![
        anchor(0.0, &[], 0.6 * scale, "table"),
        anchor(90.0, &[0.0, 1.0], scale, "walls"),
        tier(angle_deg, indices, MeetConstraint::MeetExisting, "X"),
    ]
}

fn assert_unsettled(run: &Run, i: usize, label: &str) {
    assert!(!run.settled[i], "{label}");
    assert!(run.res.origin[i] == Origin::Unset, "{label}");
    assert_eq!(run.res.phase1_pick[i], None, "{label}");
    assert_eq!(run.res.last_pick[i], None, "{label}");
    assert_eq!(
        run.res.constructive[i].cause,
        ConstructiveCause::Unsettled,
        "{label}"
    );
}

/// An arrangement without a positive level settles nothing, also under an override; a
/// single level is index 0 of 1. Fails when a rejected projection settles or when the
/// default index is 1 for a single level.
#[test]
fn zero_and_one_positive_levels_give_no_settlement_and_index_zero() {
    // Azimuth 225 faces away from the only corner: -1 + 0.6 / sqrt2 < 0.
    let away = one_corner(45.0, &[2.5], 1.0);
    for overrides in [BTreeMap::new(), BTreeMap::from([(2, 0)])] {
        assert_unsettled(&run_box(&away, &overrides), 2, "facing away");
    }
    // No anchor at all: no corner.
    let bare = vec![tier(45.0, &[0.5], MeetConstraint::MeetExisting, "X")];
    assert_unsettled(&run_box(&bare, &BTreeMap::new()), 0, "no corner");

    let towards = one_corner(45.0, &[0.5], 1.0);
    for overrides in [BTreeMap::new(), BTreeMap::from([(2, 99)])] {
        let run = run_box(&towards, &overrides);
        close(run.res.mast[2], 1.0 + HALF_DIAGONAL);
        assert_eq!(run.res.phase1_pick[2], Some((0, 1)));
        assert!(run.settled[2]);
    }
}

/// The level of a table facet through the one corner is exactly the table's mast, so
/// the strict minimum `1e-9` and the inclusive limit `4` of the normalised frame are
/// bracketed to the bit, at scale 1 and scale 8. Fails when either comparison moves.
#[test]
fn the_minimum_is_strict_and_the_domination_limit_inclusive() {
    let cases = [
        (1e-9_f64, false),
        (1e-9_f64.next_up(), true),
        (4.0, true),
        (4.0_f64.next_up(), false),
    ];
    let mut ran = 0;
    for scale in [1.0, 8.0] {
        let tiers = one_corner(0.0, &[], scale);
        let ctx = SolveContext::new(4, &tiers);
        for (level, settles) in cases {
            let anchors = BTreeMap::from([(0, level * scale)]);
            let run = phase_one(&ctx, &BTreeMap::new(), &anchors, &SolveControl::default());
            let label = format!("level {level:e} at scale {scale}");
            if settles {
                assert!(run.settled[2], "{label}");
                assert_eq!(run.res.mast[2].to_bits(), level.to_bits(), "{label}");
                assert_eq!(run.res.phase1_pick[2], Some((0, 1)), "{label}");
            } else {
                assert_unsettled(&run, 2, &label);
            }
            ran += 1;
        }
    }
    assert_eq!(ran, 8);
}

/// East and west meet the level `h` at two different corners and
/// no corner at all together. Fails when incidence is collected over several vertices
/// (the level `h` would then be taken) or when available names count as enforced.
#[test]
fn references_at_different_corners_of_one_level_are_not_incident() {
    let tiers = split_box(
        [("east", &[0.0]), ("north", &[1.0]), ("west", &[2.0])],
        meet(&["east", "west"]),
        None,
    );
    let run = run_box(&tiers, &BTreeMap::new());
    assert_eq!(
        run.res.named_cause[TARGET],
        Some(NamedFallback::NoIncidentLevel)
    );
    assert!(run.res.origin[TARGET] == Origin::ConstructiveRank1);
    assert_eq!(run.res.phase1_pick[TARGET], Some((1, 3)));
    close(run.res.mast[TARGET], 1.0 - HALF_DIAGONAL);
    let constraints = &run.res.constructive[TARGET];
    assert_eq!(constraints.cause, ConstructiveCause::RankOne);
    assert!(!constraints.released);
    assert_eq!(constraints.available_named, [EAST, THIRD]);
    assert_eq!(constraints.enforced_named, [] as [usize; 0]);
}

/// A shared corner gives the highest common level, with a second common level below it
/// (east with north and west: `1 + h` and `1 - h`), and also when the only positive common
/// level is the last one (east with south: `h`). Fails when a lower common level or the rank
/// prior is taken.
#[test]
fn a_shared_corner_gives_the_highest_common_level() {
    // East is x = 1. The pair holds west and north; north (z = 1) meets east.
    let both: [(&str, &[f64]); 3] = [("east", &[0.0]), ("pair", &[2.0, 1.0]), ("south", &[3.0])];
    let cases = [
        ("pair", 3, 0, 1.0 + HALF_DIAGONAL),
        ("south", 4, 2, HALF_DIAGONAL),
    ];
    let mut ran = 0;
    for (other, other_tier, level, mast) in cases {
        let tiers = split_box(both, meet(&["east", other]), None);
        let run = run_box(&tiers, &BTreeMap::new());
        assert_eq!(run.res.phase1_pick[TARGET], Some((level, 3)), "{other}");
        close(run.res.mast[TARGET], mast);
        assert!(
            run.res.origin[TARGET] == Origin::ConstructiveNamed,
            "{other}"
        );
        assert_eq!(run.res.named_cause[TARGET], None, "{other}");
        let constraints = &run.res.constructive[TARGET];
        assert_eq!(constraints.cause, ConstructiveCause::NamedLevel, "{other}");
        assert_eq!(constraints.enforced_named, [EAST, other_tier], "{other}");
        let ctx = SolveContext::new(4, &tiers);
        let control = SolveControl::default();
        let full = ctx
            .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
            .expect("never cancels");
        let (_, facts) = ctx.finish(&full, &control).expect("report");
        assert!(facts[TARGET].used_named, "{other}");
        ran += 1;
    }
    assert_eq!(ran, 2);
}

/// A release with a missing reference enforces the settled one; an override on the
/// same tier enforces none and records no fallback. Fails when available names are marked
/// enforced on a forced level.
#[test]
fn a_release_and_an_override_record_what_each_enforced() {
    // Z names the target, so the target can only settle by a release, with Z missing.
    let tiers = split_box(
        [("east", &[0.0]), ("north", &[1.0]), ("west", &[2.0])],
        meet(&["east", "Z"]),
        Some(tier(45.0, &[2.5], meet(&["X"]), "Z")),
    );
    let waiting = TARGET + 1;
    let control = SolveControl::default();
    let ctx = SolveContext::new(4, &tiers);
    let cases = [
        (
            None,
            1.0 + HALF_DIAGONAL,
            ConstructiveCause::NamedLevel,
            vec![EAST],
            Some(NamedFallback::RefsNotSettled),
        ),
        (
            Some(2),
            HALF_DIAGONAL,
            ConstructiveCause::RepairOverride,
            Vec::new(),
            None,
        ),
    ];
    let mut ran = 0;
    for (forced, mast, cause, enforced, fallback) in cases {
        let overrides: BTreeMap<usize, usize> =
            forced.map(|index| (TARGET, index)).into_iter().collect();
        let run = phase_one(&ctx, &overrides, &BTreeMap::new(), &control);
        close(run.res.mast[TARGET], mast);
        let full = ctx
            .run_pipeline(&overrides, &BTreeMap::new(), &control)
            .expect("never cancels");
        let (_, facts) = ctx.finish(&full, &control).expect("report");
        let fact = &facts[TARGET];
        assert_eq!(fact.resolved_named, [EAST, waiting], "{forced:?}");
        assert_eq!(fact.constructive.cause, cause, "{forced:?}");
        assert!(fact.constructive.released, "{forced:?}");
        assert_eq!(fact.constructive.available_named, [EAST], "{forced:?}");
        assert_eq!(fact.constructive.enforced_named, enforced, "{forced:?}");
        assert_eq!(fact.missing_named, [waiting], "{forced:?}");
        assert_eq!(fact.named_fallback, fallback, "{forced:?}");
        assert!(!fact.used_named, "{forced:?}");
        ran += 1;
    }
    assert_eq!(ran, 2);
}
