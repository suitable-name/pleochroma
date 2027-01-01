//! The tilt dialog's one sweep worker.
//!
//! A burst of edits launches a sweep per distinct edit. One [`LatestWorker`] serves them: a
//! newer sweep replaces the older one that has not started, and a running one stops at its next
//! pose batch when it is superseded or its window closes. At most one worker and one sweep exist
//! at a time, however many edits arrive. A
//! refused thread and a panic end the sweep with a reason, and the next request is served.

use super::{
    AxesCacheKey, AxisCurveRows, SweepBookkeeping, SweepRequest, Swept,
    ledger::{LandedSweep, SweepLedger, locked},
    publish_extras, split_axes, store_measurements, sweep_all_axes_while,
};
use crate::{
    ActivityModel, MainWindow, TiltModel,
    gui::{
        background::{Poster, event_loop_poster},
        latest_worker::{LatestWorker, Turn},
        optics::curve_path::full_axis_curve_path,
        progress_eta::PercentSteps,
        thread_start::refusal_sentence,
        tilt::{extras::SweepExtras, measurements::TiltMeasurements},
    },
};
use pleochroma::{
    color::metrics::{FinishedStone, SweepProgress},
    geometry::tool::StoneGeometry,
    optics::materials::GemMaterial,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

/// What the dialog's log says when a sweep ended in a panic.
const PANICKED: &str = "The tilt curves could not be computed because of an internal error.";

/// Why the chart is empty after a sweep that ran and measured nothing.
const UNMEASURED: &str = "The curves of this stone could not be measured: at some tilts no light path could be followed.";

/// Whether the sweep launched as generation `mine` is still the newest request.
pub(super) fn is_current(generation: &AtomicU64, mine: u64) -> bool {
    generation.load(Ordering::SeqCst) == mine
}

/// Where a sweep reports to: the window and the sweep's bookkeeping. It stays behind when the
/// job itself is lost to a panic or a refused thread.
#[derive(Clone)]
pub(super) struct SweepTicket {
    pub(super) ui: slint::Weak<MainWindow>,
    pub(super) bookkeeping: SweepBookkeeping,
}

/// One launched sweep: its inputs and its ticket.
pub(super) struct SweepJob {
    pub(super) request: SweepRequest,
    pub(super) ticket: SweepTicket,
}

/// The share (0..1) of the sweep's poses that are done; 0 for a sweep without poses.
fn share_of(progress: SweepProgress) -> f32 {
    if progress.total == 0 {
        return 0.0;
    }
    progress.done as f32 / progress.total as f32
}

/// Posts work for the still-open window using the UI thread's poster.
fn post_to_window(
    post: &Poster,
    ui: &slint::Weak<MainWindow>,
    update: impl FnOnce(&MainWindow) + Send + 'static,
) {
    let ui = ui.clone();
    post(Box::new(move || {
        if let Some(ui) = ui.upgrade() {
            update(&ui);
        }
    }));
}

/// Ends the status strip's entry of a sweep, whatever became of its result.
fn finish_activity(post: &Poster, ui: &slint::Weak<MainWindow>, activity_id: i32) {
    post_to_window(post, ui, move |ui| {
        ui.global::<ActivityModel>()
            .invoke_finish_external(activity_id);
    });
}

/// Hands a result to the UI only while the worker still owns its turn.
fn deliver(
    post: &Poster,
    ui: &slint::Weak<MainWindow>,
    turn: &Turn,
    activity_id: i32,
    result: impl FnOnce(&MainWindow) + Send + 'static,
) {
    let cancelled = turn.shared();
    post_to_window(post, ui, move |ui| {
        if cancelled.load(Ordering::Acquire) {
            ui.global::<ActivityModel>().invoke_finish_external(activity_id);
        } else {
            result(ui);
        }
    });
}

impl SweepTicket {
    /// Ends a sweep that could not run: its activity ends and, when it is still the newest
    /// request, the ledger forgets it, the older curves stay up as stale and the dialog shows
    /// the reason.
    pub(super) fn show_failure(&self, ui: &MainWindow, reason: &str) {
        tracing::warn!(%reason, "the tilt curves were not computed");
        ui.global::<ActivityModel>()
            .invoke_finish_external(self.bookkeeping.activity_id);
        // A sweep that failed is not under way: the same inputs launch again.
        let newest = locked(&self.bookkeeping.ledger).fail(self.bookkeeping.my_generation);
        if newest {
            let model = ui.global::<TiltModel>();
            model.set_extra_axes_loading(false);
            model.set_curves_stale(true);
            publish_extras(ui, &self.bookkeeping.ledger, None);
            model.set_curves_problem(reason.into());
        }
    }

    /// [`Self::show_failure`] from the worker thread.
    pub(super) fn fail(self, reason: String) {
        let ui = self.ui.clone();
        let _ = ui.upgrade_in_event_loop(move |ui| self.show_failure(&ui, &reason));
    }
}

impl SweepJob {
    /// Measures the stone and hands a still-current result to the window.
    fn run_with(
        self,
        turn: &Turn,
        post: &Poster,
        measure: impl FnOnce(
            FinishedStone<'_>,
            &GemMaterial,
            &mut dyn FnMut(SweepProgress) -> bool,
        ) -> Swept,
    ) {
        let Self { request, ticket } = self;
        let SweepTicket { ui, bookkeeping } = ticket.clone();
        let SweepRequest {
            planes,
            tools,
            finishes,
            material,
            key,
        } = request;
        let SweepBookkeeping {
            ledger,
            newest,
            my_generation,
            activity_id,
        } = bookkeeping;
        let current = || !turn.superseded() && is_current(&newest, my_generation);
        if !current() {
            finish_activity(post, &ui, activity_id);
            return;
        }
        let stone = FinishedStone::new(
            StoneGeometry {
                planes: &planes,
                tools: &tools,
            },
            &finishes,
        );
        let mut steps = PercentSteps::default();
        let outcome = measure(stone, &material, &mut |progress| {
            if !current() {
                return false;
            }
            if let Some(share) = steps.step(share_of(progress)) {
                let cancelled = turn.shared();
                post_to_window(post, &ui, move |ui| {
                    if !cancelled.load(Ordering::Acquire) {
                        ui.global::<ActivityModel>()
                            .invoke_progress_external(activity_id, share);
                    }
                });
            }
            true
        });
        if !current() {
            finish_activity(post, &ui, activity_id);
            return;
        }
        match outcome {
            Swept::Axes(axes) => {
                let extras = SweepExtras::of(&axes);
                let rows = split_axes(axes);
                let paths = [paths_of(&rows.0), paths_of(&rows.1), paths_of(&rows.2)];
                let landing = Landing {
                    rows,
                    paths,
                    extras,
                    key,
                    ledger,
                    number: my_generation,
                    activity_id,
                };
                deliver(post, &ui, turn, activity_id, move |ui| landing.apply(ui));
            }
            // Superseded while it ran: the newer request owns the dialog's state.
            Swept::Superseded => finish_activity(post, &ui, activity_id),
            Swept::NotStarted(error) => {
                let reason = refusal_sentence("The tilt curves could not be computed", &error);
                deliver(post, &ui, turn, activity_id, move |ui| ticket.show_failure(ui, &reason));
            }
        }
    }
}

/// A finished sweep on its way to the UI thread.
pub(super) struct Landing {
    pub(super) rows: (AxisCurveRows, AxisCurveRows, AxisCurveRows),
    /// The chart paths of `rows`, in the same order: brilliance, extinction, windowing.
    pub(super) paths: [Vec<SharedString>; 3],
    pub(super) extras: Option<SweepExtras>,
    pub(super) key: AxesCacheKey,
    pub(super) ledger: Arc<Mutex<SweepLedger>>,
    /// The launch number of the sweep.
    pub(super) number: u64,
    pub(super) activity_id: i32,
}

/// The chart path of each row.
pub(super) fn paths_of(rows: &AxisCurveRows) -> Vec<SharedString> {
    rows.iter()
        .map(|row| SharedString::from(full_axis_curve_path(row)))
        .collect()
}

fn path_model(paths: Vec<SharedString>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(paths))
}

