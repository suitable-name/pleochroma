//! Deep Solve and Optimize view adapters for the editor.
//!
//! They map the availability hint of Deep Solve, the Deep Solve status text and per-tier rows, and the
//! Optimize change rows to Slint structs. The formatting lives in `pleochroma_editor` (shared
//! with the web app). The Optimize result summary table is in [`super::optimize_apply`].

use super::state::EditorState;
use crate::{DeepSolveTierRow, OptimizeChangeRow};
use pleochroma_cut_core::{Design, OptimizeOutcome};
use pleochroma_editor::{
    deep_solve::{TierMastDelta, deep_solve_row_texts},
    optimize_view::OptimizeChangeLine,
};

pub(in crate::gui::editor) use pleochroma_editor::optimize_view::facet_count_from_solved;

/// Whether Deep Solve is available for `state`'s current design, and the hint shown
/// next to its button either way.
///
/// - No printed proportions: disabled, since there is no external signal to score
///   against.
/// - Every tier pinned to its recorded mast: disabled, since a run cannot change the
///   verdict. The hint asks the user to adopt a tier first (the tier list's "Adopt").
/// - At least one meet-derived tier: enabled, with the cost and cancellability caveat.
///
/// `pub(super)`: `panel_stale.rs` calls this from its availability push.
pub(super) fn deep_solve_hint(state: &EditorState) -> (bool, String) {
    pleochroma_editor::deep_solve::availability(
        &state.design,
        state.session.printed_proportions().as_ref(),
    )
}

/// Renders a completed Deep Solve's report as the status banner text.
///
/// Always shows the actual score movement and run count, never a bare pass/fail badge,
/// and never claims `accepted` proves the geometry is right. The report is a
/// [`VerifiedSolveReport`](pleochroma::geometry::meet_solver::VerifiedSolveReport).
///
/// The concave tier count comes from `design`, the snapshot the run was dispatched on.
/// A concave design is verified as its flat stone, and the text says so.
#[must_use]
pub(in crate::gui::editor) fn format_deep_solve_report(
    report: &pleochroma::geometry::meet_solver::VerifiedSolveReport,
    stale: bool,
    design: &Design,
) -> String {
    pleochroma_editor::deep_solve::format_deep_solve_report_for(
        report,
        stale,
        design.concave_tiers.len(),
    )
}

/// Builds one [`DeepSolveTierRow`] per [`TierMastDelta`]: the per-tier table behind
/// Deep Solve's aggregate verdict. It complements the status line of
/// [`format_deep_solve_report`] and the one-line suffix of
/// `pleochroma_editor::deep_solve::format_tier_mast_deltas`.
///
/// `deltas` must already be filtered to the tiers whose mast moved
/// (`pleochroma_editor::deep_solve::tier_mast_deltas`).
///
/// Number formatting and tier names come from
/// [`pleochroma_editor::deep_solve::deep_solve_row_texts`] (shared with the web page);
/// this only maps them to the Slint struct.
///
/// # Call site
/// `callbacks::solve_actions::setup_deep_solve_callback` calls this in its
/// `DeepSolveOutcome::Completed` arm and pushes the result to
/// `EditorModel.deep_solve_tier_rows`, shown in the Log popup's per-tier table.
#[must_use]
pub(in crate::gui::editor) fn deep_solve_tier_rows(
    deltas: &[TierMastDelta],
    design: &Design,
) -> Vec<DeepSolveTierRow> {
    deep_solve_row_texts(deltas, design)
        .into_iter()
        .map(|row| DeepSolveTierRow {
            tier_number: row.tier_number.into(),
            name: row.name.into(),
            before_mast: row.before_mast.into(),
            after_mast: row.after_mast.into(),
            delta: row.delta.into(),
        })
        .collect()
}

/// [`pleochroma_editor::optimize_view::optimize_change_rows`], mapped to the Optimize
/// tab's change list.
///
/// # Call site
/// `callbacks::solve_actions::handle_optimize_outcome` calls this alongside
/// [`super::optimize_apply::optimize_result_rows`] and pushes the result to
/// `EditorModel.optimize_change_rows`.
///
/// # Errors
///
/// The sentence that says why `outcome` no longer fits `design` (or has no certificate).
pub(in crate::gui::editor) fn optimize_change_rows(
    outcome: &OptimizeOutcome,
    design: &Design,
) -> Result<Vec<OptimizeChangeRow>, String> {
    pleochroma_editor::optimize_view::optimize_change_rows(outcome, design)
        .map(|lines| lines.into_iter().map(change_row).collect())
}

