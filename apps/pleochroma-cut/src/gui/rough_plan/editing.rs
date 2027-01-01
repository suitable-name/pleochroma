//! The model editing callbacks of the planner window: base, cuts, undo and redo.
//!
//! Each edit changes the session's model, mirrors it into the window and asks the shape
//! worker for fresh figures.
//!
//! Two kinds of edit exist. A live edit (typing in a cut field) changes the model and the
//! worker's figures at once but is no undo step; a committed edit (Enter or focus loss,
//! adding or removing a cut, changing the faces or the base) is one.

mod rows;

use self::rows::{mark_bad_text, set_row_error, show_model_row, show_model_values, to_slint};
use super::{
    axis,
    format::to_i32,
    host::{Host, answer, on_idle_host},
    settle,
    shape_worker::{ShapeAsk, Submitted, apply_not_started, show_blank},
};
use crate::{
    RoughCutRow, RoughPlanModel, RoughPlannerWindow,
    gui::{messages::MessageKind, tutorial_events::raise_weak},
};
use pleochroma_cut_core::rough_plan::{RoughBase, RoughCut};
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_MODEL_UNDONE, ROUGH_SHAPE_CHOSEN},
    rough_planner::{
        base::{
            BaseFields, axis_number, blank_model, is_blank, kind_of, parse_base, pending_base,
            size_string, switch_base_kind,
        },
        cuts::{
            CutField, NEEDS_SIZE, apply_field, bad_cut_row, change_faces, cut_refusal, cut_rows,
            new_cut, selection_after_removal,
        },
        inputs::{is_input_message, parse_with_unit},
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// Registers the model editing callbacks on the window's `RoughPlanModel`. While a plan
/// runs they are ignored (the controls are disabled in the window as well).
pub(super) fn setup_edit_callbacks(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_set_base(|kind| on_idle_host(|host| set_base(host, kind)));
    model.on_import_obj(|| on_idle_host(super::obj_import::start));
    model.on_base_field_committed(|| on_idle_host(base_field_committed));
    model.on_fit_to_weight(|| on_idle_host(super::carat::fit_to_weight));
    model.on_add_cut(|kind| on_idle_host(|host| add_cut(host, kind)));
    model.on_remove_cut(|row| on_idle_host(|host| remove_cut(host, row)));
    model.on_cut_field_edited(|row, field, text| {
        on_idle_host(|host| cut_field_edited(host, row, field, &text));
    });
    model.on_cut_field_committed(|row| on_idle_host(|host| cut_field_committed(host, row)));
    model.on_cut_faces_changed(|row, index| {
        on_idle_host(|host| cut_faces_changed(host, row, index));
    });
    model.on_undo_shape(|| on_idle_host(undo_shape));
    model.on_redo_shape(|| on_idle_host(redo_shape));
    model.on_new_model(|| on_idle_host(new_model));
    super::inclusions::setup_inclusion_callbacks(host);
}

/// Reads the base fields off the window.
fn read_base_fields(window: &RoughPlannerWindow) -> BaseFields {
    let model = window.global::<RoughPlanModel>();
    BaseFields {
        kind: model.get_base_kind(),
        x: model.get_rough_x().to_string(),
        y: model.get_rough_y().to_string(),
        z: model.get_rough_z().to_string(),
        diameter: model.get_cyl_diameter().to_string(),
        length: model.get_cyl_length().to_string(),
        axis: model.get_cyl_axis(),
    }
}

/// A size field's text as a Slint string.
fn base_size_text(value: f64) -> SharedString {
    size_string(value).into()
}

/// Writes `base` into the window: the kind and its size fields.
fn push_base(window: &RoughPlannerWindow, base: &RoughBase) {
    let model = window.global::<RoughPlanModel>();
    model.set_base_kind(kind_of(base));
    match *base {
        RoughBase::Block { x_mm, y_mm, z_mm }
        | RoughBase::Pebble { x_mm, y_mm, z_mm }
        | RoughBase::Hull {
            x_mm, y_mm, z_mm, ..
        } => {
            model.set_rough_x(base_size_text(x_mm));
            model.set_rough_y(base_size_text(y_mm));
            model.set_rough_z(base_size_text(z_mm));
        }
        RoughBase::Cylinder {
            diameter_mm,
            length_mm,
            axis,
        } => {
            model.set_cyl_diameter(base_size_text(diameter_mm));
            model.set_cyl_length(base_size_text(length_mm));
            model.set_cyl_axis(axis_number(axis));
        }
    }
}

/// The window inputs the shape worker needs besides the model.
pub(super) struct ShapeInputs {
    pub(super) specific_gravity: f64,
    pub(super) material_name: String,
    pub(super) weighed_ct: Option<f64>,
    pub(super) selected_cut: Option<usize>,
}

/// Reads the material, the weighed carat and the selected cut off the window. The carat
/// counts as weighed only when it was typed over the model's own (see `carat`) and is a
/// positive number; anything else only switches the weight check off (the model itself
/// is still evaluated).
pub(super) fn read_inputs(host: &Rc<Host>) -> ShapeInputs {
    let model = host.window.global::<RoughPlanModel>();
    let weighed_ct = super::carat::weighed_input(host).ok().flatten();
    let (material_name, specific_gravity) = usize::try_from(model.get_material_index())
        .ok()
        .and_then(|i| {
            host.session
                .borrow()
                .choices
                .get(i)
                .map(|c| (c.name.clone(), c.specific_gravity))
        })
        .unwrap_or_default();
    ShapeInputs {
        specific_gravity,
        material_name,
        weighed_ct,
        selected_cut: usize::try_from(model.get_selected_cut()).ok(),
    }
}

/// Shows `message` as the model error and makes every earlier shape result stale (the
/// inputs no longer describe a model that can be evaluated).
pub(super) fn input_error(host: &Rc<Host>, message: &str) {
    {
        let mut session = host.session.borrow_mut();
        session.history.revision += 1;
        session.retire_open();
        session.model_measure = None;
        session.fit_pending = false;
    }
    host.shape.invalidate();
    host.window
        .global::<RoughPlanModel>()
        .set_model_error(message.into());
    super::steps::refresh(host);
}

/// Clears the error line when it holds a message about the inputs (see
/// [`is_input_message`]) or the reason an impossible rough was refused: it is out of date once
/// an input changes. A run or library message stays.
fn clear_input_error(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    let text = model.get_error_text();
    let judged = host
        .session
        .borrow()
        .impossible
        .as_ref()
        .is_some_and(|found| found.why() == text.as_str());
    if judged || is_input_message(text.as_str()) {
        model.set_error_text("".into());
    }
}

/// Asks the shape worker for the figures of the session's model, unless it is the very
/// request the worker got last. A model without a size shows nothing instead.
pub(super) fn after_change(host: &Rc<Host>) {
    clear_input_error(host);
    let inputs = read_inputs(host);
    let mut session = host.session.borrow_mut();
    if is_blank(&session.history.model) {
        session.history.revision += 1;
        drop(session);
        host.shape.invalidate();
        show_blank(host);
        return;
    }
    let ask = ShapeAsk {
        model: session.history.model.clone(),
        specific_gravity: inputs.specific_gravity,
        material_name: inputs.material_name,
        weighed_ct: inputs.weighed_ct,
        selected_cut: inputs.selected_cut,
    };
    drop(session);
    let submitted = host.shape.submit_changed(ask);
    note_submitted(host, submitted);
}

/// What a request for figures means for the session. A request that was sent, or refused,
/// stands for a changed model: the history's revision moves on (the clicks in the view and the
/// hand-off to the editor compare it) and an open under way is retired when the model differs
/// from the committed one. A refusal is shown as the model error. A repeat changes nothing.
pub(super) fn note_submitted(host: &Rc<Host>, submitted: Submitted) {
    let refused = match submitted {
        Submitted::Repeat => return,
        Submitted::Sent => None,
        Submitted::Refused { asked, error } => Some((asked, error)),
    };
    {
        let mut session = host.session.borrow_mut();
        session.history.revision += 1;
        if session.history.model_differs_from_committed() {
            session.retire_open();
        }
    }
    if let Some((asked, error)) = refused {
        apply_not_started(host, asked, error);
    }
}

/// The material or weighed carat changed (or the material list was refilled): the
/// figures need a fresh evaluation even though the model did not change.
pub(super) fn readout_inputs_changed(host: &Rc<Host>) {
    host.shape.invalidate();
    after_change(host);
    // The material decides whether the rough has a crystal axis and which rules it offers.
    axis::sync(host);
}

/// Mirrors the undo and redo availability into the window.
pub(super) fn push_history_flags(host: &Rc<Host>) {
    let (can_undo, can_redo, results_unsaved) = {
        let session = host.session.borrow();
        (
            session.history.can_undo(),
            session.history.can_redo(),
            session.run.results_unsaved,
        )
    };
    let model = host.window.global::<RoughPlanModel>();
    model.set_can_undo(can_undo);
    model.set_can_redo(can_redo);
    model.set_results_unsaved(results_unsaved);
}

/// Mirrors the whole session model into the window after a programmatic change (undo,
/// redo, a new or removed cut, a face change, a view click): new cut rows, so the row
/// components are re-created, the history flags, and a fresh evaluation. `rewrite_base`
/// also rewrites the size fields. The azimuths typed for face rows are forgotten: the
/// cuts may have been renumbered or replaced.
pub(super) fn resync(host: &Rc<Host>, rewrite_base: bool) {
    rebuild(host, rewrite_base, false);
}

/// [`resync`], keeping the azimuths typed for face rows when `keep_azimuths` (for a change
/// that leaves the cut numbers alone).
fn rebuild(host: &Rc<Host>, rewrite_base: bool, keep_azimuths: bool) {
    let (snapshot, azimuths) = {
        let mut session = host.session.borrow_mut();
        session.bad_fields.clear();
        if !keep_azimuths {
            session.face_azimuths.clear();
        }
        (session.history.model.clone(), session.face_azimuths.clone())
    };
    let model = host.window.global::<RoughPlanModel>();
    if rewrite_base {
        push_base(&host.window, &snapshot.base);
    }
    let rows: Vec<RoughCutRow> = cut_rows(&snapshot, &azimuths)
        .iter()
        .map(to_slint)
        .collect();
    model.set_cuts(ModelRc::new(VecModel::from(rows)));
    if usize::try_from(model.get_selected_cut()).is_ok_and(|row| row >= snapshot.cuts.len()) {
        model.set_selected_cut(-1);
    }
    push_history_flags(host);
    super::inclusions::push(host);
    axis::sync(host);
    host.shape.invalidate();
    after_change(host);
}

/// The new base for a radio pick, from the size the fields show right now.
fn set_base(host: &Rc<Host>, kind: i32) {
    if !settle::settle_or_answer(host) {
        return;
    }
    let fields = read_base_fields(&host.window);
    let current = parse_base(&fields).unwrap_or_else(|_| host.session.borrow().history.model.base);
    install_base(host, switch_base_kind(&current, kind));
    // A tutorial step may wait for a shape to be chosen.
    raise_weak(&host.main, ROUGH_SHAPE_CHOSEN);
}

/// Makes `base` the model's base as one undo step and shows it: nothing placed against the
/// old geometry is carried into a new scan, unit correction or base kind, and a frame kept
/// for a saved plan's normalized hull goes with it; the old model stays in the undo history.
pub(super) fn install_base(host: &Rc<Host>, base: RoughBase) {
    {
        let mut session = host.session.borrow_mut();
        session.history.replace_base(base);
        session.after_history();
    }
    resync(host, true);
}

/// [`install_base`] for an imported file: when the import fell back or changed something,
/// `note` is shown on the window's status line in the warning color.
pub(super) fn install_imported_base(host: &Rc<Host>, base: RoughBase, note: Option<&str>) {
    install_base(host, base);
    if let Some(note) = note {
        let model = host.window.global::<RoughPlanModel>();
        model.set_status_text(note.into());
        model.set_status_level(1);
    }
}

/// What committing the typed size fields did.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BaseCommit {
    /// A field is not a number; this message is shown as the model error.
    Invalid(String),
    /// The fields show the session's base already.
    Unchanged,
    /// The typed base is the session's base now (one undo step).
    Changed,
}

