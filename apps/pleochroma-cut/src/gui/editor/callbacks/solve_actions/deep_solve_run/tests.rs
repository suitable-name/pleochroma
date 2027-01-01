//! Tests of the Deep Solve run and its landing.

use super::*;
use crate::gui::{
    editor::{
        callbacks::{
            solve_actions::{
                clear_analysis_results, deep_solve_pin::setup_deep_solve_cancel_callback,
            },
            test_window::TestWindow,
        },
        deep_solve::tests::{dummy_report, dummy_solved_tier},
    },
    long_jobs::JobTicket,
};
use crate::gui::editor::view::push_deep_solve_badge;
use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model;

#[test]
fn the_running_text_shows_seconds_with_one_decimal() {
    for (elapsed, text) in [
        (Duration::from_millis(1500), "Deep solving... 1.5s elapsed"),
        (Duration::ZERO, "Deep solving... 0.0s elapsed"),
        (Duration::from_secs(75), "Deep solving... 75.0s elapsed"),
    ] {
        assert_eq!(running_text(elapsed), text);
    }
}

// --- needs_background_baseline: the UI-thread solve guard ---
//
// The pure decision in `capture_deep_solve_run_prep`: is the cached plain solve usable?
// It must never fall back to a synchronous `Design::solve()` on the UI thread. The worker
// computes a missing baseline instead (`SolveKind::Verified::compute_baseline`).

fn brilliant() -> Design {
    Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
    )
}

fn cache_for(design: &Design) -> Vec<SolvedTier> {
    design
        .tiers
        .iter()
        .map(|_| dummy_solved_tier(1.0))
        .collect()
}

#[test]
fn needs_background_baseline_is_false_when_the_cache_was_solved_for_this_design() {
    let design = brilliant();
    let cache = cache_for(&design);
    assert!(!needs_background_baseline(
        Some(&cache),
        Some(&design),
        &design
    ));
}

#[test]
fn needs_background_baseline_is_true_when_the_cache_is_missing() {
    let design = brilliant();
    assert!(needs_background_baseline(None, Some(&design), &design));
}

#[test]
fn needs_background_baseline_is_true_when_the_cache_is_the_wrong_tier_count() {
    // A tier was just added or removed and the background solve has not caught up yet.
    let design = brilliant();
    let cache = cache_for(&design)[1..].to_vec();
    assert!(needs_background_baseline(
        Some(&cache),
        Some(&design),
        &design
    ));
}

/// An edit at a constant tier count must not reuse old masts as the Deep Solve baseline, and
/// masts of an unknown design are not trusted either.
#[test]
fn needs_background_baseline_is_true_after_an_edit_at_constant_tier_count() {
    let solved_for = brilliant();
    let cache = cache_for(&solved_for);
    let mut edited = solved_for.clone();
    edited.tiers[1].angle_deg += 1.0;
    assert!(needs_background_baseline(
        Some(&cache),
        Some(&solved_for),
        &edited
    ));
    assert!(needs_background_baseline(Some(&cache), None, &solved_for));
    // A meet binds its tier by name, so a rename is a change of the solve's inputs.
    let mut renamed = solved_for.clone();
    renamed.tiers[0].name = "Table 2".into();
    assert!(needs_background_baseline(
        Some(&cache),
        Some(&solved_for),
        &renamed
    ));
    // The material is no input of the solve, so the cached masts stay usable.
    let mut recut = solved_for.clone();
    recut.material.name = Some("Quartz".into());
    assert!(!needs_background_baseline(
        Some(&cache),
        Some(&solved_for),
        &recut
    ));
}

/// A finished run that verified every tier at mast 1.0, against a plain solve in which the
/// second tier is 0.2 shallower.
fn completed(design: &Design) -> deep_solve::DeepSolveOutcome {
    let solved = cache_for(design);
    let mut masts = cache_for(design);
    masts[1].mast -= 0.2;
    deep_solve::DeepSolveOutcome::Completed {
        solved,
        report: Box::new(dummy_report(true)),
        baseline: Some(masts),
    }
}

/// Holds a new run and returns its number.
fn hold_run(number: u64) -> JobId {
    DEEP_SOLVE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(number)))
}

fn finished_run(window: &TestWindow, run: JobId) -> FinishedRun {
    FinishedRun::for_test(&window.state.borrow(), run)
}

fn status(window: &TestWindow) -> String {
    window
        .ui
        .global::<EditorModel>()
        .get_deep_solve_status()
        .to_string()
}

fn row_count(window: &TestWindow) -> usize {
    window
        .ui
        .global::<EditorModel>()
        .get_deep_solve_tier_rows()
        .row_count()
}

/// The status and the number of kept deltas of the last complete run.
fn kept() -> Option<(String, usize)> {
    LAST_DEEP_SOLVE.with(|last| {
        last.as_ref()
            .map(|result| (result.status.clone(), result.deltas.len()))
    })
}

fn end_is_current(window: &TestWindow) -> bool {
    window
        .ui
        .global::<EditorModel>()
        .get_deep_solve_end_is_current()
}

/// Changes the design and pushes the badges as the refresh after an edit does.
fn edit_design(window: &TestWindow, width_mm: f64) {
    window
        .state
        .borrow_mut()
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(width_mm),
        })
        .expect("the width applies");
    push_deep_solve_badge(&window.ui, &window.state.borrow());
}

