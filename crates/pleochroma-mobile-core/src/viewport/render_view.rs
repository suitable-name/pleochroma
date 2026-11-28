//! The Render mode's decisions, kept apart from Slint so they can be tested natively.
//!
//! - [`trace_size`]: the raster the trace is drawn at (long edge 512 px on a phone, 768 px
//!   on a larger window, 384 px in battery saver; the Solid view's minimum aspect);
//! - [`RenderDriver`] and [`maintain`]: when the trace starts, restarts and stops, and why
//!   it could not start. A drag of the camera or the light cancels it once and restarts it
//!   once after the finger lifts (see [`render_drag`](super::render_drag)); [`live_solid`]
//!   says when the picture area shows the Solid raster at the live pose meanwhile;
//! - [`status_line`] and [`progress_fraction`]: what the overlay says about the trace;
//! - [`LightDrag`] and [`drag_light`]: one finger moving the light instead of the camera;
//! - the export options: [`size_options`], [`spp_options`], [`export_request`],
//!   [`ExportEstimate`] and [`export_file_name`].

use std::time::Duration;

use pleochroma::diag::{Engine, PrepareStep};
use pleochroma_solid::preview::view::with_min_aspect;

mod restart_probe;
use restart_probe::RestartProbe;

use super::{
    frame::{MIN_EDGE, SOLID_MIN_ASPECT},
    render_drag::Gate,
};
use crate::{
    app_state::AppState,
    design_props::{LightValues, lighting_view, set_light_values},
    diagnostics::exit::CacheDecision,
    layout::Destination,
    render::{
        self, ExportColorSpace, ExportRequest, PROBE_WAIT_SENTENCE, PauseReason, RenderStatus,
        RenderView,
    },
    settings::{LightingSettings, RenderQuality, RenderSettings},
};

/// Seconds in one preparing step after which the offer to use the CPU appears.
pub const LONG_STEP_OFFER_S: u32 = 45;
/// How often the driver asks again while the GPU probe holds the render back.
pub const PROBE_POLL: Duration = Duration::from_millis(500);

/// The trace raster's long edge on a compact window, in px.
pub const TRACE_EDGE_COMPACT: u32 = 512;
/// The trace raster's long edge on a larger window, in px.
pub const TRACE_EDGE_LARGE: u32 = 768;
/// The trace raster's long edge in battery saver, in px.
pub const TRACE_EDGE_BATTERY_SAVER: u32 = 384;
/// The shortest interval between two trace restarts while a finger is down.
pub const DRAG_RESTART_INTERVAL: Duration = Duration::from_millis(150);
/// Degrees of light azimuth per logical px of horizontal drag.
pub const AZIMUTH_DEG_PER_PX: f32 = 0.4;
/// Degrees of light elevation per logical px of vertical drag (dragging up raises it).
pub const ELEVATION_DEG_PER_PX: f32 = 0.3;
/// The export sizes the sheet offers (long edge in px), before the settings' cap.
pub const SIZE_PRESETS: [u32; 2] = [512, 1024];
/// The export sample counts the sheet offers, before the settings' cap.
pub const SPP_PRESETS: [u32; 3] = [64, 128, 256];

/// The trace raster for a viewport of `view` logical px.
///
/// The view's aspect with the long edge capped (see the constants), and never narrower than
/// the Solid raster's minimum aspect: the camera's field of view is vertical, so a narrower
/// raster would crop the stone's sides.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the edges are small, rounded, positive and at most the long edge"
)]
pub fn trace_size(view: (f32, f32), compact: bool, battery_saver: bool) -> (u32, u32) {
    let long_edge = if battery_saver {
        TRACE_EDGE_BATTERY_SAVER
    } else if compact {
        TRACE_EDGE_COMPACT
    } else {
        TRACE_EDGE_LARGE
    };
    let long = long_edge as f32;
    let (width, height) = (view.0.max(1.0), view.1.max(1.0));
    let (raster_w, raster_h) = if width >= height {
        (long, long * height / width)
    } else {
        (long * width / height, long)
    };
    let clamp = |edge: f32| (edge.round() as u32).clamp(MIN_EDGE, long_edge);
    with_min_aspect(
        (clamp(raster_w), clamp(raster_h)),
        SOLID_MIN_ASPECT,
        MIN_EDGE,
    )
}

/// Which touches are down on the picture; the restart gate coalesces while any is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TouchState {
    pointer: bool,
    pinch: bool,
}

impl TouchState {
    /// A single pointer (finger or mouse button) went down or up.
    pub const fn set_pointer(&mut self, down: bool) {
        self.pointer = down;
    }

    /// A two-finger pinch began or ended.
    pub const fn set_pinch(&mut self, down: bool) {
        self.pinch = down;
    }

    /// Whether any touch is down.
    #[must_use]
    pub const fn is_down(self) -> bool {
        self.pointer || self.pinch
    }
}

