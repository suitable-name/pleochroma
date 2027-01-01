//! A running sweep and the dialog: another design ends it, every way it can end, Cancel and
//! publishing its result.

use super::*;
use pleochroma_editor::sweep::{
    NOTHING_TO_SWEEP, STOPPING, SWEEP_STOPPED_UNEXPECTEDLY, finished_status, running_status,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[test]
fn another_design_closes_the_dialog_and_ends_its_sweep() {
    on_ui_thread(|| {
        let bare = TestWindow::on(round_brilliant());
        bare.ui.global::<SweepModel>().set_dialog_open(true);
        let untouched = bare.message();
        moved(&bare);
        assert!(
            bare.ui.global::<SweepModel>().get_dialog_open(),
            "a window without the sweep's callbacks is left alone"
        );
        assert_eq!(bare.message(), untouched);

        let (window, controller) = sweep_on();
        let model = window.ui.global::<SweepModel>();
        model.invoke_open_dialog();
        let raised = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&raised);
        let job = PolledJob::start("angle-sweep", 1, move |control| {
            while !control.cancelled() {
                thread::sleep(Duration::from_millis(5));
            }
            seen.store(true, Ordering::Release);
            outcome_of_rows(Vec::new())
        })
        .expect("started");
        controller.dialog.borrow_mut().run = Some(job);
        hold_sweep(&window, &controller);
        window
            .state
            .borrow_mut()
            .replace_wholesale(another_document());
        moved(&window);
        assert!(!model.get_dialog_open());
        assert!(!model.get_running());
        poll_until(|| (), || raised.load(Ordering::Acquire));
        assert_eq!(window.message(), (CLOSED.to_owned(), "info".to_owned()));

        model.invoke_open_dialog();
        let removals = [6, PAVILION_MAIN, 3, CROWN_MAIN, 1]
            .map(|index| Edit::RemoveTier { index })
            .to_vec();
        window
            .state
            .borrow_mut()
            .try_apply(Edit::Batch(removals))
            .expect("removed");
        moved(&window);
        assert!(!model.get_dialog_open());
        assert_eq!(window.message().0, NOTHING_TO_SWEEP);

        let shown = window.message();
        moved(&window);
        assert_eq!(window.message(), shown, "a closed dialog says nothing");
    });
}

#[test]
fn every_end_of_a_run_reaches_the_dialog() {
    on_ui_thread(|| {
        let (window, controller) = sweep_on();
        let model = window.ui.global::<SweepModel>();
        model.invoke_open_dialog();

        let (ready, started) = mpsc::channel();
        let (finish, finished) = mpsc::channel::<SweepOutcome>();
        let job = PolledJob::start("angle-sweep", 4, move |control| {
            control.set_done(1);
            ready.send(()).expect("the test listens");
            finished.recv().expect("an outcome")
        })
        .expect("started");
        controller.dialog.borrow_mut().run = Some(job);
        hold_sweep(&window, &controller);
        started.recv().expect("the job runs");
        controller.poll();
        assert!((model.get_progress() - 0.25).abs() < 1e-6);
        assert_eq!(model.get_status_text().as_str(), running_status(1, 4));
        finish
            .send(outcome_of_rows(three_rows()))
            .expect("the job waits");
        poll_until(
            || controller.poll(),
            || controller.dialog.borrow().run.is_none(),
        );
        assert!(!model.get_running());
        assert!((model.get_progress() - 1.0).abs() < 1e-6);
        assert!(model.get_has_results());

        let job = PolledJob::start("angle-sweep", 4, |_| -> SweepOutcome { panic!("boom") })
            .expect("started");
        controller.dialog.borrow_mut().run = Some(job);
        hold_sweep(&window, &controller);
        poll_until(
            || controller.poll(),
            || controller.dialog.borrow().run.is_none(),
        );
        assert_eq!(model.get_status_text().as_str(), SWEEP_STOPPED_UNEXPECTEDLY);
        assert_eq!(
            window.message(),
            (SWEEP_STOPPED_UNEXPECTEDLY.to_owned(), "error".to_owned())
        );
        assert!(!model.get_running());
        assert_eq!(crate::gui::long_jobs::running(), [] as [pleochroma_editor::long_jobs::LongJob; 0]);

        model.set_status_text("untouched".into());
        controller.poll();
        assert_eq!(model.get_status_text().as_str(), "untouched");
    });
}

