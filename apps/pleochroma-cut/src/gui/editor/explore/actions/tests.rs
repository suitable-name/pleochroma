//! Tests of what the controls of the Paths view do.

use super::{end_preview, filed_key, on_done, show_paths_view, start_run_with, store_result};
use crate::{
    EditorModel, GuideModel, MainWindow, OpticalModel, OptimizeModel, PathsAlone, PathsModel,
    SolidPreviewModel, SolverState, ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{
            explore::{
                run::{self, Finished, Outcome},
                staged::{PathsBench, path, result, stored_run},
                state::{About, PendingRun, RUN_REPLACED_TEXT, Status, with_panel},
                view::read_form,
            },
            state::EditorState,
            stone_preview::{self, PreviewRequest},
            view::setup_explore_paths_offer,
        },
        background::CancelOnDrop,
        long_jobs::{self, JobSpec},
        render::render_hold,
        window_local,
    },
    harness_support::refuse_next_thread,
};
use pleochroma::{
    observation::{ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    History,
    explore::{ExploreResult, PathId, ScoredOn, Switch},
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_editor::{
    EditorSession,
    explore_view::{
        form_from_values, measured_rate,
        text::{BUSY_TEXT, GONE_TEXT, RUN_KEPT_TEXT, STALE_TEXT},
    },
    guide::{
        InspectorTab,
        solving_events::{PATHS_FINISHED, PATHS_PREVIEWED},
    },
    long_jobs::LongJob,
    material_lookup::MaterialProblem,
    stone_preview::PreviewOwner,
};
use slint::{ComponentHandle, Model, SharedString};
use std::{sync::Arc, time::Duration};

/// Files a result with one path as a run of `pending` that took ten seconds.
fn file(bench: &PathsBench, stopped_early: bool) {
    let pending = bench.pending();
    let filed = ExploreResult {
        paths: vec![path(1, (*pending.design).clone())],
        stopped_early,
        ..result()
    };
    bench.quietly(|ui| store_result(ui, &pending, filed, GemMaterial::diamond(), 10.0));
}

#[test]
fn every_way_into_paths_opens_the_optimize_tab_once() {
    on_ui_thread(|| {
        /// The name of a way into Paths and the press that takes it.
        type Way = (&'static str, fn(&MainWindow));
        let bench = PathsBench::new();
        let editor = bench.ui.global::<EditorModel>();
        let model = bench.ui.global::<PathsModel>();
        setup_explore_paths_offer(&bench.ui);
        let ways: [Way; 3] = [
            ("the palette", crate::gui::editor::open_paths),
            ("the Optimize offer", |ui| {
                ui.global::<OptimizeModel>().invoke_explore_paths_clicked();
            }),
            ("a Check", crate::gui::editor::explore::open_paths),
        ];
        for (way, open) in ways {
            editor.set_inspector_tab(0);
            editor.set_inspector_collapsed(true);
            model.set_active(false);
            let before = editor.get_pane_pulse();
            open(&bench.ui);
            assert_eq!(
                editor.get_inspector_tab(),
                InspectorTab::Optimize.index(),
                "{way}"
            );
            assert!(!editor.get_inspector_collapsed(), "{way}");
            assert!(model.get_active(), "{way}");
            assert_eq!(editor.get_pane_pulse(), before + 1, "{way}");
        }
    });
}

#[test]
fn a_stopped_result_is_on_screen_but_not_in_the_cache() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        let model = bench.ui.global::<PathsModel>();
        let pending = bench.pending();
        let units = pending
            .config
            .budget
            .total_units_for(pending.config.tilt_rating_range_deg);
        with_panel(|panel| panel.rate = Some(5.0));

        file(&bench, true);
        assert!(model.get_has_result() && model.get_stopped_early());
        with_panel(|panel| {
            assert!(panel.cache.is_empty());
            assert_eq!(panel.rate, Some(5.0));
            panel.server.fell_back = true;
        });

        file(&bench, false);
        with_panel(|panel| {
            assert_eq!(panel.cache.len(), 1);
            assert_eq!(panel.rate, Some(5.0));
            panel.server.fell_back = false;
        });

        file(&bench, false);
        with_panel(|panel| {
            assert_eq!(panel.cache.len(), 1);
            assert_eq!(panel.rate, measured_rate(units, 10.0));
        });
    });
}