/// What the restart gate decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateDecision {
    /// Start the trace now.
    Start,
    /// Too soon after the last start: ask again after this long.
    Wait(Duration),
}

/// Limits restarts while a finger is down to one per [`DRAG_RESTART_INTERVAL`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RestartGate {
    last_start: Option<Duration>,
}

impl RestartGate {
    /// Whether a restart may happen at `now` (the time since the app started).
    #[must_use]
    pub fn decide(&self, now: Duration, touching: bool) -> GateDecision {
        if !touching {
            return GateDecision::Start;
        }
        self.last_start.map_or(GateDecision::Start, |last| {
            let due = last + DRAG_RESTART_INTERVAL;
            due.checked_sub(now)
                .filter(|wait| !wait.is_zero())
                .map_or(GateDecision::Start, GateDecision::Wait)
        })
    }

    /// Records a start at `now`.
    pub const fn started(&mut self, now: Duration) {
        self.last_start = Some(now);
    }
}

/// What the trace was started with, to notice a change the engine cannot see (the view's
/// size, the sample target).
#[derive(Debug, Clone, PartialEq, Eq)]
struct RunKey {
    size: (u32, u32),
    target_spp: u32,
}

/// What a start attempt failed on; retried only when one of these changed.
#[derive(Debug, Clone, PartialEq)]
struct BlockKey {
    generation: u64,
    solved: bool,
    material: String,
    lighting: LightingSettings,
}

/// What [`maintain`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Maintain {
    /// Nothing to do: the trace is current (or the Render mode is not on show).
    Idle,
    /// A new trace epoch was started.
    Started,
    /// A restart is due but too soon after the last one (or the pose has not rested since
    /// the finger went up): call again after this long.
    Wait(Duration),
    /// A finger is moving the camera or the light: the trace is cancelled and nothing
    /// starts until it lifts. Nothing to schedule; the release asks again.
    Held,
    /// The trace could not start; the sentence says why. Not retried until the design,
    /// its solve, the material or the lighting changes.
    Blocked(String),
    /// The Render mode went off show and the trace was stopped.
    Stopped,
}

/// The pauses before the driver starts a trace again that died while running, one per try.
pub const FAILURE_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
];

/// What [`FailureRetry::decide`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryStep {
    /// Start a new trace now.
    Now,
    /// Ask again after this long.
    Wait(Duration),
    /// The tries are used up: the failure stays on show until the user retries or the
    /// scene changes.
    GiveUp,
}

/// Paces the restarts of a trace that died while running, so a render thread that panics on
/// every epoch does not loop at the poll rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FailureRetry {
    used: usize,
    due: Option<Duration>,
}

impl FailureRetry {
    /// Forgets the tries once a trace has shown that it runs (a merged pass or the end).
    pub fn note(&mut self, status: &RenderStatus) {
        let healthy = match status {
            RenderStatus::Tracing { samples, .. } => *samples > 0,
            RenderStatus::Done { .. } => true,
            // A render still preparing has not shown that it runs.
            RenderStatus::Idle
            | RenderStatus::Paused(_)
            | RenderStatus::Failed(_)
            | RenderStatus::Preparing { .. } => false,
        };
        if healthy {
            *self = Self::default();
        }
    }

    /// Whether to start again at `now`.
    pub fn decide(&mut self, now: Duration) -> RetryStep {
        let Some(delay) = FAILURE_RETRY_DELAYS.get(self.used) else {
            return RetryStep::GiveUp;
        };
        let due = *self.due.get_or_insert(now + *delay);
        if now >= due {
            self.used += 1;
            self.due = None;
            RetryStep::Now
        } else {
            RetryStep::Wait(due.saturating_sub(now))
        }
    }
}

/// Starts, restarts and stops the trace for the Render mode. Kept in
/// [`ViewportState::driver`](super::ViewportState::driver); see [`maintain`].
#[derive(Debug, Default)]
pub struct RenderDriver {
    gate: RestartGate,
    active: bool,
    running: Option<RunKey>,
    /// The scene inputs of the last start attempt (successful or not) or of the last
    /// "nothing changed" answer: while the state still matches it, the poll skips the
    /// scene description `render::needs_restart` would build (see [`RestartProbe`]).
    last_probe: Option<RestartProbe>,
    blocked: Option<(BlockKey, String)>,
    retry: FailureRetry,
    /// A traced picture of this run is on screen (the probe gate words differ with one).
    picture_shown: bool,
}

impl RenderDriver {
    /// Whether this driver started a trace that it has not stopped.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Whether a traced picture is on screen.
    #[must_use]
    pub const fn has_picture(&self) -> bool {
        self.picture_shown
    }

    /// Forgets the run, the last start attempt and the failed tries, so the next
    /// [`maintain`] starts a new trace even when the scene did not change.
    fn forget_run(&mut self) {
        self.running = None;
        self.last_probe = None;
        self.blocked = None;
        self.retry = FailureRetry::default();
    }

