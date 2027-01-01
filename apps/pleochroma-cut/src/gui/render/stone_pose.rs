//! The Stone Pose controls: the Lighting tab's STONE POSE group, the Alt-drag and Ctrl+Shift-drag
//! gesture in the Design picture, Face the Camera, Product Shot and the chip that stands the
//! stone as designed.
//!
//! Every change goes one way: the pose is written to `RenderContext::stone_pose`, the context is
//! marked dirty, the Solid raster is redrawn at the new pose ([`resubmit_at_current_pose`]), the
//! pose is stored in the settings (`AppSettings::stone_pose`) and the controls are refreshed from
//! the clamped pose. While a slider holds the stone, `Holds::pose.slider_held` is set, and while
//! the gesture does, `Holds::pose.drag_held`; each lets go of its own flag only. While one is
//! set, the Stone Shadow waits for the release and the remote settle does not dispatch
//! mid-motion.

use super::{
    camera_lighting::{pan_picture_size, resubmit_at_current_pose, shown_viewport},
    drag_holds,
    look_angles::{POSE_ANGLES, drop_typed},
};
use crate::{
    MainWindow, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Asked, Lost, Question, run_in_background},
        messages::MessageKind,
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
    settings::{SettingsPersister, model::AppSettings},
};
use glam::Vec3;
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    render_setup::StonePose,
};
use slint::{ComponentHandle, Weak};
use std::sync::{Arc, Mutex};

mod math;
mod slider_hold;
mod text;

use slider_hold::SliderHold;

pub(in crate::gui::render) use math::solid_vertices;
pub use math::{ProductShot, face_camera_pose, pose_drag_step, product_shot};
pub use text::{pose_chip_text, pose_export_text, product_shot_toast};

/// [`product_shot`] for the stone whose `corners` were measured before ([`with_corners`]), framed
/// for the picture the view shows (the Design viewport, or a traced picture's own shape). The
/// camera yaw and the Stone Pose spin are the context's.
#[must_use]
pub(super) fn product_shot_for_view(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    corners: &[Vec3],
) -> Option<ProductShot> {
    let (yaw, spin, render_size) = {
        let ctx = RenderContext::lock(render_ctx);
        (ctx.yaw, ctx.stone_pose.spin_deg, (ctx.width, ctx.height))
    };
    let (viewport, traced) = shown_viewport(ui);
    let (width, height) = pan_picture_size(traced, viewport, render_size);
    let aspect = if width > 0.0 && height > 0.0 {
        width / height
    } else {
        1.0
    };
    product_shot(corners, yaw, spin, aspect)
}

/// The stone whose corners are measured, as the context held it when the question was asked.
struct MeasuredStone {
    planes: Arc<Vec<GpuFacetPlane>>,
    tools: Arc<Vec<ToolPrimitive>>,
}

/// What happens with corners that arrive.
#[derive(Debug, PartialEq, Eq)]
enum CornersLanding {
    Unwanted,
    StoneChanged,
    Show,
}

/// `Unwanted` when a newer question was asked; `StoneChanged` when one of the two lists in the
/// context is another `Arc`.
fn corners_landing(asked: &Asked, stone: &MeasuredStone, ctx: &RenderContext) -> CornersLanding {
    if !asked.still_wanted() {
        CornersLanding::Unwanted
    } else if !Arc::ptr_eq(&stone.planes, &ctx.active_planes)
        || !Arc::ptr_eq(&stone.tools, &ctx.active_tools)
    {
        CornersLanding::StoneChanged
    } else {
        CornersLanding::Show
    }
}

/// Measures the corners of the stone in the render context on a worker and gives them to `done`.
/// A stone that was replaced meanwhile is measured again. `done` is not called when a newer
/// question was asked.
pub(super) fn with_corners(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    asked: Asked,
    done: impl FnOnce(&MainWindow, Result<Vec<Vec3>, Lost>) + 'static,
) {
    let stone = {
        let ctx = RenderContext::lock(render_ctx);
        MeasuredStone {
            planes: Arc::clone(&ctx.active_planes),
            tools: Arc::clone(&ctx.active_tools),
        }
    };
    let planes = Arc::clone(&stone.planes);
    let tools = Arc::clone(&stone.tools);
    let render_ctx = Arc::clone(render_ctx);
    run_in_background(
        "product-shot",
        ui,
        move || solid_vertices(&planes, &tools),
        move |ui, corners| {
            let landing = corners_landing(&asked, &stone, &RenderContext::lock(&render_ctx));
            match landing {
                CornersLanding::Unwanted => {}
                CornersLanding::StoneChanged => with_corners(ui, &render_ctx, asked, done),
                CornersLanding::Show => done(ui, corners),
            }
        },
    );
}

