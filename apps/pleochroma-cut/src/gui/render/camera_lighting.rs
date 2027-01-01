//! Camera orbit/pan/zoom and light move/position callback wiring. The two resets live in
//! `reset`, the HDR environment-map load/clear callbacks in `env_map_callbacks`.

use super::{
    drag_holds,
    picture_stone::design_redraw,
    pose_camera::{solid_camera, world_camera},
};
use crate::{
    MainWindow, SettingsModel, SolidPreviewModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::stone_preview::preview_redraw,
        solid_preview::preview_state::{CameraPose, SolidPreviewState},
        view_modes::EditViewMode,
    },
    settings::SettingsPersister,
};
use pleochroma_solid::preview::{
    camera::{
        FreeBand, OrbitDrag, StandardView, pan_pose, standard_view, unroll_drag_delta, zoom_step,
    },
};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    f32::consts::TAU,
    sync::{Arc, Mutex},
};

/// Converts a Slint `view-mode` model value (a small enum index stored as `i32`) to the
/// `u8` the preview state takes; an out-of-range value falls back to 0 (the live view).
pub fn view_mode_index(raw: i32) -> u8 {
    u8::try_from(EditViewMode::from_raw(raw).raw()).unwrap_or_default()
}

/// Converts a logical-times-scale viewport extent to whole device pixels. `as` saturates
/// (negative and NaN become 0), which is the wanted behaviour for a not-yet-laid-out
/// viewport that reports a zero or negative size.
pub fn device_pixels(extent: f32) -> u32 {
    pleochroma::cast::f32_to_u32(extent)
}

/// The logical height, in px, the Cut To slider covers at the bottom of the viewport: the
/// `CutSlider` (52 px) plus its 12 px bottom margin (`solid_viewport/toolbar.slint`).
const CUT_SLIDER_COVER_LOGICAL: f32 = 52.0 + 12.0;

/// The logical gap, in px, kept between the CROWN/PAVILION caption and the slider.
const CAPTION_GAP_LOGICAL: f32 = 8.0;

/// The raster pixels the Cut To slider, its margin and the caption gap cover at the bottom
/// edge of a picture drawn at `scale` (the window's scale factor). The slider is counted
/// whether or not it is shown right now, so the caption never jumps when it appears.
pub fn caption_inset_px(scale: f32) -> u32 {
    device_pixels(((CUT_SLIDER_COVER_LOGICAL + CAPTION_GAP_LOGICAL) * scale).ceil())
}

/// Tells `preview_state` how much of the raster's bottom the viewport's controls cover at
/// the window's current scale factor. Called wherever a redraw is requested, so the value
/// is current for every frame the render worker draws afterwards.
pub fn publish_caption_inset(ui: &MainWindow, preview_state: &SolidPreviewState) {
    let scale = ui.window().scale_factor();
    preview_state.set_caption_inset(caption_inset_px(scale));
    preview_state.set_display_scale(scale);
}

/// Re-issues the planes of `ctx` at its just-updated camera pose to `preview_state`.
///
/// Sized to the Solid viewport's logical size. Camera-follow only: same planes, new pose,
/// never a re-solve. Does nothing while no planes are solved yet (`active_planes` empty).
///
/// The view mode is `SolidPreviewModel.view_mode`, whoever owns the picture.
///
/// Also forwards `ctx.design_gear` (the loaded design's gear tooth count and index
/// offset in teeth), so a Diagram-mode (`view_mode` 3) drag shows this design's gear wheel, via
/// [`SolidPreviewState::request_redraw`]. See `RenderContext::design_gear` for
/// the writers that keep it in sync with `active_planes`.
///
/// Sizes to `SolidPreviewModel.viewport_width`/`viewport_height`, the one picture's size.
///
/// Both dimensions are scaled by `ui.window().scale_factor()`, so the rasterizer produces a
/// physical-pixel image instead of one that Slint would upscale blurrily. Pointer picking maps
/// the logical position through the transform of the frame on screen (`tier_actions::
/// solid_picking::contain_pick_transform`: the frame's own scale and its letterbox margin;
/// the Diagram's hover and click go through the shown frame's size with
/// `ShownDiagram::hit_at`), which is that scale factor while the frame was drawn at the
/// viewport's size.
///
/// The render context's planes owner identifies the redraw's subject. A Slice override
/// only applies to a redraw of the design.
pub fn resubmit_at_current_pose(
    ui: &MainWindow,
    ctx: &RenderContext,
    preview_state: &SolidPreviewState,
) {
    resubmit_view(ui, ctx, preview_state, false);
}

