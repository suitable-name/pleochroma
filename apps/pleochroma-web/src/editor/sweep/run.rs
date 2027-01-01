//! Running the Angle Sweep: submitting the job to the analysis lane of the Worker pool,
//! following its progress, stopping it gracefully on Cancel, and showing its answer.
//!
//! The sweep runs as `SolveRequest::AngleSweep` under `JobKey::AngleSweep`
//! (`pleochroma_web_core::jobs`), so the live render keeps its own pool of render Workers
//! and the metrics HUD waits its turn. The progress line and fraction are the shared
//! dialog's `running_status` and the share of rows done; the answer's
//! `SweepOutcomeData::to_editor` becomes the dialog's outcome. Cancel revokes the job's
//! cancel URL (`WorkerPool::cancel_job`): the Worker answers with the rows it finished and
//! `cancelled` set, and the model's Run button reads "Cancelling..." until it does.
//!
//! The rows are kept with the designs they describe (`ResultBasis`), which decides whether they
//! can still be used.

use super::{RUNTIME, SWEEP_WORKERS, push};
use crate::{
    AppWindow, SweepModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    workers,
};
use pleochroma_editor::{
    ResultBasis,
    sweep::{Checked, STOPPING, check, finished_status, left_out_notice, running_status},
};
use pleochroma_web_core::{
    host::{Job, SolveProgress},
    jobs::{JobKey, refusal},
    solve::{SolveRequest, SolveResponse, SweepParams, design_to_toml},
    solve_error::SolveError,
};
use slint::ComponentHandle;
use std::rc::Rc;

/// Run: reads the form, checks it, and submits the sweep to the analysis lane.
///
/// A plan the form's check refuses shows the editor's sentence as an error and starts
/// nothing. When another holding job (the Tilt Performance sweep or Design Paths) holds the
/// analysis lane, the lane's refusal sentence goes into the dialog's notice and no sweep
/// starts.
pub(super) fn run(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if RUNTIME.with(|cell| cell.borrow().running) {
        return;
    }
    let Some((tier, fields, tilt_average)) = super::read_form(&ui) else {
        return;
    };
    let (design, basis, custom_materials) = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        (
            state.session.design.clone(),
            ResultBasis::of(&state.session),
            app.custom_materials.clone(),
        )
    };
    let plan = match check(&design, tier, &fields, tilt_average, SWEEP_WORKERS) {
        Checked::Ready { plan, .. } => plan,
        Checked::Refused(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let design_toml = match design_to_toml(&design) {
        Ok(toml) => toml,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let total = plan.angles.len();
    let notice = left_out_notice(&design);
    let epoch = RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.epoch = rt.epoch.wrapping_add(1);
        rt.epoch
    });
    let on_progress = progress_hook(ctx, epoch);
    let future = match pool.submit_job(Job {
        key: JobKey::AngleSweep,
        design_toml,
        request: SolveRequest::AngleSweep {
            params: SweepParams {
                plan: (&plan).into(),
                tilt_average,
            },
            custom_materials,
        },
        progress: Some(on_progress),
    }) {
        Ok(future) => future,
        Err(holder) => {
            ui.global::<SweepModel>().set_notice(refusal(holder).into());
            return;
        }
    };
    begin(&ui, basis, total, &notice);
    crate::editor::paths::holder_changed(ctx);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish(&ctx, epoch, result);
    });
}

/// The progress hook of a running sweep (one tier or two): the status line and the fraction
/// done, as long as `epoch` is still the dialog's.
pub(super) fn progress_hook(ctx: &Ctx, epoch: u64) -> Rc<dyn Fn(SolveProgress)> {
    let weak = ctx.ui.clone();
    Rc::new(move |progress| {
        if RUNTIME.with(|cell| cell.borrow().epoch) != epoch {
            return;
        }
        if let Some(ui) = weak.upgrade() {
            let model = ui.global::<SweepModel>();
            super::say(&ui, model.get_mode() == 1, progress.message);
            if let Some(fraction) = progress.fraction {
                model.set_progress(fraction);
            }
        }
    })
}

/// Shows the dialog as running: clears the old rows, records the design the sweep started
/// on (`basis`), resets the progress bar and the status line, and puts back the hint about
/// tiers left out of the list (a refusal sentence the notice may have carried is stale
/// now that the sweep runs).
fn begin(ui: &AppWindow, basis: ResultBasis, total: usize, notice: &str) {
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.dialog.clear_results();
        rt.dialog.basis = Some(basis);
        rt.running = true;
        rt.cancelling = false;
    });
    let model = ui.global::<SweepModel>();
    model.set_running(true);
    model.set_cancelling(false);
    model.set_progress(0.0);
    super::say(ui, false, running_status(0, total));
    model.set_notice(notice.into());
    RUNTIME.with(|cell| push::push_results(ui, &cell.borrow().dialog, false));
}

/// A sweep's answer arrived: shows its rows (finished or stopped) and the status line, or
/// says why the sweep could not run. An answer for an older epoch is ignored.
fn finish(ctx: &Ctx, epoch: u64, result: Result<SolveResponse, SolveError>) {
    if RUNTIME.with(|cell| cell.borrow().epoch) != epoch {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (outcome, status, failure) = match result {
        Ok(SolveResponse::AngleSwept(data)) => {
            let outcome = data.to_editor();
            let status = finished_status(&outcome);
            (Some(outcome), status, None)
        }
        Ok(SolveResponse::Cancelled) | Err(SolveError::Cancelled) => {
            (None, "Stopped before any angle finished.".to_string(), None)
        }
        Ok(SolveResponse::AnalysisFailed { message, .. }) => {
            let status = format!("The sweep could not run: {message}");
            (None, status.clone(), Some(status))
        }
        Ok(_) => {
            let status = "The analysis worker answered a different request.".to_string();
            (None, status.clone(), Some(status))
        }
        Err(error) => {
            crate::app::diagnostics::console_warn(&format!("angle sweep failed: {error}"));
            let status = format!("The sweep failed: {error}");
            (None, status.clone(), Some(status))
        }
    };
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.running = false;
        rt.cancelling = false;
        rt.dialog.clear_results();
        // A sweep stopped before its first angle has no rows to show.
        rt.dialog.outcome = outcome.filter(|outcome| !outcome.rows.is_empty());
    });
    let model = ui.global::<SweepModel>();
    model.set_running(false);
    model.set_cancelling(false);
    model.set_progress(1.0);
    super::say(&ui, false, status);
    let old = super::rows_are_old(ctx);
    RUNTIME.with(|cell| push::push_results(&ui, &cell.borrow().dialog, old));
    if let Some(message) = failure {
        show_message(ctx, MessageKind::Error, &message);
    }
}

/// Cancel: asks the analysis lane to stop the sweep between angles or pairs. The Worker
/// answers with the rows or cells finished so far; until then the model shows the sweep as
/// cancelling.
pub(super) fn cancel(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let running = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        rt.running && !rt.cancelling
    });
    if !running {
        return;
    }
    let Ok(pool) = workers::pool() else {
        return;
    };
    pool.cancel_job(JobKey::AngleSweep);
    RUNTIME.with(|cell| cell.borrow_mut().cancelling = true);
    let model = ui.global::<SweepModel>();
    model.set_cancelling(true);
    let two_tiers = model.get_mode() == 1;
    let status = if two_tiers {
        STOPPING
    } else {
        "Cancelling..."
    };
    super::say(&ui, two_tiers, status.to_owned());
}
