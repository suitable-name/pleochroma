//! Optical Diagnostics over the Render tab's Path-Traced picture (`OpticalModel`): the
//! analytical map, its hover read-out and the two rock layers, through the render pool's
//! optical jobs.
//!
//! The controller is the desktop's `bridge::optical_overlay` controller, event-driven by the
//! live render's callbacks instead of a polling timer:
//!
//! - [`displayed`] runs where `render/live.rs` shows a new beauty frame: it records the frame's
//!   stamp, hides the map and rock-layer map shown for the previous frame, and ticks.
//! - [`scene_changed`] runs from `live::request_sync`: a state change may move the live scene
//!   generation, so the map hides until a frame of the new generation is shown.
//! - [`camera_moving`] runs from the picture's orbit drag: the map hides while the camera moves.
//! - [`on_optical`] and [`on_pattern`] take the render pool's pass image and pattern stack.
//!
//! `tick` follows the desktop's `tick` and `ready_scene` with the shared rules of
//! `pleochroma_editor::optical_view`: a single-sample draft (`PASSES[0]`), then the refinement
//! (`PASSES[1]`); a finished pass is published only through `lifecycle::may_publish`, so an
//! answer of a superseded serial is dropped and a map only lies on a frame of the current
//! generation. The overlay is off for the Ray-Traced engine and outside the Render tab, and
//! while another page action holds the render lease (`render::lease`): the Workers then hold
//! the borrower's scene, not the live one, and the controller traces again after the lease
//! ends.
//!
//! Both layers, the hover read-out and the shares are shown only over a picture of the design as
//! it is now (`live::displayed_frame`); every state that cannot show them clears all of them
//! at once, and a refusal also retires the pass and the look in flight.

mod layers;

use super::{lease, live, rgba_image};
use crate::{
    AppWindow, OpticalModel, RenderModel,
    app::{
        Ctx,
        state::{SolveState, WebApp},
    },
    editor::guide::raise,
};
use pleochroma::{
    color::metrics::OpticalImage,
    geometry::{GpuFacetPlane, tool::ToolPrimitive},
    renderer::optical_overlay::{OpticalPresentation, optical_rgba_with_extent},
};
use pleochroma_editor::{
    guide::viewing_events::OPTICAL_DIAGNOSTICS_ENABLED,
    optical_view::{
        lifecycle::{Displayed, may_publish, record_displayed},
        passes::{PASSES, pass_extent},
        status::{self, Status},
        text::{
            design_facet_labels, hover_text, optical_limitations, optical_refusal, summary_text,
        },
    },
};
use pleochroma_web_core::{
    host::{PatternResult, RenderPool},
    scene::{SceneSpec, resolve_scene_material},
    settings::render_material,
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

thread_local! {
    static STATE: RefCell<Controller> = RefCell::new(Controller::default());
    /// The newest optical-pass or pattern-stack serial handed out. Every request gets one
    /// strictly greater than every earlier one, optical and pattern together: the Workers'
    /// cancel marks and the pool's failure routing compare them.
    static SERIAL: Cell<u64> = const { Cell::new(0) };
}

/// The next serial for an optical pass or a pattern-stack request.
pub(super) fn next_serial() -> u64 {
    SERIAL.with(|serial| {
        let next = serial.get() + 1;
        serial.set(next);
        next
    })
}

/// The optional channels a pass traces: each costs extra traces, so each is traced only while
/// its layer is on (the desktop's `Channels`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Channels {
    fire: bool,
    scintillation: bool,
}

/// A pass asked for and not yet answered.
struct Requested {
    /// The live scene the pass was requested for; its optical input decides whether a newer
    /// generation, which advances only for an excluded field (exposure, sample target), keeps
    /// the pass.
    spec: SceneSpec,
    /// The live scene's concave tools, part of its optical input.
    tools: Vec<ToolPrimitive>,
    /// The beauty frame the pass was requested for; its size decides where it may land.
    stamp: Displayed,
    channels: Channels,
    /// `0` for the draft pass, `1` for the refinement (`PASSES` index).
    pass: usize,
    serial: u64,
}

/// A finished pass waiting to be published by the next ready tick.
struct Completed {
    serial: u64,
    result: Result<OpticalImage, String>,
}

