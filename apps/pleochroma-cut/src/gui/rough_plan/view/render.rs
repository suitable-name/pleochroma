//! The desktop's frame hand-over for the planner's view: the shared renderer's plain RGBA
//! frames become Slint pixel buffers, with the scan's layers and the axis lines of the stones
//! drawn in afterwards.
//!
//! The frame renderer itself lives in `pleochroma_editor::rough_planner::view::renderer` and
//! draws on the calling thread; the desktop runs it on the view's render thread. A frame for
//! the window is one immutable value ([`RenderedFrame`]): its pixels, the pick buffer of
//! those pixels and the camera and area they were drawn for. The window takes all of them
//! together when it shows the frame, so a pick never reads a buffer that belongs to other
//! pixels.

pub(super) use super::renderer::FrameMeta;
use super::{
    axis_gizmo::{StoneAxes, draw_stone_axes},
    renderer::{RenderRequest, ViewFrame, ViewRenderer},
    scan_overlay::{ScanOverlay, draw_scan_overlay},
    scene::SceneKind,
};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::Arc;

/// Finished pixels; unlike a `slint::Image` they can cross threads.
pub(super) type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// One frame to draw on the desktop's render thread: the shared renderer's request and the
/// scan's layers, drawn into the finished frame afterwards (`None` for a result scene, a
/// rough that is no scan, or both layer switches off).
pub(super) struct FrameRequest {
    /// The frame for the shared renderer.
    pub(super) render: RenderRequest,
    /// The scan's layers drawn into the frame, if any.
    pub(super) scan_overlay: Option<ScanOverlay>,
    /// The axis lines through the stones of a result, drawn into the frame, if any.
    pub(super) stone_axes: Option<Arc<StoneAxes>>,
}

/// A finished frame, as the render thread hands it to the window.
pub(super) struct RenderedFrame {
    /// The generation of the request it answers.
    pub(super) generation: u64,
    /// The pixels.
    pub(super) pixels: Pixels,
    /// What the pixels were drawn for.
    pub(super) meta: FrameMeta,
    /// The frame shows the rough, not a layout.
    pub(super) of_rough: bool,
}

/// Copies a frame's RGBA bytes into a Slint pixel buffer.
pub(super) fn to_pixels(frame: &ViewFrame) -> Pixels {
    SharedPixelBuffer::clone_from_slice(&frame.rgba, frame.width, frame.height)
}

/// Draws `request` on `renderer`, copies the frame into a Slint pixel buffer and draws the
/// scan's layers into it, returning the frame the window takes over whole.
pub(super) fn render_frame(renderer: &mut ViewRenderer, request: &FrameRequest) -> RenderedFrame {
    let drawn = renderer.render_frame(&request.render);
    let mut pixels = to_pixels(&drawn.frame);
    if let Some(overlay) = &request.scan_overlay {
        draw_scan_overlay(overlay, drawn.meta.pose, drawn.meta.area, &mut pixels);
    }
    if let Some(axes) = &request.stone_axes {
        draw_stone_axes(axes, drawn.meta.pose, drawn.meta.area, &mut pixels);
    }
    RenderedFrame {
        generation: drawn.generation,
        pixels,
        meta: drawn.meta,
        of_rough: matches!(request.render.scene.kind, SceneKind::Model(_)),
    }
}