    /// Why the last start attempt failed, while that still holds.
    #[must_use]
    pub fn blocked_message(&self) -> Option<&str> {
        self.blocked.as_ref().map(|(_, message)| message.as_str())
    }

    /// A drag moved the camera or the light: cancels the running trace once (flags only, no
    /// join) so the workers leave the cores to the UI, and drops the run key so that the
    /// next start is a start.
    fn hold(&mut self, state: &mut AppState) {
        if !state.viewport.render_live.is_stopped() {
            state.render.stop();
            self.running = None;
            self.last_probe = None;
            state.viewport.render_live.mark_stopped();
        }
    }

    /// The live render is not wanted: stops a running trace and forgets the run.
    fn stop_unwanted(&mut self, state: &mut AppState) -> Maintain {
        state.viewport.render_live.reset();
        self.picture_shown = false;
        if self.active {
            state.render.stop();
            self.active = false;
            self.running = None;
            self.last_probe = None;
            return Maintain::Stopped;
        }
        Maintain::Idle
    }

    fn step(&mut self, state: &mut AppState, now: Duration, touching: bool) -> Maintain {
        if !wants(state) {
            return self.stop_unwanted(state);
        }
        // A drag in progress (camera or light) never builds a scene or starts an epoch.
        state.viewport.render_live.stamp(now);
        match state.viewport.render_live.gate(now, touching) {
            Gate::Hold => {
                self.hold(state);
                return Maintain::Held;
            }
            Gate::Wait(delay) => {
                self.hold(state);
                return Maintain::Wait(delay);
            }
            Gate::Idle | Gate::Go => {}
        }
        // While the GPU probe runs nothing starts: the ask is remembered and the driver asks
        // again soon. When the probe has ended the remembered start runs (the run is forgotten
        // so the scene comparison below cannot call the stopped render current).
        if state.render.held_by_probe() {
            state.render.note_start_asked();
            self.forget_run();
            return Maintain::Wait(PROBE_POLL);
        }
        state.render.resume_after_probe();
        if state.render.take_restart_wanted() {
            self.forget_run();
        }
        let owes = state.viewport.render_live.owes_restart();
        let compact = state.window_class == crate::layout::WindowClass::Compact;
        let size = trace_size(
            state.viewport.view_size,
            compact,
            state.settings.battery_saver,
        );
        let run_key = RunKey {
            size,
            target_spp: render::live_target_spp(state),
        };
        // A trace that died while running (a render thread panicked) is not "current" even
        // though the scene did not change: it starts again, after a short pause that grows,
        // and gives up after a few tries (the Retry chip still starts it by hand).
        let failed = state.render.run_failed();
        self.retry.note(&state.render.status());
        let mut retrying = false;
        if failed && !owes {
            match self.retry.decide(now) {
                RetryStep::Wait(delay) => return Maintain::Wait(delay),
                RetryStep::GiveUp => return Maintain::Idle,
                RetryStep::Now => retrying = true,
            }
        }
        // A moved camera or light is known to need a restart: skip the scene comparison (it
        // describes the whole scene on the UI thread). So is an unchanged state: the probe
        // compares the few inputs the description reads, and only a changed one pays for
        // the full comparison (whose "nothing changed" answer refreshes the probe).
        if !owes && !retrying && self.running.as_ref() == Some(&run_key) {
            if self
                .last_probe
                .as_ref()
                .is_some_and(|probe| !probe.differs_from_state(state))
            {
                return Maintain::Idle;
            }
            if !render::needs_restart(state) {
                self.last_probe = Some(RestartProbe::of(state));
                return Maintain::Idle;
            }
        }
        let key = block_key(state);
        if let Some((blocked, message)) = &self.blocked
            && *blocked == key
        {
            state.viewport.render_live.abandoned();
            return Maintain::Blocked(message.clone());
        }
        match self.gate.decide(now, touching) {
            GateDecision::Wait(delay) => Maintain::Wait(delay),
            GateDecision::Start => {
                let view = RenderView {
                    width: size.0,
                    height: size.1,
                };
                let started = render::start(state, view);
                // The attempt's inputs, whether it worked or not: `needs_restart` compares
                // against the attempt either way.
                self.last_probe = Some(RestartProbe::of(state));
                match started {
                    Ok(epoch) => {
                        self.gate.started(now);
                        self.active = true;
                        self.running = Some(run_key);
                        self.blocked = None;
                        let camera = state.viewport.camera;
                        state.viewport.render_live.started(epoch, camera);
                        Maintain::Started
                    }
                    Err(message) => {
                        self.blocked = Some((key, message.clone()));
                        state.viewport.render_live.abandoned();
                        Maintain::Blocked(message)
                    }
                }
            }
        }
    }
}

