//! The live render loop: the page decides WHAT to render ([`sync`]), the render
//! Workers trace it (`pleochroma_web_core::host::RenderPool`), and the page shows it.
//!
//! # Design
//!
//! - **Scene.** [`sync`] builds a `SceneSpec` from `WebApp` with
//!   `pleochroma_web_core::settings::scene_spec_with_frosting` (the solved design's planes, the
//!   design's finishes, the settings' material/lighting/bounces, the view's camera and size,
//!   the HDR id) and compares it with the one being rendered. A design with concave tiers also
//!   gets its resolved tools (`live_tools`, the same `Design::tools_for_scoring` the
//!   desktop's scoring uses), which ride with the scene to every Worker (CPU and GPU alike)
//!   and take part in the comparison. Any difference is a new scene:
//!   `set_scene_with_effects` + `start(target)`, a new epoch whose stale chunks the pool drops. A
//!   changed target alone just moves the goal. Leaving the Render tab pauses the pool
//!   (`cancel`); coming back resumes the same accumulation.
//! - **Render lease.** The live render pauses while another page action holds the render
//!   pool under its lease (`pleochroma_web_core::render_lease`): the pool's progress,
//!   pictures and failures go to the holder (`super::lease`), and the live view syncs
//!   again when the last holder gives the pool back. Jobs on the analysis, figures and
//!   planner Workers never pause the live render.
//! - **HDR map.** `hdr::sync_hdr` uploads the loaded `.hdr` to the render Workers
//!   and the analysis Worker (so the metrics HUD is scored under it) and returns the id
//!   the scene names; it drops the map again when the setting is turned off.
//! - **Display.** Every merged pass calls [`on_progress`]. The picture is the
//!   desktop's live tone map (`display::live_rgba`, its `tonemap_running_average`),
//!   shown at most every [`MIN_DISPLAY_INTERVAL_MS`] -- or every three tone-map
//!   durations if the tone map is slow, so it never takes more than about a third of
//!   the page's time. Orbiting keeps accumulating progressively at full resolution
//!   (the desktop's default has no low-resolution preview either).
//! - **Denoise on settle.** Once the target is reached, or no pass has landed for
//!   [`SETTLE_MS`], the running sum goes to the pool's picture Worker (`request_picture
//!   (DenoisedLive)`), which runs the desktop's guide pass (once per scene) and
//!   `denoise_and_tonemap_frame`. The denoise takes 0.3 to 1.2 s on one native thread at
//!   480x360 to 960x720, and wasm is slower: far past the ~300 ms the page can spare, so it
//!   runs in a Worker. It is a Worker of its own, not one of the tracing Workers, so an
//!   orbit right after a settle finds every partition free. A denoise that fails is asked
//!   for once more, then left as traced (the pill says so).
//! - **Picture identity.** The page records the camera, size and design of the picture it
//!   shows ([`displayed_frame`]); what is drawn over the picture (surface marks, the Crystal
//!   Axis, the diagnostics) is placed by that record, not by what was asked for last.
//! - **Status.** The progress pill reads `samples/target spp · spp/s · N workers`;
//!   the status strip's backend slot reads `CPU · N workers`. A Worker that crashes or
//!   goes silent is replaced by the pool; one that keeps failing shows "Restart Render
//!   Workers".

mod design_cache;
pub mod effects;
mod geometry;
mod hdr;
pub mod header_material;
mod model;
mod status;

use self::hdr::HdrState;
use super::{lease, live_ray, now_ms, panel};
use crate::{
    RenderModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::WebApp,
    },
};
pub use geometry::{live_geometry, optics_geometry};
pub(super) use hdr::{announce_nothing as quiet_next_map, borrow as borrow_map};
use model::{clear_frame, set_backend, set_frame, set_overlay};
use pleochroma::geometry::tool::ToolPrimitive;
use pleochroma_web_core::{
    display::live_rgba,
    host::{PictureResult, WorkerPool},
    protocol::PictureKind,
    render::Accumulator,
    render_lease::SceneWriter,
    scene::{CameraSpec, SceneSpec},
};
use slint::{ComponentHandle, Timer, TimerMode};
use status::{restart_workers, show_progress_text};
use std::{cell::RefCell, time::Duration};