/// Resubmits for a viewport layout pulse, keeping necessary camera and overlay updates.
pub(in crate::gui) fn resubmit_after_viewport_resize(
    ui: &MainWindow,
    ctx: &RenderContext,
    preview_state: &SolidPreviewState,
) {
    resubmit_view(ui, ctx, preview_state, true);
}

fn resubmit_view(
    ui: &MainWindow,
    ctx: &RenderContext,
    preview_state: &SolidPreviewState,
    resize_only: bool,
) {
    // The marker follows the pose immediately, including traced views whose next
    // beauty frame is still rendering. Defer past the caller's context lock.
    let _ = ui.as_weak().upgrade_in_event_loop(|ui| {
        ui.global::<crate::CrystalAxisModel>()
            .invoke_live_overlay_changed();
    });
    let view_mode = view_mode_index(ui.global::<SolidPreviewModel>().get_view_mode());
    publish_caption_inset(ui, preview_state);
    let scale = ui.window().scale_factor();
    let viewport_size = (
        device_pixels(ui.global::<SolidPreviewModel>().get_viewport_width() * scale),
        device_pixels(ui.global::<SolidPreviewModel>().get_viewport_height() * scale),
    );
    // Traced modes letterbox the image to the render size's aspect ratio; see
    // `contained_request_size`.
    let size = contained_request_size(view_mode, viewport_size, (ctx.width, ctx.height));
    if ctx.active_planes.is_empty() {
        // Keep the new view for the first plan even before there are planes to redraw.
        preview_state.note_view(solid_camera(ctx), size, view_mode);
        return;
    }
    // A preview keeps the stone through camera moves; otherwise the context's stone is drawn.
    if !preview_redraw(ui, ctx, size, view_mode) {
        let redraw = design_redraw(ctx, size, view_mode);
        if resize_only {
            preview_state.request_viewport_resize(redraw);
        } else {
            preview_state.request_redraw(redraw);
        }
    }
}

/// Shrinks `viewport_size` to the rectangle that Slint's `image-fit: contain` draws
/// `render_size` into.
///
/// The traced `Image` elements of `solid_viewport.slint` fit the render resolution
/// (`RenderContext::width`/`height`) into the viewport with `contain`. When the aspect ratios
/// differ, the traced image is letterboxed, so a raster requested at the raw viewport size
/// would overhang it. The edges overlay and the pick buffer must match the traced image's
/// on-screen rectangle, so they are requested at this function's output.
///
/// Only the traced modes (Path-Traced `1`, Both `2`, Ray-Traced `4`) are letterboxed. Solid
/// `0` and Diagram `3` never show the traced image, so the raw size is returned unchanged,
/// as is any zero dimension.
///
/// Other callers that request a solid raster for a traced mode (`submit_preview_replan` and
/// `push_viewport_after_background_solve` in the editor) must apply the same sizing, or the
/// overlay misaligns after an edit.
#[must_use]
pub(in crate::gui) fn contained_request_size(
    view_mode: u8,
    viewport_size: (u32, u32),
    render_size: (u32, u32),
) -> (u32, u32) {
    if !EditViewMode::from_raw(i32::from(view_mode)).is_traced() {
        return viewport_size;
    }
    let (viewport_width, viewport_height) = viewport_size;
    let (render_width, render_height) = render_size;
    if viewport_width == 0 || viewport_height == 0 || render_width == 0 || render_height == 0 {
        return viewport_size;
    }
    let viewport_aspect = viewport_width as f32 / viewport_height as f32;
    let render_aspect = render_width as f32 / render_height as f32;
    if render_aspect > viewport_aspect {
        // The traced image is wider than the viewport -- `contain` fits its
        // width and shrinks its height.
        let height = device_pixels((viewport_width as f32 / render_aspect).round().max(1.0));
        (viewport_width, height)
    } else {
        // The traced image is taller/narrower than the viewport -- `contain`
        // fits its height and shrinks its width. Already the on-screen size
        // whenever `render_aspect <= viewport_aspect`, so this branch is a near
        // no-op in that case beyond rounding.
        let width = device_pixels((viewport_height as f32 * render_aspect).round().max(1.0));
        (width, viewport_height)
    }
}