/// Counts the "a path was previewed" events since the last call.
fn previews_raised(events: &Calls<SharedString>) -> usize {
    events
        .take()
        .iter()
        .filter(|event| event.as_str() == PATHS_PREVIEWED)
        .count()
}

/// A bench with two staged paths and an open lesson that records its events.
fn lesson_bench(events: &Calls<SharedString>) -> PathsBench {
    let bench = PathsBench::new();
    bench.show(2, false);
    let guide = bench.ui.global::<GuideModel>();
    guide.set_open(true);
    guide.on_event(events.sink());
    bench
}

#[test]
fn preview_is_a_toggle_of_the_owner() {
    on_ui_thread(|| {
        let events = Calls::<SharedString>::default();
        let bench = lesson_bench(&events);
        let model = bench.ui.global::<PathsModel>();
        let holder = || stone_preview::current(&bench.ui).map(|(owner, _)| owner);
        let run = with_panel(|panel| panel.level().expect("a level").run.id);
        let card = |id| {
            Some(PreviewOwner::Path {
                run,
                path: PathId(id),
            })
        };

        model.invoke_preview(0);
        assert_eq!(holder(), card(1));
        model.invoke_preview(1);
        assert_eq!(holder(), card(2));
        model.invoke_preview(1);
        assert_eq!(holder(), None);
        model.invoke_preview(9);
        assert_eq!(holder(), None);

        let trial = Some(PreviewOwner::Trial { number: 1 });
        let design = with_panel(|panel| {
            let level = panel.level().expect("a level");
            level.run.result.paths[0].design.clone()
        });
        assert!(stone_preview::show(
            &bench.ui,
            PreviewRequest {
                owner: PreviewOwner::Trial { number: 1 },
                design,
                reveal: false,
            },
        ));
        assert_eq!(holder(), trial);
        end_preview(&bench.ui);
        assert_eq!(holder(), trial);
        bench.quietly(|_| model.invoke_dismiss(0));
        assert_eq!(holder(), trial);

        model.invoke_preview(0);
        assert_eq!(holder(), card(2));
        bench.quietly(|_| model.invoke_dismiss(0));
        assert_eq!(holder(), None);
        assert_eq!(previews_raised(&events), 3);

        let events = Calls::<SharedString>::default();
        let bench = lesson_bench(&events);
        let _ = bench.said();
        let fault = refuse_next_thread("editor-solve");
        bench.ui.global::<PathsModel>().invoke_preview(0);
        assert!(fault.reached());
        assert!(stone_preview::current(&bench.ui).is_none());
        assert_ne!(bench.said(), "");
        assert_eq!(previews_raised(&events), 0);
    });
}

/// Keeps a complete run of one path for the request the form asks for now.
fn keep_the_run_of_the_form(bench: &PathsBench) {
    let pending = bench.pending();
    let key = filed_key(&pending, &ScoredOn::ThisComputer);
    let found = ExploreResult {
        paths: vec![path(1, (*pending.design).clone())],
        ..result()
    };
    let run = stored_run(
        key,
        "Standard",
        found,
        Arc::clone(&pending.design),
        Arc::clone(&pending.gem),
        pending.specific_gravity,
        None,
    );
    with_panel(|panel| panel.keep_run(&Arc::new(run)));
}

