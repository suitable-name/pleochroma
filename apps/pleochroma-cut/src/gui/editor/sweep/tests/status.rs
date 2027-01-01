//! The status line of each mode, through every answer of a running sweep, and the reason the
//! use buttons are off.

use super::{
    CROWN_MAIN, Controller, PAVILION_MAIN, hold_sweep, hold_sweep_2d, metrics, outcome_of_rows,
    publish_sweep, publish_sweep_2d, round_brilliant, sweep_on, three_rows,
};
use crate::{
    SweepModel,
    gui::{
        background::{JobPoll, PolledJob},
        editor::callbacks::test_window::TestWindow,
    },
};
use pleochroma_cut_core::Design;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::sweep::{
    Sweep2dCell, Sweep2dOutcome, SweepOutcome, SweepRange, SweepRow, plan_sweep_2d,
};
use slint::ComponentHandle;
use std::{rc::Rc, thread};

const ONE_DONE: &str = "Done: 4 angles, 3 valid.";
const TWO_DONE: &str = "Done: 15 angle pairs, 14 valid.";
const DIED: &str = "The sweep stopped unexpectedly.";

/// Rows at 40, 41 (the design's own), 42 and 43 degrees; the last gives no stone.
fn four_rows() -> SweepOutcome {
    let mut rows = three_rows();
    rows[0].metrics = Some(metrics(70.0));
    rows.push(SweepRow {
        angle_deg: -43.0,
        is_current: false,
        metrics: None,
        notes: Vec::new(),
    });
    outcome_of_rows(rows)
}

/// A 5 by 3 grid around the design's own pair (2, 1); the pair (4, 2) gives no stone.
fn pairs(design: &Design) -> Sweep2dOutcome {
    let range = |tier: usize, half: f64| {
        let angle = design.tiers[tier].angle_deg.abs();
        SweepRange {
            from_deg: angle - half,
            to_deg: angle + half,
            step_deg: 1.0,
        }
    };
    let plan = plan_sweep_2d(
        design,
        CROWN_MAIN,
        &range(CROWN_MAIN, 2.0),
        PAVILION_MAIN,
        &range(PAVILION_MAIN, 1.0),
    )
    .expect("a grid");
    let mut cells = Vec::new();
    for (row, &angle_b) in plan.angles_b.iter().enumerate() {
        for (col, &angle_a) in plan.angles_a.iter().enumerate() {
            cells.push(Sweep2dCell {
                col,
                row,
                angle_a,
                angle_b,
                metrics: ((col, row) != (4, 2)).then(|| metrics(50.0)),
                notes: Vec::new(),
                is_current: (col, row) == (plan.current_col, plan.current_row),
            });
        }
    }
    Sweep2dOutcome {
        requested: cells.len(),
        cancelled: false,
        tilt_average: false,
        plan,
        cells,
    }
}

/// The open dialog of a window with the round brilliant.
fn open_sweep() -> (TestWindow, Rc<Controller>) {
    let (window, controller) = sweep_on();
    window.ui.global::<SweepModel>().invoke_open_dialog();
    (window, controller)
}

fn two_tiers(window: &TestWindow, mode: i32) {
    let model = window.ui.global::<SweepModel>();
    model.set_mode(mode);
    model.invoke_mode_changed();
}

#[test]
fn each_mode_shows_its_own_status_line() {
    on_ui_thread(|| {
        let (window, _controller) = open_sweep();
        let model = window.ui.global::<SweepModel>();
        let line = || model.get_status_text().to_string();
        assert_eq!(line(), "");
        assert!(publish_sweep(four_rows()));
        assert_eq!(line(), ONE_DONE);
        two_tiers(&window, 1);
        assert_eq!(line(), "");
        assert!(publish_sweep_2d(pairs(&round_brilliant())));
        assert_eq!(line(), TWO_DONE);
        two_tiers(&window, 0);
        assert_eq!(line(), ONE_DONE);
        two_tiers(&window, 1);
        assert_eq!(line(), TWO_DONE);
        model.invoke_close_dialog();
        model.invoke_open_dialog();
        assert_eq!(line(), "");
        two_tiers(&window, 1);
        assert_eq!(line(), "");
    });
}