/// Writes `shot`'s pose and camera into the render context and marks it dirty. The caller
/// stores the same values in the settings and redraws the Solid raster if it wants to.
pub(super) const fn write_product_shot(ctx: &mut RenderContext, shot: &ProductShot) {
    ctx.stone_pose = shot.pose;
    ctx.yaw = shot.yaw;
    ctx.pitch = shot.pitch;
    ctx.camera_roll = shot.roll;
    ctx.distance = shot.distance;
    ctx.camera_pan = shot.pan;
    // The shot's own layout, as the exports show it: no framing shift of the editor's picture.
    ctx.frame_shift = 0.0;
    ctx.dirty = true;
}

/// Stores `shot`'s pose and camera in the settings, the view the window starts with next time.
pub(super) const fn store_product_shot(app: &mut AppSettings, shot: &ProductShot) {
    app.stone_pose = shot.pose.to_array();
    app.camera_yaw = shot.yaw;
    app.camera_pitch = shot.pitch;
    app.camera_roll = shot.roll;
    app.camera_distance = shot.distance;
    app.camera_pan = shot.pan;
}

/// Stands the stone as designed in the render context: what the Lighting tab's "Reset this tab"
/// does to the pose (the settings are cleared by `AppSettings::reset_lighting_tab`'s own rule).
pub(in crate::gui) const fn stand_as_designed(ctx: &mut RenderContext) {
    ctx.stone_pose = StonePose::IDENTITY;
}

/// Shows `pose` in the controls: the chip and the export line always, the three angles unless
/// `keep_angles` (a slider the person is dragging must not be moved under the hand: a turn of 360
/// would read back as 0).
pub(in crate::gui) fn push_stone_pose_to_controls(
    ui: &MainWindow,
    pose: StonePose,
    keep_angles: bool,
) {
    let settings = ui.global::<SettingsModel>();
    if !keep_angles {
        settings.set_stone_tilt_deg(pose.tilt_deg);
        settings.set_stone_turn_deg(pose.turn_deg);
        settings.set_stone_spin_deg(pose.spin_deg);
    }
    settings.set_stone_pose_chip(pose_chip_text(pose).into());
    settings.set_stone_pose_detail(pose_export_text(pose).into());
}

/// Writes `pose` (clamped) to the render context and the settings, redraws the Solid raster and
/// refreshes the controls ([`push_stone_pose_to_controls`]). A pose the context already holds
/// changes nothing but the controls.
fn apply_pose(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &SettingsPersister,
    preview_state: &SolidPreviewState,
    pose: StonePose,
    keep_angles: bool,
) {
    let pose = pose.clamped();
    let changed = {
        let mut ctx = RenderContext::lock(render_ctx);
        if ctx.stone_pose == pose {
            false
        } else {
            ctx.stone_pose = pose;
            ctx.dirty = true;
            resubmit_at_current_pose(ui, &ctx, preview_state);
            drop(ctx);
            true
        }
    };
    if changed {
        settings_store.update(|s| s.settings.stone_pose = pose.to_array());
    }
    push_stone_pose_to_controls(ui, pose, keep_angles);
}

/// Wires `SettingsModel.stone_pose_changed` (the sliders and fields), `stone_pose_reset`,
/// `stone_face_camera` and `stone_product_shot`, shows the stored pose in the controls, and wires
/// the viewport's pose drag (`ViewportModel.stone_pose_drag` with its button edges).
pub(in crate::gui) fn setup_stone_pose_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    setup_pose_changed(ui, render_ctx, settings_store, preview_state);
    setup_reset(ui, render_ctx, settings_store, preview_state);
    setup_face_camera(ui, render_ctx, settings_store, preview_state);
    setup_product_shot(ui, render_ctx, settings_store, preview_state);
    setup_pose_drag(ui, render_ctx, settings_store, preview_state);
    let pose = RenderContext::lock(render_ctx).stone_pose;
    push_stone_pose_to_controls(ui, pose, false);
}

/// The sliders (live, held) and the number fields (on Enter).
fn setup_pose_changed(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = Arc::clone(render_ctx);
    let settings_store = Arc::clone(settings_store);
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    let hold = SliderHold::default();
    ui.global::<SettingsModel>()
        .on_stone_pose_changed(move |tilt, turn, spin, live| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if live {
                hold.engage(&ui, &render_ctx);
            }
            // A committed box value or a slider release: the harness counts it.
            #[cfg(feature = "ui-harness")]
            if !live {
                crate::harness_support::degree_writes::note_pose();
            }
            apply_pose(
                &ui,
                &render_ctx,
                &settings_store,
                &preview_state,
                StonePose::from_array([tilt, turn, spin]),
                live,
            );
            if !live {
                hold.release(&ui, &render_ctx);
            }
        });
}