#[test]
fn explore_again_shows_the_kept_result() {
    on_ui_thread(|| {
        let events = Calls::<SharedString>::default();
        let bench = PathsBench::new();
        let guide = bench.ui.global::<GuideModel>();
        guide.set_open(true);
        guide.on_event(events.sink());
        let model = bench.ui.global::<PathsModel>();
        keep_the_run_of_the_form(&bench);
        let _ = bench.said();
        // A layer in front of the gallery, an open page and the problem of an earlier run.
        model.set_alone(PathsAlone::Layer);
        let about = About::Design(bench.state.borrow().current_design_id());
        with_panel(|panel| {
            panel.detail_open = true;
            panel.status = Some(Status {
                text: "t".to_owned(),
                about,
            });
        });

        let fault = refuse_next_thread("paths-ticker");
        bench.quietly(|_| model.invoke_explore());
        assert_eq!(model.get_alone(), PathsAlone::No);
        assert!(with_panel(|panel| !panel.detail_open && panel.status.is_none()));
        assert!(model.get_has_result() && model.get_gallery_open());
        assert!(!model.get_running());
        assert_eq!(bench.said(), RUN_KEPT_TEXT);
        assert_eq!(events.take(), [SharedString::from(PATHS_FINISHED)]);
        assert!(!fault.reached());

        model.set_seed_text("9".into());
        bench.quietly(|_| model.invoke_explore());
        assert!(fault.reached());
        assert!(model.get_running());
        assert_eq!(events.take(), [] as [SharedString; 0]);
    });
}

#[test]
fn the_lesson_hears_of_a_fresh_result_only() {
    on_ui_thread(|| {
        let events = Calls::<SharedString>::default();
        let bench = PathsBench::new();
        let guide = bench.ui.global::<GuideModel>();
        guide.set_open(true);
        guide.on_event(events.sink());
        let model = bench.ui.global::<PathsModel>();
        let store = |pending: &PendingRun, filed: ExploreResult| {
            with_panel(|panel| {
                panel.sense = None;
                panel.run_base = Some(PathsBench::base());
            });
            bench.quietly(|ui| store_result(ui, pending, filed, GemMaterial::diamond(), 1.0));
            assert!(model.get_has_result());
        };
        let found = || ExploreResult {
            paths: vec![path(1, (*bench.pending().design).clone())],
            ..result()
        };
        let kept_look = || with_panel(|panel| panel.sense.is_some());

        let pending = bench.pending();
        store(&pending, found());
        assert_eq!(events.take(), [SharedString::from(PATHS_FINISHED)]);
        assert!(kept_look());

        let nudged = bench.state.borrow_mut().nudge_angles(&[2], 0.5);
        assert!(nudged.is_ok(), "the nudge was refused");
        store(&pending, found());
        assert_eq!(events.take(), [] as [SharedString; 0]);
        assert!(!kept_look());

        let pending = bench.pending();
        let filed = found();
        let held = bench.state.borrow_mut();
        store(&pending, filed);
        drop(held);
        assert_eq!(events.take(), [] as [SharedString; 0]);
        assert!(!kept_look());

        store(
            &pending,
            ExploreResult {
                stopped_early: true,
                ..result()
            },
        );
        assert_eq!(events.take(), [] as [SharedString; 0]);
        assert!(kept_look());
    });
}

#[test]
fn coming_back_to_paths_with_a_half_typed_field_says_nothing() {
    on_ui_thread(|| {
        const UNREADABLE: &str = "Seeds per Move must be a whole number.";
        let bench = PathsBench::new();
        let model = bench.ui.global::<PathsModel>();
        keep_the_run_of_the_form(&bench);
        let _ = bench.said();
        let came_back = || bench.quietly(show_paths_view);

        model.set_seeds_text("2x".into());
        came_back();
        assert_eq!(bench.said(), "");
        assert!(!model.get_has_result());

        model.invoke_explore();
        assert_eq!(bench.said(), UNREADABLE);
        assert!(!model.get_running() && !model.get_has_result());

        model.invoke_look_at_design();
        assert_eq!(bench.said(), UNREADABLE);
        assert!(!model.get_looking() && !model.get_has_result());

        with_panel(|panel| panel.in_flight.looking = true);
        model.set_seeds_text("".into());
        came_back();
        with_panel(|panel| panel.in_flight.looking = false);
        assert_eq!(bench.said(), "");
        assert!(!model.get_has_result());

        came_back();
        assert_eq!(bench.said(), "");
        assert!(model.get_has_result());

        with_panel(|panel| {
            if let Some(level) = panel.level_mut() {
                level.dismissed.insert(1);
            }
        });
        came_back();
        assert_eq!(bench.said(), "");
        assert!(model.get_has_result());
        assert!(with_panel(|panel| {
            panel.level().is_some_and(|level| level.dismissed.contains(&1))
        }));

        with_panel(crate::gui::editor::explore::state::PanelState::drop_result);
        model.set_seed_text("9".into());
        came_back();
        assert_eq!(bench.said(), "");
        assert!(!model.get_has_result());
    });
}

