//! Separate interactive diagnostic layer. The beat on the window thread compares numbers and
//! handles and shows finished pictures; the passes, the coloring and the ray lookups run on
//! workers. Beauty pixels and accumulation are never modified.
pub mod export;
mod labels;
mod paint;
mod pattern_layers;
pub mod snapshot;
mod status;
#[cfg(test)]
mod tests;
mod worker;
use crate::{
    MainWindow, OpticalModel, SolidPreviewModel, ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::window_local::window_local,
};
pub use labels::facet_labels;
use labels::{captured_labels, same_labels};
use paint::{MapKey, MapPaint, Painter, map_painter};
use pleochroma::{color::metrics::OpticalImage, renderer::optical_overlay::OpticalPresentation};
use pleochroma_editor::{
    explore_view::RockLayer,
    guide::viewing_events,
    optical_view::{
        lifecycle::{Displayed, may_publish, record_displayed},
        patterns::NOTE_NO_STONE,
        status::{
            CAMERA_MOVING, SUSPENDED_SOLID, Status, WAITING_FOR_FRAME, failed_pass, pass_detail,
            text,
        },
        text::{hover_text, summary_text},
    },
};
use slint::ComponentHandle;
use snapshot::{OpticalSnapshot, StoneInputs};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use worker::{Channels, Job, MapWorker};
/// How often the overlay looks at its window while it has something to do.
const BEAT_INTERVAL: Duration = Duration::from_millis(40);
window_local! {
    /// The beat of the overlay. It rests while there is nothing to do; [`wake`] starts it again.
    static BEAT: slint::Timer, holds: slint::Timer::running;
}
/// The trace the worker was last asked for.
struct Requested {
    scene: Arc<OpticalSnapshot>,
    /// The beauty frame the trace was requested for; its size decides where it may land.
    stamp: Displayed,
    channels: Channels,
}
/// The newest map the worker traced for the current request.
struct TracedMap {
    map: Arc<OpticalImage>,
    refined: bool,
    /// The beauty frame the map was traced for. The map may be a lower-resolution draft, and
    /// its patterns are laid out on beauty pixels so a draft and its refinement draw the same
    /// hatching.
    beauty: Displayed,
    serial: u64,
}
struct Controller {
    worker: MapWorker,
    serial: u64,
    displayed: Option<Displayed>,
    requested: Option<Requested>,
    traced: Option<TracedMap>,
    painter: Painter<MapKey, MapPaint>,
    /// What the picture in the window shows.
    shown: Option<MapKey>,
    /// The status line last written.
    line: status::Line,
    /// The capture of the latest scene generation. Every input of a capture is part of the
    /// scene generation, so the same generation needs no second capture.
    last_capture: Option<Arc<OpticalSnapshot>>,
    /// The stone of the scene generation it was captured for, or why there is none.
    stone: Option<(u64, Result<Arc<StoneInputs>, String>)>,
    /// Why the last trace failed; shown in place of the scene's limitations until the
    /// next request.
    failure: Option<String>,
    /// Why the traced map has no picture.
    paint_failure: Option<String>,
    style: OpticalPresentation,
    settled: Instant,
    /// The rock layers of this window.
    patterns: pattern_layers::State,
}
impl Controller {
    fn new() -> Self {
        Self {
            worker: MapWorker::new(),
            serial: 0,
            displayed: None,
            requested: None,
            traced: None,
            painter: map_painter(),
            shown: None,
            line: (Status::Off, String::new()),
            paint_failure: None,
            last_capture: None,
            stone: None,
            failure: None,
            style: OpticalPresentation::default(),
            settled: Instant::now(),
            patterns: pattern_layers::State::new(),
        }
    }

    /// Abandons everything in flight and everything cached for the old input.
    fn reset(&mut self) {
        self.serial += 1;
        self.worker.cancel();
        self.requested = None;
        self.failure = None;
        self.drop_map();
    }