/// Takes a sweep that measured nothing: the chart empties and says why, unless a newer request
/// superseded it.
fn show_unmeasured(ui: &MainWindow, ledger: &Mutex<SweepLedger>, number: u64) {
    let newest = locked(ledger).unmeasured(number);
    if !newest {
        return;
    }
    let model = ui.global::<TiltModel>();
    model.set_graph_brilliance_extra_paths(ModelRc::default());
    model.set_graph_extinction_extra_paths(ModelRc::default());
    model.set_graph_windowing_extra_paths(ModelRc::default());
    model.set_graph_brilliance_extra_axes(ModelRc::default());
    model.set_graph_extinction_extra_axes(ModelRc::default());
    model.set_graph_windowing_extra_axes(ModelRc::default());
    publish_extras(ui, ledger, None);
    model.set_curves_material(SharedString::new());
    model.set_extra_axes_loading(false);
    model.set_curves_stale(true);
    model.set_curves_problem(UNMEASURED.into());
}

fn model_rows(rows: AxisCurveRows) -> ModelRc<ModelRc<f32>> {
    ModelRc::new(VecModel::from(
        rows.into_iter()
            .map(|row| ModelRc::new(VecModel::from(row.to_vec())))
            .collect::<Vec<_>>(),
    ))
}

impl Landing {
    pub(super) fn apply(self, ui: &MainWindow) {
        let Self {
            rows: (brilliance, extinction, windowing),
            paths: [brilliance_paths, extinction_paths, windowing_paths],
            extras,
            key,
            ledger,
            number,
            activity_id,
        } = self;
        // Finished regardless of whether this result is superseded below: an abandoned sweep
        // still stops "running" from the status strip's point of view.
        ui.global::<ActivityModel>()
            .invoke_finish_external(activity_id);
        let Some(measurements) = TiltMeasurements::full(
            &brilliance,
            &extinction,
            &windowing,
            extras.as_ref().map(SweepExtras::axes),
        ) else {
            // A refused table publishes nothing of its sweep's extras either.
            show_unmeasured(ui, &ledger, number);
            return;
        };
        let extras = extras.map(Arc::new);
        // Landed before any curve is written: an outdated sweep writes nothing.
        let landed = LandedSweep {
            key: key.clone(),
            extras: extras.clone(),
        };
        if !locked(&ledger).land(number, landed) {
            return;
        }
        let model = ui.global::<TiltModel>();
        model.set_curves_material(key.material.name.as_str().into());
        store_measurements(ui, key, measurements);
        model.set_graph_brilliance_extra_paths(path_model(brilliance_paths));
        model.set_graph_extinction_extra_paths(path_model(extinction_paths));
        model.set_graph_windowing_extra_paths(path_model(windowing_paths));
        model.set_graph_brilliance_extra_axes(model_rows(brilliance));
        model.set_graph_extinction_extra_axes(model_rows(extinction));
        model.set_graph_windowing_extra_axes(model_rows(windowing));
        model.set_extra_axes_loading(false);
        publish_extras(ui, &ledger, extras.as_ref());
        model.set_curves_stale(false);
        model.set_curves_problem(SharedString::new());
    }
}

