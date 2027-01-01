//! Facet-label drawing and the one text primitive of the diagram.
//!
//! Every text is shaped and drawn by [`crate::text::Typesetter`] (the fonts of
//! `pleochroma-text`). Where a label goes is decided by [`super::label_plan`], on the boxes of
//! the shaped runs; the rest of this file draws it.

use super::{
    DiagramFrame, DiagramStyle,
    fill::paint_overlay_pixel,
    geometry::TextBox,
    label_plan::{LabelPlan, plan_labels},
    layout::PanelLayout,
};
use crate::{stroke::walk_line, text::Typesetter};
use pleochroma_text::Run;

/// The facet-label pass of `draw_panel`.
///
/// A label is drawn only where it fits (see [`plan_labels`]), and only on a facet that wins
/// the depth test at its centroid, so an occluded facet is never labeled. `fixed` are the
/// boxes of the panel's other texts (tooth numbers, caption), which no label covers. Kept apart
/// from `draw_panel` to keep it under clippy's function-length limit.
pub fn draw_panel_labels(
    frame: &mut DiagramFrame,
    layout: &PanelLayout,
    style: &DiagramStyle,
    label_spots: &[(u32, f32, f32, f32, f32)],
    fixed: &[TextBox],
    text: &mut Typesetter,
) {
    for plan in plan_labels(frame, layout, style, label_spots, fixed, text) {
        // A leader first, so the text sits on top of its end; its stone part is drawn in
        // the edge color and the rest in the wheel color, split where it crosses the silhouette.
        draw_leader(frame, layout, style, &plan);
        let color = if plan.on_stone {
            style.edge_color
        } else {
            style.wheel_color
        };
        draw_run(frame, text, &plan.run, plan.pen, color, Some(layout.clip));
    }
}

/// Draws the leader line of `plan`, if it has one, over everything it crosses.
///
/// It has no depth test, like the text at its end: the plan has already left out a facet that
/// is hidden at its label spot, and a leader hidden behind a facet nearer to the viewer would
/// leave the label on another facet with nothing that joins it to its own.
fn draw_leader(
    frame: &mut DiagramFrame,
    layout: &PanelLayout,
    style: &DiagramStyle,
    plan: &LabelPlan,
) {
    let Some((from, to)) = plan.leader else {
        return;
    };
    walk_line(from, to, layout.clip, |x, y, _| {
        let on_stone = frame.idx(x, y).is_some_and(|idx| frame.pick[idx] != 0);
        let color = if on_stone {
            style.edge_color
        } else {
            style.wheel_color
        };
        paint_overlay_pixel(frame, x, y, color, layout.clip);
    });
}

/// Draws `run` into the frame with its pen start (on the baseline) at `pen`, in `color`,
/// clipped to the inclusive `clip` when given (otherwise the whole frame).
pub fn draw_run(
    frame: &mut DiagramFrame,
    text: &mut Typesetter,
    run: &Run,
    pen: (f32, f32),
    color: [u8; 3],
    clip: Option<(i32, i32, i32, i32)>,
) {
    let size = (frame.width, frame.height);
    text.draw(run, &mut frame.color, size, pen, color, clip);
}