/// What a failed start is keyed on.
fn block_key(state: &AppState) -> BlockKey {
    let generation = state.session.current_generation();
    BlockKey {
        generation,
        solved: state.solve.current_tiers(generation).is_some(),
        material: state.settings.material_name.clone(),
        lighting: state.settings.lighting.clone(),
    }
}

/// Whether the Render mode is on show and wants a trace: the mode is chosen, the Design
/// destination is up, there is a design and the viewport has a size.
#[must_use]
pub fn wants(state: &AppState) -> bool {
    state.viewport.mode.is_render()
        && state.destination == Destination::Design
        && state.document.has_design(&state.session.design)
        && state.viewport.view_size.0 >= 1.0
        && state.viewport.view_size.1 >= 1.0
}

/// Whether the Render mode shows the Solid raster at the live pose instead of the traced
/// picture.
///
/// That is the case when the camera moved and the traced picture of the new pose has not
/// landed yet. It needs a solve: without one the status text is shown instead.
#[must_use]
pub fn live_solid(state: &AppState) -> bool {
    let generation = state.session.current_generation();
    state.viewport.mode.is_render()
        && state.viewport.render_live.solid()
        && state.solve.current_tiers(generation).is_some()
}

/// Whether the traced picture shows a light that has since moved, so it is dimmed.
///
/// That is the case while the Light chip is on and a light drag owes a trace that has not
/// started, or whose first pass has not merged yet. The dial shows where the light is. The
/// Solid raster shown for a camera move is never dimmed.
#[must_use]
pub fn light_picture_stale(state: &AppState) -> bool {
    let live = &state.viewport.render_live;
    state.viewport.mode.is_render()
        && state.viewport.light_drag.on
        && !live.solid()
        && (live.owes_restart()
            || matches!(
                state.render.status(),
                RenderStatus::Tracing { samples: 0, .. } | RenderStatus::Preparing { .. }
            ))
}

/// A traced frame of `epoch` was put on screen. Returns whether the Solid raster gave way to
/// it, so the viewport must be pushed again.
pub fn frame_landed(state: &mut AppState, epoch: u64) -> bool {
    state.viewport.driver.picture_shown = true;
    let camera = state.viewport.camera;
    state.viewport.render_live.frame_landed(epoch, camera)
}

/// Brings the trace in line with the state.
///
/// It starts it when the Render mode is on show and the scene (or the view) changed, and
/// stops it when the mode goes off show. While the camera or the light is being dragged it
/// cancels the trace once and starts nothing until the finger is up and the pose has rested
/// for [`SETTLE`](super::render_drag::SETTLE) (see `render_drag`); other restarts with a
/// finger down are limited to one per [`DRAG_RESTART_INTERVAL`].
///
/// `now` is the time since the app started. Cheap when nothing changed.
pub fn maintain(state: &mut AppState, now: Duration) -> Maintain {
    // The driver lives inside the viewport state; take it out so it can borrow the rest.
    let mut driver = std::mem::take(&mut state.viewport.driver);
    let touching = state.viewport.touch.is_down();
    let outcome = driver.step(state, now, touching);
    state.viewport.driver = driver;
    outcome
}

/// Starts a trace that stopped with a failure over again, with its tries renewed. Returns
/// whether there was a failure to start over from; a trace that runs, or finished, is left
/// alone.
///
/// The Android app calls it after a remote computer was found at a new address: the failed
/// trace had given up on the old one, and the next [`maintain`] starts at the new one.
pub fn restart_failed(state: &mut AppState) -> bool {
    if !matches!(state.render.status(), RenderStatus::Failed(_)) {
        return false;
    }
    state.render.stop();
    state.viewport.driver.forget_run();
    true
}

/// The overlay's status line.
#[must_use]
pub fn status_line(state: &AppState) -> String {
    let generation = state.session.current_generation();
    if state.solve.current_tiers(generation).is_none() {
        return if state.solve.is_solving() {
            "Solving the design...".to_owned()
        } else {
            "Solve the design to render it".to_owned()
        };
    }
    if state.viewport.light_drag.on {
        return "Drag to move the light".to_owned();
    }
    if state.viewport.render_live.owes_restart() && state.viewport.touch.is_down() {
        return "Release to render this view".to_owned();
    }
    if state.render.held_by_probe() {
        return probe_wait_line(state.viewport.driver.has_picture()).1;
    }
    let status = state.render.status();
    if let Some(waiting) = waiting_notice(&status, &state.render.backend_report()) {
        return waiting;
    }
    match status {
        RenderStatus::Preparing {
            step,
            done,
            total,
            elapsed_s,
        } => preparing_line(step, done, total, elapsed_s),
        RenderStatus::Idle => state
            .viewport
            .driver
            .blocked_message()
            .map_or_else(|| "Starting the render...".to_owned(), str::to_owned),
        RenderStatus::Tracing { samples, target }
            if state.settings.render.engine_spec().is_ray() =>
        {
            format!("Ray-Traced · Tap {samples} of {target}")
        }
        RenderStatus::Done { .. } if state.settings.render.engine_spec().is_ray() => {
            "Ray-Traced · Done".to_owned()
        }
        RenderStatus::Tracing { samples, target } => format!("Rendering {samples} / {target}"),
        RenderStatus::Done { samples } => format!("Done, {samples} samples"),
        RenderStatus::Paused(PauseReason::User) => "Paused".to_owned(),
        RenderStatus::Paused(PauseReason::Background) => "Paused: app in background".to_owned(),
        RenderStatus::Paused(PauseReason::Hot) => "Paused: device is hot".to_owned(),
        RenderStatus::Failed(message) => message,
    }
}

