//! The Render tab: the live CPU-worker render loop ([`live`]), the render-pool lease
//! ([`lease`]), its settings panel ([`panel`]), a design's own lighting ([`design_lighting`]),
//! the PNG export ([`export`]), the Optical Diagnostics overlay ([`optical`]), the still-picture
//! queue of the Paths cards ([`stills`]), the render jobs ([`jobs`], whose pictures and the
//! export's go through [`still_run`]) and the viewport-size tracking ([`viewport`]).
//!
//! # How the rest of the app reaches the renderer
//!
//! - [`request_sync`] after any state change. `app::persist::schedule_save` calls it,
//!   and every state change already goes through that, so material, lighting, camera,
//!   design edits, loads, undo/redo and the view tab all reach the renderer without
//!   hooks of their own. The resize debounce and the HDR upload call it directly. The
//!   sync itself runs on the next event-loop turn, so a burst of changes is one
//!   comparison, and no caller's `WebApp` borrow can still be held.
//! - [`solve_finished`] when a solve lands (`app::solve`).
//! - [`open_export_dialog`] from File > Export PNG.

pub mod design_lighting;
mod export;
pub mod gpu_gate;
pub mod job_view;
pub mod jobs;
pub mod lease;
pub mod live;
pub mod live_ray;
mod optical;
mod panel;
mod still_run;
pub mod stills;
pub mod viewport;

use crate::{AppWindow, app::Ctx};

pub use export::open_export_dialog;
pub use live::optics_geometry;

/// Wires the render panel, the design-lighting group's two buttons, the export dialog, the
/// Optical Diagnostics overlay and the worker actions, pushes the panel's initial values and
/// schedules the first sync (which runs once start-up has restored the design). Call once at
/// start-up, after `app::callbacks::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    live::install(ctx);
    gpu_gate::init(ctx);
    panel::wire(ui, ctx);
    design_lighting::wire(ui, ctx);
    export::wire(ui, ctx);
    optical::wire(ui, ctx);
    panel::push_panel(ui, &ctx.state.borrow());
    live::request_sync(ctx);
}

/// Asks the renderer to compare the scene it would render now with the one it is
/// rendering, on the next event-loop turn (see the module doc comment).
pub fn request_sync(ctx: &Ctx) {
    live::request_sync(ctx);
}

/// A solve finished: the renderer may now have planes to trace, and the Stone tab's Crystal
/// Axis card is pushed again (Along the Width needs the solved stone's width direction).
pub fn solve_finished(ctx: &Ctx) {
    live::request_sync(ctx);
    crate::editor::inspector::refresh(ctx);
}

/// The page's monotonic clock in milliseconds (0 when unavailable).
pub fn now_ms() -> f64 {
    crate::platform::monotonic().as_secs_f64() * 1000.0
}

/// An RGBA8 buffer as a Slint image.
pub fn rgba_image(width: u32, height: u32, rgba: &[u8]) -> slint::Image {
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width, height);
    let bytes = buffer.make_mut_bytes();
    if bytes.len() == rgba.len() {
        bytes.copy_from_slice(rgba);
    }
    slint::Image::from_rgba8(buffer)
}