/// Moves the typed size fields into the session's model as one undo step. The caller
/// re-evaluates the model when the answer is [`BaseCommit::Changed`].
fn commit_base_fields(host: &Rc<Host>) -> BaseCommit {
    let fields = read_base_fields(&host.window);
    let current = host.session.borrow().history.model.base;
    match pending_base(&fields, &current) {
        Err(problem) => {
            input_error(host, &problem.message);
            settle::refuse(host, problem.field, &problem.message);
            BaseCommit::Invalid(problem.message)
        }
        Ok(None) => BaseCommit::Unchanged,
        Ok(Some(base)) => {
            let recorded = {
                let mut session = host.session.borrow_mut();
                session.history.model.base = base;
                let recorded = session.history.commit();
                session.after_history();
                recorded
            };
            if recorded {
                push_history_flags(host);
            }
            BaseCommit::Changed
        }
    }
}

/// Commits the typed size fields and re-evaluates the model if they changed it (or if an
/// earlier input error still shows).
///
/// # Errors
///
/// Returns the message (also shown as the model error) of a size field that is not a
/// number.
pub(super) fn commit_sizes(host: &Rc<Host>) -> Result<(), String> {
    let stale_error = !host
        .window
        .global::<RoughPlanModel>()
        .get_model_error()
        .is_empty();
    match commit_base_fields(host) {
        BaseCommit::Invalid(message) => Err(message),
        BaseCommit::Changed => {
            after_change(host);
            Ok(())
        }
        BaseCommit::Unchanged => {
            if stale_error {
                host.shape.invalidate();
                after_change(host);
            }
            Ok(())
        }
    }
}

