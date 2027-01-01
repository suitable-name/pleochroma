//! The Tilt Performance dialog (the desktop's `gui::tilt::tilt_profile` +
//! `performance_graph_dialog.slint`): brilliance, windowing and extinction against tilt
//! away from table-up, four camera azimuths of 181 points each.
//!
//! # Flow
//!
//! Opening the dialog sweeps automatically when the curves on screen were not swept for
//! the current inputs (the desktop does the same); Run sweeps again. The sweep runs on the
//! analysis lane (`pleochroma_web_core::jobs`, `JobKey::Tilt`) as `SolveRequest::Tilt`
//! (`TiltWithTools` for a concave stone, which the sweep scores with its tools like the
//! desktop), streaming a stage line and a fraction, and Cancel asks the lane to stop the
//! sweep between points (`WorkerPool::cancel_job`) -- the curves already on screen stay.
//! The inputs are the desktop's key: the stone's solved planes and concave tools, its
//! frosting (the design's frosted-girdle effect and its frosted facets, which scatter light),
//! and the material; the camera is not one (the sweep moves it), and neither is the light. While the dialog is
//! open a short poll compares them with the swept ones and marks the curves stale.
//!
//! # Lighting
//!
//! The sweep is scored under the tilt standard (the Grading tray at the canonical light pose
//! with a 16-degree head shadow), as the desktop's dialog is: the preset, the light position and
//! a loaded HDR map light the viewport and the metrics HUD, but never this sweep, so changing
//! them does not stale the curves. The dialog says so
//! (`pleochroma_web_core::solve::tilt_lighting_note`).
//!
//! # What differs from the desktop
//!
//! Not ported: the hover preview thumbnail (a render per hovered tilt would stall the live
//! view's render pool), "Copy data table", and the tilt-video export.

use crate::{AppWindow, TiltModel, app::Ctx, workers};
use pleochroma::color::metrics::AxisProfile;
use pleochroma_editor::{
    tilt_to_window::tilt_to_window_text, view_model::curve_path::full_axis_curve_path,
};
use pleochroma_web_core::{
    host::{Job, SolveProgress},
    jobs::{JobKey, refusal},
    scene::glow_figures_note,
    solve::{SolveResponse, TiltAxisData, TiltJob, TiltResultData, tilt_lighting_note},
    solve_error::SolveError,
};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// How often an open dialog compares the swept inputs with the current ones.
const STALE_POLL: Duration = Duration::from_millis(400);

#[derive(Default)]
struct Runtime {
    /// Bumped by every Run; an answer of an older sweep is ignored.
    epoch: u64,
    running: bool,
    /// The inputs the curves on screen were swept for.
    computed: Option<TiltJob>,
    /// The Tilt to Window badge of those curves, from the answer that brought them; empty
    /// from the start of a sweep until it has one.
    badge: String,
    /// The dialog opened before there was a stone to sweep: sweep as soon as there is.
    wants_run: bool,
    poll: Timer,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

/// Whether the sweep is running (the stale poll and Run read it).
#[must_use]
fn is_running() -> bool {
    RUNTIME.with(|rt| rt.borrow().running)
}

/// The current inputs and the traced material's name, or why there is nothing to sweep.
fn current_inputs(ctx: &Ctx) -> Result<(TiltJob, String), String> {
    let (spec, tools) = crate::render::optics_geometry(ctx)?;
    let name = spec.material.name.clone();
    Ok((TiltJob::from_scene(&spec, &tools), name))
}

fn set_status(ctx: &Ctx, text: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<TiltModel>().set_status_text(text.into());
    }
}

/// The dialog opened: start the stale poll and sweep if the curves are not current.
fn opened(ctx: &Ctx) {
    start_poll(ctx);
    match current_inputs(ctx) {
        Ok((params, name)) => {
            show_inputs(ctx, &name);
            let current = RUNTIME.with(|rt| rt.borrow().computed.as_ref() == Some(&params));
            if current {
                set_stale(ctx, false);
            } else {
                run(ctx);
            }
        }
        Err(reason) => {
            RUNTIME.with(|rt| rt.borrow_mut().wants_run = true);
            show_badge(ctx, false);
            set_status(ctx, &reason);
        }
    }
}

