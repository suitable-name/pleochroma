//! Tests of the Optimize landing rules and the Preview toggle.

use super::{
    super::{
        OPTIMIZE_RUN, RunProvenance, clear_analysis_results,
        optimize_run::{RunStart, mark_run_started},
        run_slot::RunSlot,
    },
    *,
};
use crate::{KeyboardHolder, PathsModel};
use crate::gui::thread_start::refusal_sentence;
use crate::gui::{
    editor::{
        auto_solve,
        callbacks::test_window::TestWindow,
        optimize_panel::{
            push_result_state, with_panel,
            tests::{fixture, outcome_of, stored},
        },
        stone_preview,
    },
    long_jobs::JobTicket,
};
use pleochroma::geometry::meet_solver::{Block, SolveError};
use pleochroma_cut_core::{Edit, MissingAnchor, OptimizeCandidate, OptimizeResult};
use pleochroma_cut_ui_units::{keys, on_ui_thread, pump};
use pleochroma_editor::{EditorSession, guide::solving_events::OPTIMIZE_FINISHED};
use slint::Model as _;

/// A result basis made for one design, that design's id, and the id of the design after one
/// edit.
fn designs() -> (ResultBasis, HistoryDesignId, HistoryDesignId) {
    let mut session = EditorSession::fresh();
    let basis = ResultBasis::of(&session);
    let made_for = session.current_design_id();
    session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the edit applies");
    let edited = session.current_design_id();
    session.undo().unwrap().unwrap();
    assert_eq!(session.current_design_id(), made_for);
    assert_eq!(
        preview_candidate(true, Some(("result", basis.clone())), &session.current_design_id()),
        Some("result")
    );
    (basis, made_for, edited)
}

/// A run with nothing to apply neither shows a result nor finishes the lesson's run step; a run
/// with a change does both.
#[test]
fn a_landing_without_changes_raises_no_lesson_event() {
    for (can_apply, expected) in [(false, None), (true, Some(OPTIMIZE_FINISHED))] {
        let mut shown = false;
        let mut raised = None;
        landed_effects(can_apply, || shown = true, |event| raised = Some(event));
        assert_eq!(shown, can_apply);
        assert_eq!(raised, expected, "can apply: {can_apply}");
    }
}

/// The cutter in the Design place, the inspector open on the Tier tab, no field in use.
const WORKING_ON_TIERS: LandingPlace = LandingPlace {
    edit_view_showing: true,
    inspector_collapsed: false,
    inspector_tab: 0,
    text_focus: false,
};

#[test]
fn a_landed_run_does_not_replace_the_tab_the_cutter_is_using() {
    assert!(!landing_shows_optimize_tab(WORKING_ON_TIERS));
    assert!(!landing_shows_optimize_tab(LandingPlace {
        inspector_tab: 4,
        ..WORKING_ON_TIERS
    }));
}

#[test]
fn a_landed_run_shows_the_optimize_tab_where_nothing_is_replaced() {
    // The Optimize tab is the open one already.
    assert!(landing_shows_optimize_tab(LandingPlace {
        inspector_tab: InspectorTab::Optimize.index(),
        ..WORKING_ON_TIERS
    }));
    // The inspector is folded: unfolding it on the result hides nothing.
    assert!(landing_shows_optimize_tab(LandingPlace {
        inspector_collapsed: true,
        ..WORKING_ON_TIERS
    }));
    // The Design place is off screen (Cutting Instructions, Files): the tab is
    // ready when the cutter comes back.
    assert!(landing_shows_optimize_tab(LandingPlace {
        edit_view_showing: false,
        ..WORKING_ON_TIERS
    }));
}

#[test]
fn a_landed_run_never_switches_the_tab_while_a_value_is_being_typed() {
    for place in [
        LandingPlace {
            inspector_tab: InspectorTab::Optimize.index(),
            ..WORKING_ON_TIERS
        },
        LandingPlace {
            inspector_collapsed: true,
            ..WORKING_ON_TIERS
        },
        LandingPlace {
            edit_view_showing: false,
            ..WORKING_ON_TIERS
        },
    ] {
        assert!(!landing_shows_optimize_tab(LandingPlace {
            text_focus: true,
            ..place
        }));
    }
}