/// The logical size of the picture a pan drag moves the stone across, so the stone follows the
/// pointer and can reach the picture's edges (`pan_pose` measures in its half-heights).
///
/// A `traced` picture is the rectangle `image-fit: contain` draws the `render` resolution into
/// (see [`contained_request_size`]); the solid raster fills the whole `viewport`, as does a
/// traced picture before the render size is known.
#[must_use]
pub(super) const fn pan_picture_size(
    traced: bool,
    viewport: (f32, f32),
    render: (u32, u32),
) -> (f32, f32) {
    if !traced || render.0 == 0 || render.1 == 0 {
        return viewport;
    }
    let (render_width, render_height) = (render.0 as f32, render.1 as f32);
    let scale = (viewport.0 / render_width).min(viewport.1 / render_height);
    (render_width * scale, render_height * scale)
}

/// The logical size of the 3D viewport on screen and whether it shows a traced picture.
pub(super) fn shown_viewport(ui: &MainWindow) -> ((f32, f32), bool) {
    let preview = ui.global::<SolidPreviewModel>();
    (
        (preview.get_viewport_width(), preview.get_viewport_height()),
        EditViewMode::from_raw(preview.get_view_mode()).is_traced(),
    )
}

// The camera math (orbit bounds, Fit distance, pitch wrap) is shared with the web app's
// Solid view and lives in `pleochroma_solid::preview::camera`.
pub use pleochroma_solid::preview::camera::{
    fit_distance_for_radius, orbit_distance_bounds, wrap_pitch,
};

/// What a right-drag in the viewport turned: the key light (studio lighting) or the HDR map.
enum LightMoved {
    /// The light's new yaw and pitch, in radians.
    Light(f32, f32),
    /// The map's new yaw, in radians.
    Map(f32),
}