/// What a remote computer is doing, while it has sent no samples yet: the waiting or
/// preparing sentence of the report, only for a trace with 0 samples.
fn waiting_notice(status: &RenderStatus, report: &str) -> Option<String> {
    if matches!(status, RenderStatus::Tracing { samples: 0, .. }) {
        remote_waiting_sentence(report)
    } else {
        None
    }
}

/// The sentence a remote report carries while its computer has sent no samples yet
/// ("Waiting for ...", "Preparing ...'s graphics card... 12 of 40"); `None` for any other
/// report.
fn remote_waiting_sentence(report: &str) -> Option<String> {
    let rest = report.strip_prefix("Remote · ")?;
    (rest.starts_with("Waiting for ") || rest.starts_with("Preparing ")).then(|| rest.to_owned())
}

/// Where the trace runs, in plain words, from the backend report.
///
/// The report reads "Device GPU", "Device CPU · reason" or "Remote ...". `None` while the
/// report names no device yet. The engineering report itself stays available in the details
/// dialog.
#[must_use]
pub fn device_phrase(report: &str) -> Option<String> {
    if report.starts_with("Device GPU") {
        return Some("on this device's GPU".to_owned());
    }
    if let Some(rest) = report.strip_prefix("Device CPU") {
        let lower = rest.to_ascii_lowercase();
        let reason =
            if lower.contains("budget") || lower.contains("exceeds") || lower.contains("too large")
            {
                Some("picture too large for the GPU")
            } else if lower.contains("restart") || lower.contains("recover") {
                Some("the GPU is restarting")
            } else if lower.contains("requires")
                || lower.contains("needs")
                || lower.contains("fluorescence")
            {
                Some("this stone needs the CPU")
            } else {
                None
            };
        return Some(reason.map_or_else(
            || "on this device's CPU".to_owned(),
            |reason| format!("on this device's CPU ({reason})"),
        ));
    }
    if report.starts_with("Remote") {
        return Some("on the server".to_owned());
    }
    None
}

/// The render pill's two lines: a short title ("Refining", "Done", "Paused") and a detail in
/// plain words ("41 / 64 · on this device's GPU"). Says "this device", never "the phone".
#[must_use]
pub fn pill_line(state: &AppState) -> (String, String) {
    let line = status_line(state);
    let generation = state.session.current_generation();
    if state.solve.current_tiers(generation).is_none() {
        return ("Not solved".to_owned(), line);
    }
    if state.viewport.light_drag.on {
        return ("Light".to_owned(), line);
    }
    if state.viewport.render_live.owes_restart() && state.viewport.touch.is_down() {
        return ("Camera".to_owned(), line);
    }
    if state.render.held_by_probe() {
        return probe_wait_line(state.viewport.driver.has_picture());
    }
    let ray = state.settings.render.engine_spec().is_ray();
    let device = device_phrase(&state.render.backend_report());
    let with_device = |base: String| match &device {
        Some(device) => format!("{base} \u{b7} {device}"),
        None => base,
    };
    match state.render.status() {
        // No device phrase while preparing: at 390 px it would cut the count off, and Render
        // Details names the device.
        RenderStatus::Preparing {
            step,
            done,
            total,
            elapsed_s,
        } => (
            "Preparing".to_owned(),
            preparing_detail(step, done, total, elapsed_s),
        ),
        RenderStatus::Idle => ("Starting".to_owned(), line),
        RenderStatus::Tracing { samples, target } => (
            "Refining".to_owned(),
            with_device(if ray {
                line
            } else {
                format!("{samples} / {target}")
            }),
        ),
        RenderStatus::Done { samples } => (
            "Done".to_owned(),
            with_device(if ray {
                "Ray-Traced".to_owned()
            } else {
                format!("{samples} samples")
            }),
        ),
        RenderStatus::Paused(PauseReason::User) => {
            ("Paused".to_owned(), "Tap play to continue".to_owned())
        }
        RenderStatus::Paused(PauseReason::Background) => {
            ("Paused".to_owned(), "App in background".to_owned())
        }
        RenderStatus::Paused(PauseReason::Hot) => ("Paused".to_owned(), "Device is hot".to_owned()),
        RenderStatus::Failed(message) => ("Stopped".to_owned(), message),
    }
}