/// The overlay's controller (the desktop's `Controller`).
#[derive(Default)]
struct Controller {
    displayed: Option<Displayed>,
    optical: Option<Requested>,
    completed: Option<Completed>,
    cached: Option<OpticalImage>,
    /// Why the last pass failed; shown in place of the scene's limitations until the next
    /// request.
    failure: Option<String>,
    style: OpticalPresentation,
    /// The picture's orbit drag is held: the map hides until the drag ends.
    moving: bool,
    patterns: layers::State,
    /// The facet names of the design the shown picture describes, for the hover read-out.
    names: Option<Names>,
}

/// The facet names of one design state, by plane id.
struct Names {
    /// `WebApp::design_epoch` and the session generation the names were read from.
    design: (u64, u64),
    /// One name per flat plane; a surface past them is a concave tool.
    labels: Rc<Vec<String>>,
}

/// What one tick reads from the app state before the controller's borrow.
struct Gate {
    /// The live camera `[yaw, pitch, distance]` (`WebApp::view`).
    view: [f32; 3],
    engine_ray: bool,
    tab: i32,
    refusal: Option<String>,
    /// `WebApp::design_epoch` and the session generation now.
    design: Option<(u64, u64)>,
}

/// What one ready tick works with: the live scene, its planes and the beauty frame on screen.
#[derive(Clone, Copy)]
struct ReadyScene<'a> {
    spec: &'a SceneSpec,
    tools: &'a [ToolPrimitive],
    planes: &'a [GpuFacetPlane],
    displayed: Displayed,
    view: [f32; 3],
    generation: u64,
}

/// Registers the `OpticalModel` callbacks and the picture's `camera-moving` callback. Call
/// once, from `render::wire`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<OpticalModel>();
    let c = ctx.clone();
    model.on_enabled_on(move || {
        raise(&c, OPTICAL_DIAGNOSTICS_ENABLED);
        tick(&c);
    });
    let c = ctx.clone();
    model.on_changed_style(move || tick(&c));
    let c = ctx.clone();
    model.on_refresh(move || refresh(&c));
    let c = ctx.clone();
    model.on_hover(move |u, v| hover(&c, u, v));
    let c = ctx.clone();
    model.on_look_at_design(move || {
        if crate::editor::settle_typed(&c) {
            look_at_design(&c);
        }
    });
    let c = ctx.clone();
    ui.global::<RenderModel>()
        .on_camera_moving(move |moving| camera_moving(&c, moving));
}

/// A new beauty frame was shown for scene `generation` at `width` x `height`: record its stamp,
/// hide what the previous frame showed, and tick.
pub(super) fn displayed(ctx: &Ctx, generation: u64, width: u32, height: u32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OpticalModel>();
    let stamp = Displayed {
        generation,
        width,
        height,
    };
    STATE.with(|cell| {
        let mut c = cell.borrow_mut();
        if record_displayed(&mut c.displayed, stamp) {
            model.set_aspect(width as f32 / height.max(1) as f32);
            // An overlay that is off has nothing to hide, and its Off status stays.
            if model.get_enabled() {
                hide(&model, &mut c, Status::Updating, "");
            } else {
                c.patterns.clear_map(&model);
            }
        }
    });
    tick(ctx);
}

/// The app state may render a different scene now: tick to hide or update the map.
pub(super) fn scene_changed(ctx: &Ctx) {
    tick(ctx);
}

/// The picture's orbit drag started or ended: the map hides while the camera moves, and the
/// camera settles into a new pose when the drag ends.
pub(super) fn camera_moving(ctx: &Ctx, moving: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OpticalModel>();
    let changed = STATE.with(|cell| {
        let mut c = cell.borrow_mut();
        if c.moving == moving {
            return false;
        }
        c.moving = moving;
        if moving && model.get_enabled() {
            reset_optical(&mut c);
            hide(&model, &mut c, Status::Updating, status::CAMERA_MOVING);
        }
        true
    });
    if changed && !moving {
        tick(ctx);
    }
}

