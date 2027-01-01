//! Tests of what the solve wiring keeps: the release with its window, what one design leaves
//! to the next, when a debounce fires and how a solve is started.

use super::super::super::{
    apply::{BackgroundSolveResult, maybe_toast_too_many_planes},
    carry::SameStone,
    dispatch::{SolveRequest, solve_and_build_result},
    run::{self, retire_solve},
    runtime::{
        OfDesign, RUNTIME, Runtime, editor_state, init, next_seq, preview_state,
        stash_editor_state,
    },
    scheduling::{
        Fired, LiveDesign, arm_debounce, debounce_fired, forget_design, last_solve,
        record_solve_duration,
    },
};
use super::{chips, pretend_solving, request, wired};
use crate::{
    EditorModel, SolverState,
    gui::{
        editor::{
            activity::ActivityRegistry,
            callbacks::{
                adoption_notice::PendingAdoption,
                test_window::{TestWindow, round_brilliant},
            },
            state::EditorState,
            view::refresh_all_now,
        },
        latest_worker::{LatestWorker, Turn},
        window_local,
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{ComponentHandle as _, Model as _};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64},
    },
    time::{Duration, Instant},
};

/// The name the solve of a window is held under.
const HOLDER: &str = "pleochroma_cut::gui::editor::auto_solve::runtime RUNTIME";

/// The release drops the worker, which raises the flag of the running solve, and nothing keeps
/// the editor alive.
#[test]
fn releasing_the_window_stops_the_solve_and_frees_the_editor() {
    let (stopped, seen) = std::sync::mpsc::channel();
    let (entered, inside) = std::sync::mpsc::channel();
    let worker = LatestWorker::new(
        "solve-background",
        |request: &SolveRequest| request.key,
        move |_, turn: &Turn| {
            entered.send(()).unwrap();
            while !turn.superseded() {
                std::thread::yield_now();
            }
            stopped.send(()).unwrap();
        },
        |_, _| {},
    );
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    stash_editor_state(&state);
    // The first submit starts the thread.
    assert!(worker.submit(request(round_brilliant())).is_ok());
    RUNTIME.with_mut(|rt| rt.worker = Some(worker));
    assert!(window_local::held().contains(&HOLDER));
    inside.recv().unwrap();

    window_local::release_all();

    assert!(seen.recv_timeout(Duration::from_secs(60)).is_ok());
    assert_eq!(Rc::strong_count(&state), 1);
    assert!(RUNTIME.peek(|rt| rt.running.is_none() && rt.worker.is_none()));
    assert!(!window_local::held().contains(&HOLDER));
}

/// Retiring a solve takes the request that waits behind the running one out of the worker.
/// Fails when only the ticket and the banner end.
#[test]
fn a_retired_solve_drops_the_request_that_waits_in_the_worker() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let (entered, inside) = std::sync::mpsc::channel();
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let worker = LatestWorker::new(
            "solve-background",
            |request: &SolveRequest| request.key,
            move |_, _: &Turn| {
                let _ = entered.send(());
                let _ = gate.recv();
            },
            |_, _| {},
        );
        assert!(worker.submit(request(round_brilliant())).is_ok());
        assert!(inside.recv_timeout(Duration::from_secs(60)).is_ok());
        assert!(worker.submit(request(round_brilliant())).is_ok());
        RUNTIME.with_mut(|rt| rt.worker = Some(worker));

        retire_solve(&w.ui);
        let waiting = RUNTIME.with(|rt| rt.worker.as_ref().map(|held| held.cancel().is_some()));
        assert_eq!(waiting, Some(false), "the waiting request is gone");

        assert!(open.send(()).is_ok());
        window_local::release_all();
    });
}

/// A number of a closed window never becomes current again.
#[test]
fn the_sequence_goes_on_over_a_new_window() {
    let old = next_seq();
    window_local::release_all();
    let new = next_seq();
    assert!(new > old);
    assert!(!run::is_current(old));
}

