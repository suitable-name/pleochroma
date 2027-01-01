//! The frame path of the view: asking the render thread for a frame and taking a finished
//! or failed frame into the window.
//!
//! [`request_render`] sends the current scene with the current camera and render options,
//! the scan's layers riding along; [`frame_ready`] shows a finished frame unless a newer
//! one already is, and [`frame_failed`] reports the frame the render thread panicked on.

use super::{
    Undrawn,
    axis_gizmo::{self, StoneAxes},
    frame_size, interaction,
    state::ViewState,
    render::{FrameRequest, RenderedFrame},
    renderer::{CutFaces, Hover, RenderOptions, RenderRequest},
    scene::SceneKind,
    tell_undrawn, zoning_view,
};
use crate::{RoughPlanModel, gui::rough_plan::host::Host};
use slint::ComponentHandle;
use std::{rc::Rc, sync::Arc};

/// The axis lines a frame of the shown scene gets: those of its layout, while its stones are
/// drawn.
fn stone_axes_for(view: &ViewState, show_stones: bool) -> Option<Arc<StoneAxes>> {
    if !show_stones {
        return None;
    }
    let scene = view.scene.as_deref()?;
    if !matches!(scene.kind, SceneKind::Fit(_)) {
        return None;
    }
    view.scene_axes
        .as_ref()
        .filter(|axes| !axes.lines.is_empty())
        .cloned()
}

/// Sends the current scene to the render thread with the current camera.
///
/// The display scale is read again each time, so a window dragged to another display draws at
/// that display's resolution.
pub(super) fn request_render(host: &Host) {
    let model = host.window.global::<RoughPlanModel>();
    let armed = model.get_face_from_view_armed();
    let options = RenderOptions {
        cut_faces: CutFaces::of(model.get_show_cut_faces()),
        show_rough: model.get_show_rough(),
        show_saw: model.get_show_saw(),
        show_stones: model.get_show_stones(),
        selected_cut: usize::try_from(model.get_selected_cut()).ok(),
        highlight_group: usize::try_from(model.get_selected_group()).ok(),
        hover: Hover::None,
    };
    let scale = host.window.window().scale_factor();
    let mut guard = host.session.borrow_mut();
    let session = &mut *guard;
    let base = session.history.model.base;
    let view = &mut session.view;
    view.scale_factor = scale;
    let size = frame_size(view.view_size, view.scale_factor, view.interactive());
    let (Some(scene), Some(runtime)) = (view.scene.clone(), view.runtime.as_ref()) else {
        return;
    };
    if size.0 == 0 || size.1 == 0 {
        return;
    }
    if matches!(view.hover, Hover::Facet(_)) && !armed {
        view.hover = Hover::None;
    }
    // The scan's layers travel with the request and are drawn by the render thread, so no
    // repaired triangle is rasterized on the event loop.
    let scan_overlay = view.scan.overlay(
        base,
        matches!(scene.kind, SceneKind::Model(_)),
        model.get_show_problems(),
        model.get_show_outline(),
    );
    let stone_axes = stone_axes_for(view, model.get_show_stones());
    view.generation += 1;
    let generation = view.generation;
    let refused = runtime
        .renderer
        .submit(FrameRequest {
            render: RenderRequest {
                generation,
                scene,
                pose: view.pose,
                size,
                area: view.view_size,
                options: RenderOptions {
                    hover: view.hover,
                    ..options
                },
            },
            scan_overlay,
            stone_axes,
        })
        .err();
    drop(guard);
    if let Some(refused) = refused {
        tracing::warn!(error = %refused.error, "Could not start the rough planner frame worker.");
        frame_failed(host, generation);
    }
}

/// A finished frame arrives from the render thread: shown unless a newer one already is.
///
/// The frame is taken over whole: its pick buffer and camera become
/// the view's at the moment its pixels do, and the overlays are drawn with that camera, so a
/// click or a hover never reads a buffer or a pose that belongs to other pixels.
///
/// When the picture under the pointer changed since the pointer last moved, what is under the
/// pointer is looked up again in it.
pub(super) fn frame_ready(host: &Rc<Host>, frame: RenderedFrame) {
    let RenderedFrame {
        generation,
        pixels,
        meta,
        of_rough,
    } = frame;
    let (newer, rehover) = {
        let mut session = host.session.borrow_mut();
        let view = &mut session.view;
        let newer = view.accept_frame(generation, meta);
        let rehover = newer && view.rehover && !view.motion.dragging;
        if rehover {
            view.rehover = false;
        }
        (newer, rehover)
    };
    if newer {
        // The handles of the wizard's selected zone and the Crystal Axis are drawn into a frame
        // of the rough; the scan's layers and the axes of the stones came with the frame.
        let pixels = {
            let mut pixels = pixels;
            if of_rough {
                zoning_view::draw_overlay(host, &mut pixels);
                axis_gizmo::draw_overlay(host, &mut pixels);
            }
            pixels
        };
        host.window
            .global::<RoughPlanModel>()
            .set_view_image(crate::bridge::pixel_buffer::rgba_image(pixels));
    }
    if rehover {
        interaction::rehover(host);
    }
}