/// Pins what counts as typing, and that `show_landed_result` asks the runtime: with the
/// window's base scope holding the keyboard the tab is switched, with the library's search
/// box holding it the tab stays.
#[test]
fn a_landed_run_does_not_switch_tabs_while_a_text_is_typed() {
    for (held, expected) in [
        (KeyboardHolder::Control, false),
        (KeyboardHolder::Line, true),
        (KeyboardHolder::Text, true),
        (KeyboardHolder::Popup, false),
        (KeyboardHolder::Nothing, false),
    ] {
        assert_eq!(keyboard_home::typing(held), expected, "{held:?}");
    }
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let editor = ui.global::<EditorModel>();
        editor.set_inspector_collapsed(true);
        editor.set_inspector_tab(0);
        show_landed_result(&ui);
        assert_eq!(editor.get_inspector_tab(), InspectorTab::Optimize.index());

        keys(&ui, "Ctrl+F");
        assert_eq!(keyboard_home::holder(ui.window()), KeyboardHolder::Line);
        editor.set_inspector_collapsed(true);
        editor.set_inspector_tab(0);
        show_landed_result(&ui);
        assert_eq!(editor.get_inspector_tab(), 0);
    });
}

/// Where a result may be shown it is shown on the Search view, also over the Paths view;
/// where the cutter is on another tab nothing changes.
#[test]
fn a_landed_result_is_shown_over_the_paths_view() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let editor = ui.global::<EditorModel>();
        let paths = ui.global::<PathsModel>();
        let tier = InspectorTab::Tier.index();
        let optimize = InspectorTab::Optimize.index();
        for (tab, folded, shown) in [
            (optimize, false, true),
            (tier, true, true),
            (tier, false, false),
        ] {
            editor.set_inspector_tab(tab);
            editor.set_inspector_collapsed(folded);
            paths.set_active(true);
            show_landed_result(&ui);
            let seen = (
                editor.get_inspector_tab(),
                editor.get_inspector_collapsed(),
                paths.get_active(),
            );
            let expected = if shown {
                (optimize, false, false)
            } else {
                (tab, folded, true)
            };
            assert_eq!(seen, expected, "tab {tab}, folded {folded}");
        }
    });
}

#[test]
fn only_a_switched_on_preview_of_a_current_result_shows_the_ghost() {
    let (basis, made_for, edited) = designs();
    let pending = || Some(("result", basis.clone()));
    // On, and the search ran against the design as it is now.
    assert_eq!(
        preview_candidate(true, pending(), &made_for),
        Some("result")
    );
    // Off: the real design comes back whatever is pending.
    assert_eq!(preview_candidate(false, pending(), &made_for), None);
    // Nothing pending.
    assert_eq!(preview_candidate::<&str>(true, None, &made_for), None);
    // The design changed after the search (a tier removed, an angle nudged): its
    // tier indices no longer name the same tiers.
    assert_eq!(preview_candidate(true, pending(), &edited), None);
}

/// A toggle that met a held editor state is retried a tick later. The retry shows what
/// the checkbox says THEN: ticked, unticked and ticked again before the retry runs
/// must never replay the first click's value.
#[test]
fn a_retry_follows_the_checkbox_not_the_click_it_was_scheduled_for() {
    let toggle = LatestToggle::default();
    let (basis, made_for, _) = designs();
    let attempt = |toggle: &LatestToggle| {
        preview_candidate(toggle.get(), Some(("ghost", basis.clone())), &made_for)
    };

    toggle.set(true);
    assert_eq!(attempt(&toggle), Some("ghost"), "the click itself");
    // The click met a held state and scheduled a retry; the cutter unticks the box
    // before the retry runs. The retry puts the real design back.
    toggle.set(false);
    assert_eq!(
        attempt(&toggle),
        None,
        "the retry after the box was unticked"
    );
    toggle.set(true);
    assert_eq!(attempt(&toggle), Some("ghost"), "ticked again");
}

fn girdle_edit() -> Edit {
    Edit::SetGirdleDiameterMm {
        girdle_diameter_mm: Some(8.0),
    }
}

