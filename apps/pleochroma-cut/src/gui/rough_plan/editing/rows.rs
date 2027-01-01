//! The window rows of the cut list: made from the model, and written one at a time.

use super::super::host::Host;
use crate::{RoughCutRow, RoughPlanModel};
use pleochroma_editor::rough_planner::cuts::{CutField, CutRowText, cut_row, field_text};
use slint::{ComponentHandle, Model};
use std::rc::Rc;

/// The window row of a plain cut row.
pub(super) fn to_slint(text: &CutRowText) -> RoughCutRow {
    RoughCutRow {
        kind: text.kind,
        title: text.title.as_str().into(),
        hint: text.hint.as_str().into(),
        a: text.a.as_str().into(),
        b: text.b.as_str().into(),
        c: text.c.as_str().into(),
        azimuth: text.azimuth.as_str().into(),
        elevation: text.elevation.as_str().into(),
        depth: text.depth.as_str().into(),
        removed_text: text.removed_text.as_str().into(),
        error: text.error.as_str().into(),
        face_index: text.face_index,
        revision: 0,
    }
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

/// Changes cut row `index` of the window with `change`, writing it back (that row only,
/// so no row component is re-created and no field loses the keyboard focus) when the
/// change altered it.
fn update_row(host: &Rc<Host>, index: usize, change: impl FnOnce(&mut RoughCutRow)) {
    let rows = host.window.global::<RoughPlanModel>().get_cuts();
    if let Some(mut row) = rows.row_data(index) {
        let before = row.clone();
        change(&mut row);
        if row != before {
            rows.set_row_data(index, row);
        }
    }
}

/// Shows `message` under the cut row `index` (an empty message clears it).
pub(super) fn set_row_error(host: &Rc<Host>, index: usize, message: &str) {
    update_row(host, index, |row| row.error = message.into());
}

/// Marks `field` of cut row `index` as holding text that is not a valid value, with the
/// reason shown under the row. The model keeps its last valid value until the field is
/// committed.
pub(super) fn mark_bad_text(host: &Rc<Host>, index: usize, field: i32, message: &str) {
    let mut session = host.session.borrow_mut();
    session.bad_fields.insert((index, field), message.to_owned());
    let shown = session.cut_field_error(index).unwrap_or_default().to_owned();
    drop(session);
    set_row_error(host, index, &shown);
}

/// The plain row the session's model gives cut `index`, with the azimuth typed for it.
fn model_row(host: &Rc<Host>, index: usize) -> Option<CutRowText> {
    let session = host.session.borrow();
    let typed_azimuth = session.face_azimuths.get(&index).copied();
    session
        .history
        .model
        .cuts
        .get(index)
        .map(|cut| cut_row(cut, typed_azimuth))
}

/// Puts the model's values into the fields of cut row `index` that `fields` names, and
/// the row's title and hint, leaving the typed text of every other field alone.
pub(super) fn show_model_values(host: &Rc<Host>, index: usize, fields: &[CutField]) {
    let Some(fresh) = model_row(host, index) else {
        return;
    };
    update_row(host, index, |row| {
        row.title = fresh.title.as_str().into();
        row.hint = fresh.hint.as_str().into();
        for &field in fields {
            set_slint_field(row, field, field_text(&fresh, field).as_str());
        }
    });
}

/// Writes the model's title, hint and all six texts into cut row `index`, clears the row's
/// error and raises its revision, so every field of the row shows these texts, whatever stands
/// in it.
pub(super) fn show_model_row(host: &Rc<Host>, index: usize) {
    let Some(fresh) = model_row(host, index) else {
        return;
    };
    update_row(host, index, |row| {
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
