//! The tilt dialog's sweep worker: what it runs, drops and reports.

use super::{SweepJob, SweepTicket, SweepWorker, Swept, is_current, share_of};
use crate::{
    ActivityModel, MainWindow, TiltModel,
    gui::{
        background::{Posted, event_loop_poster},
        progress_eta::PercentSteps,
        tilt::{
            extras::SweepExtras,
            tilt_profile::{
                SweepBookkeeping, SweepRequest,
                bench::{self, GUARD},
                ledger::{SweepLedger, locked},
                publish_extras,
            },
        },
    },
    harness_support::view_workers::ViewWorkers,
};
use pleochroma::{color::metrics::SweepProgress, optics::materials::GemMaterial};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use slint::{ComponentHandle, Model};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

/// A job numbered 1 of a ledger of its own, with the given activity.
fn job(ui: &MainWindow, activity_id: i32) -> SweepJob {
    let ledger = Arc::new(Mutex::new(SweepLedger::default()));
    let newest = locked(&ledger).newest();
    newest.store(1, Ordering::SeqCst);
    SweepJob {
        request: SweepRequest {
            planes: Arc::default(),
            tools: Arc::default(),
            finishes: Arc::default(),
            material: GemMaterial::diamond(),
            key: bench::key("Diamond", 42),
        },
        ticket: SweepTicket {
            ui: ui.as_weak(),
            bookkeeping: SweepBookkeeping {
                ledger,
                newest,
                my_generation: 1,
                activity_id,
            },
        },
    }
}

#[test]
fn a_panicking_sweep_reports_its_own_ticket_and_the_next_one_runs() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (ran_tx, ran) = mpsc::channel();
        let (failed_tx, failures) = mpsc::channel();
        let worker = SweepWorker::with(
            move |job, _turn| {
                let id = job.ticket.bookkeeping.activity_id;
                assert_ne!(id, 1, "lost");
                let _ = ran_tx.send(id);
            },
            move |ticket, text| {
                let _ = failed_tx.send((ticket.bookkeeping.activity_id, text));
            },
        );

        assert!(worker.submit(&ui, job(&ui, 1)).is_none());
        let lost = "The tilt curves could not be computed because of an internal error.";
        assert_eq!(failures.recv_timeout(GUARD), Ok((1, lost.to_owned())));
        assert!(worker.submit(&ui, job(&ui, 2)).is_none());
        assert_eq!(ran.recv_timeout(GUARD), Ok(2));
    });
}

#[test]
fn a_sweep_that_waits_ends_its_activity_when_a_newer_one_replaces_it() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let finished = Calls::<i32>::default();
        ui.global::<ActivityModel>()
            .on_finish_external(finished.sink());
        let (started_tx, started) = mpsc::channel();
        let (open, gate) = mpsc::channel::<()>();
        let worker = SweepWorker::with(
            move |job, _turn| {
                let _ = started_tx.send(job.ticket.bookkeeping.activity_id);
                let _ = gate.recv_timeout(GUARD);
            },
            |_, _| {},
        );

        assert!(worker.submit(&ui, job(&ui, 1)).is_none());
        assert_eq!(started.recv_timeout(GUARD), Ok(1));
        assert!(worker.submit(&ui, job(&ui, 2)).is_none());
        assert!(worker.submit(&ui, job(&ui, 3)).is_none());
        assert_eq!(finished.take(), [2]);
        open.send(()).expect("the worker waits at the gate");
        assert_eq!(started.recv_timeout(GUARD), Ok(3));
        assert!(worker.submit(&ui, job(&ui, 4)).is_none());
        worker.cancel(&ui);
        assert_eq!(finished.take(), [4]);
        open.send(()).expect("the worker waits at the gate");
        assert!(worker.submit(&ui, job(&ui, 5)).is_none());
        assert_eq!(started.recv_timeout(GUARD), Ok(5));
        open.send(()).expect("the worker waits at the gate");
    });
}