/// The window of the fixture's design.
fn fixture_window() -> (TestWindow, OptimizeCandidate) {
    let (session, _, candidate) = fixture();
    (TestWindow::on(session.design), candidate)
}

/// Puts `outcome` into the slot Apply and Preview read, made for the design as it is.
fn put_pending(window: &TestWindow, outcome: OptimizeOutcome) {
    let st = window.state.borrow();
    let basis = ResultBasis::of(&st.session);
    *st.pending_optimize
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((outcome, basis));
}

fn has_pending(window: &TestWindow) -> bool {
    window
        .state
        .borrow()
        .pending_optimize
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some()
}

fn landed(window: &TestWindow) -> LandedOptimize {
    let st = window.state.borrow();
    LandedOptimize {
        provenance: RunProvenance::capture(&st),
        pending_optimize: Arc::clone(&st.pending_optimize),
        start: RunStart {
            design: Arc::new(st.design.clone()),
            pattern_term: false,
            custom_materials: Arc::default(),
        },
        elapsed_secs: 0.0,
    }
}

fn finished(result: OptimizeResult) -> SearchedRun {
    SearchedRun { result, lanes: 1 }
}

#[test]
fn a_refused_thread_says_why_optimize_cannot_start() {
    on_ui_thread(|| {
        let (window, _) = fixture_window();
        auto_solve::stash_editor_state(&window.state);
        let model = window.ui.global::<EditorModel>();
        let not_started = refusal_sentence(
            "Optimize cannot start",
            &std::io::Error::other("no thread"),
        );
        let rows = [
            (
                OptimizeRunOutcome::NotStarted {
                    sentence: not_started,
                },
                "Optimize cannot start: the worker thread could not be created (no thread).",
            ),
            (
                OptimizeRunOutcome::Refused {
                    message: "Pick a material.".into(),
                },
                "Optimize cannot start: Pick a material.",
            ),
        ];
        for (outcome, expected) in rows {
            let landed = landed(&window);
            handle_optimize_outcome(&window.ui, outcome, Delivery::Current, &landed);
            assert_eq!(model.get_optimize_status(), expected);
            assert_eq!(window.message().0, expected);
            assert!(model.get_optimize_status_is_problem(), "{expected}");
            assert!(!model.get_optimize_can_apply(), "{expected}");
        }
    });
}

#[test]
fn a_run_that_ends_without_a_list_leaves_no_badge() {
    on_ui_thread(|| {
        let (window, _) = fixture_window();
        auto_solve::stash_editor_state(&window.state);
        let model = window.ui.global::<EditorModel>();
        let outcomes = [
            (
                OptimizeRunOutcome::CancelledBeforeResult,
                "Optimize cancelled.",
            ),
            (
                OptimizeRunOutcome::Panicked {
                    message: "x".into(),
                },
                "Optimize stopped unexpectedly: x.",
            ),
            (
                OptimizeRunOutcome::Refused {
                    message: "y".into(),
                },
                "Optimize cannot start: y",
            ),
            (
                OptimizeRunOutcome::Failed {
                    error: DesignSolveError::Solve(SolveError::TooManyPlanes {
                        planes: 999,
                        max: 400,
                    }),
                },
                "Optimize failed: ",
            ),
        ];
        for (outcome, status) in outcomes {
            model.set_optimize_stale(true);
            let landed = landed(&window);
            handle_optimize_outcome(&window.ui, outcome, Delivery::Current, &landed);
            assert!(!model.get_optimize_stale(), "{status}");
            assert!(!model.get_optimize_can_apply(), "{status}");
            assert!(model.get_optimize_status().starts_with(status), "{status}");
        }
    });
}