/// The shortest gap between two displayed frames (about ten per second).
pub const MIN_DISPLAY_INTERVAL_MS: f64 = 100.0;

/// No pass for this long counts as settled (the denoise runs).
pub const SETTLE_MS: u64 = 1000;

/// What is on screen for the current scene.
#[derive(Default)]
struct Shown {
    scene_id: u64,
    started_ms: f64,
    /// `(time_ms, samples)` of the first progress report that had samples: the start
    /// of the window the spp/s readout is measured over.
    rate_anchor: Option<(f64, u32)>,
    last_display_ms: f64,
    tonemap_ms: f64,
    samples: u32,
    denoise_requested: Option<(u64, u32)>,
    denoised: Option<(u64, u32)>,
    denoise_ms: Option<f64>,
    /// The sum whose denoise failed once and was asked for again.
    denoise_retried: Option<(u64, u32)>,
    /// The sum whose denoise failed twice: it stays as traced, with no more attempts.
    denoise_failed: Option<(u64, u32)>,
}

/// What the picture on screen was traced for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayedFrame {
    /// The camera the picture was traced from.
    pub camera: CameraSpec,
    /// The picture's width in pixels.
    pub width: u32,
    /// The picture's height in pixels.
    pub height: u32,
    /// `WebApp::design_epoch` and the session generation the picture describes.
    pub design: (u64, u64),
    /// The pool scene the picture belongs to.
    scene_id: u64,
}

/// The picture on screen, or `None` when there is none.
#[must_use]
pub fn displayed_frame() -> Option<DisplayedFrame> {
    LIVE.with(|live| live.borrow().on_screen)
}

/// The camera and raster size a Render overlay is projected with: the shown picture's, and
/// while there is none, the ones the next picture is asked for.
#[must_use]
pub fn picture_pose(app: &WebApp) -> (CameraSpec, (u32, u32)) {
    displayed_frame().map_or_else(
        || {
            (
                app.settings.camera_spec(),
                (app.view.render_width, app.view.render_height),
            )
        },
        |frame| (frame.camera, (frame.width, frame.height)),
    )
}

#[derive(Default)]
struct Live {
    installed: bool,
    sync_timer: Timer,
    display_timer: Timer,
    settle_timer: Timer,
    /// The live scene being rendered.
    current: Option<SceneSpec>,
    current_engine: pleochroma::renderer::engine::EngineSpec,
    /// The concave tools `current` is cut by (empty for a flat stone).
    current_tools: Vec<ToolPrimitive>,
    /// The design's render physics `current` is traced with.
    current_effects: pleochroma_web_core::scene::EffectsSpec,
    target_spp: u32,
    hdr: HdrState,
    /// The design (`design_epoch`, generation) the newest sync found `current` to describe.
    design: (u64, u64),
    /// What the picture on screen was traced for.
    on_screen: Option<DisplayedFrame>,
    shown: Shown,
    /// The last error reported for the current scene: every Worker reports a scene
    /// that cannot be built, and one message is enough.
    last_error: Option<String>,
}

thread_local! {
    static LIVE: RefCell<Live> = RefCell::new(Live::default());
}

/// Records that the pool must get the live scene again (after a holder of the render
/// lease, or a Worker restart, replaced it).
pub(super) fn forget_scene() {
    LIVE.with(|live| live.borrow_mut().current = None);
}

/// Wires the Worker actions of the Render tab.
pub(super) fn install(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let c = ctx.clone();
    ui.global::<RenderModel>()
        .on_restart_workers(move || restart_workers(&c));
}

/// Schedules a [`sync`] on the next event-loop turn (restarting the same zero-delay
/// timer, so a burst of requests is one sync), and ticks the Optical Diagnostics controller:
/// the state change may move the live scene generation.
pub(super) fn request_sync(ctx: &Ctx) {
    let c = ctx.clone();
    LIVE.with(|live| {
        live.borrow()
            .sync_timer
            .start(TimerMode::SingleShot, Duration::ZERO, move || sync(&c));
    });
    super::optical::scene_changed(ctx);
}