/// `init` sets the handles and nothing else of the window before survives.
#[test]
fn a_second_init_drops_everything_of_the_window_before() {
    on_ui_thread(|| {
        let first = wired(round_brilliant());
        pretend_solving(&first, 1);
        record_solve_duration(Duration::from_millis(77));

        let second = TestWindow::on(round_brilliant());
        init(
            &second.preview_state,
            &second.solid_last_solved,
            &second.render_ctx,
            &ActivityRegistry::new(&second.ui),
        );

        RUNTIME.with(|rt| {
            assert!(rt.running.is_none() && rt.ticket.is_none() && rt.worker.is_none());
            assert!(rt.of_design.debounce.is_none());
        });
        assert_eq!(last_solve(), None);
        assert!(editor_state().is_none());
        let held = preview_state().expect("the second window's");
        assert!(Arc::ptr_eq(&held, &second.preview_state));
    });
}

/// The solve counts as held only while it has a handle of its window.
#[test]
fn the_runtime_is_held_only_while_it_has_a_handle() {
    on_ui_thread(|| {
        assert!(!Runtime::default().keeps_the_window());
        let mut solving = Runtime::default();
        solving.of_design.last_solve = Some(Duration::from_millis(77));
        solving.of_design.debounce = Some(slint::Timer::default());
        assert!(!solving.keeps_the_window());

        let w = wired(round_brilliant());
        let each = [
            Runtime {
                preview_state: Some(Arc::clone(&w.preview_state)),
                ..Runtime::default()
            },
            Runtime {
                solid_last_solved: Some(Arc::clone(&w.solid_last_solved)),
                ..Runtime::default()
            },
            Runtime {
                render_ctx: Some(Arc::clone(&w.render_ctx)),
                ..Runtime::default()
            },
            Runtime {
                editor_state: Some(Rc::clone(&w.state)),
                ..Runtime::default()
            },
            Runtime {
                activity: Some(ActivityRegistry::new(&w.ui)),
                ..Runtime::default()
            },
        ];
        for (row, runtime) in each.iter().enumerate() {
            assert!(runtime.keeps_the_window(), "row {row}");
        }
    });
}

/// A new design replaces everything remembered of the one before. The literal names every
/// field, so a new one has to be added here.
#[test]
fn a_new_design_starts_with_nothing_of_the_one_before() {
    on_ui_thread(|| {
        let design = Arc::new(super::super::fixture_design());
        RUNTIME.with_mut(|rt| {
            rt.of_design = OfDesign {
                last_solve: Some(Duration::from_millis(77)),
                debounce: Some(slint::Timer::default()),
                current_design: Some((1, Arc::clone(&design))),
                taken_design: Some((1, Arc::clone(&design))),
                too_many_planes_toasted: true,
                frame_pending: false,
                same_stone: SameStone::default(),
                same_masts: SameStone::default(),
                panel_on_screen: None,
                pending_adoption: Some(PendingAdoption::for_test(1)),
                solved_fields: Some((
                    1,
                    Arc::new(crate::gui::editor::view::SolvedFields::of(&design, &[], 1.54)),
                )),
            };
        });

        forget_design(0);

        RUNTIME.with(|rt| {
            let of_design = &rt.of_design;
            assert_eq!(of_design.last_solve, None);
            assert!(of_design.debounce.is_none());
            assert!(of_design.current_design.is_none());
            assert!(of_design.taken_design.is_none());
            assert!(of_design.pending_adoption.is_none());
            assert!(of_design.solved_fields.is_none());
            assert!(!of_design.too_many_planes_toasted);
            assert!(of_design.frame_pending);
        });
    });
}

const OVER_THE_LIMIT: &str = "This design has 403 facet planes; the solver supports up to 400 \
                              -- reduce symmetry or split the design.";

/// The finished solve of the round brilliant, as a design over the plane limit would answer.
fn plane_result(over: bool) -> BackgroundSolveResult {
    let mut result = solve_and_build_result(
        &request(round_brilliant()),
        &AtomicBool::new(false),
        Instant::now(),
    )
    .expect("nothing cancels it");
    let panel = result.panel.as_mut().expect("it solves");
    OVER_THE_LIMIT.clone_into(&mut panel.status_text);
    result.too_many_planes = over;
    result
}

