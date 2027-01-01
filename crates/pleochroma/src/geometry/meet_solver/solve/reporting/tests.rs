//! Mast quality, the precedence of the verification score and the five printed proportions
//! of a solid worked out by hand.

use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

use super::*;
use crate::geometry::meet_solver::{MeetConstraint, MeetTierInput, solve_meet_points_verified};

const NON_FINITE: ObservationStatus = ObservationStatus::Failed(ObservationReason::NonFinite);
const SOLVER_FAILED: ObservationStatus = ObservationStatus::Failed(ObservationReason::SolverFailed);
const FIT: ObservationStatus = ObservationStatus::Estimated(ObservationReason::FitFallback);

const fn coverage(status: ObservationStatus, valid: usize, expected: usize) -> ObservationCoverage {
    ObservationCoverage::new(status, valid, expected)
}

#[test]
fn a_complete_forward_match_does_not_verify_estimated_masts() {
    let masts = mast_coverage(&[Origin::Anchor, Origin::Estimated], |_| true);
    let exact = coverage(ObservationStatus::Measured, 2, 2);
    let score = VerificationScore {
        proportions: Observation::new(Some(0.0), exact),
        masts,
    };
    assert_eq!(masts, coverage(FIT, 1, 2));
    assert_eq!(
        score.proportions.measured_value().map(f64::to_bits),
        Some(0.0_f64.to_bits())
    );
    assert!(score.measured_value().is_none());
}

/// The eligible score needs both measured proportions and measured masts.
/// Fails when a partial comparison is ranked like a complete one.
#[test]
fn a_partial_comparison_is_not_eligible_although_the_masts_are_measured() {
    let masts = coverage(ObservationStatus::Measured, 2, 2);
    let partial = ObservationStatus::Estimated(ObservationReason::PartialCoverage);
    let score = VerificationScore {
        proportions: Observation::new(Some(0.0), coverage(partial, 4, 5)),
        masts,
    };
    assert_eq!(score.measured_value(), None);
    let score = VerificationScore {
        proportions: Observation::new(Some(0.0), coverage(ObservationStatus::Measured, 5, 5)),
        masts,
    };
    assert_eq!(score.measured_value().map(f64::to_bits), Some(0));
}

/// Status and counts of every mix of origins, counted by hand. Fails when an estimate
/// counts as measured or an unset row as valid.
#[test]
fn mast_coverage_counts_only_supplied_and_vertex_derived_masts() {
    use Origin::{
        Anchor, ConstructiveNamed, ConstructivePicked, ConstructiveRank1, Estimated, Refined, Unset,
    };
    let empty = ObservationCoverage::unavailable(ObservationReason::NoSamples, 0);
    let cases: [(&[Origin], ObservationCoverage); 6] = [
        (&[], empty),
        (
            &[
                Anchor,
                ConstructiveNamed,
                ConstructiveRank1,
                ConstructivePicked,
                Refined,
            ],
            coverage(ObservationStatus::Measured, 5, 5),
        ),
        (&[Anchor, Estimated], coverage(FIT, 1, 2)),
        (&[Estimated, Estimated], coverage(FIT, 0, 2)),
        (
            &[Anchor, Unset, Estimated],
            coverage(
                ObservationStatus::Estimated(ObservationReason::SolverFailed),
                1,
                3,
            ),
        ),
        (&[Unset, Unset], coverage(SOLVER_FAILED, 0, 2)),
    ];
    for (origins, want) in cases {
        assert_eq!(mast_coverage(origins, |_| true), want);
    }
    // An unrepresentable row outranks the fit and unset reasons; a failure counts nothing.
    assert_eq!(
        mast_coverage(&[Anchor, Anchor], |i| i == 0),
        coverage(NON_FINITE, 0, 2)
    );
    assert_eq!(
        mast_coverage(&[Unset, Estimated], |i| i == 0),
        coverage(NON_FINITE, 0, 2)
    );
}

