//! Tests of the solve wiring that need the app's window, and the helpers they share with
//! [`super::landing`].

mod lifecycle;

use super::super::{
    carry_over,
    dispatch::{
        SolveKey, SolveRequest, banner_timer, cancel_solve, dispatch_background_solve,
    },
    replan::{stash_current_design, take_matching_design},
    run::{self, Running, retire_solve, solves_the_masts_of},
    runtime::{
        RUNTIME, activity, editor_state, init, next_seq, note_late_findings, panel_is_whole,
        preview_state, render_ctx, solid_last_solved, stash_editor_state,
    },
    scheduling::{
        LiveDesign, frame_pending, last_solve, on_edit, record_solve_duration,
        reset_for_new_design,
    },
};
use crate::{
    ActivityModel, EditorModel, MainWindow, SolverState,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            activity::ActivityRegistry,
            callbacks::test_window::{TestWindow, round_brilliant},
            setup::setup_solve_cancel_callback,
            apply_late_findings,
            view::{
                PanelLook, SolvedPanel, ToolCheck, push_solved_panel,
                refresh_editor_panel_finish_only, refresh_editor_panel_stale,
            },
        },
        long_jobs::{self, JobSpec},
        solid_preview::preview_state::LastSolved,
    },
};
use pleochroma_cut_core::{Design, Edit};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::{
    long_jobs::LongJob,
    solve_policy::{SOLVE_CANCELLED_TEXT, solving_label},
};
use slint::{ComponentHandle as _, Model as _};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, atomic::AtomicU64},
    time::Duration,
};

/// The app's window with the solve handles set and `design` open.
pub(in crate::gui::editor) fn wired(design: Design) -> TestWindow {
    let w = TestWindow::on(design);
    init(
        &w.preview_state,
        &w.solid_last_solved,
        &w.render_ctx,
        &ActivityRegistry::new(&w.ui),
    );
    stash_editor_state(&w.state);
    w
}

/// A background solve of `generation` that "runs": what the dispatch sets, without a worker.
pub(super) fn pretend_solving(w: &TestWindow, generation: u64) -> u64 {
    let seq = next_seq();
    let ui = w.ui.as_weak();
    let spec = JobSpec::with_chip(
        LongJob::Solve,
        solving_label(8),
        Box::new(move || {
            if let Some(ui) = ui.upgrade() {
                run::cancel_this_solve(&ui, seq);
            }
        }),
    );
    let ticket = long_jobs::enter(&w.ui, spec);
    let banner = banner_timer(&w.ui, seq, 8);
    RUNTIME.with_mut(|rt| {
        rt.ticket = Some(ticket);
        rt.running = Some(Running {
            seq,
            started_generation: generation,
            _banner: banner,
        });
        rt.of_design.debounce = Some(slint::Timer::default());
    });
    w.ui.global::<EditorModel>().set_solve_state(SolverState::Solving);
    w.ui.global::<EditorModel>().set_status_text("kept".into());
    seq
}

/// What a dispatch hands the worker for `design`, with no window to post to.
pub(super) fn request(design: Design) -> SolveRequest {
    SolveRequest {
        key: SolveKey {
            seq: 1,
            started_generation: 0,
        },
        design: Arc::new(design),
        asked_for: false,
        look: PanelLook {
            custom: Arc::new(Vec::new()),
            custom_sg: Arc::new(Vec::new()),
        },
        known_masts: None,
        ui: slint::Weak::default(),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        generation: Arc::new(AtomicU64::new(0)),
        measure_frame: false,
        vary_anchored: false,
    }
}

/// The number of chips on the status strip.
pub(super) fn chips(ui: &MainWindow) -> usize {
    ui.global::<ActivityModel>().get_activities().row_count()
}

/// Whether a background solve stands in the wiring.
pub(super) fn is_running() -> bool {
    RUNTIME.with(|rt| rt.running.is_some())
}

