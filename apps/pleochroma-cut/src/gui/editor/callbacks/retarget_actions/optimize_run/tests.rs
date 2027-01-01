use super::super::{
    proposal::{setup_retarget_open_callback, setup_retarget_proposal_changed_callback},
    release_window_state,
    tests::{diamond_design, flat_design},
};
use super::estimate::{SCOPE, SearchScope, estimate_line};
use super::*;
use crate::gui::{
    editor::{callbacks::test_window::TestWindow, state::design_material_options},
    window_local,
};
use crate::harness_effects::search_line::search_total_of;
use pleochroma_cut_core::{Edit, MaterialSelection};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    EditorSession,
    retarget::{build_plan, view::resolved_material_from_selection_for_design},
};
use slint::Model;

/// A window on `design` with the Retarget dialog opened and no check pending.
fn opened(design: Design) -> TestWindow {
    let window = TestWindow::on(design);
    setup_retarget_open_callback(&window.ui, &window.state, &window.render_ctx);
    let model = window.ui.global::<RetargetModel>();
    model.invoke_open();
    model.set_validity_state(0);
    window
}

fn edit_under_the_dialog(window: &TestWindow) {
    window
        .state
        .borrow_mut()
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the edit applies");
    let now = window.state.borrow().current_design_id();
    stale::refresh_badges(&window.ui, &now);
}

fn pick_sapphire(window: &TestWindow) {
    let position = design_material_options(&[])
        .iter()
        .position(|name| name == "Sapphire")
        .expect("Sapphire is built in");
    let model = window.ui.global::<RetargetModel>();
    model.set_target_material_index(i32::try_from(position).expect("a short list"));
    model.set_target_ri_override_text("".into());
}

fn search(window: &TestWindow) {
    start_search(&window.ui, &window.state, &window.render_ctx);
}

#[test]
fn a_search_that_cannot_start_leaves_a_true_mark() {
    on_ui_thread(|| {
        // The check still runs: nothing changes.
        let window = opened(diamond_design());
        let model = window.ui.global::<RetargetModel>();
        model.set_validity_state(1);
        search(&window);
        assert_eq!(
            model.get_search_error().as_str(),
            "Wait for the Shift check to finish."
        );
        assert_eq!(model.get_rows().row_count(), 1);
        edit_under_the_dialog(&window);
        assert!(model.get_stale());

        // A target that cannot be used empties the table.
        let window = opened(diamond_design());
        let model = window.ui.global::<RetargetModel>();
        model.set_target_ri_override_text("abc".into());
        search(&window);
        assert!(model.get_target_material_error().contains("abc"));
        assert_eq!(model.get_rows().row_count(), 0);
        edit_under_the_dialog(&window);
        assert!(!model.get_stale());

        // Nothing to search.
        let window = opened(flat_design());
        let model = window.ui.global::<RetargetModel>();
        search(&window);
        assert_eq!(model.get_search_error().as_str(), NOTHING_TO_SEARCH);
        assert!(!model.get_is_busy());
        assert_eq!(model.get_rows().row_count(), 0);
        edit_under_the_dialog(&window);
        assert!(!model.get_stale());

        // The plan cannot be built.
        let mut unusable = diamond_design();
        unusable.material.refractive_index_override = Some(0.5);
        let window = opened(unusable);
        let model = window.ui.global::<RetargetModel>();
        pick_sapphire(&window);
        search(&window);
        assert!(!model.get_target_material_error().is_empty());
        assert_eq!(model.get_rows().row_count(), 0);
        assert!(!model.get_is_busy());
        edit_under_the_dialog(&window);
        assert!(!model.get_stale());

        // The worker is refused: the rows the search starts from stay, stamped.
        let window = opened(diamond_design());
        let model = window.ui.global::<RetargetModel>();
        pick_sapphire(&window);
        let _fault = crate::harness_support::refuse_next_thread("retarget-search");
        search(&window);
        assert_eq!(model.get_rows().row_count(), 1);
        let first = model.get_notes().row_data(0).expect("a note");
        assert!(first.starts_with("These are the Shift angles"), "{first}");
        assert!(!model.get_stale());
        assert!(
            model
                .get_search_error()
                .starts_with("The search could not start")
        );
        edit_under_the_dialog(&window);
        assert!(model.get_stale());
    });
}

/// The plan a search over `design` for Sapphire starts from.
fn sapphire_plan(design: &Design) -> RetargetPlan {
    let sapphire = MaterialSelection {
        name: Some("Sapphire".into()),
        ..MaterialSelection::none()
    };
    let target = resolved_material_from_selection_for_design(&sapphire, &[], design)
        .expect("a built-in material");
    build_plan(design, &target, CrownShift::default(), &[]).expect("the schedule names an index")
}