/// The warning comes once per design: again after the design was under the limit, and again
/// for another design.
#[test]
fn each_design_over_the_plane_limit_is_told_once() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let shown = |over: bool| {
            w.ui.set_toast_visible(false);
            maybe_toast_too_many_planes(&w.ui, &plane_result(over));
            w.ui.get_toast_visible()
        };
        let warning = (OVER_THE_LIMIT.to_owned(), "warning".to_owned());

        assert!(shown(true));
        assert_eq!(w.message(), warning);
        assert!(!shown(true));
        assert!(!shown(false));
        assert!(shown(true));
        forget_design(0);
        assert!(shown(true));
        assert_eq!(w.message(), warning);
    });
}

/// A live design that nothing has asked for, as the debounce takes it.
fn live() -> LiveDesign {
    LiveDesign {
        design: Arc::new(round_brilliant()),
        generation: Arc::new(AtomicU64::new(0)),
        started_generation: 0,
        asked_for: false,
    }
}

/// The three answers of a fired debounce, and what the timer does with them: a held state makes
/// the solve late and not lost.
#[test]
fn a_fired_debounce_solves_waits_or_stops() {
    let asked = Cell::new(0);
    let fired = |budget: i32, last: Option<Duration>, design: bool| {
        debounce_fired(budget, last, || {
            asked.set(asked.get() + 1);
            design.then(live)
        })
    };
    assert!(matches!(fired(0, None, true), Fired::Off));
    assert!(matches!(
        fired(300, Some(Duration::from_millis(400)), true),
        Fired::Off
    ));
    assert_eq!(asked.get(), 0, "a forbidden solve asks for no design");
    assert!(matches!(fired(300, None, true), Fired::Dispatch(_)));
    assert!(matches!(
        fired(300, Some(Duration::from_millis(120)), true),
        Fired::Dispatch(_)
    ));
    assert!(matches!(fired(300, None, false), Fired::Again));
    assert_eq!(asked.get(), 3);

    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let model = w.ui.global::<EditorModel>();
        let armed = || RUNTIME.with(|rt| rt.of_design.debounce.is_some());
        model.set_auto_solve_budget_ms(300);
        arm_debounce(&w.ui, &w.render_ctx);
        let held = w.state.borrow_mut();
        pump(150);
        drop(held);
        assert!(armed(), "armed again");
        assert!(RUNTIME.with(|rt| rt.running.is_none()));

        model.set_auto_solve_budget_ms(0);
        arm_debounce(&w.ui, &w.render_ctx);
        pump(150);
        assert!(!armed());

        RUNTIME.with_mut(|rt| rt.editor_state = None);
        model.set_auto_solve_budget_ms(300);
        arm_debounce(&w.ui, &w.render_ctx);
        pump(150);
        assert!(!armed());
        assert!(RUNTIME.with(|rt| rt.running.is_none()));
    });
}

/// One tier with an exact depth: a design small enough to solve in no time.
fn small_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: -42.0,
        name: "T".to_owned(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::ScaleReference(0.3),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.ensure_tier_ids();
    design
}

/// Every Solve goes to the worker, whatever the size of the design: the call returns with the
/// solve running and no result on the window.
#[test]
fn a_solve_of_any_size_is_handed_to_the_worker() {
    on_ui_thread(|| {
        for design in [small_design(), round_brilliant()] {
            for wholesale in [false, true] {
                let w = wired(design.clone());
                record_solve_duration(Duration::from_millis(5));
                let before = w
                    .solid_last_solved
                    .lock()
                    .expect("locks")
                    .as_ref()
                    .map(|held| held.generation);

                refresh_all_now(&w.ui, &w.render_ctx, &w.state, wholesale);

                let model = w.ui.global::<EditorModel>();
                assert_eq!(model.get_solve_state(), SolverState::Solving, "{wholesale}");
                assert!(model.get_solve_running());
                assert_eq!(chips(&w.ui), 1);
                let generation = w.state.borrow().current_generation();
                let running =
                    RUNTIME.with(|rt| rt.running.as_ref().map(|run| run.started_generation));
                assert_eq!(running, Some(generation));
                let rows = model.get_tiers();
                assert!(rows.row_count() > 0);
                assert!(rows.iter().all(|row| row.mast == "-"));
                if wholesale {
                    assert_eq!(last_solve(), None);
                }
                let after = w
                    .solid_last_solved
                    .lock()
                    .expect("locks")
                    .as_ref()
                    .map(|held| held.generation);
                assert_eq!(after, before);
                retire_solve(&w.ui);
            }
        }
    });
}
