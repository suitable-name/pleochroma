//! The step every action of the planner takes first: apply what is typed, or stop and mark the
//! field.
//!
//! A text field applies on Enter and when the keyboard leaves it, and a press on a button does
//! neither. A field of the planner is typed when it differs from the last text the window wrote
//! into it ([`ShownText`]), so an untouched, rounded value is never written back.

use super::{
    axis, editing,
    host::{Host, answer},
};
use crate::{RoughPlanModel, gui::messages::MessageKind};
use pleochroma_editor::rough_planner::{
    inputs::{PICK_MATERIAL_MESSAGE, parse_weighed},
    typed::ShownText,
    typed_fields::{self, ReasonDrafts},
};
use slint::{ComponentHandle, SharedString};
use std::rc::Rc;

/// What the window last wrote into the fields of the axis and the rules, and the Reasons being
/// typed.
#[derive(Default)]
pub(super) struct FieldTexts {
    /// The fields of the axis and of the two rule editors.
    pub(super) fields: typed_fields::FieldTexts,
    /// The Reasons of stones that are being typed.
    pub(super) reasons: ReasonDrafts,
}

/// The text to write into the field `id` now that its value reads `wanted`; `None` leaves it
/// alone. A mark on the field goes with the text it marked.
pub(super) fn show_text(
    model: &RoughPlanModel<'_>,
    kept: &mut ShownText,
    id: &str,
    field: &str,
    wanted: &str,
) -> Option<SharedString> {
    let text = kept.show(field, wanted)?;
    if !id.is_empty() && model.get_refused_field() == id {
        model.set_refused_field("".into());
    }
    Some(text.into())
}

/// The step a field stands in, and whether it is one of the folded losses. `None`: its editor
/// is open already.
fn home_of(field: &str) -> Option<(i32, bool)> {
    match field {
        "carat" | "material" => Some((0, false)),
        "kerf" | "allowance" | "skin" | "min-width" => Some((3, true)),
        "time-limit" => Some((3, false)),
        _ => None,
    }
}

/// Marks `field` with why its text could not be applied, and opens the place where it stands.
pub(super) fn refuse(host: &Host, field: &str, message: &str) {
    let model = host.window.global::<RoughPlanModel>();
    if let Some((step, folded)) = home_of(field) {
        model.set_open_step(step);
        if folded {
            model.set_losses_open(true);
        }
    }
    model.set_refused_text(message.into());
    model.set_refused_field(field.into());
}

/// Applies everything typed in the planner, each text as one undo step.
///
/// # Errors
///
/// The sentence for the first text that cannot be applied; its field is marked and nothing
/// after it is applied.
pub(super) fn settle_typed(host: &Rc<Host>) -> Result<(), String> {
    settle_typed_leaving(host, None)
}

/// [`settle_typed`] while cut row `leaving` is being deleted: what stands in it does not matter.
///
/// # Errors
///
/// As [`settle_typed`].
pub(super) fn settle_typed_leaving(host: &Rc<Host>, leaving: Option<usize>) -> Result<(), String> {
    let model = host.window.global::<RoughPlanModel>();
    // Every field is off while a plan runs.
    if model.get_running() {
        return Ok(());
    }
    model.set_refused_field("".into());
    editing::commit_sizes(host)?;
    editing::settle_cut_fields(host, leaving)?;
    axis::settle_fields(host).map_err(|refused| {
        refuse(host, refused.field, &refused.message);
        refused.message
    })?;
    axis::settle_reasons(host);
    Ok(())
}

/// [`settle_typed`] for a button: a refusal is answered in the planner, and the answer says
/// whether the action may go on.
pub(super) fn settle_or_answer(host: &Rc<Host>) -> bool {
    match settle_typed(host) {
        Ok(()) => true,
        Err(message) => {
            answer(host, &message, MessageKind::Error);
            false
        }
    }
}

/// [`settle_typed`], then the weighed carat and the material, for Plan, Save and Fit to Weight.
/// The two are only checked: they are not part of the model.
///
/// # Errors
///
/// The sentence for the first field that is not valid, which is also shown in the window (as
/// the model error, the weight check, the field's mark or the error line); the caller then
/// stops what it was about to do and may show the sentence where the user is looking.
pub(super) fn settle_inputs(host: &Rc<Host>) -> Result<(), String> {
    settle_typed(host)?;
    let model = host.window.global::<RoughPlanModel>();
    if let Err(problem) = parse_weighed(&super::carat::typed_text(host)) {
        model.set_weight_check_text(problem.message.clone().into());
        model.set_weight_check_level(3);
        refuse(host, problem.field, &problem.message);
        return Err(problem.message);
    }
    let material_known = usize::try_from(model.get_material_index())
        .is_ok_and(|index| index < host.session.borrow().choices.len());
    if !material_known {
        model.set_error_text(PICK_MATERIAL_MESSAGE.into());
        refuse(host, "material", PICK_MATERIAL_MESSAGE);
        return Err(PICK_MATERIAL_MESSAGE.to_string());
    }
    Ok(())
}

/// Registers the callback the window calls before fields go away.
pub(super) fn setup(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_settle_fields(|| super::host::with_host(settle_or_answer).unwrap_or(true));
}

#[cfg(test)]
mod tests;
