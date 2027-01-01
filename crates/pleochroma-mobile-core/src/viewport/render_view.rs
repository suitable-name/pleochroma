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

use pleochroma_solid::preview::view::{SOLID_MIN_ASPECT, with_min_aspect};

use super::frame::MIN_EDGE;
use crate::settings::RenderQuality;

mod driver;
mod export;
mod light;
mod restart_probe;
mod status;

pub use driver::{
    FAILURE_RETRY_DELAYS, FailureRetry, GateDecision, Maintain, RenderDriver, RestartGate,
    RetryStep, TouchState, frame_landed, light_picture_stale, live_solid, maintain, restart_failed,
    wants,
};
pub use export::{
    ExportEstimate, byte_size_text, color_space_from_index, estimate_text, export_file_name,
    export_request, size_options, spp_options,
};
pub use light::{LightDrag, drag_light, light_after_drag, light_drag_available};
pub use status::{
    LongStepOffer, PreparationTime, details_lines, device_phrase, long_step_offer, pill_line,
    probe_wait_line, progress_fraction, ray_notice, status_line,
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ray_notice_tests;
