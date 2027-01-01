//! The Render tab's metrics HUD: brilliance, fire, scintillation, windowing, extinction,
//! contrast and the Zones (ASET-style) shares of the pose on screen, and for an anisotropic
//! material the stone's Axis angle and Doubling, as the desktop's HUD shows them.
//!
//! [`scene_changed`] is called by the live render sync (`crate::render`) with the scene it
//! would render and the concave tools cut out of it. Two scenes with equal `MetricsJob`s
//! (`MetricsParams`: planes, material with its render-time overrides, camera yaw/pitch,
//! light yaw/pitch, preset, HDR map id and facet finishes; plus the tools) need no new
//! numbers, so exposure, size and bounces never recompute anything. A frosting edit does:
//! the numbers score the frosted stone.
//!
//! # Under the HDR map
//!
//! The metrics are scored under the radiance the viewport is lit with, as on the desktop:
//! a scene lit by a loaded HDR map names its id and the analysis Worker holds the same map
//! (`WorkerPool::set_hdr`). The map's id is part of the params, so loading, replacing or
//! dropping a map recomputes the numbers. A Worker that does not hold the map (it did not
//! decode, or the memory budget left it no copy) scores under the preset and the result
//! says so.
//!
//! # What the numbers say of themselves
//!
//! Under the numbers stands the figures cards' caption for the lighting and head of the
//! accepted result, with the map's file name as the request named it (never the lighting
//! chosen since); a view without figures shows one sentence and no numbers.

use crate::{MetricsModel, app::Ctx};
use pleochroma::{geometry::tool::ToolPrimitive, observation::ObservationReason};
use pleochroma_web_core::{
    host::Job,
    jobs::JobKey,
    metrics_text::{zones_pct, zones_text},
    scene::{SceneSpec, glow_figures_note},
    settings::axis,
    solve::{MeasurementData, MetricsJob, MetricsResultData, SolveResponse},
    solve_error::SolveError,
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, time::Duration};

/// How long the pose and light must hold still before new metrics are requested: an
/// orbit drag changes them dozens of times a second, and each request would supersede the
/// last.
pub const METRICS_DEBOUNCE: Duration = Duration::from_millis(250);

/// What the HUD says for a lighting that gives white paper no light (the desktop's card and
/// the command line say the same).
const NO_LIGHT: &str = "No light in this view to measure.";

#[derive(Default)]
struct Runtime {
    debounce: Timer,
    /// The inputs of the newest scene; what the HUD should end up showing.
    target: Option<MetricsJob>,
    /// The file name of the HDR map `target` names, if it names one.
    target_map: Option<String>,
    /// The inputs of the numbers on screen.
    shown: Option<MetricsJob>,
    /// The inputs of the job in the analysis lane.
    in_flight: Option<MetricsJob>,
    /// Bumped by every dispatch and reset; an answer of an older one is ignored.
    epoch: u64,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

/// What a new scene needs from the Worker.
enum Next {
    /// Its numbers are on screen.
    Shown,
    /// A job for exactly these inputs is running.
    OnItsWay,
    /// Other inputs: request after the debounce.
    Compute,
}

/// The live sync has a scene to render: make sure the HUD shows (or will show) its
/// metrics.
pub fn scene_changed(ctx: &Ctx, spec: &SceneSpec, tools: &[ToolPrimitive]) {
    push_axis(ctx);
    let params = MetricsJob::from_scene(spec, tools);
    // The scene was just synced, so the page's map is the one its id names.
    let map = params.params.hdr_id.and_then(|_| {
        let app = ctx.state.try_borrow().ok()?;
        app.hdr.as_ref().map(|hdr| hdr.name.clone())
    });
    let next = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let next = if rt.in_flight.as_ref() == Some(&params) {
            Next::OnItsWay
        } else if rt.in_flight.is_none() && rt.shown.as_ref() == Some(&params) {
            Next::Shown
        } else {
            Next::Compute
        };
        rt.target = Some(params);
        rt.target_map = map;
        if !matches!(next, Next::Compute) {
            rt.debounce.stop();
        }
        next
    });
    match next {
        Next::Shown => set_pending(ctx, false),
        Next::OnItsWay => {}
        Next::Compute => {
            set_pending(ctx, true);
            let c = ctx.clone();
            RUNTIME.with(|rt| {
                rt.borrow()
                    .debounce
                    .start(TimerMode::SingleShot, METRICS_DEBOUNCE, move || {
                        dispatch(&c);
                    });
            });
        }
    }
}

/// The live sync cannot render for now (the design is solving, or does not solve): the
/// numbers on screen describe an older stone, so they dim, and nothing is requested until
/// a scene comes back.
pub fn scene_blocked(ctx: &Ctx) {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.debounce.stop();
        rt.target = None;
    });
    push_axis(ctx);
    set_pending(ctx, true);
}

/// There is no design: the HUD is cleared and any job in the Worker is forgotten.
pub fn scene_gone(ctx: &Ctx) {
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.debounce.stop();
        rt.target = None;
        rt.shown = None;
        rt.in_flight = None;
        rt.epoch += 1;
    });
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<MetricsModel>();
        model.set_has_metrics(false);
        model.set_has_aset(false);
        model.set_pending(false);
        model.set_status_text(slint::SharedString::new());
        model.set_scored_under_text(slint::SharedString::new());
        model.set_glow_note_text(slint::SharedString::new());
        model.set_axis_text(slint::SharedString::new());
        model.set_doubling_shown(false);
    }
}