#[test]
fn a_candidate_picked_after_an_edit_is_marked_stale() {
    on_ui_thread(|| {
        let window = TestWindow::on(pick::tests::design());
        let model = window.ui.global::<RetargetModel>();
        let (design, at, watch) = {
            let st = window.state.borrow();
            (
                st.design.clone(),
                st.current_design_id(),
                st.session.design_watch(),
            )
        };
        FINISHED.set(Some(FinishedSearch {
            report: pick::tests::report(pick::tests::baseline()),
            plan: Arc::new(sapphire_plan(&design)),
            design: Arc::new(design),
            basis: ResultBasis::at(at.clone()),
            at,
            edits: vec![Ok(pleochroma_cut_core::Edit::Batch(Vec::new()))],
            target: CheckedTarget::of(&MaterialSelection::default(), &[]),
            watch,
        }));

        select_candidate(&window.ui, 0);
        assert!(!model.get_stale());
        edit_under_the_dialog(&window);
        select_candidate(&window.ui, 0);
        assert!(model.get_stale());
        assert_eq!(model.get_selected_candidate(), 0);
        select_candidate(&window.ui, 7);
        assert_eq!(model.get_selected_candidate(), 0);
        assert!(model.get_stale());
    });
}

#[test]
fn a_search_of_a_released_window_changes_nothing() {
    on_ui_thread(|| {
        let old = next_run_id();
        RETARGET_ASYNC.with_mut(|run| run.run_id = old);
        window_local::release_all();
        release_window_state();

        let window = TestWindow::on(pick::tests::design());
        let (design, at, watch) = {
            let st = window.state.borrow();
            (
                st.design.clone(),
                st.current_design_id(),
                st.session.design_watch(),
            )
        };
        let inputs = FinishedInputs {
            plan: Arc::new(sapphire_plan(&design)),
            design: Arc::new(design),
            at,
            edits: Vec::new(),
            target: CheckedTarget::of(&MaterialSelection::default(), &[]),
            watch,
        };
        finish_search(
            &window.ui,
            old,
            inputs,
            Err(SearchError::Solve("late".into())),
        );
        let model = window.ui.global::<RetargetModel>();
        assert_eq!(model.get_search_error().as_str(), "");
        assert!(!model.get_search_done());
    });
}

#[test]
fn dropping_the_search_handle_stops_its_worker() {
    let cancel = CancelOnDrop::new();
    let flag = cancel.shared();
    let handle = SearchHandle {
        progress: Arc::default(),
        started: Instant::now(),
        total_steps: 50,
        cancel,
    };
    assert!(!flag.load(AtomicOrdering::Relaxed));
    drop(handle);
    assert!(flag.load(AtomicOrdering::Relaxed));
}

#[test]
fn the_dialog_shows_the_shared_progress_line() {
    on_ui_thread(|| {
        let window = TestWindow::on(EditorSession::fresh().design);
        let model = window.ui.global::<RetargetModel>();
        poll_progress(&window.ui);
        assert_eq!(model.get_search_progress_text().as_str(), "");

        let progress = Arc::new(SearchProgress::default());
        progress.evaluations.store(5, AtomicOrdering::Relaxed);
        progress
            .stage
            .store(SearchStage::Screening.to_code(), AtomicOrdering::Relaxed);
        RETARGET_ASYNC.with_mut(|run| {
            run.handle = Some(SearchHandle {
                progress,
                started: Instant::now(),
                total_steps: 50,
                cancel: CancelOnDrop::new(),
            });
        });
        poll_progress(&window.ui);
        let line = model.get_search_progress_text();
        assert_eq!(line.as_str(), "Choosing starting points: step 5 of up to 50.");
        assert_eq!(
            line.as_str(),
            progress_text(SearchStage::Screening, 5, 50, 0.0)
        );
        assert_eq!(
            search_total_of(&progress_text(SearchStage::Coordinate, 5, 335, 0.0)),
            Some(335)
        );
        window_local::release_all();
    });
}

#[test]
fn the_estimate_follows_the_look_switch() {
    let end = " The time per step is measured once the change has been checked.";
    let defaults = SearchSettings::default();
    let no_look = SearchSettings {
        keep_look: false,
        ..defaults
    };
    let scope = |free, part| Some(SearchScope { free, part });
    assert_eq!(estimate_line(None, &defaults, None), "");
    assert_eq!(
        estimate_line(scope(0, 1.0), &defaults, None),
        NOTHING_TO_SEARCH
    );
    let table = [
        (1.0, defaults, "Up to 1005 steps in up to 3 runs of 335."),
        (1.0, no_look, "Up to 335 steps."),
        (0.4, no_look, "Up to 670 steps in up to 2 runs of 335."),
        (0.4, defaults, "Up to 1340 steps in up to 4 runs of 335."),
    ];
    for (part, settings, start) in table {
        assert_eq!(
            estimate_line(scope(5, part), &settings, None),
            format!("{start}{end}")
        );
    }
    let timed = estimate_line(scope(5, 1.0), &no_look, Some(10.0));
    assert!(
        timed.starts_with("Up to 335 steps, about 3 s at 10 ms a step"),
        "{timed}"
    );
}