/// Names the traced material and what the sweep is scored under (always the tilt standard).
fn show_inputs(ctx: &Ctx, material: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<TiltModel>();
        model.set_material_name(material.into());
        let mut note = tilt_lighting_note().to_string();
        if let Some(glow) = glow_figures_note(&ctx.state.borrow().custom_records, [material]) {
            note = format!("{note} {glow}");
        }
        model.set_lighting_note(note.into());
    }
}

/// Marks the curves stale or current; only current curves have their badge.
fn set_stale(ctx: &Ctx, stale: bool) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<TiltModel>().set_curves_stale(stale);
    }
    show_badge(ctx, !stale);
}

/// Shows the badge of the curves on screen when they are `current`, else none.
fn show_badge(ctx: &Ctx, current: bool) {
    let words = if current {
        RUNTIME.with(|rt| rt.borrow().badge.clone())
    } else {
        String::new()
    };
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<TiltModel>().set_tilt_to_window(words.into());
    }
}

/// While the dialog is open: marks the curves stale when the inputs moved, and sweeps
/// once a stone appears if opening found none.
fn start_poll(ctx: &Ctx) {
    let c = ctx.clone();
    RUNTIME.with(|rt| {
        rt.borrow()
            .poll
            .start(TimerMode::Repeated, STALE_POLL, move || poll(&c));
    });
}

fn poll(ctx: &Ctx) {
    let open = ctx
        .ui
        .upgrade()
        .is_some_and(|ui| ui.global::<TiltModel>().get_open());
    if !open {
        RUNTIME.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.poll.stop();
            rt.wants_run = false;
        });
        return;
    }
    if is_running() {
        return;
    }
    let Ok((params, name)) = current_inputs(ctx) else {
        show_badge(ctx, false);
        return;
    };
    show_inputs(ctx, &name);
    let (computed, wants_run) = RUNTIME.with(|rt| {
        let rt = rt.borrow();
        (rt.computed.clone(), rt.wants_run)
    });
    if wants_run {
        run(ctx);
        return;
    }
    set_stale(ctx, computed.is_some_and(|c| c != params));
}

/// Run: sweeps the current inputs on the analysis lane.
fn run(ctx: &Ctx) {
    if is_running() {
        return;
    }
    let (params, name) = match current_inputs(ctx) {
        Ok(inputs) => inputs,
        Err(reason) => {
            RUNTIME.with(|rt| rt.borrow_mut().wants_run = true);
            set_status(ctx, &reason);
            return;
        }
    };
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            set_status(ctx, &message);
            return;
        }
    };
    let epoch = RUNTIME.with(|rt| rt.borrow().epoch + 1);
    let weak = ctx.ui.clone();
    let on_progress: Rc<dyn Fn(SolveProgress)> = Rc::new(move |progress| {
        if RUNTIME.with(|rt| rt.borrow().epoch) != epoch {
            return;
        }
        if let Some(ui) = weak.upgrade() {
            let model = ui.global::<TiltModel>();
            model.set_status_text(progress.message.into());
            model.set_progress(progress.fraction.unwrap_or(-1.0));
        }
    });
    let future = match pool.submit_job(Job {
        key: JobKey::Tilt,
        design_toml: String::new(),
        request: params.request(),
        progress: Some(on_progress),
    }) {
        Ok(future) => future,
        Err(holder) => {
            set_status(ctx, &refusal(holder));
            return;
        }
    };
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.epoch = epoch;
        rt.running = true;
        rt.wants_run = false;
        rt.badge.clear();
    });
    show_badge(ctx, false);
    show_inputs(ctx, &name);
    crate::editor::paths::holder_changed(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<TiltModel>();
        model.set_running(true);
        model.set_cancelling(false);
        model.set_progress(0.0);
        model.set_status_text("Starting the tilt sweep...".into());
    }
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish(&ctx, epoch, params, result);
    });
}

