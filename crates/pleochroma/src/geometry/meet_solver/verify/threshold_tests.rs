//! The inclusive acceptance threshold and the strict minimum gain.

use super::{
    search_fixtures::{anchor, assert_close, box_tiers, off, solve_counted, targets},
    *,
};

fn measured() -> ObservationCoverage {
    ObservationCoverage::new(ObservationStatus::Measured, 1, 1)
}

fn complete(value: f64) -> VerificationScore {
    VerificationScore {
        proportions: Observation::new(Some(value), measured()),
        masts: measured(),
    }
}

/// Fails when acceptance turns `<=` into `<`, or takes the upper neighbor.
#[test]
fn acceptance_is_inclusive_at_the_tolerance_bit_for_bit() {
    assert_eq!(VERIFY_ACCEPT_TOL.to_bits(), 0.01_f64.to_bits());
    assert!(accepts(complete(0.01_f64.next_down())));
    assert!(accepts(complete(0.01)));
    assert!(!accepts(complete(0.01_f64.next_up())));
}

/// Fails when the gain test turns `<` into `<=`; an accepted trial needs no gain.
#[test]
fn a_gain_must_strictly_exceed_the_minimum() {
    assert_eq!(VERIFY_MIN_GAIN.to_bits(), 0.002_f64.to_bits());
    let current = complete(0.5);
    let limit = 0.5 - 0.002;
    assert!(improves(complete(f64::next_down(limit)), current, 0.002));
    assert!(!improves(complete(limit), current, 0.002));
    assert!(!improves(complete(f64::next_up(limit)), current, 0.002));
    assert!(!improves(current, current, 0.0));
    assert!(improves(complete(0.5_f64.next_down()), current, 0.0));
    // A gain of 0.0015 is too small to commit on its own, yet the trial is accepted.
    assert!(!improves(complete(0.0095), complete(0.011), 0.002));
    assert!(accepts(complete(0.0095)));
}

/// Fails when a missing, partial or non-finite score is accepted, reported as a
/// number, or displaces a complete one.
#[test]
fn incomplete_scores_are_rejected_and_read_as_infinity() {
    let partial = ObservationCoverage::new(
        ObservationStatus::Estimated(ObservationReason::PartialCoverage),
        1,
        2,
    );
    let estimated_masts = ObservationCoverage::new(
        ObservationStatus::Estimated(ObservationReason::FitFallback),
        1,
        2,
    );
    let incomplete = [
        VerificationScore {
            proportions: Observation::unavailable(ObservationReason::NoGeometry, 1),
            masts: measured(),
        },
        VerificationScore {
            proportions: Observation::new(Some(0.0), partial),
            masts: measured(),
        },
        VerificationScore {
            proportions: Observation::new(Some(f64::NAN), measured()),
            masts: measured(),
        },
        VerificationScore {
            proportions: Observation::new(Some(f64::INFINITY), measured()),
            masts: measured(),
        },
        VerificationScore {
            proportions: Observation::new(Some(0.0), measured()),
            masts: estimated_masts,
        },
    ];
    let mut checked = 0;
    for score in incomplete {
        assert!(!accepts(score), "{score:?}");
        assert_eq!(legacy_score(score).to_bits(), f64::INFINITY.to_bits());
        assert!(!improves(score, complete(0.25), 0.0), "{score:?}");
        assert!(improves(complete(0.25), score, 0.002), "{score:?}");
        checked += 1;
    }
    assert_eq!(checked, 5);
    assert_eq!(legacy_score(complete(0.25)).to_bits(), 0.25_f64.to_bits());
}

/// Fails when the public solve accepts above 0.01 or rejects below it. The box is
/// 1.2 high over a width of 2, so the printed `H/W` sets the score.
#[test]
fn the_public_solve_brackets_the_acceptance_threshold() {
    let tiers = box_tiers(0.6, 0.6);
    for (score, accepted) in [(0.01 - 1.0e-9, true), (0.01 + 1.0e-9, false)] {
        let printed = 0.6 / (1.0 + score);
        let (_, report, runs) = solve_counted(4, &tiers, &targets(printed, None), &[]);
        assert_eq!(report.accepted, accepted, "{report:?}");
        assert!((report.final_score - score).abs() < 1.0e-11, "{report:?}");
        assert_eq!((report.pipeline_runs, runs), (1, 1));
    }
}

