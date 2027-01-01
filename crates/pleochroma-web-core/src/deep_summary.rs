//! What a finished Deep Solve shows: the verdict line, the per-tier rows and the masts a
//! Pin may use. Pure functions over the Worker answer; no window, no state.

use crate::solve::{DeepSolveResultData, to_solved_tiers};
use pleochroma_cut_core::{Design, TierId};
use pleochroma_editor::deep_solve::{
    DeepSolveRowText, deep_solve_row_texts, format_deep_solve_report_for, tier_mast_deltas,
};

/// One row of the table: the tier, its display text and the mast Pin would use.
#[derive(Debug, Clone, PartialEq)]
pub struct RowEntry {
    /// The tier's 0-based position in `Design::tiers`.
    pub tier_index: usize,
    /// The stable id of that tier in the design the run solved: Pin
    /// refuses when the tier at `tier_index` is no longer this one.
    pub tier_id: TierId,
    /// The row as display text.
    pub text: DeepSolveRowText,
    /// Deep Solve's verified mast for this tier.
    pub verified_mast: f64,
}

/// A finished run as the tab shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// The verdict line.
    pub status: String,
    /// The verdict is "not accepted": shown in the problem color.
    pub problem: bool,
    /// The tiers whose verified mast differs from the plain solve's.
    pub rows: Vec<RowEntry>,
}

/// The verdict and the per-tier rows for `data`, computed against `design` (the design the
/// run solved, so the names line up with the masts). `stale` says an edit landed meanwhile.
#[must_use]
pub fn summarize(data: &DeepSolveResultData, design: &Design, stale: bool) -> Summary {
    let baseline = to_solved_tiers(&data.baseline);
    let solved = to_solved_tiers(&data.solved);
    let deltas = tier_mast_deltas(design, &baseline, &solved);
    let texts = deep_solve_row_texts(&deltas, design);
    let rows = deltas
        .iter()
        .zip(texts)
        .map(|(delta, text)| RowEntry {
            tier_index: delta.tier_index,
            tier_id: delta.tier_id,
            text,
            verified_mast: delta.after_mast,
        })
        .collect::<Vec<_>>();
    let mut status =
        format_deep_solve_report_for(&data.report.to_report(), stale, design.concave_tiers.len());
    if rows.is_empty() {
        status.push_str(" No tier's mast moved against the plain solve.");
    }
    Summary {
        status,
        problem: !data.report.accepted,
        rows,
    }
}

/// The status line for a Deep Solve the Worker declined or could not finish.
///
/// `message` is the availability hint, shown as it is, or the solver's text; `missing_anchor`
/// marks a solver's text that is a sentence of its own.
#[must_use]
pub fn failure_status(message: &str, missing_anchor: bool) -> String {
    if message.ends_with('.') && !missing_anchor {
        return message.to_owned();
    }
    format!("Deep Solve failed: {}.", message.trim_end_matches('.'))
}

/// Whether a Pin may go ahead, and with which mast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PinCheck {
    /// Pin the tier to this mast.
    Ready(f64),
    /// The design changed since the result was computed (or there is no design).
    Stale,
    /// The result names no verified mast for this tier any more.
    Missing,
}

/// Decides a Pin of `tier`.
///
/// The result must still describe the design (`shown` is the generation it was computed for
/// or last pinned at, `current` the design's now), name the tier with a finite mast, and the
/// tier at that index must still carry the id the run solved (`live_id`, the id of the tier at
/// `tier` in the design the Pin lands on, the same identity check as
/// the desktop's `pinnable_mast`). The verdict is not consulted, as on the desktop: a Pin is
/// the cutter's own opt-in.
#[must_use]
pub fn pin_check(
    shown: Option<u64>,
    current: Option<u64>,
    masts: &[(usize, TierId, f64)],
    tier: usize,
    live_id: Option<TierId>,
) -> PinCheck {
    let Some(&(_, solved_id, mast)) = masts.iter().find(|(index, ..)| *index == tier) else {
        return PinCheck::Missing;
    };
    if !mast.is_finite() {
        return PinCheck::Missing;
    }
    match (shown, current) {
        (Some(shown), Some(current)) if shown == current && live_id == Some(solved_id) => {
            PinCheck::Ready(mast)
        }
        _ => PinCheck::Stale,
    }
}