/// How far the trace is, `0.0..=1.0`, when the status says; `None` while paused (keep the
/// last value) or idle.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the fraction is within 0 to 1; f32 is plenty"
)]
pub fn progress_fraction(status: &RenderStatus) -> Option<f32> {
    match status {
        RenderStatus::Tracing { samples, target } => Some(if *target == 0 {
            0.0
        } else {
            (f64::from(*samples) / f64::from(*target)).clamp(0.0, 1.0) as f32
        }),
        RenderStatus::Done { .. } => Some(1.0),
        RenderStatus::Idle | RenderStatus::Failed(_) | RenderStatus::Preparing { .. } => Some(0.0),
        RenderStatus::Paused(_) => None,
    }
}

/// The step's words for the status line, before the time suffix.
fn preparing_words(step: PrepareStep, done: u32, total: u32) -> String {
    match step {
        PrepareStep::Idle | PrepareStep::StartingGpu => {
            "Starting the graphics card\u{2026}".to_owned()
        }
        PrepareStep::BuildingShaders if total > 1 => {
            format!("Building shaders \u{b7} {done} of {total}")
        }
        PrepareStep::BuildingShaders => "Building the Ray-Traced shader".to_owned(),
        PrepareStep::Uploading => "Uploading the stone\u{2026}".to_owned(),
        PrepareStep::FirstTrace => "Tracing the first picture\u{2026}".to_owned(),
    }
}

/// The status line while a GPU step is in flight: "Building shaders · 3 of 18",
/// "Starting the graphics card…", "Uploading the stone…" or "Building the Ray-Traced shader ·
/// 12 s". A long step adds its time ("… · 47 s").
fn preparing_line(step: PrepareStep, done: u32, total: u32, elapsed_s: u32) -> String {
    let words = preparing_words(step, done, total);
    let single_build = step == PrepareStep::BuildingShaders && total <= 1;
    if single_build || elapsed_s >= LONG_STEP_OFFER_S {
        format!("{words} \u{b7} {elapsed_s} s")
    } else {
        words
    }
}

/// The pill's detail while a GPU step is in flight: "Building shaders 3 of 18" (the count
/// without the dot), and the time once the step is long.
fn preparing_detail(step: PrepareStep, done: u32, total: u32, elapsed_s: u32) -> String {
    let words = match step {
        PrepareStep::BuildingShaders if total > 1 => format!("Building shaders {done} of {total}"),
        PrepareStep::Idle | PrepareStep::StartingGpu => "Starting the graphics card".to_owned(),
        PrepareStep::BuildingShaders => "Building the Ray-Traced shader".to_owned(),
        PrepareStep::Uploading => "Uploading the stone".to_owned(),
        PrepareStep::FirstTrace => "Tracing the first picture".to_owned(),
    };
    if elapsed_s >= LONG_STEP_OFFER_S {
        format!("{words} \u{b7} {elapsed_s} s")
    } else {
        words
    }
}

/// The offer card (or the tray's first row) after a long preparing step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongStepOffer {
    /// "This is taking long. Use the CPU instead?"
    pub sentence: String,
    /// The button's label.
    pub button: String,
    /// The engine the button switches to the CPU.
    pub engine: Engine,
}

/// The offer for a render that has spent [`LONG_STEP_OFFER_S`] seconds in one preparing step.
#[must_use]
pub fn long_step_offer(status: &RenderStatus, engine: Engine) -> Option<LongStepOffer> {
    match status {
        RenderStatus::Preparing { elapsed_s, .. } if *elapsed_s >= LONG_STEP_OFFER_S => {
            Some(LongStepOffer {
                sentence: "This is taking long. Use the CPU instead?".to_owned(),
                button: "Use the CPU".to_owned(),
                engine,
            })
        }
        _ => None,
    }
}

/// How long the last preparation took, and where it stopped if it never finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparationTime {
    /// Whole seconds.
    pub seconds: u32,
    /// The step, and its counts, that never ended.
    pub stopped_in: Option<(PrepareStep, u32, u32)>,
}

/// A time as "45 s" or "1 min 12 s".
fn minutes_text(seconds: u32) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min {} s", seconds / 60, seconds % 60)
    }
}