#[test]
fn a_candidate_that_cannot_be_built_ends_the_preview_with_its_reason() {
    let (mut session, accepted, candidate) = fixture();
    let certified = outcome_of(&candidate);
    let mut uncertified = certified.clone();
    uncertified.provenance = None;
    let basis = ResultBasis::of(&session);
    let now = session.current_design_id();
    let step = |enabled, pending| preview_step(enabled, pending, &now, &session.design);

    let PreviewStep::Show(shown) = step(true, Some((certified.clone(), basis.clone()))) else {
        panic!("a certified candidate is shown");
    };
    assert_eq!(shown.tiers, accepted.tiers);
    let refused = step(true, Some((uncertified, basis.clone())));
    assert!(matches!(refused, PreviewStep::End(Some(reason)) if !reason.is_empty()));
    let off = step(false, Some((certified.clone(), basis.clone())));
    assert!(matches!(off, PreviewStep::End(None)));
    assert!(matches!(step(true, None), PreviewStep::End(None)));

    session.apply(girdle_edit()).expect("the edit applies");
    let moved = preview_step(
        true,
        Some((certified, basis)),
        &session.current_design_id(),
        &session.design,
    );
    assert!(matches!(moved, PreviewStep::End(None)));
}

/// A window whose pending candidate cannot be built, with the Preview handler set up, and the
/// reason the refusal gives.
fn refused_preview() -> (TestWindow, String) {
    let (window, candidate) = fixture_window();
    let mut outcome = outcome_of(&candidate);
    outcome.provenance = None;
    put_pending(&window, outcome);
    setup_optimize_preview_callback(&window.ui, &window.state);
    let reason = {
        let st = window.state.borrow();
        let pending = st
            .pending_optimize
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match preview_step(true, pending, &st.current_design_id(), &st.design) {
            PreviewStep::End(Some(reason)) => reason,
            _ => panic!("the candidate is refused"),
        }
    };
    (window, reason)
}

#[test]
fn a_refused_preview_is_told_and_ended() {
    on_ui_thread(|| {
        let (window, reason) = refused_preview();
        let model = window.ui.global::<EditorModel>();
        let told = (reason, "error".to_owned());
        model.invoke_optimize_preview_toggled(true);
        assert_eq!(window.message(), told);
        assert!(stone_preview::current(&window.ui).is_none());
        model.invoke_optimize_preview_toggled(false);
        assert_eq!(window.message(), told, "switching off says nothing new");

        let (window, reason) = refused_preview();
        let model = window.ui.global::<EditorModel>();
        let held = window.state.borrow_mut();
        model.invoke_optimize_preview_toggled(true);
        drop(held);
        assert_eq!(window.message().0, "", "the held state is not read");
        pump(50);
        assert_eq!(window.message(), (reason, "error".to_owned()));
    });
}

/// The window of the three Apply tests, with the handler set up.
fn apply_window() -> (TestWindow, OptimizeCandidate) {
    let (window, candidate) = fixture_window();
    setup_optimize_apply_callback(
        &window.ui,
        &window.state,
        &window.render_ctx,
    );
    (window, candidate)
}

#[test]
fn a_failed_apply_changes_neither_the_design_nor_the_result() {
    on_ui_thread(|| {
        let (window, candidate) = apply_window();
        let run = stored(&window.state.borrow().session, vec![candidate.clone()]);
        with_panel(|panel| panel.run = Some(run));
        let mut outcome = outcome_of(&candidate);
        outcome.provenance = None;
        put_pending(&window, outcome);
        push_result_state(&window.ui, &window.state.borrow());
        let model = window.ui.global::<EditorModel>();
        let before = window.state.borrow().current_design_id();

        model.invoke_optimize_apply();
        let first = window.message();
        assert_eq!(first.1, "error");
        model.invoke_optimize_apply();
        assert_eq!(window.message(), first);
        assert_eq!(window.state.borrow().current_design_id(), before);
        assert!(has_pending(&window));
        assert!(model.get_optimize_can_apply());
    });
}

#[test]
fn an_apply_for_an_older_design_says_how_to_get_it_back() {
    on_ui_thread(|| {
        let (window, candidate) = apply_window();
        put_pending(&window, outcome_of(&candidate));
        window
            .state
            .borrow_mut()
            .apply(girdle_edit())
            .expect("the edit applies");
        let model = window.ui.global::<EditorModel>();

        model.invoke_optimize_apply();
        assert_eq!(
            window.message(),
            (
                "This result was made for the design before your last change, so it was not \
                 applied. Undo the change, or run Optimize again."
                    .to_owned(),
                "warning".to_owned()
            )
        );
        assert!(!model.get_optimize_can_apply());
        {
            let mut st = window.state.borrow_mut();
            st.undo().expect("the edit undoes");
            assert!(!st.history().can_undo(), "the design had only the edit");
        }
        push_result_state(&window.ui, &window.state.borrow());
        assert!(model.get_optimize_can_apply());
        assert!(has_pending(&window));
    });
}