/// The render pool's answer to a pass: stored for the next tick (which publishes it), or an
/// export's diagnostics pass when the serial belongs to the export.
pub(super) fn on_optical(ctx: &Ctx, serial: u64, result: Result<OpticalImage, String>) {
    if super::still_run::wants_optical(serial) {
        super::still_run::on_optical(ctx, serial, result);
        return;
    }
    let accepted = STATE.with(|cell| {
        let mut c = cell.borrow_mut();
        if c.optical.as_ref().is_none_or(|req| req.serial != serial) {
            return false;
        }
        c.completed = Some(Completed { serial, result });
        true
    });
    if accepted {
        tick(ctx);
    }
}

/// The render pool's answer to a pattern-stack request: the traced stack of the pending look,
/// or why it failed.
pub(super) fn on_pattern(ctx: &Ctx, serial: u64, result: Result<PatternResult, String>) {
    let accepted = STATE.with(|cell| cell.borrow_mut().patterns.take_answer(serial, result));
    if accepted {
        tick(ctx);
    }
}

/// The presentation the panel's controls and the export opt into.
#[must_use]
pub(super) fn presentation(ui: &AppWindow) -> OpticalPresentation {
    let model = ui.global::<OpticalModel>();
    OpticalPresentation {
        layers: [
            model.get_windowing(),
            model.get_extinction(),
            model.get_brilliance(),
            model.get_fire(),
        ],
        opacity: model.get_opacity(),
        map_mode: model.get_map_mode(),
        high_contrast: false,
        scintillation: model.get_scintillation(),
    }
}

/// Whether the app holds solved planes for the current design: a design with no facets, or a
/// generation without a solve, has none.
#[must_use]
pub(super) fn has_solved_planes(app: &WebApp) -> bool {
    let Some(design) = &app.design else {
        return false;
    };
    if design.session.design.tiers.is_empty() {
        return false;
    }
    let current = design.session.current_generation();
    matches!(
        app.drawn_solve(),
        SolveState::Solved { generation, planes, .. }
            if *generation == current && !planes.is_empty()
    )
}

/// Why the live view cannot show a diagnostic map, or `None` when it can (the desktop's
/// `OpticalSnapshot::refusal`): an unresolved material, no solved planes, or the ASET preset
/// without an HDR map lighting the scene. The browser has no Stone Pose.
fn refusal_of(app: &WebApp) -> Option<String> {
    let design = app.design.as_ref().map(|state| &state.session.design);
    let material_unresolved = render_material(&app.settings, design, &app.custom_materials).err();
    optical_refusal(
        material_unresolved.as_deref(),
        has_solved_planes(app),
        false,
        app.hdr.as_ref().is_some_and(|_| app.settings.light.use_hdr),
        app.settings.lighting_preset(),
    )
}

/// One controller tick: the desktop's `tick` and `ready_scene`.
fn tick(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let known_design = STATE.with(|cell| cell.borrow().names.as_ref().map(|names| names.design));
    let enabled = ui.global::<OpticalModel>().get_enabled();
    let (gate, names) = {
        let Ok(app) = ctx.state.try_borrow() else {
            return;
        };
        let design = app
            .design
            .as_ref()
            .map(|state| (app.design_epoch, state.session.current_generation()));
        let names = design
            .filter(|design| enabled && known_design != Some(*design))
            .and_then(|design| names_of(&app, design));
        let gate = Gate {
            view: [app.view.yaw, app.view.pitch, app.view.distance],
            engine_ray: app.settings.engine_spec().is_ray(),
            tab: app.settings.view_tab,
            refusal: refusal_of(&app),
            design,
        };
        (gate, names)
    };
    let model = ui.global::<OpticalModel>();
    STATE.with(|cell| {
        let mut c = cell.borrow_mut();
        if names.is_some() {
            c.names = names;
        } else if c
            .names
            .as_ref()
            .is_some_and(|n| Some(n.design) != gate.design)
        {
            c.names = None;
        }
        if model.get_enabled() {
            if gate.engine_ray || gate.tab != 0 || lease::holder().is_some() {
                inactive(&model, &mut c, true);
            } else {
                tick_enabled(&ui, &model, &mut c, &gate);
            }
        } else {
            inactive(&model, &mut c, false);
        }
    });
}