/// Yaw, pitch and distance of the camera. UI harness only.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::rough_plan) fn camera(host: &Rc<Host>) -> [f32; 3] {
    let pose = host.session.borrow().view.pose;
    [pose.yaw, pose.pitch, pose.distance]
}

/// Why the picture in the view is not final yet, or `None` when it is: the newest frame asked
/// for is on screen, drawn at full size, of a scene that is not still being built, and every
/// small picture of the layouts is drawn or has failed. UI harness only: a screenshot waits for
/// `None`, because frames arrive from the render thread later than `view_busy` clears.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::rough_plan) fn frame_unsettled(host: &Rc<Host>) -> Option<String> {
    let session = host.session.borrow();
    let view = &session.view;
    if view.scene.is_none() {
        Some("no scene is shown".to_owned())
    } else if view.building || view.model_building() {
        Some("the scene is still being built".to_owned())
    } else if view.interactive() {
        Some("the view is being moved or resized".to_owned())
    } else if !(view.view_size.0 > 0.0 && view.view_size.1 > 0.0) {
        Some(format!("the image area has no size ({:?})", view.view_size))
    } else if view.generation == 0 {
        Some("no frame was asked for".to_owned())
    } else if view.applied < view.generation {
        Some(format!(
            "frame {} is on screen, frame {} is being drawn",
            view.applied, view.generation
        ))
    } else if host
        .window
        .global::<RoughPlanModel>()
        .get_view_image()
        .size()
        .width
        == 0
    {
        Some("no picture is set".to_owned())
    } else {
        super::pictures::due_text(view.thumbnails.due().count())
    }
}

/// The view's state in one line, for the screenshot report: the scene shown, the frame on
/// screen and the newest asked for, the image area, and the picture's size. UI harness only.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::rough_plan) fn frame_report(host: &Rc<Host>) -> String {
    let session = host.session.borrow();
    let view = &session.view;
    let scene = view.scene.as_deref().map_or_else(
        || "none".to_owned(),
        |scene| {
            let kind = match scene.kind {
                SceneKind::Model(_) => "model",
                SceneKind::Fit(_) => "fit",
            };
            format!("{kind} #{}", scene.serial)
        },
    );
    let image = host
        .window
        .global::<RoughPlanModel>()
        .get_view_image()
        .size();
    format!(
        "scene {scene}, frame {} of {}, area {:?}, building {}, moving {}, picture {} x {}",
        view.applied,
        view.generation,
        view.view_size,
        view.building,
        view.interactive(),
        image.width,
        image.height
    )
}

/// The frame of `generation` could not be drawn (the render thread panicked on it, or was
/// refused): said only when that is still the
/// newest frame asked for (a newer request is answered by the thread's next turn), and the
/// scene being built is none of its business.
pub(super) fn frame_failed(host: &Host, generation: u64) {
    let what = {
        let session = host.session.borrow();
        if !session.view.is_newest_frame(generation) {
            return;
        }
        Undrawn::frame_of(session.view.scene.as_deref())
    };
    tell_undrawn(host, what);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_plan::view::scene::Scene;
    use glam::DVec3;
    use pleochroma_cut_core::rough_plan::RoughBase;

    fn axes(count: usize) -> Arc<StoneAxes> {
        Arc::new(StoneAxes {
            lines: vec![[DVec3::ZERO, DVec3::X]; count],
            base: RoughBase::Block {
                x_mm: 1.0,
                y_mm: 1.0,
                z_mm: 1.0,
            },
        })
    }

    fn view_with(scene: Option<SceneKind>, held: Option<Arc<StoneAxes>>) -> ViewState {
        let mut view = ViewState::default();
        view.put_on_screen(scene.map(|kind| Arc::new(Scene::new(kind))), held);
        view
    }

    #[test]
    fn the_lines_go_with_the_stones_layer() {
        let fit = || Some(SceneKind::Fit(Box::default()));
        let held = axes(1);
        let shown = view_with(fit(), Some(Arc::clone(&held)));
        assert!(stone_axes_for(&shown, true).is_some_and(|got| Arc::ptr_eq(&got, &held)));
        assert!(stone_axes_for(&shown, false).is_none());
        assert!(stone_axes_for(&view_with(fit(), None), true).is_none());
        assert!(stone_axes_for(&view_with(fit(), Some(axes(0))), true).is_none());
        assert!(stone_axes_for(&view_with(None, Some(axes(1))), true).is_none());
        let rough = crate::gui::rough_plan::view::test_planner::rough_scene(
            &pleochroma_cut_core::rough_plan::saved::fixtures::plain_block(),
        );
        let mut model = ViewState::default();
        model.put_on_screen(Some(rough), Some(axes(1)));
        assert!(stone_axes_for(&model, true).is_none());
    }
}