/// Wires `ViewportModel.on_light_move` and `on_light_pos_changed`, persisting through the
/// debounced `settings_store` like the other pose callbacks. They share no state with the
/// camera callbacks in [`setup_camera_and_lighting_callbacks`].
fn setup_light_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let render_ctx_light = render_ctx.clone();
    let settings_store_light = settings_store.clone();
    let ui_weak_light = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_light_move(move |dx: f32, dy: f32| {
            let moved = {
                let mut ctx = RenderContext::lock(&render_ctx_light);
                let (dx, dy) = unroll_drag_delta(ctx.camera_roll, dx, dy);
                ctx.dirty = true;
                if ctx.env_map.is_some() {
                    // With a map loaded the light controls turn the map; the light angles stay.
                    ctx.hdr_yaw = dx.mul_add(0.01, ctx.hdr_yaw).rem_euclid(TAU);
                    LightMoved::Map(ctx.hdr_yaw)
                } else {
                    ctx.light_yaw = dx.mul_add(0.01, ctx.light_yaw);
                    ctx.light_pitch = dy.mul_add(0.01, ctx.light_pitch).clamp(0.15, 1.55);
                    LightMoved::Light(ctx.light_yaw, ctx.light_pitch)
                }
            };
            let ui = ui_weak_light.upgrade();
            match moved {
                LightMoved::Map(hdr_yaw) => {
                    let degrees = hdr_yaw.to_degrees().rem_euclid(360.0) + 0.0;
                    settings_store_light.update(|s| s.settings.env_map_yaw_deg = degrees);
                    if let Some(ui) = &ui {
                        ui.global::<SettingsModel>().set_env_map_yaw_deg(degrees);
                    }
                }
                LightMoved::Light(light_yaw, light_pitch) => {
                    settings_store_light.update(|s| {
                        s.settings.light_yaw_deg = light_yaw.to_degrees();
                        s.settings.light_pitch_deg = light_pitch.to_degrees();
                    });
                    // The Lighting tab's direction sliders follow the drag.
                    if let Some(ui) = &ui {
                        let settings = ui.global::<SettingsModel>();
                        settings.set_light_yaw_deg(light_yaw.to_degrees().rem_euclid(360.0));
                        settings.set_light_pitch_deg(light_pitch.to_degrees());
                    }
                }
            }
        });

    let render_ctx_light_pos = render_ctx.clone();
    let settings_store_light_pos = settings_store.clone();
    ui.global::<ViewportModel>()
        .on_light_pos_changed(move |yaw_deg: f32, pitch_deg: f32| {
            // The degree box's commit lands here: the harness counts it.
            #[cfg(feature = "ui-harness")]
            crate::harness_support::degree_writes::note();
            {
                let mut ctx = RenderContext::lock(&render_ctx_light_pos);
                ctx.light_yaw = yaw_deg.to_radians();
                ctx.light_pitch = pitch_deg.to_radians().clamp(0.15, 1.55);
                ctx.dirty = true;
            }
            settings_store_light_pos.update(|s| {
                s.settings.light_yaw_deg = yaw_deg;
                s.settings.light_pitch_deg = pitch_deg;
            });
        });
}

/// Wires `ViewportModel.on_env_map_turn_changed` (the Map Rotation slider) and
/// `on_env_map_follow_changed` (the Turns with the Camera switch). The slider turns the map's own
/// yaw. The switch keeps the picture: turning it on takes the camera's yaw out of the map's yaw
/// (the map then adds it back), turning it off puts it in, so the map does not jump either way.
/// Both write the render context, the settings file and (for the switch) the controls from here;
/// Slint has no `changed` handler in this path.
fn setup_env_map_turn_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let render_ctx_turn = render_ctx.clone();
    let settings_store_turn = settings_store.clone();
    ui.global::<ViewportModel>()
        .on_env_map_turn_changed(move |degrees: f32| {
            if !degrees.is_finite() {
                return;
            }
            let degrees = degrees.rem_euclid(360.0) + 0.0;
            {
                let mut ctx = RenderContext::lock(&render_ctx_turn);
                ctx.hdr_yaw = degrees.to_radians();
                ctx.dirty = true;
            }
            settings_store_turn.update(|s| s.settings.env_map_yaw_deg = degrees);
        });

    let render_ctx_follow = render_ctx.clone();
    let settings_store_follow = settings_store.clone();
    let ui_weak_follow = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_env_map_follow_changed(move |on: bool| {
            let turned = {
                let mut ctx = RenderContext::lock(&render_ctx_follow);
                if ctx.follows.hdr_follows_camera == on {
                    None
                } else {
                    let camera_yaw = ctx.yaw;
                    let own = if on {
                        ctx.hdr_yaw - camera_yaw
                    } else {
                        ctx.hdr_yaw + camera_yaw
                    };
                    ctx.hdr_yaw = own.rem_euclid(TAU);
                    ctx.follows.hdr_follows_camera = on;
                    ctx.dirty = true;
                    Some(ctx.hdr_yaw.to_degrees().rem_euclid(360.0) + 0.0)
                }
            };
            let Some(degrees) = turned else {
                return;
            };
            settings_store_follow.update(|s| {
                s.settings.env_map_yaw_deg = degrees;
                s.settings.lighting_flags.env_map_follows_camera = on;
            });
            if let Some(ui) = ui_weak_follow.upgrade() {
                let settings = ui.global::<SettingsModel>();
                settings.set_env_map_yaw_deg(degrees);
                settings.set_env_map_follows_camera(on);
            }
        });
}