/// Nothing runs, and the strip reads as after a Cancel.
fn assert_cancelled(w: &TestWindow) {
    let model = w.ui.global::<EditorModel>();
    assert!(!model.get_solve_running());
    assert_eq!(model.get_solve_state(), SolverState::Stale);
    assert!(model.get_status_is_problem());
    assert_eq!(model.get_status_text(), SOLVE_CANCELLED_TEXT);
}

#[test]
fn init_takes_every_shared_handle() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let w = TestWindow::on(round_brilliant());
        assert!(render_ctx().is_none());

        init(
            &w.preview_state,
            &w.solid_last_solved,
            &w.render_ctx,
            &ActivityRegistry::new(&w.ui),
        );

        let held = render_ctx().expect("init stores the context");
        assert!(Arc::ptr_eq(&held, &w.render_ctx));
        assert!(preview_state().is_some());
        assert!(solid_last_solved().is_some());
        assert!(activity().is_some());
        assert!(editor_state().is_none());
        stash_editor_state(&w.state);
        assert!(editor_state().is_some());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_button_and_the_chip_cancel_a_solve_the_same_way() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        setup_solve_cancel_callback(&w.ui);
        pretend_solving(&w, 1);
        w.ui.global::<EditorModel>().invoke_solve_cancel();
        assert_cancelled(&w);

        let w = wired(round_brilliant());
        pretend_solving(&w, 1);
        cancel_solve(&w.ui);
        assert_cancelled(&w);
    });
}

/// Cancel drops the armed debounce and ends the chip in the same turn. No other design has
/// replaced this one, so it keeps what was measured and stashed.
#[test]
fn a_cancel_drops_the_debounce_and_ends_the_chip_in_the_same_turn() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        record_solve_duration(Duration::from_millis(250));
        stash_current_design(3, Arc::new(round_brilliant()));
        pretend_solving(&w, 1);
        cancel_solve(&w.ui);
        RUNTIME.with(|rt| assert!(rt.of_design.debounce.is_none()));
        assert_eq!(chips(&w.ui), 0);
        assert_eq!(last_solve(), Some(Duration::from_millis(250)));
        assert!(take_matching_design(3).is_some());
    });
}

#[test]
fn the_banner_ticks_only_for_the_running_solve() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let seq = pretend_solving(&w, 1);
        // Only the timer under test may write.
        RUNTIME.with_mut(|rt| {
            if let Some(running) = rt.running.as_mut() {
                *running = Running {
                    _banner: slint::Timer::default(),
                    ..*running
                };
            }
        });
        let model = w.ui.global::<EditorModel>();
        model.set_status_text("start".into());
        let timer = banner_timer(&w.ui, seq, 12);
        pump(249);
        assert_eq!(model.get_status_text(), "start", "not due yet");
        pump(1);
        let text = model.get_status_text().to_string();
        assert!(text.starts_with("Solving... (12 tiers) -- "), "{text}");
        assert!(text.ends_with("s elapsed"), "{text}");

        model.set_status_text("result".into());
        drop(timer);
        pump(1000);
        assert_eq!(model.get_status_text(), "result", "a dropped timer");

        let timer = banner_timer(&w.ui, seq, 12);
        RUNTIME.with_mut(|rt| {
            if let Some(running) = rt.running.as_mut() {
                running.seq = seq + 1;
            }
        });
        model.set_status_text("other".into());
        pump(250);
        assert_eq!(model.get_status_text(), "other", "another solve is current");
        drop(timer);
        retire_solve(&w.ui);
    });
}

#[test]
fn ending_a_solve_drops_its_banner() {
    on_ui_thread(|| {
        let ways: [fn(&MainWindow); 4] = [
            cancel_solve,
            |ui| {
                retire_solve(ui);
            },
            |ui| {
                run::end(ui);
            },
            |ui| reset_for_new_design(ui, 0),
        ];
        for way in ways {
            let w = wired(round_brilliant());
            pretend_solving(&w, 0);
            way(&w.ui);
            assert!(!is_running());
            let model = w.ui.global::<EditorModel>();
            model.set_status_text("kept".into());
            pump(1000);
            assert_eq!(model.get_status_text(), "kept");
        }
    });
}

