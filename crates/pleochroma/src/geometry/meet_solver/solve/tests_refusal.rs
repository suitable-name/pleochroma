//! Tests of the solver's refusal and cancellation contracts: an unused control
//! changes nothing, a pre-cancelled control cancels, the plane cap is reported
//! with its counts, and non-finite inputs are rejected up front.

use std::{cell::Cell, sync::atomic::AtomicBool};

use super::{
    super::{
        MAX_PLANES, MeetConstraint, MeetTierInput, NonFiniteField, SolveControl, SolveError,
        SolveProgress, SolveStrategy, SolvedTier, solve_meet_points_verified,
        solve_meet_points_verified_with, solve_meet_points_verified_with_facts,
    },
    context::preparation_work,
    exceeds_plane_cap, plane_instance_count, solve_meet_points, solve_meet_points_with,
    solve_meet_points_with_facts,
};
use crate::{
    geometry::{cuts::GearAngleError, stone_metrics::ExternalProportions},
    observation::{ObservationReason, ObservationStatus},
};

/// The named-meet fixture above, run through [`solve_meet_points_with`]
/// with a plain [`SolveControl::default`], must reproduce
/// [`solve_meet_points`] bit for bit -- an unused control must change
/// nothing about the result.
#[test]
fn solve_meet_points_with_a_default_control_matches_solve_meet_points_bitwise() {
    let gear = 4;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: -0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let plain = solve_meet_points(gear, &tiers);
    let via_with = solve_meet_points_with(gear, &tiers, &SolveControl::default())
        .expect("a default control never cancels and this fixture is under MAX_PLANES");
    assert_eq!(plain.len(), via_with.len());
    for (a, b) in plain.iter().zip(&via_with) {
        assert_eq!(a.mast.to_bits(), b.mast.to_bits());
        assert_eq!(a.strategy, b.strategy);
        assert_eq!(a.detail, b.detail);
    }
}

/// A control whose cancel flag is already set must return [`SolveError::Cancelled`]
/// immediately, without a slow fixture or a background thread. Mid-solve latency is
/// tested in `pleochroma-cut-core` (`design::tests::cancel_stops_a_large_real_solve_quickly`).
#[test]
fn solve_meet_points_with_a_precancelled_control_returns_cancelled() {
    let gear = 4;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let cancel = std::sync::atomic::AtomicBool::new(true);
    let control = SolveControl::with_cancel(&cancel);
    let result = solve_meet_points_with(gear, &tiers, &control);
    assert!(matches!(result, Err(SolveError::Cancelled)), "{result:?}");
}

/// Above [`MAX_PLANES`], `solve_meet_points_with` must return a distinct
/// [`SolveError::TooManyPlanes`] naming the actual plane count and the
/// cap, while `solve_meet_points` silently keeps its
/// behavior (every tier `SolveStrategy::Failed`, except the anchor,
/// which keeps its given mast) -- the two must never diverge on what
/// counts as "too many planes".
#[test]
fn solve_meet_points_with_reports_too_many_planes_above_the_cap() {
    let gear = 400;
    // One tier with 401 index instances -- one plane instance over
    // MAX_PLANES all by itself (`total_planes = 6 blank + 401`).
    let indices: Vec<f64> = (0..401).map(f64::from).collect();
    let tiers = vec![MeetTierInput {
        angle_deg: 90.0,
        indices,
        constraint: MeetConstraint::ScaleReference(1.0),
        names: vec![],
        pick: None,
    }];

    let via_with = solve_meet_points_with(gear, &tiers, &SolveControl::default());
    match via_with {
        Err(SolveError::TooManyPlanes { planes, max }) => {
            assert_eq!(max, MAX_PLANES);
            assert!(planes > MAX_PLANES, "planes: {planes}");
        }
        other => panic!("expected SolveError::TooManyPlanes, got {other:?}"),
    }

    let legacy = solve_meet_points(gear, &tiers);
    assert_eq!(legacy.len(), 1);
    assert_eq!(legacy[0].strategy, SolveStrategy::ScaleReference);
    assert!((legacy[0].mast - 1.0).abs() < 1e-12);
}

