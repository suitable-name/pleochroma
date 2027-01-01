//! The step every action of the browser's planner takes first: apply what is typed, or stop.
//!
//! A text field applies on Enter and when the keyboard leaves it, and a press on a button does
//! neither. The desktop window has the same step, and the rules of the axis, rule and Reason
//! texts are the shared `pleochroma_editor::rough_planner::typed_fields`.

use super::{axis, rough, with_state};
use crate::{
    RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
};
use pleochroma_editor::rough_planner::{typed::ShownText, typed_fields::FieldTexts};
use slint::{ComponentHandle, SharedString};

/// The text to write into the field `id` now that its value reads `wanted`; `None` leaves it
/// alone. `field` is what stands in it, and `slot` picks what was last written there. A mark on
/// the field goes with the text it marked.
pub(super) fn show_text(
    model: &RoughPlanModel<'_>,
    id: &str,
    slot: impl FnOnce(&mut FieldTexts) -> &mut ShownText,
    field: &str,
    wanted: &str,
) -> Option<SharedString> {
    let text = with_state(|state| slot(&mut state.texts).show(field, wanted))?;
    if !id.is_empty() && model.get_refused_field() == id {
        model.set_refused_field("".into());
    }
    Some(text.into())
}

/// Marks the field `id` with why its text could not be applied.
pub(super) fn refuse(model: &RoughPlanModel<'_>, id: &str, message: &str) {
    model.set_refused_text(message.into());
    model.set_refused_field(id.into());
}

/// Applies everything typed in the planner, each text as one undo step; the error is the
/// sentence for the first text that cannot be applied.
pub(super) fn settle_typed(ctx: &Ctx) -> Result<(), String> {
    settle_leaving(ctx, None)
}

/// [`settle_typed`] while cut row `leaving` is being deleted: what stands in it does not matter.
pub(super) fn settle_leaving(ctx: &Ctx, leaving: Option<usize>) -> Result<(), String> {
    let Some(ui) = ctx.ui.upgrade() else {
        return Ok(());
    };
    let model = ui.global::<RoughPlanModel>();
    // Every field is off while a plan runs.
    if model.get_running() {
        return Ok(());
    }
    model.set_refused_field("".into());
    rough::commit_sizes(ctx)?;
    rough::settle_cut_fields(ctx, leaving)?;
    axis::settle_fields(ctx, &ui)?;
    axis::settle_reasons(ctx, &ui);
    Ok(())
}

/// [`settle_typed`] for a button: a refusal is told to the cutter, and the answer says whether
/// the action may go on.
pub(super) fn settle_or_say(ctx: &Ctx) -> bool {
    match settle_typed(ctx) {
        Ok(()) => true,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            false
        }
    }
}

/// [`settle_typed`], then the weighed carat and the material, for Plan, Save and Fit to Weight.
/// The two are only checked: they are not part of the model.
pub(super) fn settle_inputs(ctx: &Ctx) -> Result<(), String> {
    settle_typed(ctx)
        .inspect_err(|message| show_message(ctx, MessageKind::Error, message))?;
    ctx.ui
        .upgrade()
        .map_or(Ok(()), |ui| rough::check_weighed_and_material(&ui))
}
