//! Dragging the angle, depth and index handles of the selected tier, on the stone and on the
//! Diagram.

use super::viewport::{is_diagram, surface};
use crate::{
    EditorModel, MainWindow, ManipulateModel, SolidPreviewModel,
    harness_effects::route_rules::solving::{CancelledDrag, DragFault, cancel_fault},
    harness_routes::{
        control::Control,
        operator::{HeldKey, Operator, Rect},
    },
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};

/// The angle handle A.
pub const ANGLE: i32 = 0;
/// The depth handle D.
pub const DEPTH: i32 = 1;
/// The index handle I.
pub const INDEX: i32 = 2;

/// How long the handle tips must stay in place before a drag grabs one: a solve or preview
/// frame landing after an edit moves the handles, and a grab at the old tip misses them.
const HANDLE_STILL: Duration = Duration::from_millis(120);
/// How long a press has to grab its handle, and an edit of a release to show.
const REACTION: Duration = Duration::from_secs(5);

/// How a handle is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Press, drag, release.
    Plain,
    /// The same with Shift held: fine steps.
    Fine,
    /// Escape before the release: the design goes back.
    Cancelled,
}

/// The tip of handle `kind`, when that handle shows.
fn tip(model: &ManipulateModel<'_>, kind: i32) -> Option<(f32, f32)> {
    let (visible, x, y) = match kind {
        ANGLE => (
            model.get_angle_visible(),
            model.get_angle_tip_x(),
            model.get_angle_tip_y(),
        ),
        DEPTH => (
            model.get_depth_visible(),
            model.get_depth_tip_x(),
            model.get_depth_tip_y(),
        ),
        INDEX => (
            model.get_index_visible(),
            model.get_index_tip_x(),
            model.get_index_tip_y(),
        ),
        _ => return None,
    };
    (model.get_handles_visible() && visible).then_some((x, y))
}

/// Whether the frame on screen and the solved masts belong to the current design.
pub(super) fn frame_current() -> bool {
    harness_support::editor_generation()
        .is_none_or(|generation| harness_support::preview_job_generation() == generation)
        && harness_support::solved_masts_match_design()
}

/// Waits until handle `kind` is placed with a usable axis and stays where it is, and returns
/// its anchor and tip.
fn wait_for_handle(op: &mut dyn Operator, kind: i32) -> Result<[(f32, f32); 2], String> {
    let ui = op.ui();
    let model = ui.global::<ManipulateModel>();
    let mut last: Option<[(f32, f32); 2]> = None;
    let mut still_since = Instant::now();
    let limit = op.timeout();
    let ready = op.wait(limit, &mut || {
        let anchor = (model.get_anchor_x(), model.get_anchor_y());
        let now = tip(&model, kind)
            .filter(|tip| (tip.0 - anchor.0).hypot(tip.1 - anchor.1) >= 1.0)
            .filter(|_| frame_current())
            .map(|tip| [anchor, tip]);
        if now.is_none() || now != last {
            last = now;
            still_since = Instant::now();
            return false;
        }
        still_since.elapsed() >= HANDLE_STILL
    });
    match last {
        Some(points) if ready => Ok(points),
        _ => {
            let editor = ui.global::<EditorModel>();
            Err(format!(
                "drag handle {kind} is not ready: handles_visible={}, angle/depth/index visible={}/{}/{}, selected_tier={}, slice_mode={}, provisional={}, dragging={}, view_mode={}, solving={}, editor_generation={:?}, preview_job_generation={}, hint={:?}",
                model.get_handles_visible(),
                model.get_angle_visible(),
                model.get_depth_visible(),
                model.get_index_visible(),
                editor.get_selected_tier_index(),
                model.get_slice_mode(),
                model.get_provisional_active(),
                model.get_dragging(),
                ui.global::<SolidPreviewModel>().get_view_mode(),
                editor.get_solve_running(),
                harness_support::editor_generation(),
                harness_support::preview_job_generation(),
                model.get_hint_text()
            ))
        }
    }
}

/// How the Diagram picture is zoomed and panned on the pointer surface; no zoom in the 3D
/// views.
fn zoom_and_pan(op: &mut dyn Operator, ui: &MainWindow) -> Result<(f32, (f32, f32)), String> {
    if !is_diagram(ui) {
        return Ok((1.0, (0.0, 0.0)));
    }
    let zoom = ui.global::<ManipulateModel>().get_view_zoom();
    let root: Rect = op
        .rect(Control::component("SolidViewportView"))
        .ok_or("the Diagram viewport is not on screen")?;
    let image = op
        .find(Control::component("Image"))
        .into_iter()
        .map(|found| found.rect)
        .find(|image| {
            root.w.mul_add(-zoom, image.w).abs() < 1.0 && root.h.mul_add(-zoom, image.h).abs() < 1.0
        })
        .ok_or("the scaled Diagram image is not on screen")?;
    Ok((zoom, (image.x - root.x, image.y - root.y)))
}

/// What a drag of handle `kind` changes in the tier table, one entry per row.
fn values(ui: &MainWindow, kind: i32) -> Vec<String> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .map(|row| match kind {
            ANGLE => row.angle_full.to_string(),
            DEPTH => format!("{} {}", row.constraint_kind, row.constraint_text),
            _ => row.indices_full.to_string(),
        })
        .collect()
}