/// Fails when an accepted trial has to clear the minimum gain as well. The culet
/// step 0.965 lowers the score from 0.01075 to 0.00959, a gain of only 0.00116.
#[test]
fn an_accepted_trial_is_committed_despite_a_small_gain() {
    let tiers = box_tiers(0.6, 0.6);
    let printed = 0.6 / 1.01;
    let length = 1.0 / 1.0115;
    let (solved, report, runs) = solve_counted(4, &tiers, &targets(printed, Some(length)), &[2]);
    let initial = f64::midpoint(off(0.6, printed), off(1.0, length));
    let lower = f64::midpoint(0.6, 0.6 * 0.965);
    let stepped = f64::midpoint(off(lower, printed), off(1.0, length));
    assert!(initial > 0.01 && stepped < 0.01 && initial - stepped < 0.002);
    assert!(report.accepted, "{report:?}");
    assert_close(report.initial_score, initial);
    assert_close(report.final_score, stepped);
    assert_eq!(report.anchor_moves_applied, 1);
    // The plain run, four coarse trials and the fine steps 0.93 and 0.965.
    assert_eq!((report.pipeline_runs, runs), (7, 7));
    assert_eq!(solved[2].mast.to_bits(), (0.6_f64 * 0.965).to_bits());
}

/// Fails when a gain below 0.002 is committed, or a gain above it is not. The
/// printed figures put the gain of the culet step 0.965 just either side of 0.002, with
/// no trial accepted.
#[test]
fn the_public_solve_brackets_the_minimum_gain() {
    let tiers = box_tiers(0.6, 0.6);
    let length = 1.0 / 1.02;
    let lower = f64::midpoint(0.6, 0.6 * 0.965);
    for (gain, commits) in [(0.002 + 1.0e-6, true), (0.002 - 1.0e-6, false)] {
        let printed = (0.6 + lower) / (2.0 * (1.0 + gain));
        let (solved, report, runs) =
            solve_counted(4, &tiers, &targets(printed, Some(length)), &[2]);
        let initial = f64::midpoint(off(0.6, printed), off(1.0, length));
        let stepped = f64::midpoint(off(lower, printed), off(1.0, length));
        assert!((initial - stepped - gain).abs() < 1.0e-9);
        assert!(!report.accepted, "{report:?}");
        assert_close(report.initial_score, initial);
        let (moves, expected_runs, culet, score) = if commits {
            // A second round of four fine steps finds nothing better.
            (1, 13, 0.6 * 0.965, stepped)
        } else {
            (0, 9, 0.6, initial)
        };
        assert_eq!(report.anchor_moves_applied, moves, "{report:?}");
        assert_eq!((report.pipeline_runs, runs), (expected_runs, expected_runs));
        assert_eq!(solved[2].mast.to_bits(), f64::to_bits(culet));
        assert_close(report.final_score, score);
    }
}

/// Fails when a partial or missing comparison counts as verified in the public
/// report. The octahedron has no girdle, so a printed `C/W` cannot be compared.
#[test]
fn the_public_solve_rejects_partial_missing_and_non_finite_comparisons() {
    let slant = std::f64::consts::FRAC_1_SQRT_2;
    let indices = vec![0.0, 1.0, 2.0, 3.0];
    let tiers = vec![
        anchor(45.0, indices.clone(), slant),
        anchor(-45.0, indices, slant),
    ];
    let (_, full, _) = solve_counted(4, &tiers, &targets(1.0, None), &[]);
    assert!(full.accepted, "{full:?}");

    let partial = ExternalProportions {
        hw: Some(1.0),
        cw: Some(0.5),
        ..Default::default()
    };
    let (_, report, _) = solve_counted(4, &tiers, &partial, &[]);
    let proportions = report.scores.final_score.proportions;
    assert_eq!(
        proportions.coverage,
        ObservationCoverage::new(
            ObservationStatus::Estimated(ObservationReason::PartialCoverage),
            1,
            2,
        )
    );
    assert!(proportions.value.is_some_and(|value| value < 0.01));
    assert!(!report.accepted);
    assert_eq!(report.final_score.to_bits(), f64::INFINITY.to_bits());

    for (printed, status) in [
        (
            ExternalProportions::default(),
            ObservationStatus::Unavailable(ObservationReason::MissingReference),
        ),
        (
            targets(f64::NAN, None),
            ObservationStatus::Failed(ObservationReason::NonFinite),
        ),
    ] {
        let (_, report, runs) = solve_counted(4, &tiers, &printed, &[]);
        assert_eq!(
            report.scores.final_score.proportions.coverage.status,
            status
        );
        assert!(!report.accepted);
        assert_eq!(report.final_score.to_bits(), f64::INFINITY.to_bits());
        assert_eq!(runs, 1);
    }
}
