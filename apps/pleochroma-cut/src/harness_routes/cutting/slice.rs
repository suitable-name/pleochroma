//! The Slice tool: the line across the stone, the depth of the provisional facet, Flip,
//! Symmetric and Keep.

use super::{
    drag::{DEPTH, Gesture, drag_handle},
    viewport::{reaches_picture, surface, wait_for_picture},
};
use crate::{
    EditorModel, ManipulateModel,
    harness_routes::{control::Control, operator::Operator},
    harness_support,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// How far the stroke reaches past the stone's outline on each side, in logical pixels.
const END_MARGIN: f32 = 24.0;
/// Fractions of the stone's height below its top that count as its upper part, in order of
/// preference.
const UPPER_ROWS: [f32; 5] = [0.32, 0.36, 0.40, 0.28, 0.24];
/// The strip under the toolbar with Keep, Flip and Symmetric.
const HINT_BAR: &str = "ManipulateHintBar";

/// A point on the screen, in logical pixels.
type Point = (f32, f32);

/// The points of the Slice line: from the right side of the stone to the left, across the upper
/// part of its picture, on a row whose two ends nothing lies over. The part to the right of that
/// drag direction (above the line) is the part cut away.
fn slice_line(op: &mut dyn Operator) -> Result<(Point, Point), String> {
    let area = surface(op)?;
    let (min_x, min_y, max_x, max_y) = harness_support::solid_stone_bounds(&op.ui())
        .ok_or("the stone's picture has no projected bounds to draw a slice line across")?;
    if !(max_x > min_x && max_y > min_y) {
        return Err(format!(
            "the stone's projected bounds are empty: x {min_x:.1} to {max_x:.1}, y {min_y:.1} to {max_y:.1}"
        ));
    }
    let left = (area.x + min_x - END_MARGIN).max(area.x + 4.0);
    let right = (area.x + max_x + END_MARGIN).min(area.x + area.w - 4.0);
    for fraction in UPPER_ROWS {
        let y = area.y + fraction.mul_add(max_y - min_y, min_y);
        if reaches_picture(op, (right, y))? && reaches_picture(op, (left, y))? {
            return Ok(((right, y), (left, y)));
        }
    }
    Err(format!(
        "no row of the stone's upper part is clear from x {left:.0} to {right:.0}"
    ))
}

/// Draws the line across the upper part of the stone and requires a provisional facet that is
/// not yet a tier.
///
/// # Errors
///
/// Slice is off, the picture is not ready, or the line makes no facet.
pub fn draw_slice(op: &mut dyn Operator) -> Result<(), String> {
    wait_for_picture(op)?;
    let ui = op.ui();
    let model = ui.global::<ManipulateModel>();
    let editor = ui.global::<EditorModel>();
    if !model.get_slice_mode() {
        return Err("Slice is not switched on".to_owned());
    }
    let rows = editor.get_tiers().row_count();
    let (from, to) = slice_line(op)?;
    op.drag(None, from, to)?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        model.get_provisional_active()
            && model.get_handles_visible()
            && model.get_depth_visible()
            && editor.get_tiers().row_count() == rows
    }) {
        op.credit("ManipulateModel.slice_end");
        Ok(())
    } else {
        Err(format!(
            "the slice line made no uncommitted facet: provisional={}, depth_visible={}, rows={rows} then {}, hint={:?}",
            model.get_provisional_active(),
            model.get_depth_visible(),
            editor.get_tiers().row_count(),
            model.get_hint_text()
        ))
    }
}

/// Drags the depth handle of the provisional facet inward until Keep takes it: the facet cuts
/// the stone.
///
/// # Errors
///
/// There is no provisional facet, or the drag does not cut it into the stone.
pub fn cut_slice_in(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let model = ui.global::<ManipulateModel>();
    if !model.get_provisional_active() {
        return Err("Slice has no provisional facet to cut in".to_owned());
    }
    drag_handle(op, DEPTH, -35.0, Gesture::Plain)?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        model.get_provisional_active() && model.get_provisional_keep_enabled()
    }) {
        op.credit("ManipulateModel.drag_end");
        Ok(())
    } else {
        Err(format!(
            "the inward depth drag did not cut the facet into the stone: provisional={}, hint={:?}",
            model.get_provisional_active(),
            model.get_hint_text()
        ))
    }
}

/// Presses Flip and requires the facet's handles to move to the other side.
///
/// # Errors
///
/// Flip is not offered, or the handles stay where they were.
pub fn flip_slice(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let model = ui.global::<ManipulateModel>();
    let before = (model.get_anchor_x(), model.get_anchor_y());
    op.press(Control::named("Flip").inside_component(HINT_BAR))?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        model.get_handles_visible()
            && (model.get_anchor_x() - before.0).hypot(model.get_anchor_y() - before.1) > 1.0
    }) {
        op.credit("ManipulateModel.slice_flip");
        Ok(())
    } else {
        Err(format!(
            "Flip did not move the facet: {}",
            model.get_hint_text()
        ))
    }
}

/// Presses Symmetric and requires the pill to change.
///
/// # Errors
///
/// Symmetric is not offered, or does not toggle.
pub fn toggle_symmetric(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let model = ui.global::<ManipulateModel>();
    let before = model.get_slice_symmetric();
    op.press(Control::named("Symmetric").inside_component(HINT_BAR))?;
    let limit = op.timeout();
    if op.wait(limit, &mut || model.get_slice_symmetric() != before) {
        op.credit("ManipulateModel.slice_symmetric_toggled");
        Ok(())
    } else {
        Err("Symmetric did not toggle".to_owned())
    }
}

/// Presses Keep and requires exactly one new, selected tier with Slice off.
///
/// # Errors
///
/// There is no facet to keep, or Keep does not commit it.
pub fn keep_slice(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let model = ui.global::<ManipulateModel>();
    let editor = ui.global::<EditorModel>();
    if !model.get_provisional_active() {
        return Err("Keep needs a provisional slice".to_owned());
    }
    let rows = editor.get_tiers().row_count();
    op.press(
        Control::starting("Keep")
            .role(AccessibleRole::Button)
            .inside_component(HINT_BAR),
    )?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        editor.get_tiers().row_count() == rows + 1
            && !model.get_provisional_active()
            && !model.get_slice_mode()
            && editor.get_selected_tier_index() >= 0
    }) {
        op.credit("ManipulateModel.slice_keep");
        Ok(())
    } else {
        Err(format!(
            "Keep did not commit exactly one selected tier: {}",
            model.get_hint_text()
        ))
    }
}