/// `plane_instance_count` and `exceeds_plane_cap` are the count the solver
/// refuses by, so a design is known to be over the cap from its input and no text of a result.
/// An under-cap design, an over-cap one and the two sides of the boundary agree with the
/// solve.
#[test]
fn the_plane_count_is_the_one_the_solver_refuses_by() {
    let tier = |angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint| MeetTierInput {
        angle_deg,
        indices,
        constraint,
        names: vec![],
        pick: None,
    };
    let control = SolveControl::default();

    // Girdle 4 + table 1 + culet 1 + two index-less-or-single tiers (1 + 1) + 6 blank = 14.
    let under = vec![
        tier(
            90.0,
            vec![0.0, 1.0, 2.0, 3.0],
            MeetConstraint::ScaleReference(1.0),
        ),
        tier(0.0, vec![], MeetConstraint::ScaleReference(0.6)),
        tier(-0.0, vec![], MeetConstraint::ScaleReference(0.6)),
        tier(45.0, vec![0.5], MeetConstraint::MeetExisting),
        tier(60.0, vec![0.5], MeetConstraint::MeetExisting),
    ];
    assert_eq!(plane_instance_count(&under), 14);
    assert!(!exceeds_plane_cap(&under));
    assert!(solve_meet_points_with(4, &under, &control).is_ok());

    let over = vec![tier(
        90.0,
        (0..401).map(f64::from).collect(),
        MeetConstraint::MeetExisting,
    )];
    assert!(exceeds_plane_cap(&over));
    match solve_meet_points_with(400, &over, &control) {
        Err(SolveError::TooManyPlanes { planes, max }) => {
            assert_eq!(planes, plane_instance_count(&over));
            assert_eq!(max, MAX_PLANES);
        }
        other => panic!("expected SolveError::TooManyPlanes, got {other:?}"),
    }

    // Exactly the cap (6 blank + the rest) is allowed, one more is refused.
    let at = |instances: usize| {
        vec![tier(
            90.0,
            (0..instances)
                .map(|i| f64::from(u32::try_from(i).expect("a small count")))
                .collect(),
            MeetConstraint::ScaleReference(1.0),
        )]
    };
    let at_cap = at(MAX_PLANES - 6);
    let past_cap = at(MAX_PLANES - 6 + 1);
    assert_eq!(plane_instance_count(&at_cap), MAX_PLANES);
    assert_eq!(plane_instance_count(&past_cap), MAX_PLANES + 1);
    assert!(!exceeds_plane_cap(&at_cap));
    assert!(exceeds_plane_cap(&past_cap));
    assert!(!matches!(
        solve_meet_points_with(400, &at_cap, &control),
        Err(SolveError::TooManyPlanes { .. })
    ));
    assert!(matches!(
        solve_meet_points_with(400, &past_cap, &control),
        Err(SolveError::TooManyPlanes { .. })
    ));
}

/// 393 girdle instances and one row without indices: with the six blank planes exactly
/// [`MAX_PLANES`].
fn full_design(table: MeetConstraint) -> Vec<MeetTierInput> {
    let tier = |angle_deg: f64, indices: Vec<f64>, constraint| MeetTierInput {
        angle_deg,
        indices,
        constraint,
        names: vec![],
        pick: None,
    };
    vec![
        tier(
            90.0,
            (0..393_u32).map(f64::from).collect(),
            MeetConstraint::ScaleReference(1.0),
        ),
        tier(0.0, vec![], table),
    ]
}

/// [`full_design`] with one plane instance too many and two rows still to be solved.
fn over_design() -> Vec<MeetTierInput> {
    let mut tiers = full_design(MeetConstraint::MeetExisting);
    tiers.push(MeetTierInput {
        angle_deg: 45.0,
        indices: vec![0.5],
        constraint: MeetConstraint::MeetExisting,
        names: vec![],
        pick: None,
    });
    tiers
}

fn one_figure() -> ExternalProportions {
    ExternalProportions {
        hw: Some(0.5),
        ..Default::default()
    }
}

/// Every checked entry point returns `expected` although the control is already cancelled,
/// without a progress report (no pipeline start) and without preparation work.
fn assert_checked_entries_refuse(gear: u32, tiers: &[MeetTierInput], expected: &SolveError) {
    let starts = Cell::new(0_usize);
    let progress = |_: SolveProgress| starts.set(starts.get() + 1);
    let cancel = AtomicBool::new(true);
    let control = SolveControl::with_cancel(&cancel).reporting(&progress);
    let targets = one_figure();
    let before = preparation_work();
    assert_eq!(
        &solve_meet_points_with(gear, tiers, &control).unwrap_err(),
        expected
    );
    assert_eq!(
        &solve_meet_points_with_facts(gear, tiers, &control).unwrap_err(),
        expected
    );
    assert_eq!(
        &solve_meet_points_verified_with(gear, tiers, &targets, &[], &control).unwrap_err(),
        expected
    );
    assert_eq!(
        &solve_meet_points_verified_with_facts(gear, tiers, &targets, &[], &control).unwrap_err(),
        expected
    );
    assert_eq!(starts.get(), 0);
    assert_eq!(preparation_work(), before);
}

