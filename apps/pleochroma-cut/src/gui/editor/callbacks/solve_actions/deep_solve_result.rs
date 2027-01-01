//! The last complete Deep Solve, and the one function that shows the state of a run: its status
//! line, its per-tier table and the "Stale" badge.

use super::{LAST_DEEP_SOLVE, deep_solve_run::running_text};
#[cfg(any(test, feature = "ui-harness"))]
use crate::harness_effects::DeepSolveEnd;
use crate::{
    DeepSolveTierRow, EditorModel, MainWindow,
    gui::editor::{
        state::EditorState,
        view::{deep_solve_tier_rows, push_deep_solve_badge},
    },
};
use pleochroma_cut_core::Design;
use pleochroma_editor::deep_solve::TierMastDelta;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::time::Duration;

/// The last Deep Solve that ran to its end for the open design. Its `ResultBasis` is
/// `EditorState::deep_solve_result_basis`.
#[derive(Clone)]
pub(super) struct DeepSolveResult {
    /// The status line of the run.
    pub status: String,
    /// Whether the verification accepted the design.
    pub accepted: bool,
    /// The tiers whose mast the run would change. Empty on full agreement, or when there was
    /// nothing to compare with. "Pin to verified mast" reads them.
    pub deltas: Vec<TierMastDelta>,
    /// `deltas` as the rows of the table.
    pub rows: Vec<DeepSolveTierRow>,
}

/// What [`show`] puts on screen.
#[derive(Clone, Copy)]
pub(super) enum Shown<'a> {
    /// A run has just started.
    Running,
    /// The cutter cancelled the run.
    Cancelled,
    /// The run could not be done.
    Failed {
        /// The reason.
        message: &'a str,
    },
    /// A run has just ended and `LAST_DEEP_SOLVE` holds its result.
    Complete,
}

impl Shown<'_> {
    /// How the run ended that this form shows; `None` while a run goes.
    #[cfg(any(test, feature = "ui-harness"))]
    const fn ended(self) -> Option<DeepSolveEnd> {
        match self {
            Self::Running => None,
            Self::Complete => Some(DeepSolveEnd::Finished),
            Self::Cancelled => Some(DeepSolveEnd::Cancelled),
            Self::Failed { .. } => Some(DeepSolveEnd::Failed),
        }
    }
}

/// The one place that builds a [`DeepSolveResult`]. `deltas` is `None` when there were no masts
/// to compare with; that and an empty list give no rows.
#[must_use]
pub(super) fn result_of(
    status: String,
    accepted: bool,
    deltas: Option<Vec<TierMastDelta>>,
    design: &Design,
) -> DeepSolveResult {
    let deltas = deltas.unwrap_or_default();
    let rows = deep_solve_tier_rows(&deltas, design);
    DeepSolveResult {
        status,
        accepted,
        deltas,
        rows,
    }
}

/// Writes the status line, its problem flag, the per-tier table and the badge for `what`.
///
/// A cancelled or failed run shows the result of the last complete run again, if there is one.
pub(super) fn show(ui: &MainWindow, state: &EditorState, what: Shown<'_>) {
    let kept = LAST_DEEP_SOLVE.with(Clone::clone);
    let (status, problem, rows) = match what {
        Shown::Running => (running_text(Duration::ZERO), false, Vec::new()),
        Shown::Complete => kept.map_or_else(
            || (String::new(), false, Vec::new()),
            |result| (result.status, !result.accepted, result.rows),
        ),
        Shown::Cancelled => ended("Deep Solve cancelled.", kept, false),
        Shown::Failed { message } => ended(&failed_lead(message), kept, true),
    };
    let model = ui.global::<EditorModel>();
    model.set_deep_solve_status(status.into());
    model.set_deep_solve_status_is_problem(problem);
    model.set_deep_solve_tier_rows(ModelRc::new(VecModel::from(rows)));
    push_deep_solve_badge(ui, state);
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_deep_solve(what.ended());
}

/// Status, problem flag and rows of a run that ended without a result of its own.
fn ended(
    lead: &str,
    kept: Option<DeepSolveResult>,
    failed: bool,
) -> (String, bool, Vec<DeepSolveTierRow>) {
    let status = ended_text(lead, kept.as_ref());
    let problem = failed || kept.as_ref().is_some_and(|result| !result.accepted);
    (status, problem, kept.map_or_else(Vec::new, |result| result.rows))
}

/// `Deep Solve could not run: {message}.` with one full stop, also when `message` ends with one.
fn failed_lead(message: &str) -> String {
    let message = message.strip_suffix('.').unwrap_or(message);
    format!("Deep Solve could not run: {message}.")
}

