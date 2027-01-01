//! Tests of the wizard host: how a job's answer reaches the window, what closing would lose and
//! what is refused while a step runs.

use super::{super::state::Job, *};
use crate::{
    KeyboardModel,
    gui::{
        rough_colour::{
            accept_guard::AcceptError,
            wizard::test_fixtures::{Planner, context, fitted_state, one_zone, wizard},
        },
        window_front::show_in_front,
    },
};
use pleochroma_cut_ui_units::{keys, on_ui_thread};
use slint::platform::WindowEvent;
use std::cell::Cell;

#[test]
fn a_restore_whose_thread_was_refused_is_offered_again() {
    use crate::gui::{background::Lost, rough_colour::wizard::state::StoredOffer};
    on_ui_thread(|| {
        let lost = |l: Lost| background::settled::<()>(Err(l), "The step did not finish");
        let rows = [
            (
                Lost::NotStarted("no thread".into()),
                "The step did not finish: the worker thread could not be created (no thread).",
            ),
            (
                Lost::Panicked,
                "The step did not finish: the work stopped because of an internal error.",
            ),
            (
                Lost::Closed,
                "The step did not finish: the work was stopped before it ended.",
            ),
        ];
        for (l, said) in rows {
            let mut state = State::new();
            state.context = Some(context(1, Some(7)));
            let host = wizard(&Planner::default(), state);
            running(&mut host.state.borrow_mut(), 5);
            host.window.set_busy(true);
            deliver(
                &host,
                5,
                false,
                lost(l).map(|()| None),
                |_, _| {},
                |host, result| actions::restore_done(host, None, result),
            );
            assert!(host.state.borrow().job.is_none(), "{said}");
            assert!(!host.window.get_busy(), "{said}");
            assert_eq!(host.state.borrow().stored_offer, StoredOffer::OnRequest);
            assert!(host.window.get_reload_offered(), "{said}");
            assert_eq!(host.window.get_error_text().as_str(), said);
        }
        close();
        let ran = Cell::new(false);
        on_host(|_| ran.set(true));
        assert!(!ran.get(), "a closed wizard takes no answer");
    });
}

#[test]
fn the_first_screen_shows_the_programs_own_defaults() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), State::new());
        let w = &host.window;
        for (shown, expected) in [
            (w.get_iterations_text(), "3"),
            (w.get_edge_band_text(), "3"),
            (w.get_brush_radius_text(), "4"),
            (w.get_roughness_text(), "0.2"),
            (w.get_panel_setback_text(), "40"),
            (w.get_panel_size_text(), "200"),
            (w.get_planned_text(), "12"),
            (w.get_softness_text(), "0"),
        ] {
            assert_eq!(shown.as_str(), expected);
        }
        assert!(!w.get_iterations_hint().is_empty());
        assert!(!w.get_edge_band_hint().is_empty());
    });
}

#[test]
fn a_finished_step_lets_the_waiting_change_in() {
    on_ui_thread(|| {
        let rows = [
            (5, "apply", false),
            (5, "cancelled", false),
            (5, "retired", false),
            (6, "superseded", true),
        ];
        for (ticket, name, waits) in rows {
            let host = wizard(&Planner::default(), State::new());
            {
                let mut state = host.state.borrow_mut();
                state.locate_waiting = true;
                running(&mut state, 5);
                if name == "cancelled"
                    && let Some(job) = &state.job
                {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                if name == "retired" {
                    state.retire_inputs();
                }
            }
            host.window.set_busy(true);
            deliver(
                &host,
                ticket,
                false,
                Ok::<(), String>(()),
                |_, ()| {},
                |_, _| {},
            );
            assert_eq!(host.state.borrow().locate_waiting, waits, "{name}");
            assert_eq!(host.window.get_busy(), waits, "{name}");
        }
    });
}

#[test]
fn a_step_that_is_cancelled_or_lost_answers_with_its_own_error_type() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), State::new());
        {
            let mut state = host.state.borrow_mut();
            running(&mut state, 5);
            if let Some(job) = &state.job {
                job.cancel.store(true, Ordering::Relaxed);
            }
        }
        let got: Rc<RefCell<Option<Result<(), AcceptError>>>> = Rc::default();
        let kept = Rc::clone(&got);
        deliver(
            &host,
            5,
            false,
            Ok::<(), AcceptError>(()),
            |_, ()| {},
            move |_, result| *kept.borrow_mut() = Some(result),
        );
        assert_eq!(
            got.borrow_mut().take(),
            Some(Err(AcceptError::Stopped("Cancelled.".to_owned())))
        );
    });
}