/// Shows the HUD's Axis figure and whether Doubling shows for the open design and the render
/// settings (`pleochroma_web_core::settings::axis`): the angle between the shown Crystal Axis
/// and the table normal, and whether the traced material is anisotropic (a uniaxial or
/// biaxial stone doubles; an isotropic one never does). An isotropic or unresolved material
/// shows neither.
fn push_axis(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Ok(app) = ctx.state.try_borrow() else {
        return;
    };
    let design = app.design.as_ref().map(|state| &state.session.design);
    let axes =
        design.and_then(|design| axis::shown_axes(&app.settings, design, &app.custom_materials));
    let model = ui.global::<MetricsModel>();
    model.set_axis_text(axis::axis_angle_text(axes.as_ref()).into());
    model.set_doubling_shown(axis::doubling_shown(
        &app.settings,
        design,
        &app.custom_materials,
    ));
}

/// Sends the newest inputs to the analysis lane, unless they are already shown or on
/// their way. The HUD yields: while a sweep or Paths runs, its request waits in the lane
/// and the HUD keeps its last figures.
fn dispatch(ctx: &Ctx) {
    let job = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let params = rt.target.clone()?;
        let current = rt.in_flight.as_ref() == Some(&params)
            || (rt.in_flight.is_none() && rt.shown.as_ref() == Some(&params));
        if current {
            return None;
        }
        rt.epoch += 1;
        rt.in_flight = Some(params.clone());
        Some((params, rt.target_map.clone(), rt.epoch))
    });
    let Some((params, map, epoch)) = job else {
        return;
    };
    let pool = match crate::workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            finish(ctx, epoch, &params, None, Err(SolveError::Failed(message)));
            return;
        }
    };
    let Ok(future) = pool.submit_job(Job {
        key: JobKey::Hud,
        design_toml: String::new(),
        request: params.request(),
        progress: None,
    }) else {
        // The HUD yields, so the lane never refuses it.
        return;
    };
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish(&ctx, epoch, &params, map.as_deref(), result);
    });
}

/// What the HUD says in place of the numbers of a view without figures, whose `reason` the
/// result names.
fn absence_words(measurement: MeasurementData, reason: &str) -> String {
    if measurement == MeasurementData::Unavailable(ObservationReason::MissingReference) {
        NO_LIGHT.to_owned()
    } else {
        format!("Metrics unavailable: {reason}")
    }
}

/// A job ended: show its numbers, or say why there are none. `map` is the file name of the
/// HDR map the job named.
fn finish(
    ctx: &Ctx,
    epoch: u64,
    params: &MetricsJob,
    map: Option<&str>,
    result: Result<SolveResponse, SolveError>,
) {
    if RUNTIME.with(|rt| rt.borrow().epoch) != epoch {
        // Superseded by a newer dispatch, or the design went away.
        return;
    }
    if matches!(result, Err(SolveError::Superseded)) {
        // A newer HUD request took this one's place; that request answers.
        return;
    }
    RUNTIME.with(|rt| rt.borrow_mut().in_flight = None);
    match result {
        Ok(SolveResponse::Metrics(metrics)) => {
            let up_to_date = RUNTIME.with(|rt| {
                let mut rt = rt.borrow_mut();
                rt.shown = Some(params.clone());
                rt.target.as_ref() == Some(params)
            });
            // A view without figures carries placeholders: they never replace the numbers
            // of an earlier view, which go.
            if let Some(reason) = metrics.measurement.absence_text() {
                show_unavailable(ctx, &absence_words(metrics.measurement, reason));
                return;
            }
            let caption = metrics.read_out_caption(params.params.hdr_id.is_some(), map);
            let material = params.params.material.name.as_str();
            let glow = glow_figures_note(&ctx.state.borrow().custom_records, [material]);
            push_numbers(
                ctx,
                &metrics,
                !up_to_date,
                &caption,
                glow.unwrap_or_default(),
            );
        }
        Ok(SolveResponse::AnalysisFailed { message, .. }) => {
            show_unavailable(ctx, &format!("Metrics unavailable: {message}"));
        }
        Err(error) => {
            crate::app::diagnostics::console_warn(&format!("metrics failed: {error}"));
            show_unavailable(ctx, &format!("Metrics unavailable: {error}"));
        }
        Ok(_) => {}
    }
}

fn set_pending(ctx: &Ctx, pending: bool) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<MetricsModel>().set_pending(pending);
    }
}

/// Shows `metrics` with `caption` (what they were scored under) and `glow` (the sentence
/// about a glowing material, or "") under the numbers.
fn push_numbers(ctx: &Ctx, metrics: &MetricsResultData, pending: bool, caption: &str, glow: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MetricsModel>();
    model.set_brilliance_pct(metrics.brilliance_pct);
    model.set_fire_index(metrics.fire_index);
    model.set_scintillation_pct(metrics.scintillation_pct);
    model.set_fire_measured(metrics.fire_measured);
    model.set_scintillation_measured(metrics.scintillation_measured);
    model.set_windowing_pct(metrics.windowing_pct);
    model.set_extinction_pct(metrics.extinction_pct);
    model.set_doubling_arcmin(metrics.doubling_arcmin);
    if let Some(aset) = &metrics.aset {
        model.set_contrast(aset.contrast);
        model.set_zones_text(zones_text(aset).into());
        model.set_zones_pct(slint::ModelRc::new(slint::VecModel::from(zones_pct(aset))));
    }
    model.set_has_aset(metrics.aset.is_some());
    model.set_status_text(slint::SharedString::new());
    model.set_scored_under_text(caption.into());
    model.set_glow_note_text(glow.into());
    model.set_has_metrics(true);
    model.set_pending(pending);
}

fn show_unavailable(ctx: &Ctx, text: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<MetricsModel>();
        model.set_has_metrics(false);
        model.set_has_aset(false);
        model.set_pending(false);
        model.set_status_text(text.into());
        model.set_scored_under_text(slint::SharedString::new());
        model.set_glow_note_text(slint::SharedString::new());
    }
}