/// The live scene being rendered, or `None` when the pool must get it again. The Optical
/// Diagnostics controller compares it with the scene its pass was requested for.
pub(super) fn current_scene() -> Option<SceneSpec> {
    LIVE.with(|live| live.borrow().current.clone())
}

/// The concave tools cut out of the live scene's planes (empty for a flat stone), as the
/// Optical Diagnostics controller compares them with the pass it requested.
pub(super) fn current_tools() -> Vec<ToolPrimitive> {
    LIVE.with(|live| live.borrow().current_tools.clone())
}

/// The pool, created on first use, with this module's callbacks installed once.
pub fn ensure_pool(ctx: &Ctx) -> Result<WorkerPool, String> {
    let pool = crate::workers::pool()?;
    let first = LIVE.with(|live| !std::mem::replace(&mut live.borrow_mut().installed, true));
    if first {
        let render = pool.render();
        let c = ctx.clone();
        render.on_progress(move |acc| on_progress(&c, acc));
        let c = ctx.clone();
        render.on_error(move |message| on_error(&c, message));
        let c = ctx.clone();
        render.on_picture(move |result| on_picture(&c, result));
        let c = ctx.clone();
        render.on_optical(move |serial, result| super::optical::on_optical(&c, serial, result));
        let c = ctx.clone();
        render.on_pattern_stack(move |serial, result| {
            super::optical::on_pattern(&c, serial, result);
        });
        let c = ctx.clone();
        render.on_gpu_event(move |event| super::gpu_gate::on_gpu_event(&c, event));
        // Only when the GPU may start by itself: not without WebGPU or after a blocked start.
        if ctx.state.borrow().settings.gpu_enabled && super::gpu_gate::worker_allowed() {
            render.set_gpu_enabled(true);
        }
    }
    Ok(pool)
}

/// What the live view should do now.
enum Desired {
    /// No design: nothing to render.
    Nothing,
    /// Another tab is showing: pause.
    Hidden,
    /// Cannot render yet or at all; the text says why.
    Blocked(String),
    /// Render this: the scene and the concave tools cut out of its planes.
    Scene(Box<SceneSpec>, Vec<ToolPrimitive>),
}

fn desired(ctx: &Ctx) -> Result<(Desired, Option<WorkerPool>), String> {
    let (has_design, tab) = {
        let app = ctx.state.borrow();
        (app.design.is_some(), app.settings.view_tab)
    };
    if !has_design {
        return Ok((Desired::Nothing, crate::workers::existing()));
    }
    if tab != 0 {
        // Another tab is showing: pause a pool that exists, but do not start Workers only to
        // hold them idle.
        let existing = crate::workers::existing();
        return Ok((Desired::Hidden, existing));
    }
    let pool = ensure_pool(ctx)?;
    let desired = match live_ray::drawable(ctx, live_geometry(ctx, &pool)) {
        Ok((spec, tools)) => Desired::Scene(Box::new(spec), tools),
        Err(reason) => Desired::Blocked(reason),
    };
    Ok((desired, Some(pool)))
}

