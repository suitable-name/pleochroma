//! Viewport-size tracking and the camera pose the render view is traced with.
//!
//! - [`apply_viewport`] sizes the Slint window to the browser viewport in physical
//!   pixels and sets Slint's scale factor from the browser's device pixel ratio and the
//!   chosen interface scale, so the canvas fills the viewport however large the page is
//!   drawn. [`track_browser_viewport`] applies it now and on every browser resize.
//!   Without it Slint's winit backend pins the canvas at the window's preferred size and
//!   the responsive layout never reacts.
//! - [`clamp_render_dims`] turns the render view's logical size and the raster ratio into
//!   a physical render-target size (DPR-aware, capped); `AppModel.render-size-changed` is
//!   debounced by [`RESIZE_DEBOUNCE`] before it lands in [`ViewState`].

use crate::{AppWindow, PreferencesModel, app::settings::RenderSettings, platform::page};
use pleochroma::cast::f32_to_u32;
use pleochroma_editor::preferences::ui_scale_percent_for_index;
use pleochroma_solid::preview::view::{SOLID_MIN_ASPECT, with_min_aspect};
use pleochroma_web_core::interface_scale;
use slint::ComponentHandle;
use std::time::Duration;

/// How long after the last `render-size-changed` event a new render-target size
/// is applied: a drag-resize fires dozens of events, and each would otherwise
/// restart accumulation.
pub const RESIZE_DEBOUNCE: Duration = Duration::from_millis(150);

/// How long after a browser `resize` the viewport is applied once more: winit's own
/// device-ratio change can arrive after the browser's `resize` event.
const RESIZE_RECHECK_DELAY: Duration = Duration::from_millis(50);

/// The smallest render-target edge, in physical pixels (the render view can
/// report zero on its first layout pass).
pub const MIN_RENDER_DIM: u32 = 64;

/// The largest render-target edge, in physical pixels, however large the view
/// lays out; the displayed image is scaled up with `image-fit: contain`.
pub const MAX_RENDER_DIM: u32 = 960;

/// The render view's logical size and the raster pixels per logical pixel (`raster_ratio`
/// from `interface_scale::raster_ratio`), as a physical render-target size clamped to
/// `MIN_RENDER_DIM..=MAX_RENDER_DIM`, and no narrower than [`SOLID_MIN_ASPECT`], the same as
/// the Solid view's raster: a portrait or square view (a phone-width window) would crop the
/// stone's sides out of the raster itself, so a narrower view gets a raster of that aspect
/// that the Render tab letterboxes with `image-fit: contain` (the PNG export follows the
/// raster's aspect).
///
/// A negative or NaN size saturates to the minimum.
#[must_use]
pub fn clamp_render_dims(logical_width: f32, logical_height: f32, raster_ratio: f32) -> (u32, u32) {
    let physical_width = f32_to_u32((logical_width.max(0.0) * raster_ratio).round());
    let physical_height = f32_to_u32((logical_height.max(0.0) * raster_ratio).round());
    with_min_aspect(
        (
            physical_width.clamp(MIN_RENDER_DIM, MAX_RENDER_DIM),
            physical_height.clamp(MIN_RENDER_DIM, MAX_RENDER_DIM),
        ),
        SOLID_MIN_ASPECT,
        MIN_RENDER_DIM,
    )
}

/// The camera pose and render-target size the renderer renders from.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewState {
    /// Camera yaw, radians.
    pub yaw: f32,
    /// Camera pitch, radians.
    pub pitch: f32,
    /// Camera distance.
    pub distance: f32,
    /// Render-target width, physical pixels (already clamped).
    pub render_width: u32,
    /// Render-target height, physical pixels (already clamped).
    pub render_height: u32,
}

impl ViewState {
    /// The camera from `settings`, and 800 x 600 until the render view reports its
    /// real size.
    #[must_use]
    pub const fn from_settings(settings: &RenderSettings) -> Self {
        Self {
            yaw: settings.camera_yaw,
            pitch: settings.camera_pitch,
            distance: settings.camera_distance,
            render_width: 800,
            render_height: 600,
        }
    }
}

/// The interface scale percent chosen in the Preferences, read from the model's combo
/// index (`0` is Automatic).
fn current_scale_percent(app: &AppWindow) -> u16 {
    ui_scale_percent_for_index(app.global::<PreferencesModel>().get_ui_scale_index())
}

/// Applies the interface scale `percent` (`0` is Automatic) to the Slint window.
///
/// Slint's scale factor becomes the browser device ratio times `percent / 100` (the device
/// ratio alone for Automatic), and the window gets the browser viewport's physical size (CSS
/// pixels times the device ratio). The canvas then fills the viewport and Slint lays out
/// `CSS x 100 / percent` logical pixels.
///
/// A physical size is passed on purpose: winit turns a logical size back into CSS pixels
/// with its own ratio.
pub fn apply_viewport(app: &AppWindow, percent: u16) {
    let device_ratio = page::device_pixel_ratio();
    let wanted = interface_scale::slint_scale_factor(device_ratio, percent);
    if (app.window().scale_factor() - wanted).abs() > 1e-3 {
        app.window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: wanted,
            });
    }
    let (width, height) = interface_scale::physical_viewport(page::size(), device_ratio);
    app.window()
        .set_size(slint::PhysicalSize::new(width, height));
}

/// Sizes the Slint window to the browser viewport and applies the interface scale, now
/// (deferred to the first event-loop turn: the winit window does not exist before `run()`),
/// on every browser `resize`, and once more 50 ms after each resize.
///
/// The late application is needed because winit's own device-ratio change can arrive after
/// the browser's `resize` event.
pub fn track_browser_viewport(app: &AppWindow) {
    let weak_initial = app.as_weak();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(app) = weak_initial.upgrade() {
            apply_viewport(&app, current_scale_percent(&app));
        }
    });

    let weak = app.as_weak();
    page::on_resize(move || {
        if let Some(app) = weak.upgrade() {
            apply_viewport(&app, current_scale_percent(&app));
            let weak_later = app.as_weak();
            slint::Timer::single_shot(RESIZE_RECHECK_DELAY, move || {
                if let Some(app) = weak_later.upgrade() {
                    apply_viewport(&app, current_scale_percent(&app));
                }
            });
        }
    });
}