#[test]
fn retiring_a_solve_ends_its_chip_its_banner_and_its_debounce() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let model = w.ui.global::<EditorModel>();
        pretend_solving(&w, 1);
        assert!(retire_solve(&w.ui));
        RUNTIME.with(|rt| {
            assert!(rt.running.is_none() && rt.ticket.is_none());
            assert!(rt.of_design.debounce.is_none());
        });
        assert!(!model.get_solve_running());
        assert_eq!(model.get_busy_action(), "");
        assert_eq!(chips(&w.ui), 0);
        assert_eq!(model.get_status_text(), "kept", "no status is written");
        assert_eq!(model.get_solve_state(), SolverState::Solving);

        assert!(!retire_solve(&w.ui));
        RUNTIME.with_mut(|rt| rt.of_design.debounce = Some(slint::Timer::default()));
        assert!(!retire_solve(&w.ui));
        RUNTIME.with(|rt| assert!(rt.of_design.debounce.is_none()));

        pretend_solving(&w, 1);
        assert!(run::end(&w.ui));
        RUNTIME.with(|rt| assert!(rt.of_design.debounce.is_some(), "`end` leaves it"));
        retire_solve(&w.ui);
    });
}

#[test]
fn only_a_solve_of_another_generation_is_obsolete() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        assert!(!run::retire_obsolete(&w.ui, 5), "none runs");
        pretend_solving(&w, 5);
        assert!(!run::retire_obsolete(&w.ui, 5));
        retire_solve(&w.ui);
        pretend_solving(&w, 4);
        assert!(run::retire_obsolete(&w.ui, 5));
        assert_eq!(chips(&w.ui), 0);
        assert!(!w.ui.global::<EditorModel>().get_solve_running());

        // With Auto-Solve off, `on_edit` still retires the solve an edit left behind.
        for edited in [true, false] {
            let w = wired(round_brilliant());
            let generation = w.state.borrow().current_generation();
            pretend_solving(&w, generation);
            if edited {
                w.state
                    .borrow_mut()
                    .apply(Edit::SetGirdleDiameterMm {
                        girdle_diameter_mm: Some(6.0),
                    })
                    .expect("the width applies");
            }
            on_edit(&w.ui, &w.render_ctx, &w.state.borrow());
            assert_eq!(is_running(), !edited, "edited: {edited}");
            retire_solve(&w.ui);
        }
    });
}

/// A frosted girdle with the refresh of a change of the look.
fn frost(w: &TestWindow) {
    let mut effects = w.state.borrow().design.render_effects;
    effects.girdle_frosted = true;
    w.state
        .borrow_mut()
        .apply(Edit::SetRenderEffects { effects })
        .expect("the effects apply");
}

fn refresh_look(w: &TestWindow) {
    refresh_editor_panel_finish_only(&w.ui, &w.render_ctx, &mut w.state.borrow_mut());
}

/// The solve dispatched at `started` still runs, and the strip reads as before.
fn assert_still_solving(w: &TestWindow, started: u64, step: &str) {
    let model = w.ui.global::<EditorModel>();
    let now = w.state.borrow().current_generation();
    let running = RUNTIME.with(|rt| rt.running.as_ref().map(|run| run.started_generation));
    assert_eq!(running, Some(started), "{step}");
    assert_eq!(chips(&w.ui), 1, "{step}");
    assert_eq!(model.get_solve_state(), SolverState::Solving, "{step}");
    assert_eq!(model.get_status_text(), "kept", "{step}");
    assert_eq!(
        model.get_tier_form_revision().to_string(),
        now.to_string(),
        "{step}"
    );
    assert!(solves_the_masts_of(now), "{step}");
}