/// A base field, the material or the weighed carat was committed.
fn base_field_committed(host: &Rc<Host>) {
    clear_input_error(host);
    if !matches!(commit_base_fields(host), BaseCommit::Invalid(_)) {
        readout_inputs_changed(host);
        // The inclusion position hint names the rough's centre, which follows its sizes.
        super::inclusions::push_centre(host);
    }
}

/// `+Edge`, `+Corner` or `+Face`.
fn add_cut(host: &Rc<Host>, kind: i32) {
    if !settle::settle_or_answer(host) {
        return;
    }
    let cut = {
        let session = host.session.borrow();
        if is_blank(&session.history.model) {
            Err(NEEDS_SIZE.to_string())
        } else {
            new_cut(&session.history.model.base, kind)
        }
    };
    let cut = match cut {
        Ok(cut) => cut,
        Err(message) => {
            host.window
                .global::<RoughPlanModel>()
                .set_model_error(message.as_str().into());
            return;
        }
    };
    add_committed_cut(host, cut);
}

/// Makes the numbers typed into the cut fields an undo step. `leaving` is a row that is being
/// deleted: what stands in it does not matter.
///
/// # Errors
///
/// "Cut 2: ..." with the reason under the first row that holds a text that is no valid value.
pub(super) fn settle_cut_fields(host: &Rc<Host>, leaving: Option<usize>) -> Result<(), String> {
    {
        let session = host.session.borrow();
        if let Some(row) = bad_cut_row(session.bad_fields.keys(), leaving)
            && let Some(reason) = session.cut_field_error(row)
        {
            return Err(cut_refusal(row, reason));
        }
    }
    let recorded = {
        let mut session = host.session.borrow_mut();
        let recorded = session.history.commit();
        session.after_history();
        recorded
    };
    if recorded {
        push_history_flags(host);
    }
    Ok(())
}