/// The number behind "Up to " in an estimate line.
fn promised_steps(line: &str) -> Option<usize> {
    line.strip_prefix("Up to ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[test]
fn switching_the_look_off_changes_the_line_on_screen() {
    on_ui_thread(|| {
        let window = TestWindow::on(diamond_design());
        setup_retarget_proposal_changed_callback(&window.ui, &window.state, &window.render_ctx);
        let model = window.ui.global::<RetargetModel>();
        model.set_keep_look(true);
        model.set_girdle_allowance(true);
        // No step is timed, whatever ran on this thread before.
        probe::invalidate();
        SCOPE.set(Some(SearchScope { free: 5, part: 1.0 }));
        push_options(&window.ui);
        let budget = || {
            let settings = settings_from_ui(&window.ui);
            probe::search_steps(probe::key(0, settings, 1.76), 5, settings, 1.0)
        };

        model.invoke_settings_changed();
        let line = model.get_estimate_text();
        assert!(
            line.starts_with("Up to 1005 steps in up to 3 runs of 335. "),
            "{line}"
        );
        assert_eq!(promised_steps(&line), budget());

        model.set_keep_look(false);
        model.invoke_settings_changed();
        let line = model.get_estimate_text();
        assert!(line.starts_with("Up to 335 steps. "), "{line}");
        assert_eq!(promised_steps(&line), Some(335));
        assert_eq!(budget(), Some(335));
        assert_eq!(model.get_free_tier_count(), 5);
        assert_eq!(
            model.get_objective_description().as_str(),
            ObjectivePreset::ALL[0].description()
        );
        window_local::release_all();
    });
}

#[test]
fn a_plan_sets_the_scope_and_no_plan_clears_it() {
    on_ui_thread(|| {
        let window = TestWindow::on(diamond_design());
        let model = window.ui.global::<RetargetModel>();
        push_options(&window.ui);
        let design = Arc::new(diamond_design());
        let quartz = MaterialSelection {
            name: Some("Quartz".into()),
            ..MaterialSelection::none()
        };
        let target = resolved_material_from_selection_for_design(&quartz, &[], &design)
            .expect("a built-in material");
        let plan = Arc::new(
            build_plan(&design, &target, CrownShift::default(), &[])
                .expect("the fixture design names Diamond"),
        );
        let _fault = crate::harness_support::refuse_next_thread("retarget-probe");
        let scope = || SCOPE.peek(|scope| scope.map(|scope| (scope.free, scope.part.to_bits())));

        prepare_for_plan(&window.ui, &design, &plan, 0);
        assert_eq!(plan.moving_count(), 1);
        assert_eq!(scope(), Some((1, plan.part.to_bits())));

        let key = probe::key(0, settings_from_ui(&window.ui), plan.n_to());
        assert!(probe::land(
            true,
            key,
            &Ok(probe::Probed::Finished(Some((2, None))))
        ));
        assert_eq!(scope(), Some((2, plan.part.to_bits())));

        clear_probe(&window.ui);
        assert_eq!(scope(), None);
        assert_eq!(model.get_free_tier_count(), 0);
        assert_eq!(model.get_estimate_text().as_str(), "");
        window_local::release_all();
    });
}

#[test]
fn effort_choices_are_named_with_their_steps() {
    assert_eq!(effort_label(1, 300), "Normal (300 Steps)");
    assert_eq!(effort_label(9, 5), "Custom (5 Steps)");
    assert_eq!(EFFORT_NAMES.len(), EFFORT_CHOICES.len());
}

#[test]
fn a_handle_cancels_the_worker_and_reads_its_progress() {
    let progress = Arc::new(SearchProgress::default());
    let cancel = CancelOnDrop::new();
    let flag = cancel.shared();
    let handle = SearchHandle {
        progress: Arc::clone(&progress),
        started: Instant::now(),
        total_steps: 50,
        cancel,
    };
    assert!(!flag.load(AtomicOrdering::Relaxed));
    progress.evaluations.store(7, AtomicOrdering::Relaxed);
    progress
        .stage
        .store(SearchStage::Polish.to_code(), AtomicOrdering::Relaxed);
    let reading = handle.snapshot();
    assert_eq!(reading.evaluations, 7);
    assert_eq!(reading.stage, SearchStage::Polish);
    assert_eq!(reading.total_steps, 50);
    handle.cancel();
    assert!(flag.load(AtomicOrdering::Relaxed));
}
