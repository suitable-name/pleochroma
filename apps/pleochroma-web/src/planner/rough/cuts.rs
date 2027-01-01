//! The Shape Cuts section: adding and removing cuts, live typing in a cut field, committing a
//! field, changing the edge or corner of a cut and showing the model's values in the rows.

use super::{
    super::{
        push_history_flags,
        settle::{settle_leaving, settle_or_say},
        with_state,
    },
    invalidate_readout, readout, rebuild, resync, scan,
};
use crate::{
    AppWindow, RoughCutRow, RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
};
use pleochroma_cut_core::rough_plan::RoughCut;
use pleochroma_editor::rough_planner::{
    base::is_blank,
    cuts::{
        CutField, CutRowText, NEEDS_SIZE, apply_field, bad_cut_row, change_faces, cut_refusal,
        cut_row, field_text, new_cut, selection_after_removal,
    },
    inputs::parse_with_unit,
};
use slint::{ComponentHandle, Model};
use std::collections::BTreeSet;

/// Makes the numbers typed into the cut fields an undo step. `leaving` is a row that is being
/// deleted: what stands in it does not matter.
///
/// # Errors
///
/// "Cut 2: ..." with the reason under the first row that holds a text that is no valid value.
pub(super) fn settle_cut_fields(ctx: &Ctx, leaving: Option<usize>) -> Result<(), String> {
    let Some(ui) = ctx.ui.upgrade() else {
        return Ok(());
    };
    let bad = with_state(|state| bad_cut_row(&state.shape.bad_fields, leaving));
    if let Some(row) = bad {
        let error = ui
            .global::<RoughPlanModel>()
            .get_cuts()
            .row_data(row)
            .map_or_default(|shown| shown.error);
        return Err(cut_refusal(row, &error));
    }
    if with_state(|state| state.history.commit()) {
        push_history_flags(&ui);
        scan::sync(&ui);
    }
    Ok(())
}

/// `+Edge`, `+Corner` or `+Face`: adds a cut of `kind` with its default values as one undo
/// step, selects its row and puts the cursor in the row's first field.
pub(super) fn add_cut(ctx: &Ctx, kind: i32) {
    if !settle_or_say(ctx) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let cut = with_state(|state| {
        let rough = &state.history.model;
        if is_blank(rough) {
            Err(NEEDS_SIZE.to_string())
        } else {
            new_cut(&rough.base, kind)
        }
    });
    let cut = match cut {
        Ok(cut) => cut,
        Err(message) => {
            ui.global::<RoughPlanModel>()
                .set_model_error(message.into());
            return;
        }
    };
    let index = with_state(|state| {
        state.history.edit_model(|model| {
            model.cuts.push(cut);
            model.cuts.len() - 1
        })
    });
    let model = ui.global::<RoughPlanModel>();
    let row = i32::try_from(index).unwrap_or(i32::MAX);
    model.set_selected_cut(row);
    model.set_focus_cut_row(row);
    // Appending renumbers nothing, so the azimuths typed for other rows stay valid.
    rebuild(ctx, &ui, false, true);
}

/// Adds `cut`, picked in the 3D view, as one undo step, selects its row, puts the cursor in the
/// row's first field and re-evaluates. The caller has settled the fields.
pub(super) fn add_committed_cut(ctx: &Ctx, cut: RoughCut) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let index = with_state(|state| {
        state.history.edit_model(|model| {
            model.cuts.push(cut);
            model.cuts.len() - 1
        })
    });
    let model = ui.global::<RoughPlanModel>();
    let row = i32::try_from(index).unwrap_or(i32::MAX);
    model.set_selected_cut(row);
    model.set_focus_cut_row(row);
    // Appending renumbers nothing, so the azimuths typed for other rows stay valid.
    rebuild(ctx, &ui, false, true);
}