/// A sweep ended: shows its curves, or says why not.
fn finish(ctx: &Ctx, epoch: u64, params: TiltJob, result: Result<SolveResponse, SolveError>) {
    if RUNTIME.with(|rt| rt.borrow().epoch) != epoch {
        return;
    }
    RUNTIME.with(|rt| rt.borrow_mut().running = false);
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<TiltModel>();
        model.set_running(false);
        model.set_cancelling(false);
        model.set_progress(-1.0);
    }
    let status = match result {
        Ok(SolveResponse::TiltCurves(data)) => install(ctx, params, &data),
        Ok(SolveResponse::Cancelled) | Err(SolveError::Cancelled) => cancelled_text(),
        Ok(SolveResponse::AnalysisFailed { message, .. }) => {
            format!("The tilt sweep could not run: {message}")
        }
        Ok(_) => "The analysis worker answered a different request.".to_string(),
        Err(error) => {
            crate::app::diagnostics::console_warn(&format!("tilt sweep failed: {error}"));
            format!("The tilt sweep failed: {error}")
        }
    };
    set_status(ctx, &status);
    // The inputs may have moved while it ran.
    poll_now(ctx);
}

fn cancelled_text() -> String {
    "Cancelled -- the curves on screen (if any) are unchanged.".to_string()
}

/// One stale check outside the timer.
fn poll_now(ctx: &Ctx) {
    if ctx
        .ui
        .upgrade()
        .is_some_and(|ui| ui.global::<TiltModel>().get_open())
    {
        poll(ctx);
    }
}

/// Puts a finished sweep on screen; the status line it leaves.
fn install(ctx: &Ctx, params: TiltJob, data: &TiltResultData) -> String {
    let profiles: Option<Vec<AxisProfile>> =
        data.axes.iter().map(TiltAxisData::to_profile).collect();
    let Some(profiles) = profiles.filter(|p| p.len() == 4) else {
        return "The analysis worker returned malformed curves.".to_string();
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return String::new();
    };
    let model = ui.global::<TiltModel>();
    model.set_brilliance_axes(rows(&profiles, |p| &p.brilliance));
    model.set_extinction_axes(rows(&profiles, |p| &p.extinction));
    model.set_windowing_axes(rows(&profiles, |p| &p.windowing));
    model.set_brilliance_paths(paths(&profiles, |p| &p.brilliance));
    model.set_extinction_paths(paths(&profiles, |p| &p.extinction));
    model.set_windowing_paths(paths(&profiles, |p| &p.windowing));
    let badge = tilt_to_window_text(data.tilt_to_window()).unwrap_or_default();
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.computed = Some(params);
        rt.badge = badge;
    });
    set_stale(ctx, false);
    "Swept 4 axes of 181 points.".to_string()
}

/// One model row of 181 values per axis, the shape the dialog's `[[float]]` wants.
fn rows(
    profiles: &[AxisProfile],
    pick: impl Fn(&AxisProfile) -> &[f32; 181],
) -> ModelRc<ModelRc<f32>> {
    ModelRc::new(VecModel::from(
        profiles
            .iter()
            .map(|p| ModelRc::new(VecModel::from(pick(p).to_vec())))
            .collect::<Vec<_>>(),
    ))
}

/// One SVG path string per axis (`full_axis_curve_path`, the desktop's drawing).
fn paths(
    profiles: &[AxisProfile],
    pick: impl Fn(&AxisProfile) -> &[f32; 181],
) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        profiles
            .iter()
            .map(|p| SharedString::from(full_axis_curve_path(pick(p))))
            .collect::<Vec<_>>(),
    ))
}

/// Cancel: asks the lane to stop the sweep between points; it then answers `Cancelled`.
fn cancel(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<TiltModel>();
    if !model.get_running() || model.get_cancelling() {
        return;
    }
    // A sweep runs only while the pool exists.
    let Ok(pool) = workers::pool() else {
        return;
    };
    pool.cancel_job(JobKey::Tilt);
    model.set_cancelling(true);
    model.set_status_text("Cancelling...".into());
}

/// Registers the dialog's callbacks.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<TiltModel>();
    let c = ctx.clone();
    model.on_opened(move || opened(&c));
    let c = ctx.clone();
    model.on_run(move || {
        if crate::editor::settle_typed(&c) {
            run(&c);
        }
    });
    let c = ctx.clone();
    model.on_cancel(move || cancel(&c));
}