/// One changed tier as the Slint row.
fn change_row(line: OptimizeChangeLine) -> OptimizeChangeRow {
    OptimizeChangeRow {
        tier_number: line.tier_number.into(),
        name: line.name.into(),
        from_angle: line.from_angle.into(),
        to_angle: line.to_angle.into(),
        delta: line.delta.into(),
        follows: line.follows.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_designs::design_with_named_tiers;
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, design::ConcaveTier};

    fn some_proportions() -> pleochroma::geometry::stone_metrics::ExternalProportions {
        pleochroma::geometry::stone_metrics::ExternalProportions {
            vol_w3: Some(1.2),
            lw: Some(1.0),
            cw: Some(0.2),
            pw: Some(0.4),
            hw: Some(0.6),
        }
    }

    fn scale_reference_tier(value: f64) -> ConstraintTier {
        ConstraintTier {
            angle_deg: 0.0,
            name: "T".to_string(),
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(value),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    }

    #[test]
    fn deep_solve_hint_is_unavailable_for_a_fresh_design_with_no_printed_proportions() {
        // No printed proportions: nothing to verify against, so unavailable, not
        // "nothing to repair yet".
        let state = EditorState::fresh();
        let (available, hint) = deep_solve_hint(&state);
        assert!(!available);
        assert!(hint.contains("printed proportions"));
    }

    #[test]
    fn deep_solve_hint_is_unavailable_when_every_tier_is_pinned_with_nothing_to_repair() {
        // Every tier pinned to a `ScaleReference`: a run cannot change the verdict, so
        // the button is disabled, with a hint that says why.
        let mut state = EditorState::fresh();
        state.seed_printed_proportions(Some(some_proportions()));
        state.design.tiers.push(scale_reference_tier(0.5));
        state.design.tiers.push(scale_reference_tier(0.8));

        let (available, hint) = deep_solve_hint(&state);
        assert!(!available);
        assert!(hint.contains("pinned"));
        assert!(hint.contains("Adopt"));
    }

    #[test]
    fn deep_solve_hint_is_available_with_the_cost_caveat_when_a_tier_is_meet_derived() {
        // A meet-derived tier gives Deep Solve something to search: the hint is the
        // cost and cancellability caveat.
        let mut state = EditorState::fresh();
        state.seed_printed_proportions(Some(some_proportions()));
        state.design.tiers.push(scale_reference_tier(0.5));
        state.design.tiers.push(ConstraintTier {
            angle_deg: -40.0,
            name: "P1".to_string(),
            indices: vec![0.0, 24.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });

        let (available, hint) = deep_solve_hint(&state);
        assert!(available);
        assert!(!hint.contains("pinned"));
        assert!(hint.to_lowercase().contains("cancel"));
    }

    /// The concave fixture with its first pavilion tier following a meet.
    fn concave_state_with_a_meet_tier() -> EditorState {
        let mut state = EditorState::fresh();
        state.seed_printed_proportions(Some(some_proportions()));
        state.design = Design::concave_fixture();
        state.design.tiers[1].constraint = MeetConstraint::MeetExisting;
        state
    }

    #[test]
    fn deep_solve_hint_is_available_for_a_concave_design_and_says_flat_stone() {
        // Deep Solve verifies the flat stone against the printed figures; concave
        // tools are not part of that check.
        let state = concave_state_with_a_meet_tier();
        assert_ne!(state.design.concave_tiers, [] as [ConcaveTier; 0]);
        let (available, hint) = deep_solve_hint(&state);
        assert!(available, "{hint}");
        assert!(hint.contains("flat stone"), "{hint}");
        assert!(hint.to_lowercase().contains("cancel"), "{hint}");
    }

    #[test]
    fn a_concave_design_with_every_tier_pinned_is_still_unavailable() {
        let mut state = concave_state_with_a_meet_tier();
        for tier in &mut state.design.tiers {
            tier.constraint = MeetConstraint::ScaleReference(0.5);
        }
        let (available, hint) = deep_solve_hint(&state);
        assert!(!available);
        assert!(hint.contains("pinned"), "{hint}");
    }

    #[test]
    fn the_status_text_counts_the_snapshots_concave_tiers() {
        use pleochroma::{
            geometry::meet_solver::{VerificationScore, VerificationScores},
            observation::{Observation, ObservationCoverage, ObservationStatus},
        };
        let measured = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
        let score = |value: f64| VerificationScore {
            proportions: Observation::new(Some(value), measured),
            masts: measured,
        };
        let report = pleochroma::geometry::meet_solver::VerifiedSolveReport {
            scores: VerificationScores {
                initial: score(0.2),
                calibrated: score(0.1),
                final_score: score(0.01),
            },
            initial_score: 0.2,
            score_after_calibration: 0.1,
            final_score: 0.01,
            accepted: true,
            overrides_applied: 0,
            anchor_moves_applied: 0,
            pipeline_runs: 1,
        };
        let flat = design_with_named_tiers(&["G1"]);
        assert_eq!(
            format_deep_solve_report(&report, false, &flat),
            pleochroma_editor::deep_solve::format_deep_solve_report(&report, false)
        );
        let concave = Design::concave_fixture();
        let count = concave.concave_tiers.len();
        let text = format_deep_solve_report(&report, false, &concave);
        assert!(
            text.contains(&format!("flat stone; {count} concave tier")),
            "{text}"
        );
    }

    #[test]
    fn a_tier_that_follows_a_relation_says_so_in_the_list() {
        let line = |follows: &str| OptimizeChangeLine {
            tier_number: "#2".into(),
            name: "C1".into(),
            from_angle: "34.50\u{b0}".into(),
            to_angle: "35.00\u{b0}".into(),
            delta: "+0.50\u{b0}".into(),
            follows: follows.into(),
        };
        for follows in ["follows C0", ""] {
            let row = change_row(line(follows));
            assert_eq!(row.tier_number.as_str(), "#2");
            assert_eq!(row.name.as_str(), "C1");
            assert_eq!(row.from_angle.as_str(), "34.50\u{b0}");
            assert_eq!(row.to_angle.as_str(), "35.00\u{b0}");
            assert_eq!(row.delta.as_str(), "+0.50\u{b0}");
            assert_eq!(row.follows.as_str(), follows);
        }
    }

    #[test]
    fn a_refused_outcome_is_an_error_and_not_an_empty_list() {
        use crate::gui::editor::optimize_panel::tests::{fixture, outcome_of};
        let (session, _, candidate) = fixture();

        let mut uncertified = outcome_of(&candidate);
        uncertified.provenance = None;
        let design = EditorState::fresh().design.clone();
        let sentence =
            pleochroma_editor::optimize_view::optimize_change_rows(&uncertified, &design)
                .unwrap_err();
        assert_eq!(optimize_change_rows(&uncertified, &design), Err(sentence));

        let rows = optimize_change_rows(&outcome_of(&candidate), &session.design)
            .expect("a certified outcome lists its tiers");
        assert_eq!(rows.len(), 2);
    }

    // --- deep_solve_tier_rows ---

    #[test]
    fn deep_solve_tier_rows_formats_one_row_per_delta_with_the_tiers_own_name() {
        let design = design_with_named_tiers(&["G1", "P1", "P2"]);
        let deltas = [
            TierMastDelta {
                tier_index: 1,
                tier_id: pleochroma_cut_core::TierId(1),
                before_mast: 1.0,
                after_mast: 1.25,
            },
            TierMastDelta {
                tier_index: 2,
                tier_id: pleochroma_cut_core::TierId(2),
                before_mast: 2.0,
                after_mast: 1.9,
            },
        ];
        let rows = deep_solve_tier_rows(&deltas, &design);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].tier_number.as_str(), "#2");
        assert_eq!(rows[0].name.as_str(), "P1");
        assert_eq!(rows[0].before_mast.as_str(), "1.0000");
        assert_eq!(rows[0].after_mast.as_str(), "1.2500");
        assert_eq!(rows[0].delta.as_str(), "+0.2500");
        // A negative movement stays signed, not just "smaller".
        assert_eq!(rows[1].delta.as_str(), "-0.1000");
    }

    #[test]
    fn deep_solve_tier_rows_is_empty_for_no_deltas() {
        let design = design_with_named_tiers(&["G1"]);
        assert_eq!(deep_solve_tier_rows(&[], &design).len(), 0);
    }

    #[test]
    fn deep_solve_tier_rows_names_an_out_of_range_tier_blank_rather_than_panicking() {
        // The tier list can shrink between Deep Solve's dispatch and its completion;
        // a stale delta must yield a blank name, not a panic or an invented one.
        let design = design_with_named_tiers(&["G1"]);
        let deltas = [TierMastDelta {
            tier_index: 5,
            tier_id: pleochroma_cut_core::TierId(5),
            before_mast: 1.0,
            after_mast: 1.1,
        }];
        let rows = deep_solve_tier_rows(&deltas, &design);
        assert_eq!(rows[0].name.as_str(), "");
    }
}