/// The lines Render Details adds: the shader cache, the preparation time, and the CPU choice.
///
/// `cache_offered` is whether the graphics card offers a pipeline cache (`None` before an
/// adapter is known); `cpu_only_engine` names the engine that renders on the CPU because its
/// preparation was abandoned in this session.
#[must_use]
pub fn details_lines(
    cache: CacheDecision,
    cache_offered: Option<bool>,
    preparation: Option<PreparationTime>,
    cpu_only_engine: Option<&str>,
) -> Vec<String> {
    let cache_line = match cache {
        CacheDecision::OffThisStart => {
            "Shader cache: off for this start (the app closed while loading it last time)"
        }
        CacheDecision::OffOnThisDevice => {
            "Shader cache: off on this device (the app closed twice while loading it)"
        }
        CacheDecision::On if cache_offered == Some(false) => {
            "Shader cache: not offered by this graphics card"
        }
        CacheDecision::On => "Shader cache: on",
    };
    let mut lines = vec![cache_line.to_owned()];
    if let Some(preparation) = preparation {
        let time = minutes_text(preparation.seconds);
        lines.push(match preparation.stopped_in {
            None => format!("Preparation: {time}"),
            Some((step, done, total)) => {
                let place = match step {
                    PrepareStep::BuildingShaders if total > 1 => {
                        format!("building shaders ({done} of {total})")
                    }
                    PrepareStep::BuildingShaders => "building the Ray-Traced shader".to_owned(),
                    PrepareStep::Idle | PrepareStep::StartingGpu => {
                        "starting the graphics card".to_owned()
                    }
                    PrepareStep::Uploading => "uploading the stone".to_owned(),
                    PrepareStep::FirstTrace => "tracing the first picture".to_owned(),
                };
                format!("Preparation: {time}, stopped while {place}")
            }
        });
    }
    if let Some(engine) = cpu_only_engine {
        lines.push(format!(
            "The graphics card did not finish preparing; this session renders {engine} on the CPU."
        ));
    }
    lines
}

/// The status line and the pill while the probe holds the render back: with no picture the
/// sentence alone (title empty), with one the title "Waiting" and the short detail.
#[must_use]
pub fn probe_wait_line(has_picture: bool) -> (String, String) {
    if has_picture {
        ("Waiting".to_owned(), "The GPU probe is running".to_owned())
    } else {
        (String::new(), PROBE_WAIT_SENTENCE.to_owned())
    }
}

/// The Slint index of `quality` (`0` Draft, `1` Normal, `2` Fine).
#[must_use]
pub const fn quality_index(quality: RenderQuality) -> i32 {
    match quality {
        RenderQuality::Draft => 0,
        RenderQuality::Normal => 1,
        RenderQuality::Fine => 2,
    }
}

/// The next quality in the cycle: Draft, Normal, Fine, Draft...
#[must_use]
pub const fn next_quality(quality: RenderQuality) -> RenderQuality {
    match quality {
        RenderQuality::Draft => RenderQuality::Normal,
        RenderQuality::Normal => RenderQuality::Fine,
        RenderQuality::Fine => RenderQuality::Draft,
    }
}

/// The display label for `quality`.
#[must_use]
pub const fn quality_label(quality: RenderQuality) -> &'static str {
    match quality {
        RenderQuality::Draft => "Draft",
        RenderQuality::Normal => "Normal",
        RenderQuality::Fine => "Fine",
    }
}

/// Whether a drag has something to move: the chosen lighting rig has a light whose
/// direction it moves, or an HDR map is the chosen lighting and the drag turns the map.
#[must_use]
pub fn light_drag_available(state: &AppState) -> bool {
    state.hdr.is_selected() || lighting_view(state).uses_light_direction
}

/// One finger moving the light: the Light chip turns it on, and the pointer events then go
/// here instead of to the camera.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LightDrag {
    /// Whether a drag moves the light.
    pub on: bool,
    last: Option<(f32, f32)>,
}

impl LightDrag {
    /// A finger went down at `(x, y)`.
    pub const fn begin(&mut self, x: f32, y: f32) {
        self.last = Some((x, y));
    }

    /// The finger moved to `(x, y)`: the movement since the last event, if a drag began.
    pub const fn moved(&mut self, x: f32, y: f32) -> Option<(f32, f32)> {
        let Some((last_x, last_y)) = self.last else {
            return None;
        };
        self.last = Some((x, y));
        Some((x - last_x, y - last_y))
    }

    /// The finger went up or the stream was cancelled.
    pub const fn end(&mut self) {
        self.last = None;
    }
}

/// The light values after a drag of `(dx, dy)` logical px (the core clamps them later).
#[must_use]
#[expect(
    clippy::suboptimal_flops,
    reason = "the unfused multiply-then-add is the documented arithmetic; mul_add would change the rounding"
)]
pub fn light_after_drag(values: LightValues, dx: f32, dy: f32) -> LightValues {
    LightValues {
        azimuth_deg: values.azimuth_deg + dx * AZIMUTH_DEG_PER_PX,
        elevation_deg: values.elevation_deg - dy * ELEVATION_DEG_PER_PX,
        ..values
    }
}