/// Both default wrappers keep the finite anchors, fail every other row with `detail`, run no
/// search and report `reason` with empty counts, infinities and no acceptance.
fn assert_wrappers_refuse(
    gear: u32,
    tiers: &[MeetTierInput],
    reason: ObservationReason,
    detail: &str,
) {
    let before = preparation_work();
    let plain = solve_meet_points(gear, tiers);
    let (verified, report) = solve_meet_points_verified(gear, tiers, &one_figure(), &[]);
    assert_eq!(preparation_work(), before);
    assert_eq!(plain, verified);
    assert_eq!(plain.len(), tiers.len());
    for (row, input) in plain.iter().zip(tiers) {
        match &input.constraint {
            MeetConstraint::ScaleReference(mast) if mast.is_finite() => {
                assert_eq!(row, &SolvedTier::given(mast.abs()));
            }
            _ => {
                assert_eq!(row.strategy, SolveStrategy::Failed, "{row:?}");
                assert_eq!(row.mast.to_bits(), 0.0_f64.to_bits());
                assert_eq!(row.detail, detail);
            }
        }
    }
    assert!(!report.accepted);
    assert_eq!(report.pipeline_runs, 0);
    assert_eq!(report.overrides_applied, 0);
    assert_eq!(report.anchor_moves_applied, 0);
    for legacy in [
        report.initial_score,
        report.score_after_calibration,
        report.final_score,
    ] {
        assert_eq!(legacy, f64::INFINITY);
    }
    let failed = ObservationStatus::Failed(reason);
    for score in [
        report.scores.initial,
        report.scores.calibrated,
        report.scores.final_score,
    ] {
        assert!(score.proportions.value.is_none());
        assert_eq!(score.proportions.coverage.status, failed);
        assert_eq!(score.proportions.coverage.valid_samples, 0);
        assert_eq!(score.proportions.coverage.expected_samples, 1);
        assert_eq!(score.masts.status, failed);
        assert_eq!(score.masts.valid_samples, 0);
        assert_eq!(score.masts.expected_samples, tiers.len());
    }
}

/// The first non-finite tier and field win over every later check, cancellation
/// included. Fails when cancellation or the gear check moves before this scan.
#[test]
fn a_non_finite_field_is_refused_first_in_tier_and_field_order() {
    /// The `(row, what)` poisons of a design, and the tier, field and name it is refused by.
    type Case = (&'static [(usize, u8)], usize, NonFiniteField, &'static str);
    let cases: [Case; 5] = [
        (&[(1, 0)], 1, NonFiniteField::AngleDeg, "angle_deg"),
        (
            &[(2, 0), (2, 1), (2, 2)],
            2,
            NonFiniteField::AngleDeg,
            "angle_deg",
        ),
        (&[(2, 1), (2, 2)], 2, NonFiniteField::Index, "an index"),
        (&[(2, 2)], 2, NonFiniteField::Mast, "a ScaleReference mast"),
        (
            &[(0, 2), (1, 0)],
            0,
            NonFiniteField::Mast,
            "a ScaleReference mast",
        ),
    ];
    for (poisons, tier, field, name) in cases {
        let mut tiers = over_design();
        // An unresolvable finite position and an impossible gear compete too.
        tiers[0].indices[0] = 1e300;
        for &(row, what) in poisons {
            match what {
                0 => tiers[row].angle_deg = f64::NAN,
                1 => tiers[row].indices.push(f64::INFINITY),
                _ => tiers[row].constraint = MeetConstraint::ScaleReference(f64::NAN),
            }
        }
        let expected = SolveError::NonFiniteInput { tier, field };
        assert_checked_entries_refuse(0, &tiers, &expected);
        let detail =
            format!("not solved: tier {tier} has a non-finite (NaN or infinite) value in {name}");
        assert_wrappers_refuse(0, &tiers, ObservationReason::NonFinite, &detail);
    }
}