/// Brings the pool in line with the state -- see the module doc comment.
fn sync(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        header_material::push(&ui, &ctx.state.borrow());
    }
    if lease::holder().is_some() {
        return;
    }
    if let Some(pool) = crate::workers::existing() {
        super::gpu_gate::admit_if_ready(ctx, &pool);
    }
    if let Some(ui) = ctx.ui.upgrade() {
        panel::push_panel(&ui, &ctx.state.borrow());
    }
    let (desired, pool) = match desired(ctx) {
        Ok(pair) => pair,
        Err(error) => {
            set_overlay(ctx, &error);
            set_backend(ctx, "CPU \u{b7} unavailable");
            return;
        }
    };
    let Some(pool) = pool else {
        // No design, or another tab with no Workers started yet.
        set_overlay(ctx, "");
        return;
    };
    set_backend(ctx, &super::gpu_gate::format_backend_text(ctx, &pool));
    match desired {
        Desired::Nothing => {
            pool.render().cancel();
            forget_scene();
            clear_frame(ctx);
            LIVE.with(|live| live.borrow_mut().on_screen = None);
            frame_changed(ctx);
            crate::metrics::scene_gone(ctx);
        }
        Desired::Hidden => pool.render().cancel(),
        Desired::Blocked(reason) => {
            pool.render().cancel();
            set_overlay(ctx, &reason);
            crate::metrics::scene_blocked(ctx);
        }
        Desired::Scene(spec, tools) => {
            set_overlay(ctx, "");
            crate::metrics::scene_changed(ctx, &spec, &tools);
            render_scene(ctx, &pool, *spec, tools);
        }
    }
}

/// Starts `spec` if it differs from the scene being rendered, and (re)starts the pool
/// towards the target.
fn render_scene(ctx: &Ctx, pool: &WorkerPool, spec: SceneSpec, tools: Vec<ToolPrimitive>) {
    let target = ctx.state.borrow().settings.live_target();
    let engine = live_ray::engine(ctx);
    let effects = effects::live_effects(ctx);
    let design = {
        let app = ctx.state.borrow();
        (app.design_epoch, app.generation().unwrap_or_default())
    };
    let shown_scene = pool.render().scene_id();
    let mut redescribed = false;
    let changed = LIVE.with(|live| {
        let mut live = live.borrow_mut();
        live.design = design;
        let changed = live.current.as_ref() != Some(&spec)
            || live.current_tools != tools
            || !live.current_effects.same_trace(&effects)
            || live.current_engine != engine;
        if changed {
            live.current = Some(spec.clone());
            live.current_tools.clone_from(&tools);
            live.current_effects.clone_from(&effects);
            live.current_engine = engine;
            live.last_error = None;
        }
        live.target_spp = target;
        // An edit that changes nothing traced leaves the picture describing the design.
        if !changed
            && let Some(shown) = live.on_screen.as_mut()
            && shown.scene_id == shown_scene
            && shown.design != design
        {
            shown.design = design;
            redescribed = true;
        }
        changed
    });
    if redescribed {
        frame_changed(ctx);
        super::optical::scene_changed(ctx);
    }
    let render = pool.render();
    if changed {
        let writer = SceneWriter::LiveView;
        if !live_ray::deliver(ctx, render, spec, tools, engine, effects, writer) {
            return;
        }
        let scene_id = render.scene_id();
        LIVE.with(|live| {
            live.borrow_mut().shown = Shown {
                scene_id,
                started_ms: now_ms(),
                ..Shown::default()
            };
        });
    }
    render.start(target);
    if !changed {
        // A new target or denoise setting may settle an unchanged scene.
        maybe_denoise(ctx, pool);
        show_progress_text(ctx, pool);
    }
}

/// A pass merged. Hands leased scenes to the pool's holder; displays live ones (throttled).
fn on_progress(ctx: &Ctx, acc: &Accumulator) {
    if lease::route_progress(ctx, acc) {
        return;
    }
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    if acc.scene_id() != pool.render().scene_id() {
        return;
    }
    let c = ctx.clone();
    LIVE.with(|live| {
        live.borrow().settle_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(SETTLE_MS),
            move || {
                if let Some(pool) = crate::workers::existing() {
                    settle(&c, &pool);
                }
            },
        );
    });
    let (last, tonemap_ms) = LIVE.with(|live| {
        let live = live.borrow();
        (live.shown.last_display_ms, live.shown.tonemap_ms)
    });
    let interval = MIN_DISPLAY_INTERVAL_MS.max(3.0 * tonemap_ms);
    let wait = last + interval - now_ms();
    let done = pool.render().is_done();
    if wait <= 0.0 || done {
        display(ctx, &pool);
    } else {
        let c = ctx.clone();
        LIVE.with(|live| {
            live.borrow().display_timer.start(
                TimerMode::SingleShot,
                Duration::from_secs_f64(wait / 1000.0),
                move || {
                    if let Some(pool) = crate::workers::existing() {
                        display(&c, &pool);
                    }
                },
            );
        });
    }
}