#[test]
fn every_answer_of_a_running_sweep_writes_the_line_of_its_mode() {
    on_ui_thread(|| {
        let (window, controller) = open_sweep();
        let ui = &window.ui;
        let model = ui.global::<SweepModel>();
        let line = || model.get_status_text().to_string();

        hold_sweep(&window, &controller);
        controller.landed(ui, JobPoll::Running { done: 2 }, 4);
        assert_eq!(line(), "2 of 4 angles done");
        assert!((model.get_progress() - 0.5).abs() < 1e-6);
        controller.landed(ui, JobPoll::Finished(four_rows()), 4);
        assert_eq!(line(), ONE_DONE);
        assert!(!model.get_running());
        assert!((model.get_progress() - 1.0).abs() < 1e-6);
        assert!(model.get_has_results());
        hold_sweep(&window, &controller);
        controller.landed(ui, JobPoll::Died("boom".into()), 4);
        assert_eq!(line(), DIED);
        assert_eq!(window.message(), (DIED.to_owned(), "error".to_owned()));
        assert!(!model.get_running());
        let mut stopped = outcome_of_rows(Vec::new());
        stopped.requested = 4;
        stopped.cancelled = true;
        controller.landed(ui, JobPoll::Finished(stopped), 4);
        assert_eq!(line(), "Stopped: 0 of 4 angles done.");
        assert!(!model.get_has_results());

        let (window, controller) = open_sweep();
        let ui = &window.ui;
        let model = ui.global::<SweepModel>();
        let line = || model.get_status_text().to_string();
        two_tiers(&window, 1);

        hold_sweep_2d(&window, &controller);
        controller.landed_2d(ui, JobPoll::Running { done: 2 }, 15);
        assert_eq!(line(), "2 of 15 angle pairs done");
        controller.landed_2d(ui, JobPoll::Finished(pairs(&round_brilliant())), 15);
        assert_eq!(line(), TWO_DONE);
        assert!(!model.get_running());
        hold_sweep_2d(&window, &controller);
        controller.landed_2d(ui, JobPoll::Died("boom".into()), 15);
        assert_eq!(line(), DIED);
        assert_eq!(window.message(), (DIED.to_owned(), "error".to_owned()));
        assert!(!model.get_running());
        let mut stopped = pairs(&round_brilliant());
        stopped.cells.clear();
        stopped.cancelled = true;
        controller.landed_2d(ui, JobPoll::Finished(stopped), 15);
        assert_eq!(line(), "Stopped: 0 of 15 angle pairs done.");
        assert!(!model.get_has_results_2d());
        assert_eq!(controller.dialog.borrow().status, "");
    });
}