/// Moves the light by a drag of `(dx, dy)` logical px and stores the result in the settings.
///
/// While an HDR map is the chosen lighting the drag turns the map by `dx` and leaves the
/// light's elevation alone, as the desktop does (it ignores `dy` with a map).
pub fn drag_light(state: &mut AppState, dx: f32, dy: f32) {
    let current = lighting_view(state).values;
    let mut values = light_after_drag(current, dx, dy);
    if state.hdr.is_selected() {
        values.elevation_deg = current.elevation_deg;
    }
    set_light_values(state, values);
    state.viewport.render_live.light_moved();
}

/// The export sizes (long edge, px) the sheet offers under the settings' cap: the presets
/// at or below it, or the cap itself when it is below them all.
#[must_use]
pub fn size_options(cap_px: u32) -> Vec<u32> {
    options_under(&SIZE_PRESETS, cap_px)
}

/// The export sample counts the sheet offers under the settings' cap.
#[must_use]
pub fn spp_options(cap_spp: u32) -> Vec<u32> {
    options_under(&SPP_PRESETS, cap_spp)
}

fn options_under(presets: &[u32], cap: u32) -> Vec<u32> {
    let cap = cap.max(1);
    let options: Vec<u32> = presets.iter().copied().filter(|&p| p <= cap).collect();
    if options.is_empty() {
        vec![cap]
    } else {
        options
    }
}

/// The export color space the sheet's segmented control numbers (`0` sRGB, `1` Display P3).
#[must_use]
pub const fn color_space_from_index(index: i32) -> ExportColorSpace {
    if index == 1 {
        ExportColorSpace::DisplayP3
    } else {
        ExportColorSpace::Srgb
    }
}

/// The export request for the sheet's choices (indices past the end pick the last option;
/// the caps of `settings` bound both numbers).
#[must_use]
pub fn export_request(
    settings: &RenderSettings,
    size_index: usize,
    spp_index: usize,
    color_space: ExportColorSpace,
) -> ExportRequest {
    let sizes = size_options(settings.export_cap_px);
    let spps = spp_options(settings.export_cap_spp);
    let pick = |options: &[u32], index: usize| {
        options
            .get(index.min(options.len().saturating_sub(1)))
            .copied()
            .unwrap_or(1)
    };
    ExportRequest {
        long_edge_px: pick(&sizes, size_index).min(settings.export_cap_px.max(1)),
        spp: pick(&spps, spp_index).min(settings.export_cap_spp.max(1)),
        color_space,
    }
}

/// A measured time for one export size, scaled to other sizes (the cost is proportional to
/// the pixels times the samples).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportEstimate {
    seconds: Option<f32>,
    long_edge_px: u32,
    spp: u32,
}

impl ExportEstimate {
    /// `seconds` (from `ExportJob::estimate_seconds`) for a job of `request`'s size.
    #[must_use]
    pub fn new(request: &ExportRequest, seconds: Option<f32>) -> Self {
        Self {
            seconds: seconds.filter(|s| s.is_finite() && *s >= 0.0),
            long_edge_px: request.long_edge_px.max(1),
            spp: request.spp.max(1),
        }
    }

    /// The estimate for `request`, if there is a measurement.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an estimate in seconds does not need f64"
    )]
    pub fn for_request(&self, request: &ExportRequest) -> Option<f32> {
        let seconds = self.seconds?;
        let ratio = |a: u32, b: u32| f64::from(a.max(1)) / f64::from(b);
        let edge = ratio(request.long_edge_px, self.long_edge_px);
        let scale = edge * edge * ratio(request.spp, self.spp);
        Some((f64::from(seconds) * scale) as f32)
    }
}

/// The sentence under the export options.
#[must_use]
pub fn estimate_text(seconds: Option<f32>) -> String {
    match seconds {
        None => "Time estimate unavailable until the preview has run.".to_owned(),
        Some(s) if s < 10.0 => "Under 10 seconds.".to_owned(),
        Some(s) if s < 90.0 => format!("About {} seconds.", round_to_5(s)),
        Some(s) => {
            let minutes = (s / 60.0).round().max(2.0);
            format!("About {minutes:.0} minutes.")
        }
    }
}

/// `value` rounded to the nearest multiple of 5.
fn round_to_5(value: f32) -> f32 {
    (value / 5.0).round() * 5.0
}

/// A file size for the sheet: "850 KB", "1.4 MB".
#[must_use]
pub fn byte_size_text(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes} bytes")
    } else if value < KB * KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{:.1} MB", value / (KB * KB))
    }
}

/// The file name an exported picture suggests: the design's title with characters a file
/// name cannot hold replaced by spaces, then `.png`.
#[must_use]
pub fn export_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let joined = words.join(" ");
    let trimmed: String = joined.chars().take(60).collect();
    let trimmed = trimmed.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        "Pleochroma Render.png".to_owned()
    } else {
        format!("{trimmed}.png")
    }
}

#[cfg(test)]
#[path = "render_view_tests.rs"]
mod tests;
