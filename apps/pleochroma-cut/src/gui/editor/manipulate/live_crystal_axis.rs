//! Immediate axis projection over the picture of a design the editor does not own, independent
//! of tracing. The lines are the shared `pleochroma_editor::manipulate::crystal_axis` ones
//! (the Y (beta) direction and the optic axes of a biaxial stone included) over the fitted
//! picture.

use super::{Shared, crystal_axis_overlay::show_lines};
use crate::{
    CrystalAxisModel, MainWindow, SolidPreviewModel, ViewportModel,
    gui::{
        render::{crystal_axis_ui, pose_camera::solid_camera},
        view_modes::EditViewMode,
    },
};
use pleochroma::optics::{
    materials::GemMaterial,
    raytracer::{Camera, DEFAULT_FOV_DEG},
};
use pleochroma_editor::manipulate::crystal_axis::{
    AxisLines, axis_lines, traced_length, traced_view, view_of,
};
use slint::ComponentHandle;
use std::sync::PoisonError;

/// The read-only lines over the fitted picture, or `None` when there is nothing to draw them
/// on or the stone has no axis.
fn placed(ui: &MainWindow, shared: &Shared, material: &GemMaterial) -> Option<AxisLines> {
    let preview = ui.global::<SolidPreviewModel>();
    let viewport = (preview.get_viewport_width(), preview.get_viewport_height());
    if viewport.0 <= 0.0 || viewport.1 <= 0.0 {
        return None;
    }
    let shown_length = shared
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .and_then(view_of)
        .map(|(_, length)| length);
    // Read under the lock, which is released before any Slint call.
    let (render_size, pose, distance) = {
        let render = shared
            .render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if render.active_planes.is_empty() {
            return None;
        }
        (
            (render.width, render.height),
            solid_camera(&render),
            render.distance,
        )
    };
    let axes = crystal_axis_ui::shown_axes(ui, material)?;
    let view = ui.global::<ViewportModel>();
    let image = view.get_render_image().size();
    let traced = EditViewMode::from_raw(preview.get_view_mode()).is_traced();
    let image = if traced && image.width > 0 && image.height > 0 {
        (image.width as f32, image.height as f32)
    } else if traced {
        (render_size.0 as f32, render_size.1 as f32)
    } else {
        viewport
    };
    // The axes are in the stone's own frame and the marker lies over the picture the design
    // viewport shows. With a Stone Pose that picture is the stone turned in front of the camera, which
    // is the unrotated stone seen by the camera turned by the inverse pose.
    let camera = Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
        .ok()?
        .with_roll(pose.roll)
        .with_pan(pose.pan);
    let length = traced_length(shown_length, distance);
    // A traced view carries the letterbox offset in view units, so the scale is 1.
    traced_view(camera, viewport, image)
        .and_then(|view| axis_lines(&view, length, &axes, &[], 1.0))
}

/// Writes the read-only lines of `material` into the model, or hides them. Nothing is cleared
/// first, so the lines are never blank between two frames.
pub(super) fn place(ui: &MainWindow, shared: &Shared, material: Option<&GemMaterial>) {
    let model = ui.global::<CrystalAxisModel>();
    let Some(lines) = material.and_then(|material| placed(ui, shared, material)) else {
        model.set_live_overlay_visible(false);
        model.set_live_second_visible(false);
        show_lines(&model.get_live_third_lines(), &[], |rows| {
            model.set_live_third_lines(rows);
        });
        show_lines(&model.get_live_optic_lines(), &[], |rows| {
            model.set_live_optic_lines(rows);
        });
        return;
    };
    model.set_live_axis_x0(lines.axis.from.0);
    model.set_live_axis_y0(lines.axis.from.1);
    model.set_live_axis_x1(lines.axis.to.0);
    model.set_live_axis_y1(lines.axis.to.1);
    if let Some(second) = &lines.second {
        model.set_live_second_x0(second.from.0);
        model.set_live_second_y0(second.from.1);
        model.set_live_second_x1(second.to.0);
        model.set_live_second_y1(second.to.1);
    }
    model.set_live_second_visible(lines.second.is_some());
    show_lines(&model.get_live_third_lines(), &lines.third, |rows| {
        model.set_live_third_lines(rows);
    });
    show_lines(&model.get_live_optic_lines(), &lines.optic, |rows| {
        model.set_live_optic_lines(rows);
    });
    model.set_live_overlay_visible(true);
}

/// The read-only lines alone (`CrystalAxisModel.live_overlay_changed`): the size of the
/// picture or the camera changed.
pub(super) fn refresh(ui: &MainWindow, shared: &Shared) {
    let material = if ui.global::<CrystalAxisModel>().get_show_axis() {
        let render = shared
            .render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        crystal_axis_ui::resolved_material(&render)
    } else {
        None
    };
    place(ui, shared, material.as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        render::pose_camera::inverse_pose_camera, solid_preview::preview_state::CameraPose,
    };
    use glam::Vec3;
    use pleochroma_editor::manipulate::{ScreenSize, project};

    /// With a Stone Pose the marker lies on the posed stone: a point of the axis in the stone's
    /// frame, seen by the inverse-pose camera, lands where the pose carries it in the plain camera.
    #[test]
    fn marker_of_a_posed_stone_lies_on_the_posed_stone() {
        let size = ScreenSize::new(600.0, 500.0);
        let pose = pleochroma::render_setup::StonePose {
            tilt_deg: 70.0,
            turn_deg: 25.0,
            spin_deg: 10.0,
        };
        let live = CameraPose {
            yaw: 0.4,
            pitch: 0.3,
            roll: 0.2,
            distance: 2.4,
            pan: [0.1, 0.05],
        };
        let plain = Camera::new(live.yaw, live.pitch, live.distance, DEFAULT_FOV_DEG)
            .expect("a fixed pose is a valid camera")
            .with_roll(live.roll)
            .with_pan(live.pan);
        let turned = inverse_pose_camera(pose, live);
        let marker = Camera::new(turned.yaw, turned.pitch, turned.distance, DEFAULT_FOV_DEG)
            .expect("an inverse pose is a valid camera")
            .with_roll(turned.roll)
            .with_pan(turned.pan);
        let axis = Vec3::new(0.3, 0.8, -0.2).normalize() * 0.5;
        let on_stone = project(&plain, pose.rotation() * axis, size).unwrap();
        let drawn = project(&marker, axis, size).unwrap();
        assert!((on_stone.x - drawn.x).abs() < 0.5, "{on_stone:?} {drawn:?}");
        assert!((on_stone.y - drawn.y).abs() < 0.5, "{on_stone:?} {drawn:?}");
    }
}