/// `ViewportModel.set_view`, selecting the pose by `kind`.
///
/// `0` = Front (girdle edge-on, index 0 towards the viewer), `1` = Top (straight down onto the
/// table), `2` = Bottom, `3` = Left, `4` = Right (the commonest inspection for windowing),
/// `5` = Fit, `6` = Turn 90°.
///
/// The pose is `pleochroma_solid::preview::camera::standard_view` of the world camera, the one
/// function the web and mobile pills use as well. Fit keeps the current orbit angle and roll and
/// recomputes `distance` and the app's framing shift for the picture on screen
/// (`fit_view::fit_basis`), clearing the pan. Turn 90° adds a quarter turn to the yaw about the
/// vertical axis (a face-up oval turns across the picture, Top included), keeping tilt, zoom and
/// the pan. Every kind but Fit clears the image-plane roll, so the drag directions are the usual
/// ones; the canonical views also centre the stone in the picture again (the pan); distance and
/// lighting stay untouched. An unknown kind changes nothing. Both viewports' pose pills call
/// this same callback.
fn setup_set_view_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
    mesh_bounding_radius: &Arc<Mutex<f64>>,
) {
    let render_ctx = render_ctx.clone();
    let settings_store = settings_store.clone();
    let preview_state = Arc::clone(preview_state);
    let mesh_bounding_radius = Arc::clone(mesh_bounding_radius);
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>().on_set_view(move |kind: i32| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        // An unknown kind leaves the camera as it is.
        let Some(view) = StandardView::from_index(kind) else {
            return;
        };
        // Only Fit needs the stone and the picture; measured outside the context lock.
        let (radius, band) = if view == StandardView::Fit {
            super::fit_view::fit_basis(&ui, &render_ctx, &mesh_bounding_radius)
        } else {
            (1.0, FreeBand::FULL)
        };
        let mut ctx = RenderContext::lock(&render_ctx);
        let result = standard_view(view, world_camera(&ctx), radius, band);
        let pose = result.pose;
        ctx.yaw = pose.yaw;
        ctx.pitch = pose.pitch;
        ctx.camera_roll = pose.roll;
        ctx.camera_pan = pose.pan;
        ctx.distance = pose.distance;
        if let Some(shift) = result.shift {
            // Fit moves the app's framing shift with the distance.
            ctx.frame_shift = shift;
        }
        ctx.dirty = true;
        resubmit_at_current_pose(&ui, &ctx, &preview_state);
        let (yaw, pitch, distance, roll, pan) = (
            ctx.yaw,
            ctx.pitch,
            ctx.distance,
            ctx.camera_roll,
            ctx.camera_pan,
        );
        drop(ctx);
        settings_store.update(|s| {
            s.settings.camera_yaw = yaw;
            s.settings.camera_pitch = pitch;
            s.settings.camera_distance = distance;
            s.settings.camera_roll = roll;
            s.settings.camera_pan = pan;
        });
    });
}

/// The orbit drag in progress in a viewport: the [`OrbitDrag`] made at the press, which fixes
/// once for the whole drag which way a horizontal drag turns the stone. Deciding it at every
/// step would flip it in the middle of a drag that crosses the pole, and the stone would turn
/// against the hand.
///
/// A step with no press before it (a drag whose press was not seen) takes the sign of the
/// pose it is given, as a drag that starts there.
#[derive(Debug, Default)]
pub(in crate::gui) struct OrbitHold(Cell<Option<OrbitDrag>>);

impl OrbitHold {
    /// The button went down with the stone shown at `pose`: a drag starts.
    pub(in crate::gui) fn press(&self, pose: CameraPose) {
        self.0.set(Some(OrbitDrag::begin(pose)));
    }