/// The value and count of one solved row for each strategy. Fails when a failed
/// placeholder gets a value, an estimate is counted or a nonfinite mast is accepted.
#[test]
fn a_solved_row_observes_its_mast_by_strategy_and_finiteness() {
    use SolveStrategy::{DependencyOrder, Failed, LeastSquaresFallback, ScaleReference};
    let measured = coverage(ObservationStatus::Measured, 1, 1);
    let cases = [
        (ScaleReference, 0.0, Some(0.0), measured),
        (DependencyOrder, 0.7, Some(0.7), measured),
        (LeastSquaresFallback, 0.7, Some(0.7), coverage(FIT, 0, 1)),
        (
            LeastSquaresFallback,
            f64::NAN,
            None,
            coverage(NON_FINITE, 0, 1),
        ),
        (
            ScaleReference,
            f64::INFINITY,
            None,
            coverage(NON_FINITE, 0, 1),
        ),
        (Failed, 0.0, None, coverage(SOLVER_FAILED, 0, 1)),
        (Failed, 0.7, None, coverage(SOLVER_FAILED, 0, 1)),
        (Failed, f64::NAN, None, coverage(SOLVER_FAILED, 0, 1)),
    ];
    for (strategy, mast, value, want) in cases {
        let row = SolvedTier {
            mast,
            strategy,
            detail: String::new(),
        };
        let observed = row.mast_observation();
        assert_eq!(observed.value.map(f64::to_bits), value.map(f64::to_bits));
        assert_eq!(observed.coverage, want, "{strategy:?} {mast}");
    }
}

fn anchor(angle_deg: f64, indices: &[f64], mast: f64) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        names: Vec::new(),
        pick: None,
    }
}

/// Runs `tiers`, lets `damage` alter the result, and scores it.
fn score_of(
    tiers: &[MeetTierInput],
    targets: &ExternalProportions,
    damage: impl FnOnce(&mut PipelineResult),
) -> VerificationScore {
    let context = SolveContext::new(4, tiers);
    let mut run = context
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &SolveControl::default())
        .expect("uncancelled");
    damage(&mut run);
    context.config_score(&run, targets)
}

