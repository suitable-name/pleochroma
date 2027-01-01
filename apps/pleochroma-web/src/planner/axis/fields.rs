//! The text fields of the Crystal Axis and of the two rule editors: what stands in them, what
//! the page writes into them, and applying what is typed.

use super::{
    super::{push_history_flags, settle, view, with_state},
    apply_orientation, refresh_form_material, set_note, sync,
};
use crate::{AppWindow, RoughPlanModel, app::Ctx};
use pleochroma_cut_core::crystal_axis::CrystalOrientation;
use pleochroma_editor::{
    guide::viewing_events::ROUGH_AXIS_SET,
    rough_planner::{
        axis::{
            panel::{edited_orientation, number},
            state::PickMode,
        },
        typed::ShownText,
        typed_fields::{self, FieldTexts, FieldsNow, Settled},
    },
};
use slint::ComponentHandle;

/// The ids of the three axis fields, in the order of their numbers: what a refused text is
/// marked by.
const FIELD_IDS: [&str; 3] = ["axis-tilt", "axis-turn", "axis-second"];

/// The texts that stand in the fields of the axis and of the two rule editors now.
fn fields_now(model: &RoughPlanModel<'_>) -> FieldsNow {
    FieldsNow {
        axis: [
            model.get_axis_tilt().into(),
            model.get_axis_azimuth().into(),
            model.get_axis_second().into(),
        ],
        plan_rule: [
            model.get_plan_rule_tolerance().into(),
            model.get_plan_rule_weight().into(),
            model.get_plan_rule_tilt().into(),
            model.get_plan_rule_azimuth().into(),
            model.get_plan_rule_reason().into(),
        ],
        design_rule: [
            model.get_design_rule_tolerance().into(),
            model.get_design_rule_weight().into(),
            model.get_design_rule_tilt().into(),
            model.get_design_rule_azimuth().into(),
            model.get_design_rule_reason().into(),
        ],
    }
}

/// Whether any of `now` was typed over what the page wrote.
fn any_typed(kept: &[ShownText], now: &[String]) -> bool {
    kept.iter()
        .zip(now)
        .any(|(kept, text)| kept.typed(text).is_some())
}

/// Whether the axis or the plan's rule, and whether the design's rule, hold a typed text.
fn typed_groups(texts: &FieldTexts, now: &FieldsNow) -> (bool, bool) {
    (
        any_typed(&texts.axis, &now.axis) || any_typed(&texts.plan_rule, &now.plan_rule),
        any_typed(&texts.design_rule, &now.design_rule),
    )
}

/// Applies the typed texts of the axis, then those of the plan's rule and of the design's rule.
/// What was applied takes effect, also when a later text is refused.
///
/// # Errors
///
/// The sentence for the first text that cannot be applied, whose field is marked.
pub(in crate::planner) fn settle_fields(ctx: &Ctx, ui: &AppWindow) -> Result<(), String> {
    refresh_form_material(ctx, ui);
    let model = ui.global::<RoughPlanModel>();
    let now = fields_now(&model);
    let (outcome, settled, typed) = with_state(|state| {
        let material = state.axis.form_material.clone();
        let presets = material
            .as_ref()
            .map(|material| state.axis.presets.presets(material));
        let (plan_typed, design_typed) = typed_groups(&state.texts, &now);
        let outcome = typed_fields::settle_fields(
            &mut state.history,
            &mut state.texts,
            &now,
            material.as_ref().zip(presets.as_deref()),
        );
        let settled = outcome
            .as_ref()
            .map_or_else(|refused| refused.settled, |&settled| settled);
        if settled != Settled::default() {
            state.after_history();
        }
        if settled.axis {
            state.axis.note = None;
            state.axis.pick = PickMode::Off;
        }
        match &outcome {
            Ok(_) => {
                let noted = state
                    .axis
                    .note
                    .as_ref()
                    .is_some_and(|&(_, level)| level == 3);
                if (plan_typed || design_typed) && noted {
                    state.axis.note = None;
                }
            }
            Err(refused) => {
                state.axis.note = Some((refused.problem.message.clone(), 3));
            }
        }
        (outcome, settled, plan_typed || design_typed)
    });
    if settled != Settled::default() {
        push_history_flags(ui);
    }
    if typed {
        sync(ctx, ui);
    }
    if settled.axis {
        view::redraw_now(ctx);
        // A tutorial step may wait for the rough's axis to be set.
        crate::editor::guide::raise(ctx, ROUGH_AXIS_SET);
    }
    outcome.map(|_| ()).map_err(|refused| {
        settle::refuse(&model, refused.problem.field, &refused.problem.message);
        refused.problem.message
    })
}

/// Writes the angles of `orientation` into the three fields; a field whose value did not change
/// keeps what is typed into it.
pub(super) fn push_angles(model: &RoughPlanModel<'_>, orientation: &CrystalOrientation) {
    let tilt = number(orientation.axis.tilt_deg());
    let field = model.get_axis_tilt();
    if let Some(text) = settle::show_text(
        model,
        FIELD_IDS[0],
        |texts| &mut texts.axis[0],
        &field,
        &tilt,
    ) {
        model.set_axis_tilt(text);
    }
    let azimuth = number(orientation.axis.azimuth_deg());
    let field = model.get_axis_azimuth();
    if let Some(text) = settle::show_text(
        model,
        FIELD_IDS[1],
        |texts| &mut texts.axis[1],
        &field,
        &azimuth,
    ) {
        model.set_axis_azimuth(text);
    }
    let second = orientation
        .second_turn_deg
        .map_or_else(String::new, number);
    let field = model.get_axis_second();
    if let Some(text) = settle::show_text(
        model,
        FIELD_IDS[2],
        |texts| &mut texts.axis[2],
        &field,
        &second,
    ) {
        model.set_axis_second(text);
    }
}

/// A field of the card was typed. A text the field cannot take marks it and stays in it.
pub(super) fn edit_field(ctx: &Ctx, field: i32, text: &str) {
    let current = with_state(|state| state.history.model.orientation);
    let Some(current) = current else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let slot = usize::try_from(field).unwrap_or(0).min(FIELD_IDS.len() - 1);
    match edited_orientation(&current, field, text) {
        Ok(next) => {
            let model = ui.global::<RoughPlanModel>();
            let held = fields_now(&model).axis[slot] == text;
            if held {
                with_state(|state| state.texts.axis[slot].accept(text));
            }
            apply_orientation(ctx, Some(next), None);
        }
        Err(message) => {
            set_note(ctx, Some((message.clone(), 3)));
            settle::refuse(&ui.global::<RoughPlanModel>(), FIELD_IDS[slot], &message);
        }
    }
}
