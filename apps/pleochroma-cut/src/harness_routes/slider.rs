//! Dragging the thumb of a slider.

use super::{control::Control, operator::Operator};
use crate::harness_effects::screen::Track;

/// The track of `slider` as it is on screen.
fn track(op: &mut dyn Operator, slider: Control<'_>) -> Result<Track, String> {
    let label = slider.label();
    let bar = op
        .rect(slider)
        .ok_or_else(|| format!("the slider {label:?} is not on screen"))?;
    let thumb = Control::element("Slider::thumb")
        .inside_labelled(label)
        .in_window_of(slider.window());
    let thumbs: Vec<_> = op.find(thumb).into_iter().map(|found| found.rect).collect();
    Track::new(bar, &thumbs).ok_or_else(|| format!("the slider {label:?} has no usable thumb"))
}

/// Drags the thumb of `slider` to `fraction` (0 to 1) of its travel.
pub(super) fn drag_to(
    op: &mut dyn Operator,
    slider: Control<'_>,
    fraction: f32,
) -> Result<(), String> {
    let track = track(op, slider)?;
    op.drag(slider.window(), track.grip(), track.at(fraction))
}

/// Drags the thumb of `slider` by `share` of the slider's width (negative: to the left).
pub(super) fn drag_by(
    op: &mut dyn Operator,
    slider: Control<'_>,
    share: f32,
) -> Result<(), String> {
    let track = track(op, slider)?;
    op.drag(slider.window(), track.grip(), track.moved_by(share))
}
