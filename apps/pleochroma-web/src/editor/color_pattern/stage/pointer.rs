//! The stage's pointer handling over the Slice picture: the port of the desktop
//! `apps/pleochroma-cut/src/gui/color_pattern/pointer_actions.rs`. A press picks the handle under
//! the pointer and drags it (one undo step for the whole drag), or selects the zone under it
//! when it misses every handle; a release catches the colors and pictures up; a cancel ends the
//! gesture wherever the pointer is.

use crate::{AppWindow, app::Ctx};
use pleochroma_cut_core::rough_plan::colour_fit::zones::{ZoneParameter, parameter_value};
use pleochroma_editor::color_pattern::{
    cross_section::{dragged_value, pick_handle},
    order::stored_to_row,
    session::{PatternAction, VIEW_SLICE},
};

use super::{
    super::{Drag, colors, with_open},
    area_view, effective_view, push_handles, refresh, zone_under,
};

/// The pointer over the Slice: `kind` 0 down, 1 move, 2 up, 3 cancel.
pub fn pointer(ctx: &Ctx, fx: f32, fy: f32, kind: i32, ui: &AppWindow) {
    if kind == 0 {
        super::super::rename::settle(ctx);
    }
    if kind == 3 {
        pointer_up(ctx);
        let _ = with_open(|open| open.hover = None);
        let _ = with_open(|open| push_handles(ui, open));
        return;
    }
    if with_open(|open| effective_view(open)) != Some(VIEW_SLICE) {
        return;
    }
    let (fx, fy) = (f64::from(fx), f64::from(fy));
    match kind {
        0 => pointer_down(ctx, ui, fx, fy),
        1 => pointer_move(ctx, ui, fx, fy),
        _ => pointer_up(ctx),
    }
}

/// A press: picks the handle under the pointer and starts dragging it; a press that misses every
/// handle selects the zone under it.
fn pointer_down(ctx: &Ctx, ui: &AppWindow, fx: f64, fy: f64) {
    let (zone, dragging) = with_open(|open| {
        let view = area_view(ui, open.stone_width_mm);
        if let Some(index) = pick_handle(&open.handles, view, fx, fy) {
            let handle = open.handles[index];
            let Some(layer) = open.session.layer_at(handle.zone) else {
                return (None, false);
            };
            open.drag = Some(Drag {
                layer,
                handle,
                started: false,
            });
            open.hover = Some(index);
            return (None, true);
        }
        (zone_under(ctx, open, view, fx, fy), false)
    })
    .unwrap_or((None, false));
    if dragging {
        let _ = with_open(|open| push_handles(ui, open));
        return;
    }
    let Some(zone) = zone else {
        return;
    };
    let (selected, zones) =
        with_open(|open| (open.session.selected(), open.session.pattern().zones.len()))
            .unwrap_or((0, 0));
    if selected != zone {
        let row = stored_to_row(zone, zones);
        super::super::act(ctx, PatternAction::SelectRow(row));
    }
}

/// What a pointer move did.
enum Moved {
    /// A handle was dragged: the zone, its parameter and the value to store.
    Dragged {
        zone: usize,
        parameter: ZoneParameter,
        value: f64,
    },
    /// The handle under the pointer changed.
    Hovered,
}

/// A move: drags the handle (one undo step for the whole drag) or updates the hover.
fn pointer_move(ctx: &Ctx, ui: &AppWindow, fx: f64, fy: f64) {
    let moved = with_open(|open| {
        let view = area_view(ui, open.stone_width_mm);
        if open.drag.is_none() {
            let hover = pick_handle(&open.handles, view, fx, fy);
            if hover == open.hover {
                return None;
            }
            open.hover = hover;
            return Some(Moved::Hovered);
        }
        let drag = open.drag.as_ref()?;
        let (x_mm, z_mm) = view.at_fraction(fx, fy);
        // The layer keeps its number; its stored index may be another one now.
        let zone_index = open.session.index_of_layer(drag.layer)?;
        let pattern = open.session.pattern();
        let relative = pattern.relative_to_stone;
        let width = open.stone_width_mm;
        let zone = pattern.zone(zone_index)?;
        let value = dragged_value(&drag.handle, zone, x_mm, z_mm, relative, width)?;
        let parameter = drag.handle.parameter;
        if parameter_value(&zone.shape, parameter) == Some(value) {
            return None;
        }
        if let Some(drag) = open.drag.as_mut() {
            drag.started = true;
        }
        Some(Moved::Dragged {
            zone: zone_index,
            parameter,
            value,
        })
    })
    .flatten();
    match moved {
        Some(Moved::Dragged {
            zone,
            parameter,
            value,
        }) => {
            let action = PatternAction::DragHandle {
                zone,
                parameter,
                value,
            };
            super::super::act(ctx, action);
        }
        Some(Moved::Hovered) => {
            let _ = with_open(|open| push_handles(ui, open));
        }
        None => {}
    }
}

/// A release: ends the drag; the colors and pictures catch up.
fn pointer_up(ctx: &Ctx) {
    let started =
        with_open(|open| open.drag.take().is_some_and(|drag| drag.started)).unwrap_or(false);
    super::super::act(ctx, PatternAction::DragEnd);
    if started {
        colors::ensure(ctx);
        refresh(ctx);
    }
}
