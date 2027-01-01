//! Optical metrics in the browser: the Render tab's gemological-metrics HUD ([`hud`]) and
//! the Tilt Performance dialog ([`tilt`]), both computed in the analysis Worker
//! (`WorkerPool::analysis`) by the desktop's own functions (`pleochroma_web_core::solve`'s
//! `Metrics` and `Tilt` requests).
//!
//! # Scheduling
//!
//! - The design solve keeps its own Worker. A new job on a `SolveClient` supersedes the
//!   running one and terminates the Worker once that has run for 500 ms, so metrics on the
//!   solve Worker would kill a long solve every time the camera settled. They never
//!   touch it.
//! - The HUD's metrics are requested when the rendered pose or light has held still for
//!   [`hud::METRICS_DEBOUNCE`], and only when their inputs differ from the ones on screen
//!   or on their way (the desktop's `MetricsCacheKey` rule). A newer request supersedes an
//!   older one; the HUD dims meanwhile.
//! - The HUD is scored under the HDR map that lights the viewport, which the analysis
//!   Worker holds a copy of (`WorkerPool::set_hdr`); the map's id is one of the request's
//!   inputs. The tilt sweep is scored under the lighting preset only, as on the desktop.
//! - The HUD and the tilt sweep run on the analysis lane (`pleochroma_web_core::jobs`): the
//!   sweep holds it, and the HUD waits and runs after it.

pub mod hud;
pub mod tilt;

use crate::{AppWindow, MetricsModel, app::Ctx};
use pleochroma_editor::figure_limits::{EXTINCTION_FLAG_PCT, WINDOWING_FLAG_PCT};
use slint::ComponentHandle;

pub use hud::{scene_blocked, scene_changed, scene_gone};

/// Gives the HUD its flag limits and wires the Tilt dialog's callbacks. Call once at start-up.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let metrics = ui.global::<MetricsModel>();
    metrics.set_windowing_flag_pct(WINDOWING_FLAG_PCT);
    metrics.set_extinction_flag_pct(EXTINCTION_FLAG_PCT);
    tilt::wire(ui, ctx);
}