/// The generation a shown result carries after a finish-only edit moved the design from `before`
/// to `now`: `now` when the result was current at `before`, else unchanged (it was already stale).
#[must_use]
pub const fn restamped_generation(shown: u64, before: u64, now: u64) -> u64 {
    if shown == before { now } else { shown }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solve::{SolvedTierData, StrategyData, VerificationScoresData, VerifiedReportData};
    use pleochroma::{
        geometry::meet_solver::{Block, MeetConstraint, VerificationScore, classify_blocks},
        observation::{Observation, ObservationCoverage, ObservationStatus},
    };

    /// A verdict that was current when a finish-only edit landed follows it; a stale one stays so.
    #[test]
    fn a_finish_edit_moves_only_a_current_verdict() {
        assert_eq!(restamped_generation(4, 4, 5), 5);
        assert_eq!(restamped_generation(3, 4, 5), 3, "already stale");
        assert_eq!(restamped_generation(6, 4, 5), 6, "ahead of the edit");
    }
    use pleochroma_cut_core::DesignSolveError;
    use pleochroma_editor::session::EditorSession;

    /// A design with tiers: a row needs the id of its tier in the solved design
    /// (`tier_mast_deltas` leaves a tier without one out, because Pin could never verify it),
    /// so the fixture is the round brilliant template, not a design without tiers.
    fn tiered_design() -> Design {
        let template = &pleochroma_cut_core::templates::TEMPLATES[0];
        let design = EditorSession::from_template(
            template.fresh_spec(template.default_material_selection()),
            1,
        )
        .design;
        assert!(
            design.tier_id_at(2).is_some(),
            "the fixture has three tiers"
        );
        design
    }

    fn tier(mast: f64) -> SolvedTierData {
        SolvedTierData {
            mast,
            strategy: StrategyData::DependencyOrder,
            detail: String::new(),
        }
    }

    fn measured_score(value: f64) -> VerificationScore {
        let measured = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
        VerificationScore {
            proportions: Observation::new(Some(value), measured),
            masts: measured,
        }
    }

    fn report(accepted: bool, initial: f64) -> VerifiedReportData {
        VerifiedReportData {
            scores: VerificationScoresData {
                initial: measured_score(initial),
                calibrated: measured_score(0.5),
                final_score: measured_score(0.1),
            },
            initial_score: initial,
            score_after_calibration: 0.5,
            final_score: 0.1,
            accepted,
            overrides_applied: 2,
            anchor_moves_applied: 1,
            pipeline_runs: 40,
        }
    }

    fn data(baseline: &[f64], solved: &[f64], accepted: bool) -> DeepSolveResultData {
        DeepSolveResultData {
            solved: solved.iter().copied().map(tier).collect(),
            baseline: baseline.iter().copied().map(tier).collect(),
            report: report(accepted, 1.0),
        }
    }

    #[test]
    fn only_tiers_whose_mast_moved_get_a_row() {
        let summary = summarize(
            &data(&[1.0, 2.0, 3.0], &[1.0, 2.5, 3.0], true),
            &tiered_design(),
            false,
        );
        assert_eq!(summary.rows.len(), 1);
        let row = &summary.rows[0];
        assert_eq!(row.tier_index, 1);
        assert_eq!(row.text.tier_number, "#2");
        assert_eq!(row.text.before_mast, "2.0000");
        assert_eq!(row.text.after_mast, "2.5000");
        assert_eq!(row.text.delta, "+0.5000");
        assert!((row.verified_mast - 2.5).abs() < f64::EPSILON);
    }

    #[test]
    fn a_pure_move_down_has_a_signed_delta() {
        let summary = summarize(&data(&[2.0], &[1.5], true), &tiered_design(), false);
        assert_eq!(summary.rows[0].text.delta, "-0.5000");
    }

    #[test]
    fn an_accepted_verdict_is_not_a_problem_and_a_rejected_one_is() {
        let accepted = summarize(&data(&[1.0], &[1.5], true), &tiered_design(), false);
        assert!(!accepted.problem);
        assert!(accepted.status.contains("ACCEPTED"));
        let rejected = summarize(&data(&[1.0], &[1.5], false), &tiered_design(), false);
        assert!(rejected.problem);
        assert!(rejected.status.contains("not accepted"));
    }

    #[test]
    fn a_run_that_moved_nothing_says_so() {
        let summary = summarize(
            &data(&[1.0, 2.0], &[1.0, 2.0], true),
            &tiered_design(),
            false,
        );
        assert_eq!(summary.rows, [] as [RowEntry; 0]);
        assert!(
            summary
                .status
                .ends_with("No tier's mast moved against the plain solve.")
        );
    }

    #[test]
    fn a_stale_run_carries_the_shared_note() {
        let fresh = summarize(&data(&[1.0], &[1.5], true), &tiered_design(), false);
        let stale = summarize(&data(&[1.0], &[1.5], true), &tiered_design(), true);
        assert!(!fresh.status.contains("the design changed"));
        assert!(stale.status.contains("the design changed while this ran"));
    }

    #[test]
    fn nothing_measurable_reads_as_unverifiable() {
        let mut result = data(&[1.0], &[1.5], false);
        result.report = report(false, f64::INFINITY);
        let summary = summarize(&result, &tiered_design(), false);
        assert!(summary.status.contains("unverifiable"));
    }

    #[test]
    fn the_lists_are_paired_up_to_the_shorter_one() {
        // A design edited between the plain solve and the verified one can change the tier
        // count; the shared pairing stops at the shorter list instead of panicking.
        let summary = summarize(&data(&[1.0, 2.0], &[1.5], true), &tiered_design(), false);
        assert_eq!(summary.rows.len(), 1);
    }

    #[test]
    fn a_declined_run_shows_the_availability_hint_as_it_is() {
        let hint = "Deep Solve needs this design's printed proportions. Enter the figures.";
        assert_eq!(failure_status(hint, false), hint);
    }

    #[test]
    fn a_solver_failure_gets_a_prefix_and_a_full_stop() {
        assert_eq!(
            failure_status("too many planes", false),
            "Deep Solve failed: too many planes."
        );
    }

    /// The message of a design whose crown has no scale anchor, as the solver words it.
    fn crown_refusal() -> String {
        let mut design = tiered_design();
        let blocks = classify_blocks(&design.meet_tier_inputs());
        for (tier, block) in design.tiers.iter_mut().zip(blocks) {
            if block == Block::Crown {
                tier.constraint = MeetConstraint::MeetExisting;
            }
        }
        design.tier_targets.clear();
        let error = design.solve().expect_err("the crown has no anchor");
        assert!(
            matches!(error, DesignSolveError::MissingAnchor(_)),
            "{error}"
        );
        error.to_string()
    }

    #[test]
    fn a_missing_anchor_is_told_with_its_own_remedy() {
        const CROWN: &str = "Crown has no anchor: set one of its tiers to Center Point, or give one a depth or a girdle thickness.";
        let real = crown_refusal();
        assert!(real.contains("has no anchor"), "{real}");
        let hint = "Deep Solve needs this design's printed proportions. Enter the figures.";
        for (message, missing_anchor, expected) in [
            (CROWN, true, format!("Deep Solve failed: {CROWN}")),
            (
                "tier 3 has no anchor",
                true,
                "Deep Solve failed: tier 3 has no anchor.".to_owned(),
            ),
            (hint, false, hint.to_owned()),
            (
                "too many planes",
                false,
                "Deep Solve failed: too many planes.".to_owned(),
            ),
            (real.as_str(), true, format!("Deep Solve failed: {real}")),
        ] {
            let text = failure_status(message, missing_anchor);
            assert_eq!(text, expected, "{message}");
            for banned in [" -- ", "Solve first", ".."] {
                assert!(!text.contains(banned), "{banned}: {text}");
            }
        }
    }

    #[test]
    fn a_pin_needs_the_tier_in_the_result() {
        let masts = [(1, TierId(11), 2.5), (4, TierId(14), 3.5)];
        let live = Some(TierId(14));
        assert_eq!(
            pin_check(Some(7), Some(7), &masts, 4, live),
            PinCheck::Ready(3.5)
        );
        assert_eq!(
            pin_check(Some(7), Some(7), &masts, 2, live),
            PinCheck::Missing
        );
    }

    /// The web Pin verifies by tier identity. A tier whose id at the row's
    /// index differs from the solved one (or is gone) is refused even at an equal generation,
    /// and a non-finite mast is never offered.
    #[test]
    fn a_pin_refuses_a_tier_whose_id_differs_from_the_solved_one() {
        let masts = [(3, TierId(13), 2.5), (1, TierId(11), f64::NAN)];
        assert_eq!(
            pin_check(Some(7), Some(7), &masts, 3, Some(TierId(13))),
            PinCheck::Ready(2.5)
        );
        assert_eq!(
            pin_check(Some(7), Some(7), &masts, 3, Some(TierId(99))),
            PinCheck::Stale
        );
        assert_eq!(
            pin_check(Some(7), Some(7), &masts, 3, None),
            PinCheck::Stale
        );
        assert_eq!(
            pin_check(Some(7), Some(7), &masts, 1, Some(TierId(11))),
            PinCheck::Missing
        );
    }

    /// Each summary row carries the id of the tier in the solved design.
    #[test]
    fn each_row_carries_the_solved_designs_tier_id() {
        let design = tiered_design();
        let summary = summarize(&data(&[1.0, 2.0], &[1.0, 2.5], true), &design, false);
        assert_eq!(summary.rows.len(), 1);
        assert_eq!(Some(summary.rows[0].tier_id), design.tier_id_at(1));
    }

    #[test]
    fn a_pin_after_an_unrelated_edit_is_stale() {
        let masts = [(1, TierId(1), 2.5)];
        let live = Some(TierId(1));
        assert_eq!(
            pin_check(Some(7), Some(8), &masts, 1, live),
            PinCheck::Stale
        );
        assert_eq!(pin_check(Some(7), None, &masts, 1, live), PinCheck::Stale);
        assert_eq!(pin_check(None, Some(7), &masts, 1, live), PinCheck::Stale);
    }

    #[test]
    fn a_missing_tier_wins_over_a_stale_result() {
        // Nothing to pin is the more useful answer than "stale".
        assert_eq!(pin_check(Some(7), Some(8), &[], 0, None), PinCheck::Missing);
    }
}
