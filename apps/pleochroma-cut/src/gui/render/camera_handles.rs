//! Camera handle registration and controls for runtime camera reframe and UI harness.

use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        render::{
            camera_lighting::{resubmit_at_current_pose, wrap_pitch},
            pose_camera::solid_camera,
        },
        solid_preview::preview_state::SolidPreviewState,
    },
    settings::SettingsPersister,
};
use pleochroma_solid::preview::{CameraPose, camera::orbit_distance_bounds_in};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, PoisonError, Weak};

pub struct CameraHandles {
    pub(crate) ui: slint::Weak<MainWindow>,
    pub(crate) render_ctx: Weak<Mutex<RenderContext>>,
    pub(crate) settings_store: Weak<SettingsPersister>,
    pub(crate) preview_state: Weak<SolidPreviewState>,
    pub(crate) mesh_bounding_radius: Weak<Mutex<f64>>,
}

crate::gui::window_local::window_local! {
    /// The camera handles for the main window built last (UI thread only).
    static CAMERA: Option<CameraHandles>, holds: |_| false;
}

/// Remembers weak handles to the camera context and wiring, for reframing and the harness.
pub fn register_camera(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
    mesh_bounding_radius: &Arc<Mutex<f64>>,
) {
    CAMERA.set(Some(CameraHandles {
        ui: ui.as_weak(),
        render_ctx: Arc::downgrade(render_ctx),
        settings_store: Arc::downgrade(settings_store),
        preview_state: Arc::downgrade(preview_state),
        mesh_bounding_radius: Arc::downgrade(mesh_bounding_radius),
    }));
}

/// Camera pose (yaw and pitch in radians, distance) of the registered viewport, if any.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn camera_pose() -> Option<(f32, f32, f32)> {
    CAMERA.peek(|guard| {
        let handles = guard.as_ref()?;
        let render_ctx = handles.render_ctx.upgrade()?;
        let ctx = RenderContext::lock(&render_ctx);
        Some((ctx.yaw, ctx.pitch, ctx.distance))
    })
}

/// The camera of the Solid picture now, for a reader that draws a picture of its own.
///
/// Read only: Cutting Mode draws its own picture from the same direction.
#[must_use]
pub fn shown_camera() -> Option<CameraPose> {
    CAMERA.peek(|guard| {
        let render_ctx = guard.as_ref()?.render_ctx.upgrade()?;
        Some(camera_of(&render_ctx))
    })
}

/// The Solid camera of `ctx`, read through a poisoned lock and without the edit guard of
/// [`RenderContext::lock`].
fn camera_of(ctx: &Mutex<RenderContext>) -> CameraPose {
    solid_camera(&ctx.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The pan of the registered viewport (`[x, y]` in image half-heights, x right, y up), if any.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn camera_pan() -> Option<[f32; 2]> {
    CAMERA.peek(|guard| {
        let handles = guard.as_ref()?;
        let render_ctx = handles.render_ctx.upgrade()?;
        let ctx = RenderContext::lock(&render_ctx);
        Some(ctx.camera_pan)
    })
}

/// The framing shift of the registered viewport, in image half-heights, if any.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn camera_frame_shift() -> Option<f32> {
    CAMERA.peek(|guard| {
        let handles = guard.as_ref()?;
        let render_ctx = handles.render_ctx.upgrade()?;
        let ctx = RenderContext::lock(&render_ctx);
        Some(ctx.frame_shift)
    })
}

/// The light's current yaw and pitch in radians, read without changing the render.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn light_pose() -> Option<(f32, f32)> {
    CAMERA.peek(|guard| {
        let handles = guard.as_ref()?;
        let render_ctx = handles.render_ctx.upgrade()?;
        let ctx = RenderContext::lock(&render_ctx);
        Some((ctx.light_yaw, ctx.light_pitch))
    })
}

/// Sets the camera pose (yaw and pitch in radians). A `None` distance keeps the current one.
/// Any distance is clamped to the wheel's zoom range ([`orbit_distance_bounds_in`] of the stone
/// and picture Fit frames, [`super::fit_view::fit_basis`]).
pub fn set_camera_pose(yaw: f32, pitch: f32, distance: Option<f32>) -> bool {
    CAMERA.peek(|guard| {
        let Some(handles) = guard.as_ref() else {
            return false;
        };
        let Some(ui) = handles.ui.upgrade() else {
            return false;
        };
        let Some(render_ctx) = handles.render_ctx.upgrade() else {
            return false;
        };
        let Some(settings_store) = handles.settings_store.upgrade() else {
            return false;
        };
        let Some(preview_state) = handles.preview_state.upgrade() else {
            return false;
        };
        let Some(mesh_bounding_radius) = handles.mesh_bounding_radius.upgrade() else {
            return false;
        };

        let (radius, band) = super::fit_view::fit_basis(&ui, &render_ctx, &mesh_bounding_radius);
        let (min, max) = orbit_distance_bounds_in(radius, band);
        let pitch = wrap_pitch(pitch);

        let mut ctx = RenderContext::lock(&render_ctx);
        let target_distance = distance.unwrap_or(ctx.distance).clamp(min, max);
        ctx.yaw = yaw;
        ctx.pitch = pitch;
        ctx.distance = target_distance;
        ctx.dirty = true;
        resubmit_at_current_pose(&ui, &ctx, &preview_state);
        drop(ctx);

        settings_store.update(|s| {
            s.settings.camera_yaw = yaw;
            s.settings.camera_pitch = pitch;
            s.settings.camera_distance = target_distance;
        });
        true
    })
}

/// Returns what `set_view(5)` (Fit) would set for the current view and stone size.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn fit_distance_now() -> Option<f32> {
    CAMERA.peek(|guard| {
        let handles = guard.as_ref()?;
        let ui = handles.ui.upgrade()?;
        let render_ctx = handles.render_ctx.upgrade()?;
        let mesh_bounding_radius = handles.mesh_bounding_radius.upgrade()?;
        Some(
            crate::gui::render::fit_view::fit_distance(&ui, &render_ctx, &mesh_bounding_radius)
                .distance,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pose of the Solid picture is read with the pan and the framing shift, also through a
    /// poisoned lock, and nothing of the context is written.
    #[test]
    fn the_camera_is_read_and_never_written() {
        let ctx = Arc::new(Mutex::new(RenderContext {
            yaw: 0.4,
            pitch: 0.7,
            distance: 6.5,
            camera_pan: [0.2, -0.1],
            frame_shift: 0.15,
            dirty: false,
            ..RenderContext::default()
        }));
        let wanted = solid_camera(&ctx.lock().expect("the lock is free"));
        let kept = || {
            let ctx = ctx.lock().unwrap_or_else(PoisonError::into_inner);
            (
                [ctx.yaw, ctx.pitch, ctx.distance, ctx.frame_shift].map(f32::to_bits),
                ctx.camera_pan.map(f32::to_bits),
                ctx.dirty,
            )
        };
        let before = kept();
        let pose = camera_of(&ctx);
        assert_eq!(pose, wanted);
        assert_eq!((pose.yaw, pose.pitch, pose.distance), (0.4, 0.7, 6.5));
        assert_eq!(kept(), before);

        let held = Arc::clone(&ctx);
        let joined = std::thread::spawn(move || {
            let _guard = held.lock().expect("the lock is free");
            panic!("poison the render context lock");
        })
        .join();
        assert!(joined.is_err() && ctx.is_poisoned());
        assert_eq!(camera_of(&ctx), wanted);
        assert_eq!(kept(), before);

        assert_eq!(shown_camera(), None, "no window registered on this thread");
    }
}
