//! Copies a finished frame into `SolidModel`: the image (the pipeline's RGBA bytes
//! into a Slint pixel buffer, the web's `to_pixel_buffer`), the status line, and
//! the pick buffers/tables hover and click read afterwards.

use super::state::ViewsState;
use crate::{
    AppWindow, SolidModel,
    app::state::{SolveState, WebApp},
};
use pleochroma_solid::preview::{RenderedFrame, ViewMode};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::time::Duration;

/// An RGBA8 buffer of `width x height` pixels as a Slint image.
fn image_from_rgba(rgba: &[u8], width: u32, height: u32) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let bytes = buffer.make_mut_bytes();
    if bytes.len() == rgba.len() {
        bytes.copy_from_slice(rgba);
    }
    Image::from_rgba8(buffer)
}

/// Keeps `frame`'s pick buffers and tables in `views` and shows its image and
/// status in the view `view_mode` names (Solid or Diagram).
pub fn show_frame(
    ui: &AppWindow,
    views: &mut ViewsState,
    frame: RenderedFrame,
    view_mode: ViewMode,
) {
    let model = ui.global::<SolidModel>();
    views.keep_pick(frame.pick);
    views.tables = frame.tables;
    views.bounding_radius = frame.mesh_bounding_radius;
    views.geometry = frame.geometry;
    views.frame_generation = frame.generation;
    views.held_over = frame.held_over;
    if view_mode.is_diagram() {
        views.keep_diagram(frame.diagram);
        match &views.diagram {
            Some(diagram) => {
                model.set_diagram_frame(image_from_rgba(
                    diagram.color(),
                    diagram.width(),
                    diagram.height(),
                ));
                model.set_has_diagram(true);
            }
            None => model.set_has_diagram(false),
        }
    } else {
        let (width, height) = views.pipeline.size();
        model.set_frame(image_from_rgba(views.pipeline.solid_rgba(), width, height));
        model.set_has_solid(frame.has_solid);
    }
    super::input::refresh_readouts(ui, views);
    // The status is the frame's own: a held-over stone says why it is held over (the
    // toolbar shows it as it is).
    model.set_status(frame.status.into());
}

/// The status while the views wait for a solve they cannot run here (the last
/// frame stays on screen): the solver's message if the solve failed, otherwise a
/// "solving" note.
pub fn show_waiting(ui: &AppWindow, app: &WebApp, generation: u64) {
    let text = match app.drawn_solve() {
        SolveState::Failed {
            generation: failed,
            message,
        } if *failed == generation => format!("Preview cannot be solved: {message}"),
        _ => "Solving the design for the preview...".to_string(),
    };
    let model = ui.global::<SolidModel>();
    model.set_status(text.into());
}

/// The "12.3 ms" readout: the last update's plan + raster time on the main thread.
pub fn show_timing(ui: &AppWindow, took: Duration) {
    ui.global::<SolidModel>()
        .set_timing_text(format!("{:.1} ms", took.as_secs_f64() * 1000.0).into());
}
