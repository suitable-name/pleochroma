//! What the overlay, the pill and Render Details say about the trace.

use pleochroma::diag::{Engine, PrepareStep};

use super::LONG_STEP_OFFER_S;
use crate::{
    app_state::AppState,
    diagnostics::exit::CacheDecision,
    render::{PROBE_WAIT_SENTENCE, PauseReason, RenderStatus},
};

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
    let traced = matches!(
        status,
        RenderStatus::Tracing { .. } | RenderStatus::Done { .. }
    );
    let line = match status {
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
    };
    match state.render.solve_warning().filter(|_| traced) {
        Some(warning) => format!("{line} \u{b7} {warning}"),
        None => line,
    }
}

/// What a remote computer is doing, while it has sent no samples yet: the waiting or
/// preparing sentence of the report, only for a trace with 0 samples.
pub(super) fn waiting_notice(status: &RenderStatus, report: &str) -> Option<String> {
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
                || lower.contains("traced on the cpu only")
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
    // At 390 px the pill holds one note: lost light says more than where it traces.
    let device = if state.render.solve_warning().is_some() {
        Some("light missing".to_owned())
    } else {
        device_phrase(&state.render.backend_report())
    };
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
            "Starting the graphics card...".to_owned()
        }
        PrepareStep::BuildingShaders if total > 1 => {
            format!("Building shaders \u{b7} {done} of {total}")
        }
        PrepareStep::BuildingShaders => "Building the Ray-Traced shader".to_owned(),
        PrepareStep::Uploading => "Uploading the stone...".to_owned(),
        PrepareStep::FirstTrace => "Tracing the first picture...".to_owned(),
    }
}

/// The status line while a GPU step is in flight: "Building shaders · 3 of 18",
/// "Starting the graphics card...", "Uploading the stone..." or "Building the Ray-Traced shader ·
/// 12 s". Longer steps append their elapsed time.
pub(super) fn preparing_line(step: PrepareStep, done: u32, total: u32, elapsed_s: u32) -> String {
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
pub(super) fn preparing_detail(step: PrepareStep, done: u32, total: u32, elapsed_s: u32) -> String {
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
pub(super) fn minutes_text(seconds: u32) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min {} s", seconds / 60, seconds % 60)
    }
}

/// The one sentence naming what the Ray-Traced engine leaves out of the scene being rendered;
/// `None` for the Path-Traced engine or when nothing is left out.
///
/// It reads the traced material with the design's effects applied and the requested surface,
/// the same inputs every front end hands to `whitted::approximation_notice`. Render Details
/// shows it ([`details_lines`]); the two-line pill does not, because at 390 px it does not fit.
#[must_use]
pub fn ray_notice(state: &AppState) -> Option<String> {
    state.render.ray_approximation_notice().map(str::to_owned)
}

/// The lines Render Details adds: the shader cache, the preparation time, the CPU choice, and
/// what the Ray-Traced engine leaves out.
///
/// `cache_offered` is whether the graphics card offers a pipeline cache (`None` before an
/// adapter is known); `cpu_only_engine` names the engine that renders on the CPU because its
/// preparation was abandoned in this session; `ray_notice` is [`ray_notice`]'s sentence.
#[must_use]
pub fn details_lines(
    cache: CacheDecision,
    cache_offered: Option<bool>,
    preparation: Option<PreparationTime>,
    cpu_only_engine: Option<&str>,
    ray_notice: Option<&str>,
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
    if let Some(sentence) = ray_notice {
        lines.push(sentence.to_owned());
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