#[test]
fn closing_the_view_stops_a_running_sweep_at_its_next_pose_checkpoint() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let workers = ViewWorkers::begin();
        let jobs = Calls::<i32>::default();
        ui.global::<ActivityModel>()
            .on_finish_external(jobs.sink());
        let (entered_tx, entered) = mpsc::channel();
        let (advance, hold) = mpsc::channel();
        let (allowed_tx, allowed) = mpsc::channel();
        let posted = Posted::default();
        let post = posted.capture(event_loop_poster);
        let worker = SweepWorker::with(
            move |job, turn| {
                job.run_with(turn, &post, |_, _, step| {
                    let progress = |done| SweepProgress {
                        axis: 0,
                        done,
                        total: 2,
                    };
                    assert!(step(progress(0)));
                    entered_tx.send(()).expect("entered the pose evaluation");
                    hold.recv_timeout(GUARD)
                        .expect("release the pose after shutdown");
                    allowed_tx
                        .send(step(progress(1)))
                        .expect("the last checkpoint is observed");
                    // Even an answer that completed its pose must not publish after shutdown.
                    Swept::Axes(bench::axes(19.0, true))
                });
            },
            |_, reason| panic!("{reason}"),
        );
        assert!(worker.submit(&ui, job(&ui, 1)).is_none());
        assert_eq!(entered.recv_timeout(GUARD), Ok(()));
        assert_eq!(workers.started(), ["tilt-sweep"]);
        drop(worker);
        workers.end();
        advance.send(()).expect("release a running pose");
        assert_eq!(allowed.recv_timeout(GUARD), Ok(false));
        assert!(workers.drained_within(GUARD));
        assert_eq!(workers.take_panicked(), [] as [&str; 0]);
        posted.wait_for(1);
        assert!(posted.land() > 0);
        assert_eq!(jobs.take(), [1]);
        assert_eq!(ui.global::<TiltModel>().get_curves_material().as_str(), "");
    });
}

#[test]
fn a_posted_sweep_does_not_replace_landed_curves_after_its_turn_is_cancelled() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<TiltModel>();
        model.set_curves_material("Earlier stone".into());
        let finished = Calls::<i32>::default();
        ui.global::<ActivityModel>()
            .on_finish_external(finished.sink());
        let posted = Posted::default();
        let post = posted.capture(event_loop_poster);
        let worker = SweepWorker::with(
            move |job, turn| {
                job.run_with(turn, &post, |_, _, _| Swept::Axes(bench::axes(50.0, true)));
            },
            |_, reason| panic!("{reason}"),
        );
        assert!(worker.submit(&ui, job(&ui, 7)).is_none());
        // The worker has posted the reply, but it has not been delivered to the UI.
        posted.wait_for(1);
        assert_eq!(finished.take(), [] as [i32; 0]);
        worker.cancel(&ui);
        assert_eq!(posted.land(), 1);
        assert_eq!(finished.take(), [7]);
        assert_eq!(model.get_curves_material().as_str(), "Earlier stone");

        assert!(worker.submit(&ui, job(&ui, 8)).is_none());
        posted.wait_for(1);
        assert_eq!(posted.land(), 1);
        assert_eq!(finished.take(), [8]);
        assert_eq!(model.get_curves_material().as_str(), "Diamond");
    });
}

#[test]
fn a_failure_ends_the_activity_and_touches_the_curves_only_while_it_is_the_newest() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let finished = Calls::<i32>::default();
        ui.global::<ActivityModel>()
            .on_finish_external(finished.sink());
        let model = ui.global::<TiltModel>();
        model.set_extra_axes_loading(true);
        model.set_curves_stale(false);
        let rows = || model.get_extra_curves().head_shadow.values.row_count();
        let mut ticket = job(&ui, 7).ticket;
        ticket.bookkeeping.my_generation = 2;
        let shown = SweepExtras::of(&bench::axes(50.0, true)).map(Arc::new);
        publish_extras(&ui, &ticket.bookkeeping.ledger, shown.as_ref());

        ticket.bookkeeping.newest.store(3, Ordering::SeqCst);
        ticket.show_failure(&ui, "x");
        assert_eq!(finished.take(), [7]);
        assert!(model.get_extra_axes_loading());
        assert!(!model.get_curves_stale());
        assert_eq!(rows(), 4);

        ticket.bookkeeping.newest.store(2, Ordering::SeqCst);
        ticket.show_failure(&ui, "x");
        assert_eq!(finished.take(), [7]);
        assert!(!model.get_extra_axes_loading());
        assert!(model.get_curves_stale());
        assert_eq!(rows(), 0);
    });
}

#[test]
fn the_strip_gets_each_percent_of_a_sweep_once() {
    let at = |done, total| {
        share_of(SweepProgress {
            axis: 0,
            done,
            total,
        })
    };
    let mut steps = PercentSteps::default();
    let told: Vec<f32> = (0..721)
        .filter_map(|done| steps.step(at(done, 721)))
        .collect();
    assert_eq!(told.len(), 100);
    assert!(told.windows(2).all(|pair| pair[0] < pair[1]), "{told:?}");
    assert_eq!(told.first(), Some(&0.0));
    assert_eq!(told.last(), Some(&0.99));
    assert_eq!(at(3, 0).to_bits(), 0.0_f32.to_bits());
}

/// Only the newest launched number is current.
#[test]
fn only_the_newest_generation_is_current() {
    let generation = AtomicU64::new(3);
    assert!(is_current(&generation, 3));
    generation.store(4, Ordering::SeqCst);
    assert!(!is_current(&generation, 3));
}
