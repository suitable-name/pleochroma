//! The Cut slider, the Diagram's panel pills and Cutting Mode.

use crate::{
    CuttingModeModel, SolidPreviewModel,
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        slider::drag_to,
    },
};
use pleochroma_editor::guide::viewing_events::{
    CUT_SLIDER_FINISHED, CUT_SLIDER_ROUGH, CUT_SLIDER_STEP,
};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

/// The positions the Cut slider of a design with `steps` steps is dragged to, in turn, for
/// `event` (one of the three slider events).
///
/// # Errors
///
/// The design has too few steps, or `event` is no slider event.
pub fn cut_slider_targets(event: &str, steps: i32) -> Result<Vec<i32>, String> {
    if steps < 3 {
        return Err(format!(
            "Cut To has only {steps} steps; the lesson needs at least three"
        ));
    }
    match event {
        CUT_SLIDER_ROUGH => Ok(vec![0]),
        CUT_SLIDER_STEP => Ok(vec![1, 2]),
        CUT_SLIDER_FINISHED => Ok(vec![steps]),
        _ => Err(format!("{event:?} is no Cut To event")),
    }
}

/// Drags the thumb of the Cut slider to position `target` and requires the app to cut there.
///
/// # Errors
///
/// The slider is not on screen, or the drag does not move the cut.
pub fn drag_cut_slider(op: &mut dyn Operator, target: i32) -> Result<(), String> {
    op.design_place()?;
    let ui = op.ui();
    let model = ui.global::<SolidPreviewModel>();
    let steps = model.get_cut_step_count();
    let position = |value: i32| {
        i16::try_from(value)
            .map(f32::from)
            .map_err(|_| format!("Cut To {value} is out of range"))
    };
    let (wanted, last) = (position(target)?, position(steps)?);
    let slider = Control::named("Cut To").role(AccessibleRole::Slider);
    drag_to(op, slider, wanted / last)?;
    let cutoff = match target {
        0 => -2,
        _ if target == steps => -1,
        _ => target - 1,
    };
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        (model.get_cut_position() - wanted).abs() < 0.5 && model.get_tier_cutoff() == cutoff
    }) {
        op.credit("SolidPreviewModel.tier_cutoff_changed");
        Ok(())
    } else {
        Err(format!(
            "the Cut To drag to {target}/{steps} did not commit: position={}, cutoff={}, expected cutoff={cutoff}",
            model.get_cut_position(),
            model.get_tier_cutoff()
        ))
    }
}

/// Drags the Cut slider through the positions of `event`.
pub(super) fn cut_slider(op: &mut dyn Operator, event: &str) -> Result<(), String> {
    let steps = op.ui().global::<SolidPreviewModel>().get_cut_step_count();
    for target in cut_slider_targets(event, steps)? {
        drag_cut_slider(op, target)?;
        op.pause(Pause::Result)?;
    }
    Ok(())
}

/// Presses the Pavilion pill of the Diagram and requires that panel to fill the view.
///
/// # Errors
///
/// The pill is not there, a panel is enlarged already, or the press does not enlarge it.
pub(super) fn enlarge_pavilion(op: &mut dyn Operator) -> Result<(), String> {
    op.design_place()?;
    let ui = op.ui();
    let model = ui.global::<SolidPreviewModel>();
    if model.get_diagram_enlarged_panel() == 1 {
        return Err("the Pavilion panel fills the view already".to_owned());
    }
    op.press(Control::named("Pavilion").inside_component("SolidViewportToolbar"))?;
    let limit = op.timeout();
    if op.wait(limit, &mut || model.get_diagram_enlarged_panel() == 1) {
        Ok(())
    } else {
        Err("the Pavilion pill did not enlarge the Diagram panel".to_owned())
    }
}

/// Opens Cutting Mode, marks the step done and leaves with Escape.
///
/// # Errors
///
/// Cutting Mode does not open, the step is marked already, or the mark is not counted.
pub(super) fn mark_cutting_step(op: &mut dyn Operator) -> Result<(), String> {
    op.design_place()?;
    let ui = op.ui();
    let model = ui.global::<CuttingModeModel>();
    if !model.get_open() {
        op.press(Control::named("Cut Mode").role(AccessibleRole::Button))?;
    }
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        model.get_open() && !model.get_busy() && model.get_error().is_empty()
    }) {
        return Err(format!(
            "Cutting Mode did not become ready: open={}, busy={}, error={:?}",
            model.get_open(),
            model.get_busy(),
            model.get_error()
        ));
    }
    if model.get_step_state() == 1 {
        return Err("the cutting step is marked done already".to_owned());
    }
    // The button marks the step and goes on to the next one, so the step now showing is not the
    // marked one: the count of done steps is the readback.
    let done = model.get_done_count();
    op.press(
        Control::named("Mark Step Done")
            .role(AccessibleRole::Button)
            .inside_component("CuttingModeScreen"),
    )?;
    if !op.wait(limit, &mut || model.get_done_count() == done + 1) {
        return Err(format!(
            "Mark Step Done did not update the progress: done_count={} (was {done})",
            model.get_done_count()
        ));
    }
    op.credit("CuttingModeModel.mark_done_and_next");
    op.pause(Pause::Result)?;
    op.keys("Escape")?;
    if op.wait(limit, &mut || !model.get_open()) {
        Ok(())
    } else {
        Err("Escape did not close Cutting Mode after the mark".to_owned())
    }
}