/// Presses handle `kind` at its tip, drags it `distance` viewport pixels along the line from
/// its anchor (negative: towards the anchor) and releases.
///
/// # Errors
///
/// The handle is not placed, the press does not grab it, the release leaves it grabbed, or a
/// cancelled drag changed no tier or did not take its change back.
pub fn drag_handle(
    op: &mut dyn Operator,
    kind: i32,
    distance: f32,
    gesture: Gesture,
) -> Result<(), String> {
    op.design_place()?;
    let [anchor, at] = wait_for_handle(op, kind)?;
    let ui = op.ui();
    let area = surface(op)?;
    let (zoom, pan) = zoom_and_pan(op, &ui)?;
    let (dx, dy) = (at.0 - anchor.0, at.1 - anchor.1);
    let length = dx.hypot(dy);
    let start = (
        at.0.mul_add(zoom, area.x) + pan.0,
        at.1.mul_add(zoom, area.y) + pan.1,
    );
    let end = (
        (distance * dx / length).mul_add(zoom, start.0),
        (distance * dy / length).mul_add(zoom, start.1),
    );
    let before = values(&ui, kind);
    let fine = gesture == Gesture::Fine;
    if fine {
        op.hold(None, HeldKey::Shift, true)?;
    }
    let dragged = press_and_drag(op, kind, start, end, gesture, &before);
    if fine {
        op.hold(None, HeldKey::Shift, false)?;
    }
    let changed = dragged?;
    let model = ui.global::<ManipulateModel>();
    if !op.wait(REACTION, &mut || !model.get_dragging()) {
        return Err(format!("releasing drag handle {kind} left the drag active"));
    }
    if gesture != Gesture::Cancelled {
        return Ok(());
    }
    let back = op.wait(REACTION, &mut || values(&ui, kind) == before);
    match cancel_fault(CancelledDrag {
        grabbed: true,
        changed,
        back,
    }) {
        None => Ok(()),
        // A press that did not grab has returned its own error already.
        Some(DragFault::NotGrabbed | DragFault::NothingChanged) => Err(format!(
            "dragging handle {kind} changed no tier, so Escape had nothing to take back"
        )),
        Some(DragFault::NotBack) => Err(format!(
            "Escape did not take drag handle {kind} back to where it was"
        )),
    }
}

/// The pointer part of [`drag_handle`]; the button is released on every path. Returns whether
/// the tier table left the rows `before` ahead of Escape, `true` for the other gestures.
fn press_and_drag(
    op: &mut dyn Operator,
    kind: i32,
    start: (f32, f32),
    end: (f32, f32),
    gesture: Gesture,
    before: &[String],
) -> Result<bool, String> {
    let ui = op.ui();
    let model = ui.global::<ManipulateModel>();
    op.pointer_down(None, start)?;
    if !op.wait(REACTION, &mut || {
        model.get_dragging() && model.get_hovered_handle() == kind
    }) {
        let hint = model.get_hint_text();
        op.pointer_up(None, start)?;
        return Err(format!("the press did not grab handle {kind}: {hint}"));
    }
    let glided = op.glide(None, start, end);
    let (changed, escaped) = if gesture == Gesture::Cancelled {
        let changed =
            glided.is_ok() && op.wait(REACTION, &mut || values(&ui, kind) != before);
        (changed, op.keys("Escape"))
    } else {
        (true, Ok(()))
    };
    op.pointer_up(None, end)?;
    glided?;
    escaped?;
    Ok(changed)
}

/// Drags handle `kind` by each distance in turn until the tier table shows another value.
fn drag_to_change(op: &mut dyn Operator, kind: i32, distances: &[f32]) -> Result<(), String> {
    let ui = op.ui();
    let before = values(&ui, kind);
    for &distance in distances {
        drag_handle(op, kind, distance, Gesture::Plain)?;
        if op.wait(REACTION, &mut || values(&ui, kind) != before) {
            op.credit("ManipulateModel.drag_end");
            return Ok(());
        }
    }
    Err(format!(
        "dragging handle {kind} changed no tier: {}",
        ui.global::<ManipulateModel>().get_hint_text()
    ))
}

/// Tilts the selected tier with the angle handle. On the Diagram a drag towards the outside
/// that leaves the angle is followed by one towards the middle.
///
/// # Errors
///
/// As [`drag_handle`], or no drag changed an angle.
pub fn change_angle(op: &mut dyn Operator, on_diagram: bool) -> Result<(), String> {
    if on_diagram {
        drag_to_change(op, ANGLE, &[55.0, -110.0])
    } else {
        drag_to_change(op, ANGLE, &[70.0])
    }
}

/// Moves the selected tier in with the depth handle.
///
/// # Errors
///
/// As [`drag_handle`], or the depth did not change.
pub fn change_depth(op: &mut dyn Operator) -> Result<(), String> {
    drag_to_change(op, DEPTH, &[-70.0])
}

/// Turns the selected tier round the wheel with the index handle.
///
/// # Errors
///
/// As [`drag_handle`], or the indices did not change.
pub fn change_indices(op: &mut dyn Operator) -> Result<(), String> {
    drag_to_change(op, INDEX, &[80.0])
}
