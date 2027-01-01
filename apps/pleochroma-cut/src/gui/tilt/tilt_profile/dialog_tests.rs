//! What the dialog shows for each request and for each end of a sweep.

use super::{
    AxesStep, SweepState, WithStone, ask_for_curves,
    bench::{GUARD, axes, key_of, land, landing, launches, measurable, recording},
    continue_request, current_measurements, handle_request_tilt_profile_axes,
    request_axes_for_stone, wire_close, wire_requests,
};
use crate::{
    MainWindow, TiltModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{editor::Withheld, tilt::tilt_hover_preview::showing_for_test},
    harness_support::refuse_next_thread,
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{ComponentHandle, Model, SharedString};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

/// What one request leaves on screen.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    launched: i32,
    loading: bool,
    stale: bool,
    head_shadow_rows: usize,
}

const fn seen(launched: i32, loading: bool, stale: bool, head_shadow_rows: usize) -> Seen {
    Seen {
        launched,
        loading,
        stale,
        head_shadow_rows,
    }
}

#[test]
fn the_dialog_follows_the_ledger() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (state, _jobs) = recording();
        let launched = launches(&ui);
        let diamond = measurable("Diamond");
        let ruby = measurable("Ruby");
        let before = Cell::new(0);
        let look = || {
            let model = ui.global::<TiltModel>();
            let grown = launched.get() - before.get();
            before.set(launched.get());
            seen(
                grown,
                model.get_extra_axes_loading(),
                model.get_curves_stale(),
                model.get_extra_curves().head_shadow.values.row_count(),
            )
        };
        let ask = |ctx: &Arc<Mutex<RenderContext>>, again| {
            request_axes_for_stone(&ui, ctx, &state, None, again);
            look()
        };

        assert_eq!(ask(&diamond, false), seen(1, true, true, 0), "first");
        assert_eq!(ask(&diamond, false), seen(0, true, true, 0), "running");
        land(&ui, &state, key_of(&diamond), axes(50.0, true));
        assert_eq!(look(), seen(0, false, false, 4), "landed");
        assert_eq!(ask(&ruby, false), seen(1, true, true, 0), "another");
        assert_eq!(ask(&diamond, false), seen(0, false, false, 4), "back");
        assert_eq!(ask(&diamond, true), seen(1, true, false, 4), "again");
        assert_eq!(ask(&diamond, false), seen(0, true, false, 4), "running again");

        let job_stone = || RenderContext {
            planes_owner: PlanesOwner::Job { job_id: 1 },
            ..RenderContext::default()
        };
        let built_in = || RenderContext {
            planes_owner: PlanesOwner::Builtin,
            ..RenderContext::default()
        };
        let unresolved = || RenderContext {
            material_unresolved: Some("x".to_owned()),
            ..job_stone()
        };
        let no_planes = || RenderContext {
            active_planes: Arc::new(Vec::new()),
            ..job_stone()
        };
        let contexts: [&dyn Fn() -> RenderContext; 3] = [&built_in, &unresolved, &no_planes];
        for context in contexts {
            let context = Arc::new(Mutex::new(context()));
            assert_eq!(ask(&context, false), seen(0, false, true, 0), "withdrawn");
        }
    });
}

/// The rows of the first of the three rated curves.
fn rated_rows(ui: &MainWindow) -> usize {
    ui.global::<TiltModel>()
        .get_graph_brilliance_extra_axes()
        .row_count()
}

/// The rows of one further curve.
fn further_rows(ui: &MainWindow) -> usize {
    ui.global::<TiltModel>()
        .get_extra_curves()
        .head_shadow
        .values
        .row_count()
}

/// Loading and stale, as the model holds them.
fn flags(ui: &MainWindow) -> (bool, bool) {
    let model = ui.global::<TiltModel>();
    (model.get_extra_axes_loading(), model.get_curves_stale())
}

/// A window with the Diamond curves landed and its state.
fn landed_diamond() -> (MainWindow, SweepState) {
    let ui = MainWindow::new().expect("the window is built");
    let (state, _jobs) = recording();
    let diamond = key_of(&measurable("Diamond"));
    land(&ui, &state, diamond, axes(50.0, true));
    (ui, state)
}