/// [`settle_cut_fields`] for an action on the cut list: a refusal is told to the cutter, and
/// the answer says whether the action may go on.
fn answer_bad_cuts(host: &Rc<Host>, leaving: Option<usize>) -> bool {
    match settle_cut_fields(host, leaving) {
        Ok(()) => true,
        Err(text) => {
            answer(host, &text, MessageKind::Error);
            false
        }
    }
}

/// Adds `cut` to the model as one undo step, selects its row, puts the cursor in the
/// row's first field and re-evaluates. Answers false, having added nothing, while a cut field
/// holds a text that cannot be applied.
pub(super) fn add_committed_cut(host: &Rc<Host>, cut: RoughCut) -> bool {
    if !answer_bad_cuts(host, None) {
        return false;
    }
    let index = {
        let mut session = host.session.borrow_mut();
        let index = session.history.edit_model(|model| {
            model.cuts.push(cut);
            model.cuts.len() - 1
        });
        session.after_history();
        index
    };
    let model = host.window.global::<RoughPlanModel>();
    model.set_selected_cut(to_i32(index));
    model.set_focus_cut_row(to_i32(index));
    // Appending renumbers nothing, so the azimuths typed for other rows stay valid.
    rebuild(host, false, true);
    true
}

/// The delete button of a cut row: removes the cut as one undo step and moves the selection
/// with its row.
fn remove_cut(host: &Rc<Host>, row: i32) {
    let Ok(index) = usize::try_from(row) else {
        return;
    };
    let count = host.session.borrow().history.model.cuts.len();
    if index >= count {
        return;
    }
    if let Err(text) = settle::settle_typed_leaving(host, Some(index)) {
        answer(host, &text, MessageKind::Error);
        return;
    }
    {
        let mut session = host.session.borrow_mut();
        session.history.edit_model(|model| {
            model.cuts.remove(index);
        });
        session.after_history();
    }
    let model = host.window.global::<RoughPlanModel>();
    model.set_selected_cut(selection_after_removal(model.get_selected_cut(), row));
    resync(host, false);
}