/// Shows the current running sum (unless its denoised picture is already up).
fn display(ctx: &Ctx, pool: &WorkerPool) {
    if lease::holder().is_some() {
        return;
    }
    let render = pool.render();
    let acc = render.accumulator();
    let acc = acc.borrow();
    let samples = acc.sample_count();
    let scene_id = acc.scene_id();
    let denoised = LIVE.with(|live| live.borrow().shown.denoised);
    if samples == 0 || denoised == Some((scene_id, samples)) {
        return;
    }
    let start = now_ms();
    let rgba = live_rgba(acc.sum(), samples);
    let (width, height) = (acc.width(), acc.height());
    drop(acc);
    let elapsed = now_ms() - start;
    set_frame(ctx, width, height, &rgba);
    frame_shown(ctx, scene_id, width, height);
    super::gpu_gate::admit_if_ready(ctx, pool);
    LIVE.with(|live| {
        let mut live = live.borrow_mut();
        let shown = &mut live.shown;
        shown.last_display_ms = now_ms();
        shown.tonemap_ms = if shown.tonemap_ms > 0.0 {
            0.5f64.mul_add(elapsed - shown.tonemap_ms, shown.tonemap_ms)
        } else {
            elapsed
        };
        shown.samples = samples;
    });
    show_progress_text(ctx, pool);
    if render.is_done() {
        maybe_denoise(ctx, pool);
    }
}

/// A picture of pool scene `scene_id` went on screen: records what it was traced for, then
/// places what lies over it.
fn frame_shown(ctx: &Ctx, scene_id: u64, width: u32, height: u32) {
    LIVE.with(|live| {
        let mut live = live.borrow_mut();
        let design = live.design;
        live.on_screen = live.current.as_ref().map(|spec| DisplayedFrame {
            camera: spec.camera,
            width,
            height,
            design,
            scene_id,
        });
    });
    super::optical::displayed(ctx, scene_id, width, height);
    frame_changed(ctx);
}

/// The picture on screen changed: the surface marks and the Crystal Axis follow it.
fn frame_changed(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        crate::views::surface_overlay::refresh(&ui, ctx);
        crate::views::axis_overlay::refresh(ctx);
    }
}

/// No pass for [`SETTLE_MS`]: denoise what there is.
fn settle(ctx: &Ctx, pool: &WorkerPool) {
    if lease::holder().is_none() {
        maybe_denoise(ctx, pool);
    }
}

/// Asks a Worker for the denoised picture of the current sum, once per sample count.
fn maybe_denoise(ctx: &Ctx, pool: &WorkerPool) {
    if !live_ray::engine(ctx).denoises() {
        return;
    }
    let enabled = ctx.state.borrow().settings.denoise;
    let render = pool.render();
    let (scene_id, samples) = {
        let acc = render.accumulator();
        let acc = acc.borrow();
        (acc.scene_id(), acc.sample_count())
    };
    let key = Some((scene_id, samples));
    let (requested, denoised, failed) = LIVE.with(|live| {
        let live = live.borrow();
        (
            live.shown.denoise_requested,
            live.shown.denoised,
            live.shown.denoise_failed,
        )
    });
    if !enabled || samples == 0 || requested == key || denoised == key || failed == key {
        return;
    }
    if render.request_picture(PictureKind::DenoisedLive).is_ok() {
        LIVE.with(|live| live.borrow_mut().shown.denoise_requested = key);
        show_progress_text(ctx, pool);
    }
}