/// The overlay is Off, or enabled but not shown (Ray-Traced, another tab, a leased pool):
/// nothing is traced and nothing is displayed. A suspended overlay is `Suspended`.
fn inactive(model: &OpticalModel<'_>, c: &mut Controller, enabled: bool) {
    if c.optical.take().is_some() {
        c.cached = None;
    }
    c.completed = None;
    c.moving = false;
    if enabled {
        hide(model, c, Status::Suspended, status::SUSPENDED_SOLID);
    } else {
        hide(model, c, Status::Off, "");
        set_limitations(model, "");
    }
}

/// The facet names of the design as solved now.
fn names_of(app: &WebApp, design: (u64, u64)) -> Option<Names> {
    let state = app.design.as_ref()?;
    let labels = design_facet_labels(&state.session.design, app.drawn_solved()?)?;
    Some(Names {
        design,
        labels: Rc::new(labels),
    })
}

/// Hides the map and the rock layers, the hover read-out and the shares, and says why.
fn hide(model: &OpticalModel<'_>, c: &mut Controller, status: Status, detail: &str) {
    clear(model, status, detail);
    c.patterns.clear_map(model);
}

/// The scene cannot be analyzed: the pass and the look in flight are retired, nothing of the
/// earlier scene stays on screen, and `reason` is shown.
fn invalidate(model: &OpticalModel<'_>, c: &mut Controller, reason: &str) {
    reset_optical(c);
    c.names = None;
    c.patterns.retire(model);
    hide(model, c, Status::Unavailable, "");
    set_limitations(model, reason);
}

/// The enabled, Path-Traced, Render-tab, unleased tick: refusal, camera motion, frame match,
/// limitations, rock layers, the pass request and publication.
fn tick_enabled(ui: &AppWindow, model: &OpticalModel<'_>, c: &mut Controller, gate: &Gate) {
    if let Some(reason) = gate.refusal.as_deref() {
        invalidate(model, c, reason);
        return;
    }
    if c.moving {
        reset_optical(c);
        hide(model, c, Status::Updating, status::CAMERA_MOVING);
        return;
    }
    // A picture of an earlier design state is analyzed by nothing: the layers wait for the
    // next one.
    if live::displayed_frame().map(|frame| frame.design) != gate.design {
        hide(model, c, Status::Updating, status::WAITING_FOR_FRAME);
        return;
    }
    let Some(pool) = crate::workers::existing() else {
        hide(model, c, Status::Updating, status::WAITING_FOR_FRAME);
        return;
    };
    let render = pool.render();
    let generation = render.scene_id();
    let Some(displayed) = c.displayed.filter(|d| d.generation == generation) else {
        hide(model, c, Status::Updating, status::WAITING_FOR_FRAME);
        return;
    };
    let Some(spec) = live::current_scene() else {
        hide(model, c, Status::Updating, status::WAITING_FOR_FRAME);
        return;
    };
    let tools = live::current_tools();
    let planes: Vec<GpuFacetPlane> = spec
        .planes
        .iter()
        .copied()
        .map(GpuFacetPlane::from)
        .collect();
    let material = match resolve_scene_material(&spec.material, &planes) {
        Ok(material) => material,
        Err(error) => {
            invalidate(model, c, &error.to_string());
            return;
        }
    };
    let limitations = optical_limitations(
        &material,
        spec.hdr_id.is_some(),
        spec.lighting.preset(),
        !spec.material.physics_color.is_empty(),
    );
    let shown = c.failure.as_deref().unwrap_or(&limitations);
    set_limitations(model, shown);
    let ready = ReadyScene {
        spec: &spec,
        tools: &tools,
        planes: &planes,
        displayed,
        view: gate.view,
        generation,
    };
    let style = presentation(ui);
    layers::update(model, &mut c.patterns, &ready, &style, render);
    let channels = Channels {
        fire: style.layers[3],
        scintillation: style.scintillation,
    };
    request_if_needed(model, c, &ready, channels, render);
    let style_changed = c.style != style;
    c.style = style;
    publish_if_ready(model, c, &ready, channels, render, style_changed);
}

/// Abandons everything in flight and everything cached for the old input.
fn reset_optical(c: &mut Controller) {
    c.optical = None;
    c.completed = None;
    c.cached = None;
    c.failure = None;
}