    /// The button went up: the drag is over.
    pub(in crate::gui) fn release(&self) {
        self.0.set(None);
    }

    /// The pose after `(dx, dy)` logical pixels of the drag from `pose`.
    pub(in crate::gui) fn step(&self, pose: CameraPose, dx: f32, dy: f32) -> CameraPose {
        let drag = self.0.get().unwrap_or_else(|| OrbitDrag::begin(pose));
        drag.step(pose, dx, dy)
    }
}

crate::gui::window_local::window_local! {
    /// The orbit drag of the Solid viewports (the editor's and the compare view's); the Slint
    /// callbacks run on the UI thread.
    static ORBIT: OrbitHold, holds: |_| false;
}

/// A camera drag starts with the stone shown at the world camera `world`.
fn press_orbit(world: CameraPose) {
    ORBIT.with(|hold| hold.press(world));
}

/// The camera drag is over.
fn release_orbit() {
    ORBIT.with(OrbitHold::release);
}

/// The world camera after an orbit step of `(dx, dy)` logical pixels from `world`.
fn orbit_pose(world: CameraPose, dx: f32, dy: f32) -> CameraPose {
    ORBIT.with(|hold| hold.step(world, dx, dy))
}

/// Wires orbit dragging through the shared camera math, including image-plane roll.
fn setup_orbit_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = render_ctx.clone();
    let settings_store = settings_store.clone();
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_camera_orbit(move |dx: f32, dy: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let (yaw, pitch) = {
                let mut ctx = RenderContext::lock(&render_ctx);
                // The WORLD camera moves, never the turned Solid camera. The way up was read
                // at the press (`setup_camera_drag_callbacks`), so a drag across the pole keeps
                // following the hand.
                let world = world_camera(&ctx);
                let pose = orbit_pose(world, dx, dy);
                ctx.yaw = pose.yaw;
                ctx.pitch = pose.pitch;
                ctx.dirty = true;
                resubmit_at_current_pose(&ui, &ctx, &preview_state);
                (ctx.yaw, ctx.pitch)
            };
            settings_store.update(|s| {
                s.settings.camera_yaw = yaw;
                s.settings.camera_pitch = pitch;
            });
        });
}

/// Wires pan dragging (`ViewportModel.camera_pan`: the middle button, or Ctrl or Cmd with the
/// left button) through [`pan_pose`]: the stone follows the pointer across the picture on
/// screen ([`pan_picture_size`]) and stays in it.
///
/// Camera motion like an orbit step: the context is marked dirty, the solid raster is redrawn
/// at the new pose and the pan is persisted. A step the clamp swallows (the stone already at
/// the picture's edge) changes nothing, so the converged image stays.
fn setup_pan_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = render_ctx.clone();
    let settings_store = settings_store.clone();
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_camera_pan(move |dx: f32, dy: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let (viewport, traced) = shown_viewport(&ui);
            let pan = {
                let mut ctx = RenderContext::lock(&render_ctx);
                let (width, height) = pan_picture_size(traced, viewport, (ctx.width, ctx.height));
                let pose = pan_pose(world_camera(&ctx), dx, dy, width, height);
                if pose.pan == ctx.camera_pan {
                    return;
                }
                ctx.camera_pan = pose.pan;
                ctx.dirty = true;
                resubmit_at_current_pose(&ui, &ctx, &preview_state);
                ctx.camera_pan
            };
            settings_store.update(|s| s.settings.camera_pan = pan);
        });
}