#[test]
fn every_end_of_a_pair_run_reaches_the_dialog() {
    on_ui_thread(|| {
        let (window, controller) = sweep_on();
        let model = window.ui.global::<SweepModel>();
        model.invoke_open_dialog();
        model.set_mode(1);

        let outcome = pair_outcome(&window.state.borrow().design);
        let (ready, started) = mpsc::channel();
        let (finish, finished) = mpsc::channel::<Sweep2dOutcome>();
        let job = PolledJob::start("angle-sweep-2d", 4, move |control| {
            control.set_done(1);
            ready.send(()).expect("the test listens");
            finished.recv().expect("an outcome")
        })
        .expect("started");
        controller.two.borrow_mut().run = Some(job);
        hold_sweep_2d(&window, &controller);
        started.recv().expect("the job runs");
        controller.poll_2d();
        assert!((model.get_progress() - 0.25).abs() < 1e-6);
        finish.send(outcome).expect("the job waits");
        poll_until(
            || controller.poll_2d(),
            || controller.two.borrow().run.is_none(),
        );
        assert!(!model.get_running());
        assert!(model.get_has_results_2d());

        let job = PolledJob::start("angle-sweep-2d", 4, |_| -> Sweep2dOutcome { panic!("boom") })
            .expect("started");
        controller.two.borrow_mut().run = Some(job);
        hold_sweep_2d(&window, &controller);
        poll_until(
            || controller.poll_2d(),
            || controller.two.borrow().run.is_none(),
        );
        assert_eq!(model.get_status_text().as_str(), SWEEP_STOPPED_UNEXPECTEDLY);
        assert!(!model.get_running());

        model.set_status_text("untouched".into());
        controller.poll_2d();
        assert_eq!(model.get_status_text().as_str(), "untouched");
    });
}

#[test]
fn cancel_reaches_the_running_job() {
    on_ui_thread(|| {
        let (window, controller) = sweep_on();
        let model = window.ui.global::<SweepModel>();
        model.invoke_open_dialog();

        let mut outcome = outcome_of_rows(three_rows());
        outcome.rows.truncate(1);
        outcome.cancelled = true;
        let handed = outcome.clone();
        let job = PolledJob::start("angle-sweep", 3, move |control| {
            while !control.flag().load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            handed
        })
        .expect("started");
        controller.dialog.borrow_mut().run = Some(job);
        hold_sweep(&window, &controller);
        model.invoke_cancel();
        assert_eq!(model.get_status_text().as_str(), STOPPING);
        poll_until(
            || controller.poll(),
            || controller.dialog.borrow().run.is_none(),
        );
        assert_eq!(
            model.get_status_text().as_str(),
            finished_status(&outcome)
        );
        assert_eq!(model.get_rows().row_count(), 1);

        model.set_status_text("untouched".into());
        model.invoke_cancel();
        assert_eq!(model.get_status_text().as_str(), "untouched");

        model.set_mode(1);
        model.invoke_mode_changed();
        let pairs = pair_outcome(&window.state.borrow().design);
        let job = PolledJob::start("angle-sweep-2d", 4, move |control| {
            while !control.flag().load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            pairs
        })
        .expect("started");
        controller.two.borrow_mut().run = Some(job);
        hold_sweep_2d(&window, &controller);
        model.invoke_cancel();
        assert_eq!(model.get_status_text().as_str(), STOPPING);
        poll_until(
            || controller.poll_2d(),
            || controller.two.borrow().run.is_none(),
        );
        assert!(!model.get_running());
    });
}

#[test]
fn a_sweep_is_published_only_into_an_open_dialog() {
    on_ui_thread(|| {
        let outcome = outcome_of_rows(three_rows());
        assert!(!publish_sweep(outcome.clone()), "there is no controller");

        let (window, _controller) = sweep_on();
        let model = window.ui.global::<SweepModel>();
        assert!(!publish_sweep(outcome.clone()), "the dialog is closed");
        assert!(!model.get_has_results());

        model.invoke_open_dialog();
        assert!(publish_sweep(outcome));
        assert!(model.get_has_results());

        let pairs = || pair_outcome(&window.state.borrow().design);
        assert!(!publish_sweep_2d(pairs()), "the dialog shows One Tier");
        model.set_mode(1);
        model.invoke_mode_changed();
        assert!(publish_sweep_2d(pairs()));
        model.invoke_close_dialog();
        assert!(!publish_sweep_2d(pairs()), "the dialog is closed");
    });
}