/// Hides the map, its hover read-out and the shares, and sets the status line; a repeat of what
/// is already shown writes nothing.
fn clear(model: &OpticalModel<'_>, status: Status, detail: &str) {
    let text = status::text(status, detail);
    if !model.get_ready()
        && model.get_hover_text().is_empty()
        && model.get_summary().is_empty()
        && model.get_status_text().as_str() == text.as_str()
    {
        return;
    }
    model.set_ready(false);
    model.set_status_text(text.into());
    if !model.get_hover_text().is_empty() {
        model.set_hover_text("".into());
    }
    if !model.get_summary().is_empty() {
        model.set_summary("".into());
    }
}

/// Shows `text` as the limitations line when it is not shown already.
fn set_limitations(model: &OpticalModel<'_>, text: &str) {
    if model.get_limitations().as_str() != text {
        model.set_limitations(text.into());
    }
}

/// Remembers why a pass failed, hides the overlay and shows the reason in place of the scene's
/// limitations until the next request.
fn record_failure(model: &OpticalModel<'_>, c: &mut Controller, error: &str) {
    let text = status::failed_pass(error);
    c.failure = Some(text.clone());
    clear(model, Status::Unavailable, "");
    set_limitations(model, &text);
}

/// Whether two live scenes have the same optical input. Presentation, exposure, bounce and
/// sample targets, the frame size and the backdrop are not part of it (the desktop's
/// `OpticalSnapshot::same_input`).
fn same_optical_input(
    a: &SceneSpec,
    a_tools: &[ToolPrimitive],
    b: &SceneSpec,
    b_tools: &[ToolPrimitive],
) -> bool {
    let (la, lb) = (&a.lighting, &b.lighting);
    a.planes == b.planes
        && a_tools == b_tools
        && a.finishes == b.finishes
        && a.material == b.material
        && a.camera == b.camera
        && a.hdr_id == b.hdr_id
        && la.preset_index == lb.preset_index
        && la.light_yaw.to_bits() == lb.light_yaw.to_bits()
        && la.light_pitch.to_bits() == lb.light_pitch.to_bits()
        && la.head_shadow_deg.to_bits() == lb.head_shadow_deg.to_bits()
        && la.hdr_yaw_deg.to_bits() == lb.hdr_yaw_deg.to_bits()
        && la.hdr_follows_camera == lb.hdr_follows_camera
}

/// Submits a trace when the optical input, the frame size or a channel request changed.
fn request_if_needed(
    model: &OpticalModel<'_>,
    c: &mut Controller,
    ready: &ReadyScene<'_>,
    channels: Channels,
    render: &RenderPool,
) {
    // A channel already traced stays valid when its layer is switched off; only a newly
    // requested channel needs a new trace.
    let needs_trace = c.optical.as_ref().is_none_or(|req| {
        !same_optical_input(&req.spec, &req.tools, ready.spec, ready.tools)
            || req.stamp.width != ready.displayed.width
            || req.stamp.height != ready.displayed.height
            || (!req.channels.fire && channels.fire)
            || (!req.channels.scintillation && channels.scintillation)
    });
    if needs_trace {
        clear(model, Status::Updating, "");
        c.cached = None;
        c.failure = None;
        c.completed = None;
        start_pass(model, c, ready, channels, 0, render);
    } else if let Some(req) = c.optical.as_mut()
        && (req.spec != *ready.spec || req.tools.as_slice() != ready.tools)
    {
        // The same optical input under a newer generation (exposure, sample targets).
        req.spec = ready.spec.clone();
        req.tools = ready.tools.to_vec();
    }
}

/// Asks the render pool for pass `pass` of `PASSES` on the live scene.
fn start_pass(
    model: &OpticalModel<'_>,
    c: &mut Controller,
    ready: &ReadyScene<'_>,
    channels: Channels,
    pass: usize,
    render: &RenderPool,
) {
    let Some((edge, samples, _)) = PASSES.get(pass).copied() else {
        return;
    };
    let longest = ready.displayed.width.max(ready.displayed.height).max(1);
    let width = pass_extent(ready.displayed.width, edge, longest);
    let height = pass_extent(ready.displayed.height, edge, longest);
    let camera = [ready.view[0], ready.view[1], ready.view[2], 0.0, 0.0, 0.0];
    let serial = next_serial();
    let old_optical = c.optical.as_ref().map(|req| req.serial);
    match render.request_optical(
        serial,
        camera,
        [width, height],
        samples,
        (channels.fire, channels.scintillation),
    ) {
        Ok(()) => {
            c.optical = Some(Requested {
                spec: ready.spec.clone(),
                tools: ready.tools.to_vec(),
                stamp: ready.displayed,
                channels,
                pass,
                serial,
            });
            if let Some(old) = old_optical {
                layers::resend_if_superseded(&mut c.patterns, render, old);
            }
        }
        Err(error) => {
            c.optical = None;
            record_failure(model, c, &error);
        }
    }
}