/// Live typing in a cut field: applies a number at once (no undo step), or marks the
/// field as invalid until the edit is committed. The number of an azimuth or elevation
/// must be in range (-180..=180 and -90..=90 degrees); the typed azimuth of a face is
/// remembered, because a vertical face cannot tell it.
fn cut_field_edited(host: &Rc<Host>, row: i32, field: i32, text: &str) {
    let (Ok(index), Some(cut_field)) = (usize::try_from(row), CutField::from_index(field)) else {
        return;
    };
    if index >= host.session.borrow().history.model.cuts.len() {
        return;
    }
    let value = match parse_with_unit(text, cut_field.label(), cut_field.unit()) {
        Ok(value) => value,
        Err(message) => {
            mark_bad_text(host, index, field, &message);
            return;
        }
    };
    let applied = {
        let mut session = host.session.borrow_mut();
        let typed_azimuth = session.face_azimuths.get(&index).copied();
        let Some(cut) = session.history.model.cuts.get_mut(index) else {
            return;
        };
        apply_field(cut, cut_field, value, typed_azimuth)
    };
    match applied {
        Ok(azimuth) => {
            let remaining_error = {
                let mut session = host.session.borrow_mut();
                session.bad_fields.remove(&(index, field));
                if let Some(azimuth) = azimuth {
                    session.face_azimuths.insert(index, azimuth);
                }
                session.cut_field_error(index).unwrap_or_default().to_owned()
            };
            set_row_error(host, index, &remaining_error);
            push_history_flags(host);
            after_change(host);
        }
        Err(message) => mark_bad_text(host, index, field, &message),
    }
}

