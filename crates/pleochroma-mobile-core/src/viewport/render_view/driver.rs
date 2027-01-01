//! What starts, restarts and stops the Render mode's trace.

use std::time::Duration;

use super::{DRAG_RESTART_INTERVAL, PROBE_POLL, restart_probe::RestartProbe, trace_size};
use crate::{
    app_state::AppState,
    layout::Destination,
    render::{self, RenderStatus, RenderView},
    settings::LightingSettings,
    viewport::render_drag::Gate,
};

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
/// [`ViewportState::driver`](crate::viewport::ViewportState::driver); see [`maintain`].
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
    pub(super) retry: FailureRetry,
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
    pub(super) fn forget_run(&mut self) {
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
/// for [`SETTLE`](crate::viewport::render_drag::SETTLE) (see `render_drag`); other restarts with a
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