#[test]
fn nothing_pending_is_no_apply() {
    on_ui_thread(|| {
        let (window, _) = apply_window();
        window.ui.global::<EditorModel>().invoke_optimize_apply();
        assert_eq!(window.message().0, "");
        assert!(!window.state.borrow().history().can_undo());
    });
}

/// The result of a search that found `candidates` against a start of score 20.
fn search_result(
    window: &TestWindow,
    candidate: &OptimizeCandidate,
    candidates: Vec<OptimizeCandidate>,
) -> OptimizeResult {
    let run = stored(&window.state.borrow().session, vec![candidate.clone()]);
    let mut result = run.result;
    result.outcome.before_score = 20.0;
    result.candidates = candidates;
    result
}

/// A landed search is told by how it ended: only a gain is a success and only a tie is a
/// problem, a cancelled run opens the Optimize tab, and an edited design says to run again.
#[test]
fn a_landed_search_is_told_by_its_ending() {
    on_ui_thread(|| {
        let (window, candidate) = fixture_window();
        auto_solve::stash_editor_state(&window.state);
        let model = window.ui.global::<EditorModel>();
        let mut landed = landed(&window);
        // A material the catalog lacks, so that the pattern measurement traces nothing.
        Arc::make_mut(&mut landed.start.design).material.name =
            Some("Not in the Catalog".to_owned());
        let land = |outcome, delivery| {
            handle_optimize_outcome(&window.ui, outcome, delivery, &landed);
            (window.message(), model.get_optimize_status_is_problem())
        };
        let found = || search_result(&window, &candidate, vec![candidate.clone()]);

        let (gain, problem) = land(
            OptimizeRunOutcome::Completed { run: finished(found()) },
            Delivery::Current,
        );
        assert_eq!(gain.1, "success");
        assert!(
            gain.0.starts_with("Optimize finished. Found 1 candidate"),
            "{}",
            gain.0
        );
        assert!(!problem);

        let mut tie = found();
        let best = &mut tie.candidates[0];
        assert!(best.changes.iter().any(|change| change.from_deg.to_bits() != change.to_deg.to_bits()));
        best.score = 20.0;
        tie.outcome.after_score = best.score;
        assert_eq!(best.score.to_bits(), tie.outcome.before_score.to_bits());
        let summary = optimize_run_status(&tie, &landed.start.design, Some(landed.elapsed_secs));
        let warning = format!("The best candidate scores no better than the starting stone, so applying it is not recommended. {summary}");
        let (tie, problem) = land(
            OptimizeRunOutcome::Completed { run: finished(tie) },
            Delivery::Current,
        );
        let optimize = window.ui.global::<OptimizeModel>();
        assert_eq!(optimize.get_run_state(), OptimizeRunState::NoGain);
        assert!(optimize.get_has_results());
        assert_eq!(model.get_optimize_status(), warning.as_str());
        assert_eq!(tie, (warning, "info".to_owned()));
        assert!(problem);

        let empty = search_result(&window, &candidate, Vec::new());
        let (empty, problem) = land(
            OptimizeRunOutcome::Completed { run: finished(empty) },
            Delivery::Current,
        );
        assert_eq!(empty.1, "info");
        assert!(!problem);
        assert_eq!(optimize.get_run_state(), OptimizeRunState::Nothing);
        assert!(optimize.get_has_results());
        assert_eq!(optimize.get_selected_candidate(), -1);
        assert_eq!(optimize.get_candidate_rows().row_count(), 0);
        assert_eq!(optimize.get_baseline_row().rank, "Start");
        assert!(!model.get_optimize_can_apply());

        model.set_inspector_collapsed(true);
        model.set_inspector_tab(0);
        let mut cancelled = found();
        cancelled.outcome.cancelled = true;
        let (cancelled, problem) = land(
            OptimizeRunOutcome::Cancelled { run: finished(cancelled) },
            Delivery::Current,
        );
        assert_eq!(cancelled.1, "info");
        assert!(
            cancelled.0.starts_with("Optimize was stopped"),
            "{}",
            cancelled.0
        );
        assert!(!problem);
        assert_eq!(model.get_inspector_tab(), InspectorTab::Optimize.index());

        let (stale, problem) = land(
            OptimizeRunOutcome::Completed { run: finished(found()) },
            Delivery::EditedSince,
        );
        assert_eq!(stale.1, "info");
        assert!(
            stale
                .0
                .ends_with("Run Optimize again on the current design."),
            "{}",
            stale.0
        );
        assert!(!problem);
        with_panel(|panel| panel.run = None);
    });
}