/// Publishes the finished pass, or the cached map under a changed presentation. A published
/// draft asks for the refinement of the same input.
fn publish_if_ready(
    model: &OpticalModel<'_>,
    c: &mut Controller,
    ready: &ReadyScene<'_>,
    channels: Channels,
    render: &RenderPool,
    style_changed: bool,
) {
    let requested = c.optical.as_ref().map_or(ready.displayed, |req| req.stamp);
    let taken = c.completed.take();
    let done = taken.filter(|done| {
        c.optical.as_ref().is_some_and(|req| {
            req.serial == done.serial
                && may_publish(
                    req.serial,
                    done.serial,
                    requested,
                    c.displayed,
                    ready.generation,
                    true,
                )
        })
    });
    if let Some(done) = done {
        match done.result {
            Ok(map) => {
                publish(model, c, &map, requested);
                let refine = c.optical.as_ref().is_some_and(|req| req.pass == 0);
                c.cached = Some(map);
                c.failure = None;
                if refine {
                    let spec = c.optical.as_ref().map(|req| req.spec.clone());
                    if let Some(spec) = spec {
                        let next = ReadyScene {
                            spec: &spec,
                            ..*ready
                        };
                        start_pass(model, c, &next, channels, 1, render);
                    }
                }
            }
            Err(error) => record_failure(model, c, &error),
        }
    } else if (style_changed || !model.get_ready())
        && let Some(map) = &c.cached
    {
        publish(model, c, map, requested);
    }
}

/// Shows `map` over the beauty frame `stamp`: the overlay bytes, the summary line and the
/// status `"{w} x {h} - {n} Samples/Pixel"`.
fn publish(model: &OpticalModel<'_>, c: &Controller, map: &OpticalImage, stamp: Displayed) {
    let bytes = optical_rgba_with_extent(map, c.style, [stamp.width, stamp.height]);
    model.set_image(rgba_image(map.width, map.height, &bytes));
    model.set_summary(summary_text(map, c.style.scintillation).into());
    let status = if map.samples > 1 {
        Status::Ready
    } else {
        Status::Draft
    };
    set_status(model, status, &status::pass_detail(map));
    model.set_ready(true);
}

/// Sets the status line as `status::text` spells it.
fn set_status(model: &OpticalModel<'_>, status: Status, detail: &str) {
    model.set_status_text(status::text(status, detail).into());
}

/// Refreshes the map from scratch: "Refresh Diagnostic Map".
fn refresh(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OpticalModel>();
    STATE.with(|cell| {
        let mut c = cell.borrow_mut();
        reset_optical(&mut c);
        hide(&model, &mut c, Status::Updating, "");
    });
    tick(ctx);
}

/// The hover read-out at image fractions `(u, v)`: the shared `hover_text` of the cached map.
fn hover(ctx: &Ctx, u: f32, v: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OpticalModel>();
    if !model.get_ready() {
        return;
    }
    let text = STATE.with(|cell| {
        let c = cell.borrow();
        let names = c.names.as_ref().map(|names| names.labels.as_slice());
        let planes = names.map_or(0, <[String]>::len);
        c.cached
            .as_ref()
            .map(|map| hover_text(map, names, planes, u, v))
    });
    if let Some(text) = text
        && model.get_hover_text().as_str() != text.as_str()
    {
        model.set_hover_text(text.into());
    }
}

/// "Look at This Design": the next ready tick traces the stone's pattern stack once.
fn look_at_design(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OpticalModel>();
    if !model.get_enabled() {
        return;
    }
    let started = STATE.with(|cell| cell.borrow_mut().patterns.begin_look());
    if started {
        model.set_pattern_looking(true);
        tick(ctx);
    }
}