#[test]
fn a_paths_run_that_may_not_start_changes_nothing() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);
        let model = bench.ui.global::<PathsModel>();
        let _ = bench.said();

        let busy = long_jobs::enter(&bench.ui, JobSpec::plain(LongJob::Optimize));
        bench.quietly(|_| model.invoke_explore());
        assert_eq!(
            bench.said(),
            "Optimize is running. Wait for it to finish or cancel it first."
        );
        assert_eq!(model.get_cards().row_count(), 2);
        assert!(!model.get_running());
        assert_eq!(long_jobs::running(), [LongJob::Optimize]);

        busy.finish(&bench.ui);
        model.set_seed_text("9".into());
        let fault = refuse_next_thread("paths-ticker");
        bench.quietly(|_| model.invoke_explore());
        assert!(fault.reached());
        assert_eq!(long_jobs::running(), [LongJob::DesignPaths]);
        assert_eq!(
            bench
                .ui
                .global::<EditorModel>()
                .get_busy_action()
                .as_str(),
            "Design Paths"
        );
    });
}

#[test]
fn the_picture_names_the_job_that_holds_it() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        render_hold::install(&bench.render_ctx);
        let reason = || {
            bench
                .ui
                .global::<ViewportModel>()
                .get_render_hold_reason()
                .to_string()
        };
        let paths = long_jobs::enter(&bench.ui, JobSpec::plain(LongJob::DesignPaths));
        assert_eq!(reason(), "Paused while Design Paths runs");
        let optimize = long_jobs::enter(&bench.ui, JobSpec::plain(LongJob::Optimize));
        assert_eq!(reason(), "Paused while Design Paths runs");
        optimize.finish(&bench.ui);
        assert_eq!(reason(), "Paused while Design Paths runs");
        paths.finish(&bench.ui);
        assert_eq!(reason(), "");
    });
}

/// Puts a run of number 4 in flight.
fn start(bench: &PathsBench) {
    let pending = bench.pending();
    with_panel(|panel| {
        panel.epoch = 4;
        // As a real start does: the sentence about the run before goes.
        panel.status = None;
        panel.cancel = Some(CancelOnDrop::new());
        panel.pending = Some(pending);
    });
}

/// The end of a run with one path whose base observation is `base`.
fn finished(bench: &PathsBench, base: ObservationStatus) -> Outcome {
    let mut found = ExploreResult {
        paths: vec![path(1, (*bench.pending().design).clone())],
        ..result()
    };
    found.observations.base = base;
    Outcome::Finished(Box::new(Finished {
        result: found,
        material: GemMaterial::diamond(),
        elapsed: Duration::from_secs(2),
        gave_up: true,
        base: None,
    }))
}

fn busy() -> bool {
    with_panel(|panel| panel.busy())
}

fn status() -> String {
    with_panel(|panel| panel.status_text())
}