/// `lead` alone, or with the status of the result of the last complete run behind it.
fn ended_text(lead: &str, kept: Option<&DeepSolveResult>) -> String {
    kept.map_or_else(
        || lead.to_owned(),
        |result| {
            format!(
                "{lead} The result of the last complete run is shown: {}",
                result.status
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        editor::callbacks::test_window::TestWindow,
        long_jobs::{self, JobSpec},
    };
    use pleochroma_cut_core::{ConstraintTier, Edit, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{ResultBasis, long_jobs::LongJob};
    use slint::Model;

    const VERIFIED: &str = "Verified: every printed figure is met.";

    fn brilliant() -> Design {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.ensure_tier_ids();
        design
    }

    fn delta(design: &Design) -> TierMastDelta {
        TierMastDelta {
            tier_index: 2,
            tier_id: design.tier_id_at(2).expect("tier 3 exists"),
            before_mast: 1.0,
            after_mast: 1.25,
        }
    }

    /// A result with one row, stored for the design of `window`.
    fn store(window: &TestWindow, accepted: bool) {
        let design = window.state.borrow().design.clone();
        LAST_DEEP_SOLVE.set(Some(result_of(
            VERIFIED.to_owned(),
            accepted,
            Some(vec![delta(&design)]),
            &design,
        )));
        let basis = ResultBasis::of(&window.state.borrow().session);
        window.state.borrow_mut().deep_solve_result_basis = Some(basis);
    }

    fn edit(window: &TestWindow) {
        window
            .state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(8.0),
            })
            .expect("the edit applies");
    }

    /// Status, problem flag, rows and badge.
    fn shown(window: &TestWindow) -> (String, bool, usize, bool) {
        let model = window.ui.global::<EditorModel>();
        (
            model.get_deep_solve_status().to_string(),
            model.get_deep_solve_status_is_problem(),
            model.get_deep_solve_tier_rows().row_count(),
            model.get_deep_solve_stale(),
        )
    }

    fn show_in(window: &TestWindow, what: Shown<'_>) {
        show(&window.ui, &window.state.borrow(), what);
    }

    #[test]
    fn the_end_of_a_run_names_the_result_that_is_shown() {
        let kept = DeepSolveResult {
            status: VERIFIED.to_owned(),
            accepted: true,
            deltas: Vec::new(),
            rows: Vec::new(),
        };
        assert_eq!(
            ended_text("Deep Solve cancelled.", None),
            "Deep Solve cancelled."
        );
        assert_eq!(
            ended_text("Deep Solve cancelled.", Some(&kept)),
            "Deep Solve cancelled. The result of the last complete run is shown: \
             Verified: every printed figure is met."
        );
        assert_eq!(
            ended_text("Deep Solve could not run: no anchor.", Some(&kept)),
            "Deep Solve could not run: no anchor. The result of the last complete run is \
             shown: Verified: every printed figure is met."
        );
    }

    #[test]
    fn a_run_without_a_comparison_leaves_no_old_rows() {
        let design = brilliant();
        for deltas in [None, Some(Vec::new())] {
            let result = result_of("S".to_owned(), true, deltas, &design);
            assert_eq!(result.rows, [] as [crate::DeepSolveTierRow; 0]);
            assert_eq!(result.deltas, [] as [pleochroma_editor::deep_solve::TierMastDelta; 0]);
        }
        let result = result_of("S".to_owned(), true, Some(vec![delta(&design)]), &design);
        assert_eq!(result.status, "S");
        assert!(result.accepted);
        assert_eq!(result.deltas.len(), 1);
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].tier_number, "#3");
        assert_eq!(result.rows[0].delta, "+0.2500");
    }

    #[test]
    fn the_table_is_empty_while_a_run_goes_and_comes_back_after_a_cancel() {
        on_ui_thread(|| {
            let window = TestWindow::on(brilliant());
            store(&window, true);
            let again = |lead: &str| {
                format!("{lead} The result of the last complete run is shown: {VERIFIED}")
            };

            show_in(&window, Shown::Complete);
            assert_eq!(shown(&window), (VERIFIED.to_owned(), false, 1, false));
            show_in(&window, Shown::Running);
            assert_eq!(
                shown(&window),
                ("Deep solving... 0.0s elapsed".to_owned(), false, 0, false)
            );
            show_in(&window, Shown::Cancelled);
            assert_eq!(
                shown(&window),
                (again("Deep Solve cancelled."), false, 1, false)
            );
            show_in(&window, Shown::Failed { message: "x" });
            assert_eq!(
                shown(&window),
                (again("Deep Solve could not run: x."), true, 1, false)
            );

            store(&window, false);
            show_in(&window, Shown::Cancelled);
            assert_eq!(
                shown(&window),
                (again("Deep Solve cancelled."), true, 1, false)
            );

            edit(&window);
            push_deep_solve_badge(&window.ui, &window.state.borrow());
            assert_eq!(
                shown(&window),
                (again("Deep Solve cancelled."), true, 1, true)
            );

            LAST_DEEP_SOLVE.take();
            window.state.borrow_mut().deep_solve_result_basis = None;
            show_in(&window, Shown::Cancelled);
            assert_eq!(
                shown(&window),
                ("Deep Solve cancelled.".to_owned(), false, 0, false)
            );
        });
    }

    #[test]
    fn a_running_deep_solve_has_no_result_to_be_out_of_date() {
        on_ui_thread(|| {
            let window = TestWindow::on(brilliant());
            store(&window, true);
            show_in(&window, Shown::Complete);
            edit(&window);
            push_deep_solve_badge(&window.ui, &window.state.borrow());
            let badge = |window: &TestWindow| (shown(window).3, shown(window).2);
            assert_eq!(badge(&window), (true, 1));

            let ticket = long_jobs::enter(&window.ui, JobSpec::plain(LongJob::DeepSolve));
            show_in(&window, Shown::Running);
            assert_eq!(badge(&window), (false, 0));
            push_deep_solve_badge(&window.ui, &window.state.borrow());
            assert_eq!(badge(&window), (false, 0));

            ticket.finish(&window.ui);
            show_in(&window, Shown::Cancelled);
            assert_eq!(badge(&window), (true, 1));
        });
    }

    #[test]
    fn each_form_of_the_result_names_its_end() {
        let failed = Shown::Failed {
            message: "no anchor",
        };
        assert_eq!(Shown::Running.ended(), None);
        assert_eq!(Shown::Complete.ended(), Some(DeepSolveEnd::Finished));
        assert_eq!(Shown::Cancelled.ended(), Some(DeepSolveEnd::Cancelled));
        assert_eq!(failed.ended(), Some(DeepSolveEnd::Failed));
    }

    #[test]
    fn a_failure_ends_with_one_full_stop() {
        for message in ["no anchor", "no anchor."] {
            assert_eq!(failed_lead(message), "Deep Solve could not run: no anchor.");
        }
    }
}