#[test]
fn a_look_that_changes_leaves_the_running_solve_alone() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let g = w.state.borrow().current_generation();
        pretend_solving(&w, g);

        frost(&w);
        refresh_look(&w);
        assert_still_solving(&w, g, "the frosting");
        w.state
            .borrow_mut()
            .apply(Edit::SetTierNote {
                index: 0,
                note: Some("n".to_owned()),
            })
            .expect("the note applies");
        refresh_look(&w);
        assert_still_solving(&w, g, "the note");
        assert!(w.state.borrow_mut().undo().expect("undoes").is_some());
        refresh_look(&w);
        assert_still_solving(&w, g, "Undo");
        assert!(w.state.borrow_mut().jump_to(0).is_ok());
        refresh_look(&w);
        assert_still_solving(&w, g, "the jump");

        w.state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the width applies");
        refresh_editor_panel_stale(&w.ui, &w.render_ctx, &w.state.borrow(), &BTreeSet::new());
        assert!(!is_running());
        assert_eq!(chips(&w.ui), 0);
        assert_eq!(w.ui.global::<EditorModel>().get_solve_state(), SolverState::Stale);
        assert!(!solves_the_masts_of(w.state.borrow().current_generation()));
    });
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        frost(&w);
        assert!(!solves_the_masts_of(w.state.borrow().current_generation()));
        refresh_look(&w);
        let model = w.ui.global::<EditorModel>();
        assert_eq!(model.get_solve_state(), SolverState::Stale);
        assert_eq!(
            model.get_status_text(),
            "Not solved -- click Solve to compute masts and validate this design."
        );
    });
}

#[test]
fn a_panel_on_screen_is_not_asked_for_again() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let g = w.state.borrow().current_generation();
        let design = w.state.borrow().design.clone();
        let solved = design.solve().expect("it solves");
        *w.solid_last_solved.lock().expect("locks") = Some(LastSolved::for_design(
            g,
            solved.clone(),
            Arc::new(design.clone()),
        ));
        let look = PanelLook::of(&RenderContext::lock(&w.render_ctx));
        let panel = |design: &Design, findings: bool| {
            let mut panel = SolvedPanel::of(design, &solved, &look, ToolCheck::Now, &|| false)
                .expect("nothing stops it");
            if !findings {
                panel.findings = None;
            }
            panel
        };
        let push = |design: &Design, findings, generation| {
            push_solved_panel(&w.ui, design, &solved, panel(design, findings), generation);
        };
        let late = |design: &Design, generation| {
            let _ =
                apply_late_findings(&w.ui, &w.render_ctx, generation, design, &solved, &[]);
        };

        assert!(!panel_is_whole(g, &look), "fresh");
        push(&design, true, g);
        assert!(panel_is_whole(g, &look), "shown");
        let other = PanelLook {
            custom: Arc::new(Vec::new()),
            custom_sg: Arc::clone(&look.custom_sg),
        };
        assert!(!panel_is_whole(g, &other), "another list");
        assert!(!panel_is_whole(g + 1, &look), "another design");
        refresh_editor_panel_stale(&w.ui, &w.render_ctx, &w.state.borrow(), &BTreeSet::new());
        assert!(!panel_is_whole(g, &look), "the rows show no solve");
        push(&design, false, g);
        assert!(!panel_is_whole(g, &look), "without findings");
        late(&design, g);
        assert!(panel_is_whole(g, &look), "the findings came");

        frost(&w);
        refresh_look(&w);
        assert!(panel_is_whole(g + 1, &look), "a finish");

        let frosted = w.state.borrow().design.clone();
        push(&frosted, false, g + 1);
        RenderContext::lock(&w.render_ctx).custom_materials = Arc::new(Vec::new());
        late(&frosted, g + 1);
        let now = PanelLook::of(&RenderContext::lock(&w.render_ctx));
        assert!(!panel_is_whole(g + 1, &now), "made with the old list");
        assert!(panel_is_whole(g + 1, &look));

        push(&frosted, false, g + 1);
        note_late_findings(g + 5);
        assert!(!panel_is_whole(g + 1, &look), "findings of another design");
    });
}