#[test]
fn the_end_of_a_run_reaches_the_panel() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        let model = bench.ui.global::<PathsModel>();
        let measured = |bench: &PathsBench| finished(bench, ObservationStatus::Measured);
        let end = |epoch, outcome| bench.quietly(|ui| on_done(ui, epoch, outcome));
        let _ = bench.said();

        start(&bench);
        end(3, measured(&bench));
        assert!(with_panel(|panel| panel.pending.is_some()) && busy());

        end(4, Outcome::PathGone);
        assert_eq!(status(), GONE_TEXT);
        assert_eq!(bench.said(), GONE_TEXT);
        assert!(!busy());
        end(4, Outcome::PathGone);
        assert_eq!((status(), bench.said()), (GONE_TEXT.to_owned(), String::new()));

        start(&bench);
        let outcome = measured(&bench);
        let design = bench.state.borrow().session.design.clone();
        bench
            .state
            .borrow_mut()
            .replace_wholesale(EditorState::fresh_from_session(
                EditorSession::with_history(design, History::new()),
            ));
        end(4, outcome);
        assert_eq!(status(), RUN_REPLACED_TEXT);
        assert_eq!(model.get_cards().row_count(), 0);
        assert!(!busy());

        start(&bench);
        end(4, measured(&bench));
        assert!(model.get_has_result());
        assert_eq!(status(), "");
        assert!(with_panel(|panel| panel.server.fell_back));
        assert!(!busy());

        let _ = bench.said();
        start(&bench);
        let stopped = ObservationStatus::Cancelled(ObservationReason::CallerStopped);
        end(4, finished(&bench, stopped));
        assert!(!busy());
        assert_eq!((status(), bench.said()), (String::new(), String::new()));
    });
}

#[test]
fn a_refused_run_and_a_refused_page_say_why() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        start(&bench);
        let refused = run::refused(&std::io::Error::other("none left"));
        bench.quietly(|ui| on_done(ui, 4, refused));
        assert_eq!(
            status(),
            "Design Paths could not start: the worker thread could not be created (none left)."
        );
    });
}

/// Fails unless the press said `said` and changed nothing.
fn expect_refused(bench: &PathsBench, said: &str) {
    let model = bench.ui.global::<PathsModel>();
    assert_eq!(bench.said(), said);
    assert!(model.get_keep_meet_points(), "{said}");
    assert!(!model.get_running(), "{said}");
    assert_eq!(model.get_cards().row_count(), 1, "{said}");
}

#[test]
fn a_refused_run_leaves_the_options_alone() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(1, false);
        let model = bench.ui.global::<PathsModel>();
        model.set_keep_meet_points(true);
        let press = || bench.quietly(|_| model.invoke_explore_again_without_meet_points());
        let _ = bench.said();

        let held = long_jobs::enter(&bench.ui, JobSpec::plain(LongJob::Optimize));
        press();
        expect_refused(
            &bench,
            "Optimize is running. Wait for it to finish or cancel it first.",
        );
        held.finish(&bench.ui);

        model.set_seeds_text("x".into());
        press();
        expect_refused(&bench, "Seeds per Move must be a whole number.");
        model.set_seeds_text("".into());

        let held = bench.state.borrow_mut();
        press();
        drop(held);
        expect_refused(&bench, BUSY_TEXT);

        let unknown = "No Such Gem".to_owned();
        bench.state.borrow_mut().session.design.material.name = Some(unknown.clone());
        press();
        expect_refused(&bench, &MaterialProblem::NotInCatalog(unknown).sentence());
        bench.state.borrow_mut().session.design.material.name = Some("Diamond".to_owned());

        let held = long_jobs::enter(&bench.ui, JobSpec::plain(LongJob::DesignPaths));
        press();
        expect_refused(
            &bench,
            "Design Paths is running. Wait for it to finish or cancel it first.",
        );
        held.finish(&bench.ui);

        let run = with_panel(|panel| Arc::clone(&panel.level().expect("a level").run));
        let form = form_from_values(&read_form(&model)).expect("the form reads");
        let nudged = bench.state.borrow_mut().nudge_angles(&[2], 0.5);
        assert!(nudged.is_ok(), "the nudge was refused");
        let began = bench.quietly(|ui| start_run_with(ui, &form, Some((run, 0))));
        assert!(!began);
        expect_refused(&bench, STALE_TEXT);
    });
}