#[test]
fn every_end_of_a_run_is_told_until_the_next_edit() {
    on_ui_thread(|| {
        let window = TestWindow::on(brilliant());
        auto_solve::stash_editor_state(&window.state);
        let land = |number: u64, outcome: deep_solve::DeepSolveOutcome| {
            let run = hold_run(number);
            let finished = finished_run(&window, run);
            assert!(land_deep_solve(&window.ui, outcome, finished));
        };

        let outcomes = [
            deep_solve::DeepSolveOutcome::Failed("no anchor".into()),
            deep_solve::DeepSolveOutcome::Cancelled,
            completed(&window.state.borrow().design),
        ];
        for ((number, width_mm), outcome) in [(1, 8.0), (2, 9.0), (3, 10.0)]
            .into_iter()
            .zip(outcomes)
        {
            land(number, outcome);
            assert!(end_is_current(&window), "run {number}");
            edit_design(&window, width_mm);
            assert!(!end_is_current(&window), "run {number} after an edit");
        }

        let run = hold_run(4);
        let finished = finished_run(&window, run);
        let outcome = completed(&window.state.borrow().design);
        edit_design(&window, 11.0);
        assert!(land_deep_solve(&window.ui, outcome, finished));
        assert!(!end_is_current(&window), "an overtaken run");
        assert!(window.ui.global::<EditorModel>().get_deep_solve_stale());

        land(5, deep_solve::DeepSolveOutcome::Failed("no anchor".into()));
        assert!(end_is_current(&window));
        clear_analysis_results(&window.ui);
        assert!(!end_is_current(&window));
    });
}

#[test]
fn a_result_replaces_the_one_before_and_a_new_design_forgets_it() {
    on_ui_thread(|| {
        let window = TestWindow::on(brilliant());
        auto_solve::stash_editor_state(&window.state);

        let run = hold_run(1);
        let outcome = completed(&window.state.borrow().design);
        assert!(land_deep_solve(
            &window.ui,
            outcome,
            finished_run(&window, run)
        ));
        let first = kept().expect("the run is kept");
        assert_eq!(first.1, 1);
        {
            let st = window.state.borrow();
            let basis = st.deep_solve_result_basis.as_ref();
            assert!(basis.is_some_and(|basis| basis.describes(&st.current_design_id())));
        }

        for (number, message) in [(2, "no anchor."), (3, "no anchor")] {
            let run = hold_run(number);
            assert!(land_deep_solve(
                &window.ui,
                deep_solve::DeepSolveOutcome::Failed(message.into()),
                finished_run(&window, run),
            ));
            assert!(
                status(&window).starts_with("Deep Solve could not run: no anchor. The result"),
                "{}",
                status(&window)
            );
            assert_eq!(kept().as_ref(), Some(&first));
        }

        let run = hold_run(4);
        assert!(land_deep_solve(
            &window.ui,
            deep_solve::DeepSolveOutcome::Cancelled,
            finished_run(&window, run),
        ));
        assert_eq!(kept().as_ref(), Some(&first));

        clear_analysis_results(&window.ui);
        assert_eq!(kept(), None);
        assert_eq!(row_count(&window), 0);
        assert_eq!(status(&window), "");
    });
}

#[test]
fn a_cancelled_deep_solve_is_not_awaited_any_more() {
    on_ui_thread(|| {
        let window = TestWindow::on(brilliant());
        auto_solve::stash_editor_state(&window.state);
        setup_deep_solve_cancel_callback(&window.ui, &window.state);
        let run = hold_run(3);
        let model = window.ui.global::<EditorModel>();
        model.set_deep_solve_status("Deep solving... 2.0s elapsed".into());

        model.invoke_deep_solve_cancel();

        assert_eq!(status(&window), "Deep Solve cancelled.");
        assert!(!model.get_deep_solve_status_is_problem());
        assert!(!DEEP_SOLVE_RUN.with(|slot| slot.awaits(run)));
        let outcome = completed(&window.state.borrow().design);
        assert!(!land_deep_solve(
            &window.ui,
            outcome,
            finished_run(&window, run)
        ));
        assert_eq!(status(&window), "Deep Solve cancelled.");
        assert_eq!(row_count(&window), 0);
        assert!(!model.get_deep_solve_status_is_problem());
    });
}

#[test]
fn a_report_nobody_waits_for_paints_nothing() {
    on_ui_thread(|| {
        let window = TestWindow::on(brilliant());
        auto_solve::stash_editor_state(&window.state);
        let model = window.ui.global::<EditorModel>();
        model.set_deep_solve_status("live".into());
        model.set_optimize_status("live".into());
        let can_apply = model.get_optimize_can_apply();

        let run = JobTicket::for_test(5).id();
        assert!(!land_deep_solve(
            &window.ui,
            deep_solve::DeepSolveOutcome::Cancelled,
            finished_run(&window, run),
        ));
        let run = hold_run(6);
        let finished = finished_run(&window, run);
        window
            .state
            .borrow_mut()
            .replace_wholesale(EditorState::fresh());
        assert!(!land_deep_solve(
            &window.ui,
            deep_solve::DeepSolveOutcome::Cancelled,
            finished,
        ));

        assert_eq!(status(&window), "live");
        assert_eq!(model.get_optimize_status(), "live");
        assert_eq!(model.get_optimize_can_apply(), can_apply);
    });
}