/// A Worker finished a picture: a leased scene's go to the pool's holder, denoised frames
/// here, and a PNG that reached nobody (the export let go of the pool meanwhile) is dropped.
fn on_picture(ctx: &Ctx, result: PictureResult) {
    if lease::route_picture(ctx, &result) {
        return;
    }
    if matches!(result.kind, PictureKind::Png { .. }) {
        return;
    }
    if let Err(error) = &result.bytes {
        denoise_failed(ctx, result.scene_id, error);
        return;
    }
    LIVE.with(|live| {
        let mut live = live.borrow_mut();
        if live.shown.denoise_requested == Some((result.scene_id, result.sample_count)) {
            live.shown.denoise_requested = None;
        }
    });
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    let render = pool.render();
    let (scene_id, samples, width, height) = {
        let acc = render.accumulator();
        let acc = acc.borrow();
        (
            acc.scene_id(),
            acc.sample_count(),
            acc.width(),
            acc.height(),
        )
    };
    let wanted = ctx.state.borrow().settings.denoise && live_ray::engine(ctx).denoises();
    if lease::holder().is_some() || !wanted || result.scene_id != scene_id {
        return;
    }
    let Ok(rgba) = result.bytes else {
        return;
    };
    if result.sample_count != samples {
        // Newer samples arrived meanwhile; the settled sum is denoised again.
        if render.is_done() {
            maybe_denoise(ctx, &pool);
        }
        return;
    }
    set_frame(ctx, width, height, &rgba);
    frame_shown(ctx, scene_id, width, height);
    LIVE.with(|live| {
        let mut live = live.borrow_mut();
        live.shown.denoised = Some((scene_id, samples));
        live.shown.denoise_ms = Some(result.elapsed_ms);
    });
    show_progress_text(ctx, &pool);
}

/// A denoise failed (the picture Worker crashed, or could not make it).
///
/// The same sum is asked for once more; a second failure leaves the frame as traced and
/// says so, instead of showing "denoising..." forever.
fn denoise_failed(ctx: &Ctx, scene_id: u64, error: &str) {
    crate::app::diagnostics::console_warn(&format!("denoise failed: {error}"));
    let retry = LIVE.with(|live| {
        let mut live = live.borrow_mut();
        let shown = &mut live.shown;
        let key = shown
            .denoise_requested
            .filter(|(scene, _)| *scene == scene_id)?;
        shown.denoise_requested = None;
        if shown.denoise_retried == Some(key) {
            shown.denoise_failed = Some(key);
            Some(false)
        } else {
            shown.denoise_retried = Some(key);
            Some(true)
        }
    });
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    match retry {
        Some(true) => maybe_denoise(ctx, &pool),
        Some(false) => show_progress_text(ctx, &pool),
        None => {}
    }
}

/// A Worker, scene or HDR failure: shows the message, flags failed Workers for "Restart
/// Render Workers", and hands a Worker failure or a stopped scene to the render lease's holder,
/// so its job ends and it gives the pool back.
fn on_error(ctx: &Ctx, message: &str) {
    let repeated = LIVE.with(|live| {
        let mut live = live.borrow_mut();
        let repeated = live.last_error.as_deref() == Some(message);
        live.last_error = Some(message.to_string());
        repeated
    });
    if !repeated {
        show_message(ctx, MessageKind::Error, &format!("Render: {message}"));
    }
    let (workers_failed, scene_failed) =
        crate::workers::existing().map_or((false, false), |pool| {
            let render = pool.render();
            (render.failed_worker_count() > 0, render.scene_failed())
        });
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RenderModel>()
            .set_workers_failed(workers_failed);
    }
    if workers_failed || scene_failed {
        lease::route_failure(ctx);
    }
}

/// Shows the denoise setting's effect at once: the raw frame when it was turned off, or a
/// denoise of the current sum when it was turned on. While a borrower holds the render
/// lease the live view is paused and leaves the pool alone; the setting takes effect when
/// the pool comes back.
pub(super) fn denoise_setting_changed(ctx: &Ctx) {
    let enabled = ctx.state.borrow().settings.denoise;
    if !enabled {
        LIVE.with(|live| live.borrow_mut().shown.denoised = None);
    }
    if lease::holder().is_some() {
        return;
    }
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    if enabled {
        maybe_denoise(ctx, &pool);
    } else {
        display(ctx, &pool);
    }
}