#[test]
fn late_progress_leaves_stopping_until_each_sweep_ends() {
    on_ui_thread(|| {
        let (window, controller) = open_sweep();
        let model = window.ui.global::<SweepModel>();
        let line = || model.get_status_text().to_string();
        assert!(publish_sweep(four_rows()));
        model.invoke_cancel();
        assert_eq!(line(), ONE_DONE);

        let mut outcome = four_rows();
        outcome.rows.truncate(2);
        outcome.cancelled = true;
        let job = PolledJob::start("angle-sweep", 4, move |control| {
            while !control.cancelled() {
                thread::yield_now();
            }
            outcome
        })
        .expect("started");
        hold_sweep(&window, &controller);
        controller.dialog.borrow_mut().run = Some(job);
        controller.landed(&window.ui, JobPoll::Running { done: 1 }, 4);
        assert_eq!(line(), "1 of 4 angles done");
        model.invoke_cancel();
        assert_eq!(line(), "Stopping...");
        controller.landed(&window.ui, JobPoll::Running { done: 2 }, 4);
        assert_eq!(line(), "Stopping...");
        assert_eq!(controller.two.borrow().status, "");
        controller.dialog.borrow_mut().run.as_mut().expect("held sweep").wait();
        controller.poll();
        assert_eq!(line(), "Stopped: 2 of 4 angles done.");
        assert!(!model.get_running());
        hold_sweep(&window, &controller);
        let next = PolledJob::start("angle-sweep", 4, |_| four_rows()).expect("started");
        controller.dialog.borrow_mut().run = Some(next);
        controller.landed(&window.ui, JobPoll::Running { done: 1 }, 4);
        assert_eq!(line(), "1 of 4 angles done");
        controller.dialog.borrow_mut().run.as_mut().expect("next sweep").wait();
        controller.poll();
        assert_eq!(line(), ONE_DONE);

        two_tiers(&window, 1);
        assert!(publish_sweep_2d(pairs(&round_brilliant())));
        model.invoke_cancel();
        assert_eq!(line(), TWO_DONE);

        let mut outcome = pairs(&round_brilliant());
        outcome.cells.truncate(3);
        outcome.cancelled = true;
        let job = PolledJob::start("angle-sweep-2d", 15, move |control| {
            while !control.cancelled() {
                thread::yield_now();
            }
            outcome
        })
        .expect("started");
        hold_sweep_2d(&window, &controller);
        controller.two.borrow_mut().run = Some(job);
        controller.landed_2d(&window.ui, JobPoll::Running { done: 1 }, 15);
        assert_eq!(line(), "1 of 15 angle pairs done");
        model.invoke_cancel();
        assert_eq!(line(), "Stopping...");
        controller.landed_2d(&window.ui, JobPoll::Running { done: 3 }, 15);
        assert_eq!(line(), "Stopping...");
        assert_eq!(controller.dialog.borrow().status, ONE_DONE);
        controller.two.borrow_mut().run.as_mut().expect("held sweep").wait();
        controller.poll_2d();
        assert_eq!(line(), "Stopped: 3 of 15 angle pairs done.");
        assert!(!model.get_running());
        hold_sweep_2d(&window, &controller);
        let next = PolledJob::start("angle-sweep-2d", 15, |_| pairs(&round_brilliant())).expect("started");
        controller.two.borrow_mut().run = Some(next);
        controller.landed_2d(&window.ui, JobPoll::Running { done: 1 }, 15);
        assert_eq!(line(), "1 of 15 angle pairs done");
        controller.two.borrow_mut().run.as_mut().expect("next sweep").wait();
        controller.poll_2d();
        assert_eq!(line(), TWO_DONE);
    });
}

#[test]
fn a_started_map_is_empty_until_its_sweep_has_ended() {
    on_ui_thread(|| {
        let (window, controller) = open_sweep();
        let ui = &window.ui;
        let model = ui.global::<SweepModel>();
        two_tiers(&window, 1);
        assert!(publish_sweep_2d(pairs(&round_brilliant())));
        assert!(model.get_has_results_2d());

        // As a start does it: the old cells go, and the running sweep has none to show.
        controller.two.borrow_mut().clear_results();
        super::super::present2d::push_results(ui, &controller.two.borrow(), false);
        assert!(!model.get_has_results_2d());
        assert_eq!(model.get_heat_cols(), 0);

        controller.landed_2d(ui, JobPoll::Running { done: 3 }, 15);
        assert!(!model.get_has_results_2d());
        assert_eq!(model.get_heat_cols(), 0);
        assert_eq!(model.get_status_text().as_str(), "3 of 15 angle pairs done");

        controller.landed_2d(ui, JobPoll::Finished(pairs(&round_brilliant())), 15);
        assert!(model.get_has_results_2d());
        assert_eq!(model.get_heat_cols(), 5);
    });
}

#[test]
fn the_reason_is_pushed_with_the_selection() {
    on_ui_thread(|| {
        let (window, _controller) = open_sweep();
        let model = window.ui.global::<SweepModel>();
        assert_eq!(model.get_use_reason(), "Run a sweep first.");
        assert_eq!(model.get_use_reason_2d(), "Run a sweep first.");
        assert!(publish_sweep(four_rows()));
        for (row, expected) in [
            (1, "The design already has this angle. Select another one."),
            (3, "This angle gives no stone. Select another one."),
            (2, ""),
        ] {
            model.invoke_select_row(row);
            assert_eq!(model.get_use_reason(), expected, "row {row}");
        }
        two_tiers(&window, 1);
        assert!(publish_sweep_2d(pairs(&round_brilliant())));
        for (col, row, expected) in [
            (4_u8, 2_u8, "This pair gives no stone. Select another one."),
            (2, 1, "The design already has this pair. Select another one."),
            (0, 0, ""),
        ] {
            model.invoke_heat_pointer(
                (f32::from(col) + 0.5) / 5.0,
                (f32::from(row) + 0.5) / 3.0,
                1,
            );
            assert_eq!(model.get_use_reason_2d(), expected, "pair {col} {row}");
        }
    });
}