/// The delete button of cut row `row`: removes it as one undo step and moves the selection.
pub(super) fn remove_cut(ctx: &Ctx, row: i32) {
    let Ok(index) = usize::try_from(row) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if let Err(text) = settle_leaving(ctx, Some(index)) {
        show_message(ctx, MessageKind::Error, &text);
        return;
    }
    let removed = with_state(|state| {
        if index >= state.history.model.cuts.len() {
            return false;
        }
        state.history.edit_model(|model| {
            model.cuts.remove(index);
        });
        true
    });
    if !removed {
        return;
    }
    let model = ui.global::<RoughPlanModel>();
    model.set_selected_cut(selection_after_removal(model.get_selected_cut(), row));
    resync(ctx, &ui, false);
}

/// Changes cut row `index` of the window with `change`, writing it back (that row only, so no
/// row component is re-created and no field loses the keyboard focus) when the change altered
/// it.
fn update_row(ui: &AppWindow, index: usize, change: impl FnOnce(&mut RoughCutRow)) {
    let rows = ui.global::<RoughPlanModel>().get_cuts();
    if let Some(mut row) = rows.row_data(index) {
        let before = row.clone();
        change(&mut row);
        if row != before {
            rows.set_row_data(index, row);
        }
    }
}

/// Shows `message` under cut row `index` (an empty message clears it).
fn set_row_error(ui: &AppWindow, index: usize, message: &str) {
    update_row(ui, index, |row| row.error = message.into());
}

/// Marks field `field` of cut row `index` as holding text that is not a valid value, with the
/// reason shown under the row. The model keeps its last valid value until the field is
/// committed.
fn mark_bad_text(ui: &AppWindow, index: usize, field: i32, message: &str) {
    with_state(|state| {
        state.shape.bad_fields.insert((index, field));
    });
    set_row_error(ui, index, message);
}

/// Live typing in a cut field: applies a number at once (no undo step), or marks the field as
/// invalid until the edit is committed. The azimuth of a face row is remembered, because a
/// vertical face cannot tell it.
pub(super) fn cut_field_edited(ctx: &Ctx, row: i32, field: i32, text: &str) {
    let (Ok(index), Some(cut_field)) = (usize::try_from(row), CutField::from_index(field)) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let value = match parse_with_unit(text, cut_field.label(), cut_field.unit()) {
        Ok(value) => value,
        Err(message) => {
            mark_bad_text(&ui, index, field, &message);
            return;
        }
    };
    let applied = with_state(|state| {
        let typed_azimuth = state.shape.face_azimuths.get(&index).copied();
        let cut = state.history.model.cuts.get_mut(index)?;
        Some(apply_field(cut, cut_field, value, typed_azimuth))
    });
    let Some(applied) = applied else {
        return;
    };
    match applied {
        Ok(azimuth) => {
            let others_bad = with_state(|state| {
                state.shape.bad_fields.remove(&(index, field));
                if let Some(azimuth) = azimuth {
                    state.shape.face_azimuths.insert(index, azimuth);
                }
                state.shape.bad_fields.iter().any(|&(bad, _)| bad == index)
            });
            if !others_bad {
                set_row_error(&ui, index, "");
            }
            push_history_flags(&ui);
            readout::after_change(ctx);
        }
        Err(message) => mark_bad_text(&ui, index, field, &message),
    }
}

/// The plain row the model gives cut `index`, with the azimuth typed for it.
fn model_row(index: usize) -> Option<CutRowText> {
    with_state(|state| {
        let typed_azimuth = state.shape.face_azimuths.get(&index).copied();
        state
            .history
            .model
            .cuts
            .get(index)
            .map(|cut| cut_row(cut, typed_azimuth))
    })
}

/// Puts `text` into the `field` of the window row `row`.
fn set_slint_field(row: &mut RoughCutRow, field: CutField, text: &str) {
    let slot = match field {
        CutField::A => &mut row.a,
        CutField::B => &mut row.b,
        CutField::C => &mut row.c,
        CutField::Azimuth => &mut row.azimuth,
        CutField::Elevation => &mut row.elevation,
        CutField::Depth => &mut row.depth,
    };
    *slot = text.into();
}