/// Wires up camera orbit/pan/zoom, light move/position, and reset-camera callbacks. Each also
/// feeds the debounced `settings_store` so camera pose and light position survive a restart.
///
/// `preview_state` is the solid-inspection preview controller -- dragging or
/// zooming the design viewport moves the shared camera (yaw/pitch/distance/pan), so `on_camera_orbit`/`on_camera_pan`/`on_camera_zoom`
/// re-issue the last solved plane set at the new pose (see
/// `resubmit_at_current_pose`) while still holding `render_ctx`'s lock.
pub(in crate::gui) fn setup_camera_and_lighting_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
    mesh_bounding_radius: &Arc<Mutex<f64>>,
) {
    setup_orbit_callback(ui, render_ctx, settings_store, preview_state);
    setup_pan_callback(ui, render_ctx, settings_store, preview_state);
    super::look_angles::setup_look_angle_callbacks(ui);
    // The Stone Pose controls and the Alt-drag / Ctrl+Shift-drag gesture, tested in the viewport
    // before the pan.
    super::stone_pose::setup_stone_pose_callbacks(ui, render_ctx, settings_store, preview_state);

    let render_ctx_zoom = render_ctx.clone();
    let settings_store_zoom = settings_store.clone();
    let preview_state_zoom = Arc::clone(preview_state);
    let mesh_bounding_radius_zoom = Arc::clone(mesh_bounding_radius);
    let ui_weak_zoom = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_camera_zoom(move |delta: f32| {
            let Some(ui) = ui_weak_zoom.upgrade() else {
                return;
            };
            // The zoom range's far end follows the Fit framing of the stone on screen, so the
            // wheel can always reach (and come back from) the distance Fit chooses.
            let (radius, band) =
                super::fit_view::fit_basis(&ui, &render_ctx_zoom, &mesh_bounding_radius_zoom);
            let distance = {
                let mut ctx = RenderContext::lock(&render_ctx_zoom);
                ctx.distance = zoom_step(ctx.distance, delta, radius, band);
                ctx.dirty = true;
                resubmit_at_current_pose(&ui, &ctx, &preview_state_zoom);
                ctx.distance
            };
            settings_store_zoom.update(|s| s.settings.camera_distance = distance);
        });

    setup_light_callbacks(ui, render_ctx, settings_store);
    setup_env_map_turn_callbacks(ui, render_ctx, settings_store);

    setup_set_view_callback(
        ui,
        render_ctx,
        settings_store,
        preview_state,
        mesh_bounding_radius,
    );

    reset::setup_reset_camera_callback(ui, render_ctx, settings_store, preview_state);
    reset::setup_reset_lighting_tab_callback(ui, render_ctx, settings_store, preview_state);

    // Settings are loaded by now. The built-in stand-in is framed like Fit: at the default pose
    // distance the frame would cut it.
    super::fit_view::frame_stand_in_stone(ui, render_ctx);

    super::camera_handles::register_camera(
        ui,
        render_ctx,
        settings_store,
        preview_state,
        mesh_bounding_radius,
    );
}

/// Mirrors `ViewportModel.camera_drag_begin`/`camera_drag_end` (both viewports' orbit, pan and
/// light drags) into `RenderContext::holds.camera_drag_held`, which `Holds::view_held` reads.
/// Only this flag changes here: each move in
/// `on_camera_orbit`/`on_camera_pan`/`on_light_move` still restarts the interactive preview.
///
/// The press also takes the orbit's way up from the world camera at that moment ([`OrbitHold`]),
/// which `on_camera_orbit` keeps for every step of the drag.
pub(in crate::gui) fn setup_camera_drag_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let render_ctx_begin = render_ctx.clone();
    let ui_weak_begin = ui.as_weak();
    ui.global::<ViewportModel>().on_camera_drag_begin(move || {
        if let Some(ui) = ui_weak_begin.upgrade() {
            drag_holds::change(&ui, &render_ctx_begin, |holds| holds.camera_drag_held = true);
        }
        let camera = world_camera(&RenderContext::lock(&render_ctx_begin));
        press_orbit(camera);
    });

    let render_ctx_end = render_ctx.clone();
    let ui_weak_end = ui.as_weak();
    ui.global::<ViewportModel>().on_camera_drag_end(move || {
        release_orbit();
        if let Some(ui) = ui_weak_end.upgrade() {
            drag_holds::change(&ui, &render_ctx_end, |holds| holds.camera_drag_held = false);
        }
    });
}

mod reset;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pan_tests;