#[test]
fn an_unmeasured_stone_empties_the_chart_and_says_why() {
    on_ui_thread(|| {
        const WHY: &str = "The curves of this stone could not be measured: at some tilts no light path could be followed.";
        let ui = MainWindow::new().expect("the window is built");
        let (state, _jobs) = recording();
        let launched = launches(&ui);
        let diamond = key_of(&measurable("Diamond"));
        let ruby = key_of(&measurable("Ruby"));
        let look = |rows: usize, problem: &str, stale: bool, material: &str, loading: bool| {
            let model = ui.global::<TiltModel>();
            assert_eq!(rated_rows(&ui), rows);
            assert_eq!(model.get_curves_problem(), problem);
            assert_eq!(model.get_curves_stale(), stale);
            assert_eq!(model.get_curves_material(), material);
            assert_eq!(model.get_extra_axes_loading(), loading);
        };

        land(&ui, &state, diamond.clone(), axes(50.0, true));
        look(4, "", false, "Diamond", false);
        land(&ui, &state, ruby.clone(), axes(0.0, false));
        look(0, WHY, true, "", false);
        let before = launched.get();
        request_axes_for_stone(&ui, &measurable("Ruby"), &state, None, false);
        assert_eq!(launched.get() - before, 1);
        look(0, "", true, "", true);
        land(&ui, &state, diamond, axes(50.0, true));
        look(4, "", false, "Diamond", false);
        let late = landing(&state, ruby, axes(0.0, false));
        state.lock().withdraw();
        late.apply(&ui);
        look(4, "", false, "Diamond", false);
    });
}

#[test]
fn a_failed_sweep_leaves_the_older_curves_and_their_reason_up() {
    on_ui_thread(|| {
        const REFUSED: &str = "The tilt curves could not be computed: the worker thread could not be created (refused by the UI harness).";
        let ui = MainWindow::new().expect("the window is built");
        let (state, jobs) = recording();
        let launched = launches(&ui);
        let ruby = measurable("Ruby");
        let diamond = measurable("Diamond");
        let model = ui.global::<TiltModel>();
        let problem = || model.get_curves_problem();
        land(&ui, &state, key_of(&diamond), axes(50.0, true));

        let fault = refuse_next_thread("tilt-sweep");
        request_axes_for_stone(&ui, &ruby, &state, None, false);
        assert!(fault.reached());
        assert_eq!(rated_rows(&ui), 4);
        assert_eq!(model.get_curves_material(), "Diamond");
        assert_eq!(flags(&ui), (false, true));
        assert_eq!(problem(), REFUSED);

        request_axes_for_stone(&ui, &ruby, &state, None, false);
        assert_eq!(launched.get(), 2);
        assert_eq!(problem(), "");
        let job = jobs.recv_timeout(GUARD).expect("the job is queued");
        job.ticket.show_failure(&ui, "why");
        assert_eq!(problem(), "why");
        state.withdraw(&ui);
        assert_eq!(problem(), "");

        request_axes_for_stone(&ui, &ruby, &state, None, false);
        let job = jobs.recv_timeout(GUARD).expect("the job is queued");
        job.ticket.show_failure(&ui, "why");
        assert_eq!(problem(), "why");
        // The curves on screen are the Diamond ones: nothing is launched.
        request_axes_for_stone(&ui, &diamond, &state, None, false);
        assert_eq!(launched.get(), 3);
        assert_eq!(problem(), "");
    });
}

#[test]
fn the_wait_for_the_solve_marks_the_curves_stale() {
    on_ui_thread(|| {
        let (ui, state) = landed_diamond();
        let launched = launches(&ui);
        let number = state.wait_for_solve(&ui);
        assert!(state.lock().is_newest(number));
        assert_eq!(flags(&ui), (true, true));
        assert_eq!(further_rows(&ui), 0);
        assert_eq!(ui.global::<TiltModel>().get_curves_problem(), "");
        assert_eq!(rated_rows(&ui), 4);
        assert_eq!(launched.get(), 0);
    });
}

#[test]
fn closing_the_chart_retires_its_solve_wait_before_a_deferred_result_arrives() {
    on_ui_thread(|| {
        let (ui, state) = landed_diamond();
        wire_close(&ui, &state);
        let model = ui.global::<TiltModel>();
        let launched = launches(&ui);
        model.set_dialog_open(true);
        pump(1);
        let waiting = state.wait_for_solve(&ui);
        assert_eq!(flags(&ui), (true, true));
        assert_eq!(rated_rows(&ui), 4);

        model.set_dialog_open(false);
        pump(1);
        assert_eq!(flags(&ui), (false, true));
        assert!(!state.lock().is_newest(waiting));
        continue_request(
            &ui,
            &measurable("Ruby"),
            &state,
            AxesStep::Sweep(None),
            Some(waiting),
            true,
        );
        assert_eq!(launched.get(), 0);
        assert_eq!(rated_rows(&ui), 4);
        assert_eq!(model.get_curves_material().as_str(), "Diamond");

        model.set_dialog_open(true);
        request_axes_for_stone(&ui, &measurable("Diamond"), &state, None, false);
        assert_eq!(launched.get(), 0);
        assert_eq!(flags(&ui), (false, false));
        assert_eq!(further_rows(&ui), 4);
    });
}