/// The sweep worker of one dialog. The thread starts with the first job and is tried again after
/// a refusal; dropping the worker ends it.
pub(super) struct SweepWorker {
    worker: LatestWorker<SweepJob>,
}

impl SweepWorker {
    pub(super) fn new() -> Self {
        let post = event_loop_poster();
        Self::with(
            move |job, turn| job.run_with(turn, &post, sweep_all_axes_while),
            SweepTicket::fail,
        )
    }

    /// The worker with its two ends given: what runs a job, and what reports one that panicked.
    pub(super) fn with(
        run: impl FnMut(SweepJob, &Turn) + Send + 'static,
        mut failed: impl FnMut(SweepTicket, String) + Send + 'static,
    ) -> Self {
        Self {
            worker: LatestWorker::new_for_view(
                "tilt-sweep",
                |job: &SweepJob| job.ticket.clone(),
                run,
                move |ticket, _text| failed(ticket, PANICKED.to_owned()),
            ),
        }
    }

    /// Cancels the active turn and retires a request that was still waiting.
    pub(super) fn cancel(&self, ui: &MainWindow) {
        if let Some(waiting) = self.worker.cancel() {
            ui.global::<ActivityModel>()
                .invoke_finish_external(waiting.ticket.bookkeeping.activity_id);
        }
    }

    /// Queues `job`; an older job that never started ends without running. `None` when the job
    /// was queued, otherwise the ticket of the job no thread could be started for, and the
    /// sentence.
    pub(super) fn submit(&self, ui: &MainWindow, job: SweepJob) -> Option<(SweepTicket, String)> {
        match self.worker.submit(job) {
            Ok(replaced) => {
                if let Some(old) = replaced {
                    ui.global::<ActivityModel>()
                        .invoke_finish_external(old.ticket.bookkeeping.activity_id);
                }
                None
            }
            Err(refused) => {
                let job = *refused.request;
                let reason =
                    refusal_sentence("The tilt curves could not be computed", &refused.error);
                Some((job.ticket, reason))
            }
        }
    }
}

#[cfg(test)]
mod tests;