/// Puts the model's values into the fields of cut row `index` that `fields` names, and the
/// row's title and hint, leaving the typed text of every other field alone.
fn show_model_values(ui: &AppWindow, index: usize, fields: &[CutField]) {
    let Some(fresh) = model_row(index) else {
        return;
    };
    update_row(ui, index, |row| {
        row.title = fresh.title.as_str().into();
        row.hint = fresh.hint.as_str().into();
        for &field in fields {
            set_slint_field(row, field, field_text(&fresh, field).as_str());
        }
    });
}

/// Shows the model's row `index` in full, whatever stands in its fields: the raised revision
/// makes every field take its text again, also one that did not change. The error goes.
fn show_model_row(ui: &AppWindow, index: usize) {
    let Some(fresh) = model_row(index) else {
        return;
    };
    update_row(ui, index, |row| {
        row.title = fresh.title.as_str().into();
        row.hint = fresh.hint.as_str().into();
        for field in [
            CutField::A,
            CutField::B,
            CutField::C,
            CutField::Azimuth,
            CutField::Elevation,
            CutField::Depth,
        ] {
            set_slint_field(row, field, field_text(&fresh, field).as_str());
        }
        row.error = "".into();
        row.revision += 1;
    });
}

/// Enter or focus loss in a cut field: the live edits become one undo step. When a field still
/// holds text that is not a valid value, the whole row goes back to the model's values
/// (`show_model_row`); else the angles of a face row are rewritten from the model, so the row
/// shows what the model holds and the pole hint.
pub(super) fn cut_field_committed(ctx: &Ctx, row: i32) {
    let Ok(index) = usize::try_from(row) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (bad, recorded) = with_state(|state| {
        let bad = state
            .shape
            .bad_fields
            .iter()
            .any(|&(bad_row, _)| bad_row == index);
        state
            .shape
            .bad_fields
            .retain(|&(bad_row, _)| bad_row != index);
        let recorded = state.history.commit();
        (bad, recorded)
    });
    if recorded {
        push_history_flags(&ui);
        scan::sync(&ui);
    }
    if bad {
        show_model_row(&ui, index);
        // The row's error line was for the bad text; the evaluation shows the real one.
        invalidate_readout();
        readout::after_change(ctx);
    } else {
        show_model_values(&ui, index, &[CutField::Azimuth, CutField::Elevation]);
    }
}

/// The edge or corner choice of a cut row: puts the cut on the faces of entry `index`, keeping
/// its setbacks clamped to the new faces' extents, as one undo step.
pub(super) fn cut_faces_changed(ctx: &Ctx, row: i32, index: i32) {
    let (Ok(row), Ok(index)) = (usize::try_from(row), usize::try_from(index)) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if !settle_or_say(ctx) {
        return;
    }
    let changed = with_state(|state| {
        state.history.edit_model(|model| {
            let extents = model.base.bounding_box_extents();
            model
                .cuts
                .get_mut(row)
                .is_some_and(|cut| change_faces(cut, index, extents))
        })
    });
    if changed {
        rebuild(ctx, &ui, false, true);
    }
}

/// A cut row became the selected one: asks for the figures again, so the "removes ..." line
/// moves to that row.
pub(super) fn cut_selected(ctx: &Ctx) {
    readout::after_change(ctx);
}

/// Writes the error and removed-volume lines into the cut rows, leaving alone the rows whose own
/// fields hold text that is not a number (their message is the live one).
pub(super) fn set_row_notes(
    model: &RoughPlanModel<'_>,
    error_row: Option<usize>,
    error: &str,
    removed: Option<&(usize, String)>,
    typing_errors: &BTreeSet<usize>,
) {
    let rows = model.get_cuts();
    for index in 0..rows.row_count() {
        let Some(mut row) = rows.row_data(index) else {
            continue;
        };
        let row_error = if error_row == Some(index) { error } else { "" };
        let line = match removed {
            Some((at, text)) if *at == index => text.as_str(),
            _ => "",
        };
        let error_changed = !typing_errors.contains(&index) && row.error.as_str() != row_error;
        if error_changed || row.removed_text.as_str() != line {
            if error_changed {
                row.error = row_error.into();
            }
            row.removed_text = line.into();
            rows.set_row_data(index, row);
        }
    }
}