/// Missing targets outrank a bad scale, which outranks an unset tier, which outranks
/// missing geometry. Fails when any two of these reasons change places.
#[test]
fn the_score_reports_the_first_reason_of_overlapping_failures() {
    // Walls and a table but no floor: the solid is open.
    let tiers = [
        anchor(90.0, &[0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(0.0, &[], 0.6),
    ];
    let targets = ExternalProportions {
        lw: Some(1.0),
        hw: Some(0.6),
        ..Default::default()
    };
    let both = |run: &mut PipelineResult| {
        run.invalid_anchor_scale = true;
        run.origin[1] = Origin::Unset;
    };
    let none = score_of(&tiers, &ExternalProportions::default(), both);
    assert_eq!(
        none.proportions,
        Observation::unavailable(ObservationReason::MissingReference, 0)
    );

    let scale = score_of(&tiers, &targets, both);
    assert_eq!(scale.proportions.coverage, coverage(NON_FINITE, 0, 2));
    assert_eq!(scale.proportions.value, None);
    let unset = score_of(&tiers, &targets, |run| run.origin[1] = Origin::Unset);
    assert_eq!(unset.proportions.coverage, coverage(SOLVER_FAILED, 0, 2));
    let open = score_of(&tiers, &targets, |_| {});
    assert_eq!(
        open.proportions,
        Observation::unavailable(ObservationReason::NoGeometry, 2)
    );
    assert_eq!(open.masts, coverage(ObservationStatus::Measured, 2, 2));

    let empty = score_of(&[], &targets, |_| {});
    assert_eq!(
        empty.masts,
        ObservationCoverage::unavailable(ObservationReason::NoSamples, 0)
    );
    assert_eq!(empty.measured_value(), None);
}

/// A capped box matches its own figures and verifies; one infinite mast in the same
/// run fails both observations. Fails when a nonfinite mast is measured.
#[test]
fn an_exact_match_verifies_until_one_mast_is_unrepresentable() {
    let tiers = [
        anchor(90.0, &[0.0, 1.0, 2.0, 3.0], 1.0),
        anchor(0.0, &[], 0.6),
        anchor(-0.0, &[], 0.6),
    ];
    // Width 2, length 2, height 1.2.
    let targets = ExternalProportions {
        lw: Some(1.0),
        hw: Some(0.6),
        ..Default::default()
    };
    let exact = score_of(&tiers, &targets, |_| {});
    assert!(exact.measured_value().is_some_and(|score| score < 1e-9));

    // A meet-derived fourth tier whose mast the run lost.
    let mut tiers = tiers.to_vec();
    tiers.push(MeetTierInput {
        constraint: MeetConstraint::MeetExisting,
        ..anchor(45.0, &[0.5], 1.0)
    });
    let lost = score_of(&tiers, &targets, |run| run.mast[3] = f64::INFINITY);
    assert_eq!(lost.masts, coverage(NON_FINITE, 0, 4));
    assert_eq!(lost.proportions.coverage, coverage(NON_FINITE, 0, 2));
    assert_eq!(lost.proportions.value, None);
}

/// The scores of a solve with one unrepresentable mast among representable anchors
/// survive serialization. Fails when a failed coverage still counts the representable rows,
/// which the serializer refuses as contradicting its status.
#[test]
fn the_scores_of_an_unrepresentable_solve_serialize_and_read_back() {
    let targets = ExternalProportions {
        hw: Some(0.5),
        ..Default::default()
    };
    for (scale, masts) in [
        (1.0, coverage(ObservationStatus::Measured, 4, 4)),
        (f64::from_bits(1), coverage(NON_FINITE, 0, 4)),
    ] {
        let tiers = [
            anchor(90.0, &[0.0, 1.0, 2.0, 3.0], scale),
            anchor(0.0, &[], scale),
            anchor(-0.0, &[], scale),
            MeetTierInput {
                constraint: MeetConstraint::MeetExisting,
                ..anchor(60.0, &[0.5], scale)
            },
        ];
        let (_, report) = solve_meet_points_verified(4, &tiers, &targets, &[]);
        assert_eq!(report.scores.final_score.masts, masts);
        let text = serde_json::to_string(&report.scores).expect("the scores serialize");
        let back: crate::geometry::meet_solver::VerificationScores =
            serde_json::from_str(&text).expect("the scores read back");
        assert_eq!(back.initial, report.scores.initial);
        assert_eq!(back.calibrated, report.scores.calibrated);
        assert_eq!(back.final_score, report.scores.final_score);
    }
}

/// A stepped stone with unequal axes, all masts anchored, at `scale`. Girdle `|x| <= 1.5`,
/// `|z| <= 1` between `y = -0.25` and `0.25`; 45 degree crown to the table at `y = 0.75`;
/// 45 degree pavilion to the culet at `y = -1`.
///
/// Volume `3 + 23/12 + 9/4 = 43/6`, width 2, length 3, height 1.75, crown 0.5, pavilion 0.75.
fn stone(scale: f64) -> Vec<MeetTierInput> {
    let x = 1.75 * FRAC_1_SQRT_2 * scale;
    let z = 1.25 * FRAC_1_SQRT_2 * scale;
    vec![
        anchor(90.0, &[0.0, 2.0], 1.5 * scale),
        anchor(90.0, &[1.0, 3.0], scale),
        anchor(45.0, &[0.0, 2.0], x),
        anchor(45.0, &[1.0, 3.0], z),
        anchor(0.0, &[], 0.75 * scale),
        anchor(-45.0, &[0.0, 2.0], x),
        anchor(-45.0, &[1.0, 3.0], z),
        anchor(-0.0, &[], scale),
    ]
}

/// `Vol/W^3`, `L/W`, `C/W`, `P/W` and `H/W` of [`stone`].
const FIGURES: [f64; 5] = [43.0 / 48.0, 1.5, 0.25, 0.375, 0.875];

const fn printed(figures: [f64; 5]) -> ExternalProportions {
    ExternalProportions {
        vol_w3: Some(figures[0]),
        lw: Some(figures[1]),
        cw: Some(figures[2]),
        pw: Some(figures[3]),
        hw: Some(figures[4]),
    }
}

/// The public verified solve scores all five proportions of the stone, at every
/// uniform scale. Fails when the length is the denominator or a figure is left out.
#[test]
fn the_verified_solve_scores_five_proportions_at_every_scale() {
    // Deviations 1/4, 1/2, 1/4, 1/4 and 0: mean 0.25.
    let [vol, ..] = FIGURES;
    let off = printed([vol / 1.25, 3.0, 0.2, 0.5, 0.875]);
    for scale in [1.0, 4.0, 0.125, 3.0] {
        for (targets, want) in [(printed(FIGURES), 0.0), (off, 0.25)] {
            let (_, report) = solve_meet_points_verified(4, &stone(scale), &targets, &[]);
            let score = report.scores.final_score;
            assert_eq!(score.masts, coverage(ObservationStatus::Measured, 8, 8));
            assert_eq!(
                score.proportions.coverage,
                coverage(ObservationStatus::Measured, 5, 5)
            );
            let got = score.measured_value().expect("closed and measured");
            assert!((got - want).abs() < 1e-9, "scale {scale}: {got} vs {want}");
            assert_eq!(report.accepted, want < 0.01);
        }
    }
}

/// Without its pavilion and culet the stone is open and nothing is compared.
/// Fails when an open solid gets a score.
#[test]
fn the_verified_solve_of_an_open_stone_has_no_geometry() {
    let mut tiers = stone(1.0);
    tiers.truncate(5);
    let (_, report) = solve_meet_points_verified(4, &tiers, &printed(FIGURES), &[]);
    assert_eq!(
        report.scores.final_score.proportions,
        Observation::unavailable(ObservationReason::NoGeometry, 5)
    );
    assert!(!report.accepted);
}