#[test]
fn a_run_that_begins_switches_the_option_off() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        let model = bench.ui.global::<PathsModel>();
        model.set_keep_meet_points(true);
        let fault = refuse_next_thread("paths-ticker");
        bench.quietly(|_| model.invoke_explore_again_without_meet_points());
        assert!(fault.reached());
        assert!(!model.get_keep_meet_points());
        assert!(!with_panel(|panel| {
            let pending = panel.pending.as_ref().expect("a run was asked");
            pending.options.switches.is_on(Switch::KeepMeetPoints)
        }));
        // The refusal is posted, which a unit test cannot take: end the run here.
        let epoch = with_panel(|panel| panel.epoch);
        let refused = run::refused(&std::io::Error::other("none left"));
        bench.quietly(|ui| on_done(ui, epoch, refused));
        window_local::release_all();

        let bench = PathsBench::new();
        let model = bench.ui.global::<PathsModel>();
        model.set_keep_meet_points(false);
        keep_the_run_of_the_form(&bench);
        model.set_keep_meet_points(true);
        let fault = refuse_next_thread("paths-ticker");
        bench.quietly(|_| model.invoke_explore_again_without_meet_points());
        assert!(!fault.reached());
        let _ = fault.withdraw();
        assert!(model.get_has_result());
        assert!(!model.get_keep_meet_points());
    });
}

/// The switches of Optical Diagnostics the link turns on.
fn flags(bench: &PathsBench) -> (bool, bool) {
    let optical = bench.ui.global::<OpticalModel>();
    (optical.get_enabled(), optical.get_panel_open())
}

/// Turns Optical Diagnostics off again and sets the view mode.
fn start_from(bench: &PathsBench, view_mode: i32) {
    bench
        .ui
        .global::<SolidPreviewModel>()
        .set_view_mode(view_mode);
    let optical = bench.ui.global::<OpticalModel>();
    optical.set_enabled(false);
    optical.set_panel_open(false);
}

#[test]
fn the_link_opens_the_view_that_draws_its_layer() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        let model = bench.ui.global::<PathsModel>();
        let solid = bench.ui.global::<SolidPreviewModel>();
        let looks = Calls::<i32>::default();
        bench
            .ui
            .global::<OpticalModel>()
            .on_show_layer(looks.sink());

        for view_mode in [0, 3, 4, 1] {
            start_from(&bench, view_mode);
            model.invoke_show_in_live_render(1);
            assert_eq!(solid.get_view_mode(), 1, "from {view_mode}");
            assert!(solid.get_path_selected());
            assert_eq!(flags(&bench), (true, true));
            assert_eq!(looks.take(), [1]);
        }

        for unknown in [0, 3] {
            start_from(&bench, 0);
            model.invoke_show_in_live_render(unknown);
            assert_eq!(solid.get_view_mode(), 0, "layer {unknown}");
            assert_eq!(flags(&bench), (false, false));
            assert_eq!(looks.take(), [] as [i32; 0]);
        }

        start_from(&bench, 0);
        RenderContext::lock(&bench.render_ctx).planes_owner =
            PlanesOwner::Catalogue { entry_id: 5 };
        let held = bench.state.borrow_mut();
        model.invoke_show_in_live_render(1);
        drop(held);
        assert_eq!(bench.said(), BUSY_TEXT);
        assert_eq!(solid.get_view_mode(), 0);
        assert_eq!(flags(&bench), (false, false));
        assert_eq!(looks.take(), [] as [i32; 0]);
        assert_eq!(
            RenderContext::lock(&bench.render_ctx).planes_owner,
            PlanesOwner::Catalogue { entry_id: 5 }
        );

        start_from(&bench, 0);
        let editor = bench.ui.global::<EditorModel>();
        assert_ne!(editor.get_solve_state(), SolverState::Solving);
        model.invoke_show_in_live_render(1);
        assert_eq!(solid.get_view_mode(), 1);
        assert_eq!(looks.take(), [1]);
        // The open design takes the picture back with the solve this asks for. A unit test has
        // no event loop to land it, so the request is what shows.
        assert_eq!(editor.get_solve_state(), SolverState::Solving);
    });
}