/// What follows the wait in one row of the table below.
#[derive(Clone, Copy, Debug)]
enum After {
    SameStone,
    OtherStone,
    MarkStale,
    Skip,
    SkipAfterNewerRequest,
    SkipWithoutWait,
}

#[test]
fn every_answer_of_the_solve_ends_the_wait() {
    on_ui_thread(|| {
        for (row, loading, stale, grown) in [
            (After::SameStone, false, false, 0),
            (After::OtherStone, true, true, 1),
            (After::MarkStale, false, true, 0),
            (After::Skip, false, true, 0),
            (After::SkipAfterNewerRequest, true, true, 0),
            (After::SkipWithoutWait, false, false, 0),
        ] {
            let (ui, state) = landed_diamond();
            let launched = launches(&ui);
            let waiting =
                (!matches!(row, After::SkipWithoutWait)).then(|| state.wait_for_solve(&ui));
            if matches!(row, After::SkipAfterNewerRequest) {
                request_axes_for_stone(&ui, &measurable("Ruby"), &state, None, false);
            }
            let ctx = measurable(if matches!(row, After::OtherStone) {
                "Ruby"
            } else {
                "Diamond"
            });
            let step = match row {
                After::SameStone | After::OtherStone => AxesStep::Sweep(None),
                After::MarkStale => AxesStep::MarkStale { told: None },
                After::Skip | After::SkipAfterNewerRequest | After::SkipWithoutWait => {
                    AxesStep::Skip
                }
            };
            let before = launched.get();
            continue_request(&ui, &ctx, &state, step, waiting, false);
            assert_eq!(flags(&ui), (loading, stale), "{row:?}");
            assert_eq!(launched.get() - before, grown, "{row:?}");
            if matches!(row, After::SameStone) {
                assert_eq!(further_rows(&ui), 4, "the further curves are back");
            }
        }
    });
}

#[test]
fn a_request_from_a_busy_editor_is_repeated_in_the_next_turn() {
    on_ui_thread(|| {
        // (dialog open at the next turn, curves landed and `again`, sweeps launched)
        for (open, again, grown) in [(true, false, 1), (false, false, 0), (true, true, 1)] {
            let ui = MainWindow::new().expect("the window is built");
            let (state, _jobs) = recording();
            let launched = launches(&ui);
            let ctx = measurable("Diamond");
            if again {
                land(&ui, &state, key_of(&ctx), axes(50.0, true));
            }
            ui.global::<TiltModel>().set_dialog_open(true);
            continue_request(&ui, &ctx, &state, AxesStep::Later, None, again);
            assert_eq!(flags(&ui), (false, true));
            assert_eq!(launched.get(), 0);
            ui.global::<TiltModel>().set_dialog_open(open);
            pump(1);
            assert_eq!(launched.get(), grown, "open {open}, again {again}");
        }
    });
}

#[test]
fn a_request_that_needs_a_solve_shows_the_wait_until_its_answer() {
    on_ui_thread(|| {
        let (ui, state) = landed_diamond();
        let launched = launches(&ui);
        let ctx = measurable("Diamond");
        let kept: Cell<Option<WithStone>> = Cell::new(None);
        let hold = || {
            ask_for_curves(&ui, &ctx, &state, false, |ui, _, while_solving, then| {
                while_solving(ui);
                kept.set(Some(then));
            });
        };
        let answer = |finished| (kept.take().expect("the answer is held"))(&ui, finished);

        hold();
        assert_eq!(flags(&ui), (true, true));
        assert_eq!(further_rows(&ui), 0);
        answer(Err(Withheld::Displaced));
        assert_eq!(flags(&ui), (false, true));

        hold();
        assert_eq!(flags(&ui), (true, true));
        answer(Ok(None));
        assert_eq!(flags(&ui), (false, false));
        assert_eq!(further_rows(&ui), 4);
        assert_eq!(launched.get(), 0);

        let builtin = Arc::new(Mutex::new(RenderContext {
            planes_owner: PlanesOwner::Builtin,
            ..RenderContext::default()
        }));
        let mut asked = false;
        ask_for_curves(&ui, &builtin, &state, false, |_, _, _, _| asked = true);
        assert!(!asked);
        assert_eq!(flags(&ui), (false, true));
    });
}