#[test]
fn an_edit_after_a_range_choice_retires_the_solve_and_the_choice_does_not() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        carry_over(5, 6);
        pretend_solving(&w, 5);
        assert!(!run::retire_obsolete(&w.ui, 6));
        assert!(is_running());
        assert!(run::retire_obsolete(&w.ui, 7));
        assert!(!is_running());
    });
}

#[test]
fn cancel_reaches_only_the_solve_on_screen() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let model = w.ui.global::<EditorModel>();
        model.set_solve_state(SolverState::Solved);
        model.set_status_text("Closed solid".into());
        cancel_solve(&w.ui);
        assert_eq!(model.get_solve_state(), SolverState::Solved);
        assert_eq!(model.get_status_text(), "Closed solid");

        let old = pretend_solving(&w, 1);
        retire_solve(&w.ui);
        let new = pretend_solving(&w, 2);
        run::cancel_this_solve(&w.ui, old);
        assert!(run::is_current(new));
        assert_eq!(model.get_status_text(), "kept");
        run::cancel_this_solve(&w.ui, new);
        assert_eq!(chips(&w.ui), 0);
        assert_cancelled(&w);

        pretend_solving(&w, 3);
        let id = w
            .ui
            .global::<ActivityModel>()
            .get_activities()
            .row_data(0)
            .expect("the chip")
            .id;
        w.ui.global::<ActivityModel>().invoke_cancel(id);
        assert_eq!(chips(&w.ui), 0);
        assert_cancelled(&w);
    });
}

#[test]
fn a_new_design_retires_the_solve_before_it() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        pretend_solving(&w, 1);
        record_solve_duration(Duration::from_millis(77));
        reset_for_new_design(&w.ui, 9);
        assert_eq!(chips(&w.ui), 0);
        assert_eq!(last_solve(), None);
        assert!(frame_pending());

        // A finish-only edit keeps the masts, so the solve that runs would repeat them.
        crate::gui::window_local::release_all();
        let w = wired(round_brilliant());
        let generation = w.state.borrow().current_generation();
        // The findings of those masts, so the panel is built here.
        crate::gui::editor::view::remember_worker_findings(generation, &[]);
        let masts = w.state.borrow().design.solve().expect("it solves");
        *w.solid_last_solved.lock().expect("locks") =
            Some(LastSolved::without_design(generation, masts));
        pretend_solving(&w, generation);
        w.state
            .borrow_mut()
            .apply(Edit::SetTierNote {
                index: 0,
                note: Some("Polish twice".to_owned()),
            })
            .expect("the note applies");
        refresh_editor_panel_finish_only(&w.ui, &w.render_ctx, &mut w.state.borrow_mut());
        assert_eq!(chips(&w.ui), 0);
        let model = w.ui.global::<EditorModel>();
        assert!(!model.get_solve_running());
        assert_eq!(model.get_solve_state(), SolverState::Solved);
        let cached = w
            .solid_last_solved
            .lock()
            .expect("locks")
            .as_ref()
            .map(|held| held.generation);
        assert_eq!(cached, Some(w.state.borrow().current_generation()));

        // A request behind the live design starts nothing and retires nothing.
        pretend_solving(&w, 1);
        dispatch_background_solve(
            &w.ui,
            &w.render_ctx,
            LiveDesign {
                design: Arc::new(round_brilliant()),
                generation: Arc::new(AtomicU64::new(2)),
                started_generation: 1,
                asked_for: false,
            },
        );
        assert!(is_running());
        assert_eq!(chips(&w.ui), 1);
        retire_solve(&w.ui);
    });
}