/// One delivery: the ticket, whether it is durable, the value, what changed meanwhile and
/// what the closures were told.
type Row = (
    u64,
    bool,
    Result<&'static str, &'static str>,
    Meanwhile,
    &'static [&'static str],
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Meanwhile {
    Nothing,
    Retired,
    Cancelled,
}

#[test]
fn each_answer_of_a_job_reaches_the_window_once() {
    use Meanwhile::{Cancelled, Nothing, Retired};
    const WRITTEN: &str = "The rig, plan or photos changed after this step had already written its result.";
    const DROPPED: &str = "The rig, plan or photos changed while this step was running, so its result was dropped. Run the step again.";
    on_ui_thread(|| {
        let rows: [Row; 10] = [
            (5, true, Ok("ok"), Nothing, &["wrote", "done: ok"]),
            (5, true, Err("x"), Nothing, &["done: x"]),
            (5, true, Ok("ok"), Retired, &["wrote"]),
            (5, false, Ok("ok"), Nothing, &["done: ok"]),
            (5, false, Ok("ok"), Retired, &[]),
            (5, true, Err("x"), Retired, &[]),
            (5, true, Ok("ok"), Cancelled, &["wrote", "done: ok"]),
            (5, false, Ok("ok"), Cancelled, &["done: Cancelled."]),
            (6, true, Ok("ok"), Nothing, &[]),
            (6, false, Err("x"), Nothing, &[]),
        ];
        for (index, (ticket, durable, value, meanwhile, told)) in rows.into_iter().enumerate()
        {
            let host = wizard(&Planner::default(), State::new());
            {
                let mut state = host.state.borrow_mut();
                running(&mut state, 5);
                if meanwhile == Retired {
                    state.retire_inputs();
                }
                if meanwhile == Cancelled
                    && let Some(job) = &state.job
                {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            host.window.set_busy(true);
            let log: Rc<RefCell<Vec<String>>> = Rc::default();
            let wrote_log = Rc::clone(&log);
            let done_log = Rc::clone(&log);
            deliver(
                &host,
                ticket,
                durable,
                value.map_err(str::to_owned),
                move |_, _| wrote_log.borrow_mut().push("wrote".to_owned()),
                move |_, result| {
                    let text = match result {
                        Ok(text) => text.to_owned(),
                        Err(text) => text,
                    };
                    done_log.borrow_mut().push(format!("done: {text}"));
                },
            );
            assert_eq!(*log.borrow(), told, "row {index}");
            let other = ticket != 5;
            assert_eq!(host.state.borrow().job.is_some(), other, "row {index}");
            assert_eq!(host.window.get_busy(), other, "row {index}");
            let error = host.window.get_error_text();
            match (meanwhile, durable && value.is_ok()) {
                (Retired, true) => assert_eq!(error.as_str(), WRITTEN, "row {index}"),
                (Retired, false) => assert_eq!(error.as_str(), DROPPED, "row {index}"),
                _ => assert_eq!(error.as_str(), "", "row {index}"),
            }
        }
    });
}

#[test]
fn closing_the_planner_names_what_would_be_lost() {
    const WORKING: &str = "The rough color wizard is still working on a step.";
    const FIT: &str = "The rough color wizard has a fit that was not accepted.";
    const EDITS: &str =
        "The rough color wizard has mask or zone edits that were not accepted.";
    on_ui_thread(|| {
        assert_eq!(work_at_risk(), None, "no wizard");
        let host = wizard(&Planner::default(), State::new());
        assert_eq!(work_at_risk(), None, "an empty wizard");
        running(&mut host.state.borrow_mut(), 5);
        assert_eq!(work_at_risk(), Some(Risk::Running(WORKING.to_owned())));

        *host.state.borrow_mut() = fitted_state();
        assert_eq!(work_at_risk(), Some(Risk::Unsaved(FIT.to_owned())));
        host.state.borrow_mut().mark_accepted();
        assert_eq!(work_at_risk(), None, "an accepted fit");
        {
            let mut state = host.state.borrow_mut();
            state.geometry = Some(one_zone());
            state.forget_fit();
        }
        assert_eq!(work_at_risk(), Some(Risk::Unsaved(EDITS.to_owned())));
        let held = host.state.borrow_mut();
        assert_eq!(work_at_risk(), None, "a handler is writing");
        drop(held);
    });
}

#[test]
fn the_wizard_and_the_pattern_window_say_what_they_hold() {
    let working = "The rough color wizard is still working on a step.";
    let fit = "The rough color wizard has a fit that was not accepted.";
    let edits = "The rough color wizard has mask or zone edits that were not accepted.";
    assert_eq!(
        wizard_risk(true, true, true),
        Some(Risk::Running(working.to_owned()))
    );
    assert_eq!(
        wizard_risk(false, true, true),
        Some(Risk::Unsaved(fit.to_owned()))
    );
    assert_eq!(
        wizard_risk(false, false, true),
        Some(Risk::Unsaved(edits.to_owned()))
    );
    assert_eq!(wizard_risk(false, false, false), None);
}

#[test]
fn escape_and_the_title_bar_hide_each_photo_window() {
    on_ui_thread(|| {
        let window = RoughColourWindow::new().expect("the rough color window is built");
        wire_close(&window);
        window.set_status_text("Ready.".into());
        let state = || {
            (
                window.window().is_visible(),
                window.global::<KeyboardModel>().get_shown(),
            )
        };
        assert!(show_in_front(&window).is_ok());
        keys(&window, "A");
        assert_eq!(state(), (true, true));
        keys(&window, "Escape");
        assert_eq!(state(), (false, false));
        assert!(show_in_front(&window).is_ok());
        window.window().dispatch_event(WindowEvent::CloseRequested);
        assert_eq!(state(), (false, false));
        assert_eq!(window.get_status_text().as_str(), "Ready.");
    });
}

fn running(state: &mut State, ticket: u64) {
    state.job = Some(Job {
        ticket,
        cancel: Arc::new(AtomicBool::new(false)),
        epoch: state.input_epoch,
    });
}

/// A calibration job running while the camera or backlight choice changes is not delivered.
#[test]
fn a_calibration_job_is_retired_by_a_change_of_camera_or_backlight() {
    let mut state = State::new();
    running(&mut state, 5);
    assert!(progress_allowed(&state, 5));
    state.forget_calibration();
    assert!(!progress_allowed(&state, 5));
    assert!(state.calibration.is_none());
}

/// A job started before the computed state, the zones or the number of views changed is
/// retired at delivery; a wrong ticket never delivers.
#[test]
fn a_job_whose_inputs_changed_is_not_delivered() {
    let mut state = State::new();
    running(&mut state, 5);
    assert_eq!(delivery(&state, 5, false), Delivery::Apply);
    assert_eq!(delivery(&state, 6, false), Delivery::Superseded);

    state.forget_computed();
    assert_eq!(delivery(&state, 5, false), Delivery::Retired);

    running(&mut state, 7);
    state.forget_zones();
    assert_eq!(delivery(&state, 7, false), Delivery::Retired);

    // A rig with fewer views than there are slots retires the job (a delayed prepare would
    // index a removed slot).
    state.prepared.resize_with(state.view_count() + 2, || None);
    running(&mut state, 8);
    state.sync_views();
    assert_eq!(delivery(&state, 8, false), Delivery::Retired);

    running(&mut state, 9);
    state.sync_views();
    assert_eq!(delivery(&state, 9, false), Delivery::Apply);
}

/// Only the running job with unchanged inputs may report progress; a superseded job's
/// progress is refused.
#[test]
fn a_superseded_job_cannot_report_progress() {
    let mut state = State::new();
    running(&mut state, 5);
    assert!(!progress_allowed(&state, 4), "an older ticket");
    assert!(progress_allowed(&state, 5));
    state.forget_computed();
    assert!(!progress_allowed(&state, 5), "the inputs changed");
}

/// Marks, zones, brush and window edits are refused while a step runs and accepted again
/// once it ended.
#[test]
fn edits_of_the_inputs_are_refused_while_a_step_runs() {
    let mut state = State::new();
    assert_eq!(edit_refusal(&state), None);
    running(&mut state, 3);
    assert!(edit_refusal(&state).is_some());
    state.job = None;
    assert_eq!(edit_refusal(&state), None);
}