/// Enter or focus loss in a cut field: the live edits become one undo step. A field that
/// still holds text that is not a valid value goes back to the model's value (that row
/// only is written, see [`show_model_row`]); the angles of a face row are rewritten
/// from the model, so the row shows what the model holds and the pole hint.
fn cut_field_committed(host: &Rc<Host>, row: i32) {
    let Ok(index) = usize::try_from(row) else {
        return;
    };
    let (bad, recorded) = {
        let mut session = host.session.borrow_mut();
        let bad = session.cut_field_error(index).is_some();
        session.bad_fields.retain(|&(bad_row, _), _| bad_row != index);
        let recorded = session.history.commit();
        session.after_history();
        (bad, recorded)
    };
    if recorded {
        push_history_flags(host);
    }
    if bad {
        show_model_row(host, index);
        // The row's error line was for the bad text; the evaluation shows the real one.
        host.shape.invalidate();
        after_change(host);
    } else {
        show_model_values(host, index, &[CutField::Azimuth, CutField::Elevation]);
    }
}

/// The edge or corner menu of a cut row: puts the cut on the chosen faces, its setbacks kept
/// inside them, as one undo step.
fn cut_faces_changed(host: &Rc<Host>, row: i32, index: i32) {
    if !settle::settle_or_answer(host) {
        return;
    }
    let (Ok(row), Ok(index)) = (usize::try_from(row), usize::try_from(index)) else {
        return;
    };
    let changed = {
        let mut session = host.session.borrow_mut();
        let changed = session.history.edit_model(|model| {
            let extents = model.base.bounding_box_extents();
            model
                .cuts
                .get_mut(row)
                .is_some_and(|cut| change_faces(cut, index, extents))
        });
        session.after_history();
        changed
    };
    if changed {
        rebuild(host, false, true);
    }
}

/// The Undo button. Everything typed is applied first, so Undo takes it back like any other
/// edit; a text that cannot be applied stops Undo and stays in its field.
pub(in crate::gui::rough_plan) fn undo_shape(host: &Rc<Host>) {
    if !settle::settle_or_answer(host) {
        return;
    }
    // A drag under way is one step of its own, which Undo then takes back.
    axis::finish_turn(host);
    let changed = {
        let mut session = host.session.borrow_mut();
        let changed = session.history.undo_step();
        session.after_history();
        changed
    };
    if changed {
        resync(host, true);
        // A tutorial step may wait for an edit to be taken back.
        raise_weak(&host.main, ROUGH_MODEL_UNDONE);
    } else {
        push_history_flags(host);
    }
}

/// The Redo button. Everything typed is applied first and counts as a new edit, which ends
/// the redo branch; a text that cannot be applied stops Redo and stays in its field.
pub(in crate::gui::rough_plan) fn redo_shape(host: &Rc<Host>) {
    if !settle::settle_or_answer(host) {
        return;
    }
    axis::finish_turn(host);
    let changed = {
        let mut session = host.session.borrow_mut();
        let changed = session.history.redo_step();
        session.after_history();
        changed
    };
    if changed {
        resync(host, true);
    } else {
        push_history_flags(host);
    }
}

/// The New button: an empty model (one undo step), without weighed carat or selection. A
/// mesh that is still being read or scaled in the background is dropped.
pub(in crate::gui::rough_plan) fn new_model(host: &Rc<Host>) {
    if !settle::settle_or_answer(host) {
        return;
    }
    // Committed first, so Undo after New brings the turned stone back.
    axis::finish_turn(host);
    super::mesh_task::cancel(host);
    {
        let mut session = host.session.borrow_mut();
        session.history.replace_model(blank_model());
        session.reset_model_view();
        session.after_history();
    }
    super::carat::write_field(host, "", None);
    let model = host.window.global::<RoughPlanModel>();
    model.set_selected_cut(-1);
    model.set_model_error("".into());
    resync(host, true);
}

#[cfg(test)]
mod tests;