/// After the non-finite scan come the gear, the positions, the cap and only then the
/// cancellation. Fails when an implicit plane is dropped from the count or a wrapper gives
/// the wrong failure reason.
#[test]
fn gear_positions_and_the_cap_are_refused_before_cancellation() {
    let mut bad_position = over_design();
    bad_position[0].indices[0] = 1e300;
    // A finite negative anchor keeps its magnitude.
    bad_position[1].constraint = MeetConstraint::ScaleReference(-0.75);
    assert_checked_entries_refuse(
        0,
        &bad_position,
        &SolveError::InvalidGear {
            tier: None,
            source: GearAngleError::ToothCount { teeth: 0 },
        },
    );
    assert_wrappers_refuse(
        0,
        &bad_position,
        ObservationReason::InvalidInput,
        "not solved: index gear has 0 teeth; expected 1\u{2013}16777216",
    );
    assert_checked_entries_refuse(
        400,
        &bad_position,
        &SolveError::InvalidGear {
            tier: Some(0),
            source: GearAngleError::IndexPrecision,
        },
    );
    assert_wrappers_refuse(
        400,
        &bad_position,
        ObservationReason::InvalidInput,
        "not solved: tier 0: gear index or offset exceeds the resolvable range",
    );

    let over = over_design();
    assert_eq!(plane_instance_count(&over), 401);
    assert_checked_entries_refuse(
        400,
        &over,
        &SolveError::TooManyPlanes {
            planes: 401,
            max: MAX_PLANES,
        },
    );
    assert_wrappers_refuse(
        400,
        &over,
        ObservationReason::SolverFailed,
        "design has 401 planes, above the 400-plane cap for candidate-vertex enumeration",
    );
}

/// Exactly [`MAX_PLANES`] is solved (and cancelled when asked to). Fails when the cap
/// comparison becomes `>=`.
#[test]
fn exactly_the_cap_is_prepared_and_solved() {
    let at = full_design(MeetConstraint::ScaleReference(-0.6));
    assert_eq!(plane_instance_count(&at), MAX_PLANES);
    assert_checked_entries_refuse(400, &at, &SolveError::Cancelled);

    let starts = Cell::new(0_usize);
    let progress = |_: SolveProgress| starts.set(starts.get() + 1);
    let control = SolveControl::with_progress(&progress);
    let before = preparation_work();
    let (solved, _) = solve_meet_points_with_facts(400, &at, &control).expect("at the cap");
    assert!(starts.get() > 0, "the pipeline started");
    assert_eq!(preparation_work(), (before.0 + 394, before.1));
    assert_eq!(solved, [SolvedTier::given(1.0), SolvedTier::given(0.6)]);
    assert_eq!(solve_meet_points(400, &at), solved);
    let (verified, report) =
        solve_meet_points_verified(400, &at, &ExternalProportions::default(), &[]);
    assert_eq!(verified, solved);
    assert!(report.pipeline_runs >= 1);
    assert!(!report.accepted);
}

/// A NaN `ScaleReference` mast must be rejected up front, never
/// silently folded away by the scale-prior/domination-limit computation and
/// never reach candidate-vertex geometry as a NaN plane offset.
#[test]
fn solve_meet_points_with_rejects_a_nan_mast() {
    let gear = 96;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 24.0, 48.0, 72.0],
            constraint: MeetConstraint::ScaleReference(f64::NAN),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 41.0,
            indices: vec![12.0, 36.0, 60.0, 84.0],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let result = solve_meet_points_with(gear, &tiers, &SolveControl::default());
    match result {
        Err(SolveError::NonFiniteInput { tier, field }) => {
            assert_eq!(tier, 0);
            assert_eq!(field, NonFiniteField::Mast);
        }
        other => panic!(
            "expected Err(SolveError::NonFiniteInput), got {other:?} (never a solved/Closed result)"
        ),
    }
}

/// An infinite index must be rejected the same way a NaN mast is --
/// checked before `SolveContext::new` derives anything from it.
#[test]
fn solve_meet_points_with_rejects_an_infinite_index() {
    let gear = 96;
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 24.0, 48.0, f64::INFINITY],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 41.0,
            indices: vec![12.0, 36.0, 60.0, 84.0],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let result = solve_meet_points_with(gear, &tiers, &SolveControl::default());
    match result {
        Err(SolveError::NonFiniteInput { tier, field }) => {
            assert_eq!(tier, 0);
            assert_eq!(field, NonFiniteField::Index);
        }
        other => panic!(
            "expected Err(SolveError::NonFiniteInput), got {other:?} (never a solved/Closed result)"
        ),
    }
}

/// A non-finite `angle_deg` is rejected the same way.
#[test]
fn solve_meet_points_with_rejects_a_nan_angle() {
    let gear = 96;
    let tiers = vec![MeetTierInput {
        angle_deg: f64::NAN,
        indices: vec![0.0],
        constraint: MeetConstraint::ScaleReference(1.0),
        names: vec![],
        pick: None,
    }];
    let result = solve_meet_points_with(gear, &tiers, &SolveControl::default());
    match result {
        Err(SolveError::NonFiniteInput { tier, field }) => {
            assert_eq!(tier, 0);
            assert_eq!(field, NonFiniteField::AngleDeg);
        }
        other => panic!("expected Err(SolveError::NonFiniteInput), got {other:?}"),
    }
}
