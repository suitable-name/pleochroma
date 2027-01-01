//! The Preform tab's inputs: the rough's shape and size, the girdle Y-offset, the girdle
//! width and the specific-gravity override, and their Apply buttons. The two yield fields
//! are also applied by every other action.
//!
//! Each group is re-seeded from the design only when that group changed
//! (`pleochroma_editor::scratch`), so an unrelated edit or solve never discards what is
//! being typed; the Y-offset alone follows the solve, since converting millimetres needs
//! one.

use super::{PushCtx, finish_size};
use crate::{
    AppWindow, InspectorModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::guide::raise,
};
use pleochroma_cut_core::{Edit, PreformShape};
use pleochroma_editor::{
    guide::viewing_events::STONE_WIDTH_SET,
    loading::{parse_preform_form, preform_source_note},
    scratch::ScratchGroup,
    stone_look::{design_gravity_text, design_width_text, yield_edit},
    view_model::yield_report::{preform_y_offset_edit, preform_y_offset_mm_text},
};
use slint::ComponentHandle;

/// The side count of a cylinder preform from the form: fixed, independent of the index gear.
const FIXED_CYLINDER_PREFORM_SIDES: usize = 96;

/// Re-seeds the preform and yield fields of the groups that changed.
pub(super) fn push(pcx: &PushCtx<'_>) {
    let model = pcx.ui.global::<InspectorModel>();
    let design = pcx.design;
    if pcx.delta.changed(ScratchGroup::Preform) {
        let preform = &design.preform;
        // A planned piece shows its bounding box in the Block form; the note under the shape
        // says where it came from (empty for a block or cylinder).
        model.set_preform_shape_index(match preform.shape {
            PreformShape::Block | PreformShape::Planes(_) => 0,
            PreformShape::Cylinder { .. } => 1,
        });
        model.set_preform_source_note(preform_source_note(preform).into());
        model.set_preform_half_width(format!("{:.4}", preform.half_width).into());
        model.set_preform_length_over_width(format!("{:.4}", preform.length_over_width).into());
        model.set_preform_depth(format!("{:.4}", preform.depth).into());
        model.set_preform_pending(false);
    }
    if !model.get_preform_pending() {
        model.set_preform_y_offset_mm(
            preform_y_offset_mm_text(design.preform_y_offset, mm_per_unit(pcx)).into(),
        );
    }
    if pcx.delta.changed(ScratchGroup::Girdle) {
        model.set_girdle_diameter_mm(design_width_text(design.girdle_diameter_mm).into());
        model.set_yield_pending(false);
    }
    if pcx.delta.changed(ScratchGroup::Material) {
        model.set_specific_gravity_override(
            design_gravity_text(design.material.specific_gravity_override).into(),
        );
        model.set_yield_pending(false);
    }
}

/// Model units per millimetre of the current solve. Returns `None` without a stone width to
/// anchor the scale.
fn mm_per_unit(pcx: &PushCtx<'_>) -> Option<f64> {
    pcx.solved
        .and_then(|solved| pcx.design.mm_per_unit_from_solved(solved))
}

/// Apply Preform: the shape and size, plus the Y-offset when it was typed. One undo step.
fn apply_preform(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    let preform = match parse_preform_form(
        model.get_preform_shape_index(),
        &model.get_preform_half_width(),
        &model.get_preform_length_over_width(),
        &model.get_preform_depth(),
        FIXED_CYLINDER_PREFORM_SIDES,
    ) {
        Ok(preform) => preform,
        Err(e) => {
            show_message(ctx, MessageKind::Error, &e);
            return;
        }
    };
    let y_text = model.get_preform_y_offset_mm();
    let result = {
        let mut app = ctx.state.borrow_mut();
        // The solve that anchors millimetres is the one for the design as it stands now,
        // read before the preform edit invalidates it.
        let mm = app.current_solved().and_then(|solved| {
            app.design
                .as_ref()
                .and_then(|d| d.session.design.mm_per_unit_from_solved(solved))
        });
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        preform_y_offset_edit(&design_state.session.design, mm, y_text.as_str()).and_then(|y_offset| {
            let mut edits = vec![Edit::SetPreform { preform }];
            edits.extend(y_offset);
            let edit = if edits.len() == 1 {
                edits.remove(0)
            } else {
                Edit::Batch(edits)
            };
            design_state
                .session
                .apply(edit)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    };
    match result {
        Ok(()) => {
            model.set_preform_pending(false);
            finish_size(ctx);
        }
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Whether `edit` gives the design a girdle width.
fn sets_width(edit: &Edit) -> bool {
    match edit {
        Edit::SetGirdleDiameterMm { girdle_diameter_mm } => girdle_diameter_mm.is_some(),
        Edit::Batch(parts) => parts.iter().any(sets_width),
        _ => false,
    }
}

/// Apply Yield Inputs records the stone's width and the specific-gravity override in one undo
/// step. `pressed` records a press of Apply Yield Inputs. A refused input shows its reason on
/// screen and returns `false`.
fn put_yield(ctx: &Ctx, pressed: bool) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return true;
    };
    let model = ui.global::<InspectorModel>();
    let girdle = model.get_girdle_diameter_mm();
    let gravity = model.get_specific_gravity_override();
    let result = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return true;
        };
        yield_edit(&design_state.session.design, &girdle, &gravity).and_then(|edit| {
            let Some(edit) = edit else {
                return Ok(None);
            };
            let width = sets_width(&edit);
            design_state
                .session
                .apply(edit)
                .map(|_| Some(width))
                .map_err(|e| e.to_string())
        })
    };
    match result {
        Ok(applied) => {
            model.set_yield_pending(false);
            if applied.is_some() {
                finish_size(ctx);
            }
            // The stone-effects lesson waits for the stone's width.
            if pressed || applied == Some(true) {
                raise(ctx, STONE_WIDTH_SET);
            }
            true
        }
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            false
        }
    }
}

/// Applies the two yield fields without the button. `false`: a text was refused.
pub fn settle_yield(ctx: &Ctx) -> bool {
    put_yield(ctx, false)
}

/// Registers the Preform tab's callbacks.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<InspectorModel>();
    let c = ctx.clone();
    model.on_apply_preform(move || {
        if crate::editor::settle_typed(&c) {
            apply_preform(&c);
        }
    });
    let c = ctx.clone();
    model.on_apply_yield(move || {
        let _ = put_yield(&c, true);
    });
}