/// The group's Reset and the Live view's chip: the stone as designed.
fn setup_reset(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = Arc::clone(render_ctx);
    let settings_store = Arc::clone(settings_store);
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    ui.global::<SettingsModel>().on_stone_pose_reset(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        drop_typed(&ui, &POSE_ANGLES);
        apply_pose(
            &ui,
            &render_ctx,
            &settings_store,
            &preview_state,
            StonePose::IDENTITY,
            false,
        );
    });
}

/// Face the Camera: the table turns to the eye, the spin stays.
fn setup_face_camera(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = Arc::clone(render_ctx);
    let settings_store = Arc::clone(settings_store);
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    ui.global::<SettingsModel>().on_stone_face_camera(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let pose = {
            let ctx = RenderContext::lock(&render_ctx);
            face_camera_pose(
                ctx.yaw,
                ctx.pitch,
                ctx.camera_roll,
                ctx.camera_pan,
                ctx.stone_pose.spin_deg,
            )
        };
        // A camera that cannot be built has no eye to face.
        let Some(pose) = pose else {
            return;
        };
        apply_pose(
            &ui,
            &render_ctx,
            &settings_store,
            &preview_state,
            pose,
            false,
        );
    });
}

/// Product Shot: pose and camera in one step, lighting untouched. The camera is written like a
/// pose pill's (`setup_set_view_callback`): the context, a redraw, then the settings.
fn setup_product_shot(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx = Arc::clone(render_ctx);
    let settings_store = Arc::clone(settings_store);
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    let question = Question::default();
    ui.global::<SettingsModel>()
        .on_stone_product_shot(move |tray_in_scope| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let asked_pose = RenderContext::lock(&render_ctx).stone_pose;
            let asked = question.ask();
            let ctx = Arc::clone(&render_ctx);
            let store = Arc::clone(&settings_store);
            let preview = Arc::clone(&preview_state);
            with_corners(&ui, &render_ctx, asked, move |ui, corners| {
                show_product_shot(
                    ui,
                    &ctx,
                    &store,
                    &preview,
                    tray_in_scope,
                    asked_pose,
                    corners,
                );
            });
        });
}

/// Poses the stone and the camera from the measured `corners`, unless the cutter posed the stone
/// since the button was pressed (`asked_pose`): that is the newer wish.
fn show_product_shot(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &SettingsPersister,
    preview_state: &SolidPreviewState,
    tray_in_scope: bool,
    asked_pose: StonePose,
    corners: Result<Vec<Vec3>, Lost>,
) {
    if RenderContext::lock(render_ctx).stone_pose != asked_pose {
        return;
    }
    let corners = match corners {
        Ok(corners) => corners,
        Err(lost) => {
            show_toast(
                ui,
                &lost.sentence("Product Shot could not measure the stone"),
                MessageKind::Error,
            );
            return;
        }
    };
    let Some(shot) = product_shot_for_view(ui, render_ctx, &corners) else {
        show_toast(ui, "Product Shot needs a solved stone.", MessageKind::Info);
        return;
    };
    let tray_reflection = {
        let mut ctx = RenderContext::lock(render_ctx);
        write_product_shot(&mut ctx, &shot);
        resubmit_at_current_pose(ui, &ctx, preview_state);
        ctx.tray_reflection
    };
    settings_store.update(|s| store_product_shot(&mut s.settings, &shot));
    push_stone_pose_to_controls(ui, shot.pose, false);
    show_toast(
        ui,
        product_shot_toast(tray_reflection, tray_in_scope),
        MessageKind::Info,
    );
}

/// The viewport gesture: Alt or Ctrl and Shift with the left button, vertical tilts, horizontal
/// turns. The button edges hold the shadow like a slider does.
fn setup_pose_drag(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let model = ui.global::<ViewportModel>();

    let begin_ctx = Arc::clone(render_ctx);
    let begin_weak: Weak<MainWindow> = ui.as_weak();
    model.on_stone_pose_drag_begin(move || {
        if let Some(ui) = begin_weak.upgrade() {
            drag_holds::change(&ui, &begin_ctx, |holds| holds.pose.drag_held = true);
        }
    });

    let end_ctx = Arc::clone(render_ctx);
    let end_weak = ui.as_weak();
    model.on_stone_pose_drag_end(move || {
        if let Some(ui) = end_weak.upgrade() {
            drag_holds::change(&ui, &end_ctx, |holds| holds.pose.drag_held = false);
        }
    });

    let render_ctx = Arc::clone(render_ctx);
    let settings_store = Arc::clone(settings_store);
    let preview_state = Arc::clone(preview_state);
    let ui_weak = ui.as_weak();
    model.on_stone_pose_drag(move |dx, dy| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let pose = {
            let ctx = RenderContext::lock(&render_ctx);
            pose_drag_step(ctx.stone_pose, ctx.yaw, ctx.camera_roll, dx, dy)
        };
        apply_pose(
            &ui,
            &render_ctx,
            &settings_store,
            &preview_state,
            pose,
            false,
        );
    });
}

#[cfg(test)]
mod tests;