#[test]
fn a_recompute_keeps_the_table_until_the_new_one_lands() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (state, _jobs) = recording();
        let launched = launches(&ui);
        let ctx = measurable("Diamond");
        let table = || current_measurements(&ui, &ctx, None).expect("a table").csv();
        land(&ui, &state, key_of(&ctx), axes(50.0, true));
        handle_request_tilt_profile_axes(&ui, &ctx, &state, true);

        assert_eq!(launched.get(), 1);
        let (csv, summary) = table();
        assert_eq!(csv.lines().count(), 725);
        assert!(csv.contains("\n-90,0,50.0,5.0,3.0,"), "{csv}");
        assert_eq!(
            summary,
            "Copied 724 measured rows, four axes from −90° to +90° in 1° steps."
        );
        land(&ui, &state, key_of(&ctx), axes(60.0, true));
        assert!(table().0.contains("\n-90,0,60.0,5.0,3.0,"));
    });
}

#[test]
fn a_video_takes_its_curves_from_a_landed_sweep_only() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (state, _jobs) = recording();
        let diamond = measurable("Diamond");
        let found = |ctx: &Arc<Mutex<RenderContext>>| current_measurements(&ui, ctx, None).is_some();
        assert!(!found(&diamond));
        land(&ui, &state, key_of(&diamond), axes(50.0, true));
        assert!(found(&diamond));
        assert!(!found(&measurable("Ruby")));
        for context in [
            RenderContext {
                planes_owner: PlanesOwner::Builtin,
                material_name: "Diamond".to_owned(),
                ..RenderContext::default()
            },
            RenderContext {
                planes_owner: PlanesOwner::Job { job_id: 1 },
                material_name: "Diamond".to_owned(),
                material_unresolved: Some("x".to_owned()),
                ..RenderContext::default()
            },
        ] {
            assert!(!found(&Arc::new(Mutex::new(context))));
        }
    });
}

#[test]
fn a_request_that_finds_the_curves_current_writes_no_curve() {
    on_ui_thread(|| {
        let (ui, state) = landed_diamond();
        let ctx = measurable("Diamond");
        let model = ui.global::<TiltModel>();
        let mark = || model.set_tilt_to_window_deg(77.0);
        let degrees = || model.get_tilt_to_window_deg().to_bits();
        mark();
        request_axes_for_stone(&ui, &ctx, &state, None, false);
        request_axes_for_stone(&ui, &ctx, &state, None, false);
        assert_eq!(degrees(), 77.0_f32.to_bits());
        state.withdraw(&ui);
        assert_eq!(degrees(), 0.0_f32.to_bits());
        mark();
        state.withdraw(&ui);
        assert_eq!(degrees(), 77.0_f32.to_bits());
    });
}

#[test]
fn the_landed_paths_are_the_curves_of_the_sweep() {
    on_ui_thread(|| {
        let (ui, _state) = landed_diamond();
        let model = ui.global::<TiltModel>();
        for (paths, start) in [
            (model.get_graph_brilliance_extra_paths(), "M 0.00 50.00 "),
            (model.get_graph_windowing_extra_paths(), "M 0.00 95.00 "),
            (model.get_graph_extinction_extra_paths(), "M 0.00 97.00 "),
        ] {
            assert_eq!(paths.row_count(), 4);
            let first: SharedString = paths.row_data(0).expect("a path");
            assert!(first.starts_with(start), "{first}");
        }
    });
}

#[test]
fn a_request_for_curves_tells_the_picture_that_the_stone_may_have_moved() {
    on_ui_thread(|| {
        for (with_hover, ready) in [(true, false), (false, true)] {
            let ui = MainWindow::new().expect("the window is built");
            let (mut state, _jobs) = recording();
            let launched = launches(&ui);
            let ctx = measurable("Diamond");
            let old = RenderContext::lock(&ctx).scene_generation();
            RenderContext::lock(&ctx).material_name = "Ruby".to_owned();
            state.hover = with_hover.then(|| showing_for_test(&ui, &ctx, old));
            ui.global::<TiltModel>().set_hover_ready(true);

            handle_request_tilt_profile_axes(&ui, &ctx, &state, false);

            assert_eq!(
                ui.global::<TiltModel>().get_hover_ready(),
                ready,
                "{with_hover}"
            );
            assert_eq!(launched.get(), 1, "{with_hover}");
        }
    });
}

#[test]
fn the_two_callbacks_differ_only_in_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (state, jobs) = recording();
        let launched = launches(&ui);
        let ctx = measurable("Diamond");
        wire_requests(&ui, &ctx, &state);
        land(&ui, &state, key_of(&ctx), axes(50.0, true));

        ui.global::<TiltModel>().invoke_request_tilt_profile_axes();
        assert_eq!(launched.get(), 0);
        ui.global::<TiltModel>().invoke_recompute_curves();
        assert_eq!(launched.get(), 1);
        let job = jobs.recv_timeout(GUARD).expect("the job is queued");
        assert!(job.request.key == key_of(&ctx));
    });
}