#[test]
fn the_applied_candidate_is_named_and_the_problem_is_over() {
    on_ui_thread(|| {
        let (window, _) = fixture_window();
        let model = window.ui.global::<EditorModel>();
        model.set_optimize_status("The best candidate scores no better".into());
        model.set_optimize_status_is_problem(true);
        tell_applied(&window.ui, Some((2, 2)), 2);
        assert_eq!(
            model.get_optimize_status(),
            "Applied: candidate 2 of 2, 2 tiers changed."
        );
        assert!(!model.get_optimize_status_is_problem());
        assert_eq!(
            window.message(),
            (
                "Applied 2 tier changes from Optimize.".to_owned(),
                "success".to_owned()
            )
        );
    });
}

#[test]
fn a_failure_is_told_in_the_errors_own_words() {
    let anchor = DesignSolveError::MissingAnchor(MissingAnchor {
        blocks: vec![Block::Crown],
    });
    assert_eq!(
        failed_text(&anchor),
        "Optimize failed: Crown has no anchor: set one of its tiers to Center Point, or give \
         one a depth or a girdle thickness."
    );
    let other = DesignSolveError::Solve(SolveError::TooManyPlanes {
        planes: 999,
        max: 400,
    });
    let words = other.to_string();
    assert_eq!(
        failed_text(&other),
        format!("Optimize failed: {}.", words.trim_end_matches('.'))
    );
}

#[test]
fn every_cancel_of_optimize_is_answered_at_once_and_once() {
    on_ui_thread(|| {
        let (window, _) = fixture_window();
        setup_optimize_cancel_callback(&window.ui, &window.state);
        let model = window.ui.global::<EditorModel>();
        model.set_optimize_status("Idle".into());
        model.invoke_optimize_cancel();
        assert_eq!(model.get_optimize_status(), "Idle");
        assert!(!model.get_optimize_cancelling());
        assert!(OPTIMIZE_RUN.with(RunSlot::run).is_none());

        let run = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(4)));
        model.set_optimize_status("Trying angles".into());
        model.set_optimize_status_is_problem(true);
        model.invoke_optimize_cancel();
        assert_eq!(
            model.get_optimize_status(),
            "Cancelling. Optimize finishes the try it is in."
        );
        assert!(model.get_optimize_cancelling());
        assert!(!model.get_optimize_status_is_problem());
        assert_eq!(OPTIMIZE_RUN.with(RunSlot::run), Some(run));

        model.set_optimize_status("Trying more".into());
        model.invoke_optimize_cancel();
        assert_eq!(model.get_optimize_status(), "Trying more");
        OPTIMIZE_RUN.with_mut(RunSlot::take);
    });
}

#[test]
fn the_latch_goes_with_the_run() {
    on_ui_thread(|| {
        let (window, _) = fixture_window();
        auto_solve::stash_editor_state(&window.state);
        let model = window.ui.global::<EditorModel>();

        model.set_optimize_cancelling(true);
        mark_run_started(&window.ui, &window.state.borrow(), None);
        assert!(!model.get_optimize_cancelling(), "a new run");

        model.set_optimize_cancelling(true);
        let landed = landed(&window);
        handle_optimize_outcome(
            &window.ui,
            OptimizeRunOutcome::CancelledBeforeResult,
            Delivery::Current,
            &landed,
        );
        assert!(!model.get_optimize_cancelling(), "the landing");

        model.set_optimize_cancelling(true);
        clear_analysis_results(&window.ui);
        assert!(!model.get_optimize_cancelling(), "a new design");
    });
}