    /// Drops the traced map, its picture and why it could not be painted.
    fn drop_map(&mut self) {
        self.traced = None;
        self.painter.forget();
        self.shown = None;
        self.paint_failure = None;
    }
}
/// The controller of one window. The window's `RenderContext` carries it (see
/// [`OverlayState`]), so every window has its own and nothing is global; the lock is taken on
/// the UI thread only, and never while the render context is locked by the same caller.
#[derive(Clone, Default)]
pub struct OverlayHandle(Arc<Mutex<Option<Controller>>>);
impl OverlayHandle {
    fn lock(&self) -> MutexGuard<'_, Option<Controller>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
/// What a window's `RenderContext` holds for the optical overlay: its controller and the facet
/// names registered for the geometry of that window.
#[derive(Default)]
pub struct OverlayState {
    handle: OverlayHandle,
    labels: Option<labels::LabelRecord>,
}
/// Called by both UI image setters with the producer's scene stamp.
///
/// Every frame is shown, including one whose scene generation has already moved on. Such a
/// stale frame only hides the overlay: its stamp is recorded and `tick` refuses to publish
/// against it until a frame of the current generation arrives. A previous map is cleared
/// before the new beauty image can appear.
pub fn displayed(
    ui: &MainWindow,
    ctx: &Mutex<RenderContext>,
    generation: u64,
    width: u32,
    height: u32,
) {
    let handle = RenderContext::lock(ctx).optical_overlay.handle.clone();
    let stamp = Displayed {
        generation,
        width,
        height,
    };
    let mut state = handle.lock();
    let Some(c) = state.as_mut() else {
        return;
    };
    if record_displayed(&mut c.displayed, stamp) {
        let m = ui.global::<OpticalModel>();
        m.set_aspect(width as f32 / height.max(1) as f32);
        hide_for_update(ui, c);
        // A frame can land after the beat came to rest; it must not leave "Updating".
        if m.get_enabled() {
            wake();
        }
    }
    drop(state);
}
/// Stores `map` as the traced one of this window, as a finished pass does, for the harness and
/// the tests of the pointer read-out. Without a controller it does nothing.
#[cfg(any(test, feature = "ui-harness"))]
pub fn seed_map(ctx: &Mutex<RenderContext>, map: OpticalImage) {
    let handle = RenderContext::lock(ctx).optical_overlay.handle.clone();
    if let Some(c) = handle.lock().as_mut() {
        c.traced = Some(TracedMap {
            beauty: Displayed {
                generation: 0,
                width: map.width,
                height: map.height,
            },
            refined: true,
            serial: 0,
            map: Arc::new(map),
        });
    }
}
/// Hides the overlay and sets the status line; a repeat of what is already shown writes nothing.
fn clear(ui: &MainWindow, c: &mut Controller, status: Status, detail: &str) {
    let m = ui.global::<OpticalModel>();
    // Both are asked of the model: the pointer handler writes them too.
    if m.get_ready() {
        m.set_ready(false);
    }
    if !m.get_hover_text().is_empty() {
        m.set_hover_text("".into());
    }
    status::set(ui, &mut c.line, status, detail);
}
/// Whether the overlay is on and lies on a picture: the Path-Traced view, alone or beside Solid.
fn is_shown(ui: &MainWindow) -> bool {
    ui.global::<OpticalModel>().get_enabled()
        && matches!(ui.global::<SolidPreviewModel>().get_view_mode(), 1 | 2)
}
/// The map on screen is out of date: hides it and says that a new one is coming. An overlay that
/// is off or not shown has nothing to hide, and its status line stays.
fn hide_for_update(ui: &MainWindow, c: &mut Controller) {
    if is_shown(ui) {
        clear(ui, c, Status::Updating, "");
    }
}
/// Capture once for exports; the worker never reads mutable UI properties.
pub fn presentation(ui: &MainWindow) -> OpticalPresentation {
    let m = ui.global::<OpticalModel>();
    OpticalPresentation {
        layers: [
            m.get_windowing(),
            m.get_extinction(),
            m.get_brilliance(),
            m.get_fire(),
        ],
        opacity: m.get_opacity(),
        map_mode: m.get_map_mode(),
        high_contrast: ui.global::<crate::PreferencesModel>().get_high_contrast(),
        scintillation: m.get_scintillation(),
    }
}
/// The overlay is Off, or enabled but not shown (hidden tab, Solid view): nothing is
/// traced and nothing is displayed. An Off overlay never takes the render lock.
fn inactive(ui: &MainWindow, c: &mut Controller, enabled: bool) {
    if c.requested.take().is_some() {
        c.serial += 1;
        c.worker.cancel();
        c.drop_map();
    }
    c.last_capture = None;
    let (status, detail) = if enabled {
        (Status::Suspended, SUSPENDED_SOLID)
    } else {
        (Status::Off, "")
    };
    let m = ui.global::<OpticalModel>();
    if m.get_ready() || c.line.0 != status || c.line.1 != detail {
        m.set_image(slint::Image::default());
        clear(ui, c, status, detail);
    }
}
/// What `tick` needs once the scene is known and a matching beauty frame is on screen.
struct Ready {
    scene: Arc<OpticalSnapshot>,
    displayed: Displayed,
    generation: u64,
}
/// The capture of the current scene generation, reused while the generation holds.
fn current_scene(
    c: &mut Controller,
    ctx: &mut RenderContext,
    generation: u64,
) -> Result<Arc<OpticalSnapshot>, String> {
    if let Some(reason) = OpticalSnapshot::refusal(ctx) {
        c.last_capture = None;
        return Err(reason);
    }
    let labels = captured_labels(ctx);
    if let Some(scene) = c.last_capture.as_mut()
        && scene.generation == generation
    {
        // The solid worker can publish facet names after the capture; names are the one
        // part of a capture that moves without a new scene generation.
        if !same_labels(scene.labels.as_ref(), labels.as_ref()) {
            Arc::make_mut(scene).labels = labels;
        }
        return Ok(Arc::clone(scene));
    }
    let stone = current_stone(c, ctx, generation)?;
    let scene = Arc::new(OpticalSnapshot::of_stone(ctx, stone));
    c.last_capture = Some(Arc::clone(&scene));
    Ok(scene)
}
/// The stone of scene generation `generation`, captured once and kept while it stays the same
/// stone, so two holders compare pointers.
fn current_stone(
    c: &mut Controller,
    ctx: &RenderContext,
    generation: u64,
) -> Result<Arc<StoneInputs>, String> {
    // An unresolved material moves no scene generation, so the refusal is asked every time.
    if let Some(reason) = StoneInputs::refusal(ctx) {
        return Err(reason);
    }
    if let Some((kept_generation, kept)) = &c.stone
        && *kept_generation == generation
    {
        return kept.clone();
    }
    let answer = match (StoneInputs::capture(ctx).map(Arc::new), &c.stone) {
        (Ok(new), Some((_, Ok(kept)))) if kept.same_stone(&new) => Ok(Arc::clone(kept)),
        (new, _) => new,
    };
    c.stone = Some((generation, answer.clone()));
    answer
}
/// The stone of this moment. A stale trace has none: the planes in the window are not the
/// design's any more.
fn stone_now(
    c: &mut Controller,
    ctx: &RenderContext,
    generation: u64,
    trace_stale: bool,
) -> Result<Arc<StoneInputs>, String> {
    if trace_stale {
        return Err(NOTE_NO_STONE.to_owned());
    }
    current_stone(c, ctx, generation)
}
/// The press of "Look at This Design": starts the look, or says under the button why not.
fn press_look(ui: &MainWindow, c: &mut Controller, ctx: &Mutex<RenderContext>) {
    let trace_stale = ui.global::<ViewportModel>().get_trace_stale();
    let stone = {
        let mut ctx = RenderContext::lock(ctx);
        let generation = ctx.scene_generation();
        let stone = stone_now(c, &ctx, generation, trace_stale);
        drop(ctx);
        stone
    };
    c.patterns.look(stone);
    pattern_layers::show_state(ui, &mut c.patterns);
}
/// The link of a layer: looks at the design with `layer` to switch on when the look lands. While
/// another stone is on the picture the layer waits for the design to claim it.
fn press_layer(ui: &MainWindow, c: &mut Controller, ctx: &Mutex<RenderContext>, layer: RockLayer) {
    let trace_stale = ui.global::<ViewportModel>().get_trace_stale();
    let mut guard = RenderContext::lock(ctx);
    let owner = guard.planes_owner;
    if matches!(owner, PlanesOwner::Editor { .. }) {
        let generation = guard.scene_generation();
        let stone = stone_now(c, &guard, generation, trace_stale);
        drop(guard);
        c.patterns.look_for(stone, layer);
    } else {
        drop(guard);
        c.patterns.wait_for_design(layer, owner);
    }
    pattern_layers::show_state(ui, &mut c.patterns);
}
/// Starts the look a layer waited with, now that the design holds the picture. A design that
/// does not solve gives a refusal, and the panel says why.
fn start_waiting_look(c: &mut Controller, ctx: &mut RenderContext, trace_stale: bool) {
    if let Some(layer) = c.patterns.design_arrived(ctx.planes_owner) {
        let generation = ctx.scene_generation();
        let stone = stone_now(c, ctx, generation, trace_stale);
        c.patterns.look_for(stone, layer);
    }
}
/// Everything up to a capture of the current scene on a matching beauty frame; `None`
/// (with the overlay hidden and the reason shown) while any of that is missing.
fn ready_scene(ui: &MainWindow, c: &mut Controller, ctx: &mut RenderContext) -> Option<Ready> {
    let m = ui.global::<OpticalModel>();
    if ui.global::<ViewportModel>().get_trace_stale() {
        c.reset();
        clear(ui, c, Status::Unavailable, "Solve the Current Design");
        return None;
    }
    let generation = ctx.scene_generation();
    if ctx.holds.camera_moving {
        c.reset();
        c.settled = Instant::now();
        clear(ui, c, Status::Updating, CAMERA_MOVING);
        return None;
    }
    let Some(displayed) = c.displayed.filter(|d| d.generation == generation) else {
        // Hide immediately, but retain the bounded cached/requested data until
        // the new beauty frame arrives. Exposure and sample-target changes
        // advance its generation without changing the optical input. The
        // comparison in `request_if_needed` either reuses that data or supersedes its serial.
        clear(ui, c, Status::Updating, WAITING_FOR_FRAME);
        return None;
    };
    match current_scene(c, ctx, generation) {
        Ok(scene) => Some(Ready {
            scene,
            displayed,
            generation,
        }),
        Err(reason) => {
            c.reset();
            clear(ui, c, Status::Unavailable, "");
            if m.get_limitations().as_str() != reason {
                m.set_limitations(reason.into());
            }
            None
        }
    }
}
/// What [`request_if_needed`] did about the input of this beat.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// Nothing new to trace.
    Current,
    /// A new input that has not settled for 120 ms.
    Settling,
    /// Traced from now on.
    Sent,
    /// The worker's thread was refused.
    Refused,
}
/// Submits a trace when the optical input, the frame size or a channel request changed.
fn request_if_needed(
    c: &mut Controller,
    scene: &Arc<OpticalSnapshot>,
    displayed: Displayed,
    channels: Channels,
) -> Asked {
    // A channel already traced stays valid when its layer is switched off; only a newly
    // requested channel needs a new trace.
    let needs_trace = c.requested.as_ref().is_none_or(|r| {
        !(Arc::ptr_eq(&r.scene, scene) || r.scene.same_input(scene))
            || r.stamp.width != displayed.width
            || r.stamp.height != displayed.height
            || (!r.channels.fire && channels.fire)
            || (!r.channels.scintillation && channels.scintillation)
    });
    if !needs_trace {
        // The same optical input under a newer generation (exposure, sample targets) or
        // with newly published facet names: attribution must not need a second trace.
        if let Some(requested) = c.requested.as_mut()
            && !Arc::ptr_eq(&requested.scene, scene)
        {
            requested.scene = Arc::clone(scene);
        }
        return Asked::Current;
    }
    // What failed or was traced before says nothing about the new input.
    c.failure = None;
    c.traced = None;
    c.paint_failure = None;
    if c.settled.elapsed().as_millis() < 120 {
        return Asked::Settling;
    }
    c.serial += 1;
    let submitted = c.worker.submit(Job {
        serial: c.serial,
        scene: Arc::clone(scene),
        width: displayed.width,
        height: displayed.height,
        channels,
    });
    // Remembered after a refusal too, so the next beat does not ask again.
    c.requested = Some(Requested {
        scene: Arc::clone(scene),
        stamp: displayed,
        channels,
    });
    match submitted {
        Ok(()) => Asked::Sent,
        Err(sentence) => {
            c.failure = Some(sentence);
            Asked::Refused
        }
    }
}
/// Remembers why the pass failed; it is shown in place of the scene's limitations until the
/// next request.
fn record_failure(c: &mut Controller, error: &impl std::fmt::Display) {
    c.failure = Some(failed_pass(&error.to_string()));
}
/// Takes the worker's answer when it may still be shown: a map is kept as the traced one, a
/// failed pass is returned as its text.
fn take_pass(c: &mut Controller, displayed: Displayed, generation: u64) -> Option<String> {
    let requested = c.requested.as_ref().map_or(displayed, |r| r.stamp);
    // `tick` only gets here while the overlay is enabled and shown.
    let done = c
        .worker
        .take()
        .filter(|r| may_publish(c.serial, r.serial, requested, c.displayed, generation, true))?;
    match done.result {
        Ok(map) => {
            c.traced = Some(TracedMap {
                map,
                refined: done.refined,
                beauty: requested,
                serial: done.serial,
            });
            None
        }
        Err(error) => Some(error),
    }
}
/// Asks the painter for the picture of the traced map and shows it when it is there; until then
/// the old one stays.
///
/// # Errors
///
/// Why the traced map has no picture.
fn show_map(ui: &MainWindow, c: &mut Controller) -> Result<(), String> {
    let Some(traced) = &c.traced else {
        return Ok(());
    };
    let key = MapKey {
        serial: traced.serial,
        refined: traced.refined,
        style: c.style,
        extent: [traced.beauty.width, traced.beauty.height],
    };
    let job = || MapPaint {
        map: Arc::clone(&traced.map),
    };
    let Some(pixels) = c.painter.want(&key, job)? else {
        return Ok(());
    };
    let m = ui.global::<OpticalModel>();
    if c.shown != Some(key) || !m.get_ready() {
        m.set_image(crate::bridge::pixel_buffer::rgba_image(pixels));
        m.set_summary(summary_text(&traced.map, c.style.scintillation).into());
        let status = if traced.refined {
            Status::Ready
        } else {
            Status::Draft
        };
        status::set(ui, &mut c.line, status, &pass_detail(&traced.map));
        m.set_ready(true);
        c.shown = Some(key);
    }
    Ok(())
}
/// Keeps a failure on screen, in every beat: the status, and its reason in the line of the
/// limitations.
fn show_outcome(ui: &MainWindow, c: &mut Controller, scene: &OpticalSnapshot) {
    let failure = c.failure.clone().or_else(|| c.paint_failure.clone());
    if failure.is_some() {
        clear(ui, c, Status::Unavailable, "");
    }
    let shown = failure.as_deref().unwrap_or(&scene.limitations);
    let m = ui.global::<OpticalModel>();
    if m.get_limitations().as_str() != shown {
        m.set_limitations(shown.into());
    }
}
fn tick(ui: &MainWindow, handle: &OverlayHandle, ctx: &Arc<Mutex<RenderContext>>) -> Beat {
    handle
        .lock()
        .as_mut()
        .map_or(Beat::Rest, |c| tick_controller(ui, c, ctx))
}
/// A beat of an overlay that is off or not shown; the look, if one runs, is still shown.
fn rest(ui: &MainWindow, c: &mut Controller, enabled: bool) -> Beat {
    inactive(ui, c, enabled);
    pattern_layers::show_state(ui, &mut c.patterns);
    after_beat(false, c.patterns.busy())
}
fn tick_controller(ui: &MainWindow, c: &mut Controller, ctx: &Arc<Mutex<RenderContext>>) -> Beat {
    let m = ui.global::<OpticalModel>();
    c.patterns.poll();
    if !m.get_enabled() {
        c.patterns.forget_wanted();
        return rest(ui, c, false);
    }
    let trace_stale = ui.global::<ViewportModel>().get_trace_stale();
    let mut ctx = RenderContext::lock(ctx);
    start_waiting_look(c, &mut ctx, trace_stale);
    if ctx.engine.is_ray() || !ctx.suspend.tab_visible || !is_shown(ui) {
        drop(ctx);
        return rest(ui, c, true);
    }
    // The stone is compared outside the refusals of the map: a look needs none of them.
    if !ctx.holds.camera_moving {
        let generation = ctx.scene_generation();
        if let Ok(stone) = stone_now(c, &ctx, generation, trace_stale) {
            c.patterns.keep_current(&stone);
        }
    }
    let ready = ready_scene(ui, c, &mut ctx);
    drop(ctx);
    pattern_layers::show_state(ui, &mut c.patterns);
    let Some(Ready {
        scene,
        displayed,
        generation,
    }) = ready
    else {
        return after_beat(true, c.patterns.busy());
    };
    let style = presentation(ui);
    pattern_layers::draw(
        ui,
        &mut c.patterns,
        &scene,
        [displayed.width, displayed.height],
        &style,
    );
    let channels = Channels {
        fire: style.layers[3],
        scintillation: style.scintillation,
    };
    let asked = request_if_needed(c, &scene, displayed, channels);
    if matches!(asked, Asked::Settling | Asked::Sent) {
        clear(ui, c, Status::Updating, "");
    }
    if asked != Asked::Settling && c.failure.is_none() {
        c.style = style;
        match take_pass(c, displayed, generation) {
            Some(error) => record_failure(c, &error),
            None => c.paint_failure = show_map(ui, c).err(),
        }
    }
    show_outcome(ui, c, &scene);
    after_beat(true, c.patterns.busy())
}
/// The shared hover read-out for `map`, with the names of the scene it was traced for. A
/// scene without registered names still tells concave tool surfaces from facets.
fn hover_read_out(map: &OpticalImage, scene: Option<&OpticalSnapshot>, u: f32, v: f32) -> String {
    let labels = scene.map(|s| s.labels.as_deref().map_or(&[][..], Vec::as_slice));
    hover_text(map, labels, scene.map_or(0, |s| s.stone.planes.len()), u, v)
}
/// What one timer beat decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beat {
    Continue,
    /// Nothing to do until something wakes the overlay; the controller stays.
    Rest,
    /// The window is gone: the controller is dropped (its worker closes) and the timer stops.
    Stop,
}
/// The beat goes on while the overlay is shown, a look runs or a layer waits for the design.
const fn after_beat(shown: bool, busy: bool) -> Beat {
    if shown || busy {
        Beat::Continue
    } else {
        Beat::Rest
    }
}
/// One beat of the polling timer. `ui` is `None` once the window is gone.
fn beat(ui: Option<&MainWindow>, handle: &OverlayHandle, ctx: &Arc<Mutex<RenderContext>>) -> Beat {
    ui.map_or_else(
        || {
            handle.lock().take();
            Beat::Stop
        },
        |ui| tick(ui, handle, ctx),
    )
}
/// Lets the overlay look at its window again. It does nothing before `setup` and after the
/// window was released.
pub fn wake() {
    BEAT.with(|timer| {
        if !timer.running() {
            timer.restart();
        }
    });
}
/// Whether the beat of this window runs.
#[cfg(any(test, feature = "ui-harness"))]
#[must_use]
pub fn beat_runs() -> bool {
    BEAT.peek(slint::Timer::running)
}
/// Installs the overlay of this window: its controller in the render context, and one timer
/// that rests while the overlay is off or hidden, in the state of the window. The workers start
/// with their first request.
pub fn setup(ui: &MainWindow, ctx: &Arc<Mutex<RenderContext>>) {
    let handle = RenderContext::lock(ctx).optical_overlay.handle.clone();
    *handle.lock() = Some(Controller::new());
    // What the new controller takes as written, also when a window is set up twice.
    ui.global::<OpticalModel>()
        .set_status(text(Status::Off, "").into());
    let weak = ui.as_weak();
    // Held weakly, so a resting timer keeps no scene alive.
    let beat_ctx = Arc::downgrade(ctx);
    let beat_handle = handle.clone();
    BEAT.with(|timer| {
        timer.start(slint::TimerMode::Repeated, BEAT_INTERVAL, move || {
            let next = beat_ctx.upgrade().map_or(Beat::Stop, |ctx| {
                beat(weak.upgrade().as_ref(), &beat_handle, &ctx)
            });
            if next != Beat::Continue {
                BEAT.with(slint::Timer::stop);
            }
        });
    });
    let enabled_weak = ui.as_weak();
    ui.global::<OpticalModel>()
        .on_enabled_changed(move |enabled| {
            // A lesson waits for this event.
            if enabled {
                crate::gui::tutorial_events::raise_weak(
                    &enabled_weak,
                    viewing_events::OPTICAL_DIAGNOSTICS_ENABLED,
                );
            }
            wake();
        });
    let refresh_weak = ui.as_weak();
    let refresh_handle = handle.clone();
    ui.global::<OpticalModel>().on_refresh(move || {
        if let Some(ui) = refresh_weak.upgrade()
            && let Some(c) = refresh_handle.lock().as_mut()
        {
            c.reset();
            hide_for_update(&ui, c);
        }
        wake();
    });
    let invalid_weak = ui.as_weak();
    let invalid_handle = handle.clone();
    ui.global::<OpticalModel>().on_invalidate(move || {
        if let Some(ui) = invalid_weak.upgrade()
            && let Some(c) = invalid_handle.lock().as_mut()
        {
            hide_for_update(&ui, c);
        }
        wake();
    });
    let hover_weak = ui.as_weak();
    let hover_handle = handle.clone();
    ui.global::<OpticalModel>().on_hover(move |u, v| {
        let Some(ui) = hover_weak.upgrade() else {
            return;
        };
        let m = ui.global::<OpticalModel>();
        if !m.get_ready() {
            return;
        }
        let state = hover_handle.lock();
        if let Some(c) = state.as_ref()
            && let Some(traced) = &c.traced
        {
            let scene = c.requested.as_ref().map(|r| &*r.scene);
            m.set_hover_text(hover_read_out(&traced.map, scene, u, v).into());
        }
    });
    wire_look(ui, handle, ctx);
}
/// Answers the two presses that start a look: the button and the link of a layer.
fn wire_look(ui: &MainWindow, handle: OverlayHandle, ctx: &Arc<Mutex<RenderContext>>) {
    let layer_weak = ui.as_weak();
    let layer_ctx = ctx.clone();
    let layer_handle = handle.clone();
    ui.global::<OpticalModel>().on_show_layer(move |code| {
        let Some(layer) = RockLayer::from_code(code) else {
            return;
        };
        if let Some(ui) = layer_weak.upgrade()
            && let Some(c) = layer_handle.lock().as_mut()
        {
            press_layer(&ui, c, &layer_ctx, layer);
        }
        wake();
    });
    let look_weak = ui.as_weak();
    let look_ctx = ctx.clone();
    ui.global::<OpticalModel>().on_look_at_design(move || {
        if let Some(ui) = look_weak.upgrade()
            && let Some(c) = handle.lock().as_mut()
        {
            press_look(&ui, c, &look_ctx);
        }
        wake();
    });
}
