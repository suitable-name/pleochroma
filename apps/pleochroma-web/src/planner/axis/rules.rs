//! The rule editor of the browser's Crystal Axis: the plan's rule and the rule of the selected
//! design, shown from the planner's state, and their field edits.
//!
//! The form and how a typed field changes a setting are the shared
//! `pleochroma_editor::rough_planner::axis::rules`.

use super::{selected_design, sync};
use crate::{
    AppWindow, RoughPlanModel,
    app::Ctx,
    planner::{
        push_history_flags,
        settle::{self, settle_or_say},
        view, with_state,
    },
};
use pleochroma_cut_core::crystal_axis::default_rule;
use pleochroma_editor::rough_planner::axis::rules::{
    FIELD_TOLERANCE, RuleForm, apply_field, edit_targets_selection, form_of, kind_names,
    rule_line_text,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// The ids of the five text fields of the plan's rule (Tolerance, Weight, Tilt, Turn, Reason):
/// what a refused text is marked by. A Reason is never refused and has none.
const PLAN_IDS: [&str; 5] = [
    "plan-tolerance",
    "plan-weight",
    "plan-tilt",
    "plan-turn",
    "",
];

/// The same ids of the design's rule.
const DESIGN_IDS: [&str; 5] = [
    "design-tolerance",
    "design-weight",
    "design-tilt",
    "design-turn",
    "",
];

/// The place of rule field `field` among the five texts; `None` for a segment or the kind.
fn slot_of(field: i32) -> Option<usize> {
    usize::try_from(field - FIELD_TOLERANCE)
        .ok()
        .filter(|&slot| slot < PLAN_IDS.len())
}

/// The text in the field at `slot` of the plan's or the design's rule.
fn rule_text(model: &RoughPlanModel<'_>, design: bool, slot: usize) -> SharedString {
    match (design, slot) {
        (false, 0) => model.get_plan_rule_tolerance(),
        (false, 1) => model.get_plan_rule_weight(),
        (false, 2) => model.get_plan_rule_tilt(),
        (false, 3) => model.get_plan_rule_azimuth(),
        (false, _) => model.get_plan_rule_reason(),
        (true, 0) => model.get_design_rule_tolerance(),
        (true, 1) => model.get_design_rule_weight(),
        (true, 2) => model.get_design_rule_tilt(),
        (true, 3) => model.get_design_rule_azimuth(),
        (true, _) => model.get_design_rule_reason(),
    }
}

/// The text of `form` at `slot` of the five text fields.
fn form_text(form: &RuleForm, slot: usize) -> &str {
    match slot {
        0 => &form.tolerance,
        1 => &form.weight,
        2 => &form.tilt,
        3 => &form.azimuth,
        _ => &form.reason,
    }
}

/// Writes the five texts of `form` into the fields of the plan's or the design's rule; a field
/// whose value did not change keeps what is typed into it.
fn push_texts(model: &RoughPlanModel<'_>, design: bool, form: &RuleForm) {
    let ids = if design { DESIGN_IDS } else { PLAN_IDS };
    for (slot, id) in ids.into_iter().enumerate() {
        let field = rule_text(model, design, slot);
        let Some(text) = settle::show_text(
            model,
            id,
            |texts| {
                if design {
                    &mut texts.design_rule[slot]
                } else {
                    &mut texts.plan_rule[slot]
                }
            },
            &field,
            form_text(form, slot),
        ) else {
            continue;
        };
        match (design, slot) {
            (false, 0) => model.set_plan_rule_tolerance(text),
            (false, 1) => model.set_plan_rule_weight(text),
            (false, 2) => model.set_plan_rule_tilt(text),
            (false, 3) => model.set_plan_rule_azimuth(text),
            (false, _) => model.set_plan_rule_reason(text),
            (true, 0) => model.set_design_rule_tolerance(text),
            (true, 1) => model.set_design_rule_weight(text),
            (true, 2) => model.set_design_rule_tilt(text),
            (true, 3) => model.set_design_rule_azimuth(text),
            (true, _) => model.set_design_rule_reason(text),
        }
    }
}

/// Shows `form` in the plan's rule editor.
fn push_plan_form(model: &RoughPlanModel<'_>, form: &RuleForm) {
    model.set_plan_rule_choice(form.choice);
    model.set_plan_rule_kind(form.kind);
    model.set_plan_rule_hold(form.hold);
    push_texts(model, false, form);
}

/// Shows `form` in the design's rule editor.
fn push_design_form(model: &RoughPlanModel<'_>, form: &RuleForm) {
    model.set_design_rule_choice(form.choice);
    model.set_design_rule_kind(form.kind);
    model.set_design_rule_hold(form.hold);
    push_texts(model, true, form);
}

/// Mirrors the plan's rule, the rule of the selected design and the kind list into the window.
pub(super) fn push_rules(ui: &AppWindow) {
    let model = ui.global::<RoughPlanModel>();
    let design = selected_design(ui);
    // A refused value is told at its own design's rule only.
    let error = with_state(|state| {
        let (entry, message) = state.axis.design_rule_error.as_ref()?;
        let (selected, _) = design.as_ref()?;
        (entry == selected).then(|| message.clone())
    });
    model.set_design_rule_error(error.unwrap_or_default().into());
    let material = with_state(|state| state.axis.form_material.clone());
    let Some(material) = material else {
        model.set_rule_line("".into());
        model.set_design_rule_entry(-1);
        with_state(|state| state.texts.design = None);
        return;
    };
    let (overrides, orientation) = with_state(|state| {
        (
            state.history.overrides.clone(),
            state.history.model.orientation,
        )
    });
    let presets = with_state(|state| state.axis.presets.presets(&material));
    let names: Vec<SharedString> = kind_names(&presets)
        .into_iter()
        .map(SharedString::from)
        .collect();
    model.set_rule_kind_names(ModelRc::new(VecModel::from(names)));
    let plan_form = form_of(&overrides.plan, &presets, default_rule(&material));
    push_plan_form(&model, &plan_form);
    let line = overrides
        .rule_line(orientation.as_ref(), &material)
        .map(|line| line.text);
    model.set_rule_line(rule_line_text(line, orientation.is_some()).into());
    match design {
        Some((entry_id, title)) if orientation.is_some() => {
            let setting = overrides
                .designs
                .get(&entry_id)
                .cloned()
                .unwrap_or_default();
            let base = overrides.plan_rule(orientation.as_ref(), &material);
            // Another design: what stands in the fields belongs to the one before.
            if with_state(|state| state.texts.design != Some(entry_id)) {
                let held: [SharedString; 5] =
                    std::array::from_fn(|slot| rule_text(&model, true, slot));
                with_state(|state| {
                    for (kept, field) in state.texts.design_rule.iter_mut().zip(&held) {
                        kept.accept(field);
                    }
                    state.texts.design = Some(entry_id);
                });
            }
            push_design_form(&model, &form_of(&setting, &presets, base));
            model.set_design_rule_title(format!("Rule for {title}").into());
            model.set_design_rule_entry(i32::try_from(entry_id).unwrap_or(-1));
        }
        _ => {
            model.set_design_rule_entry(-1);
            with_state(|state| state.texts.design = None);
        }
    }
}

/// An edit of the rule editor of the plan (`entry < 0`) or of design `entry`.
pub(super) fn rule_edit(ctx: &Ctx, entry: i32, field: i32, text: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<RoughPlanModel>().get_running() {
        return;
    }
    // A press (the choice, the kind, Preferred or Required) first applies what is typed; a
    // typed field applies its own text alone.
    if field < FIELD_TOLERANCE && !settle_or_say(ctx) {
        return;
    }
    // An edit of a design's rule must name the design that is selected now: the editor may
    // still show the previous group's rule.
    if !edit_targets_selection(entry, selected_design(&ui).map(|(id, _)| id)) {
        sync(ctx, &ui);
        return;
    }
    let Some(material) = with_state(|state| state.axis.form_material.clone()) else {
        return;
    };
    let (setting, base) = with_state(|state| {
        if entry < 0 {
            (
                state.history.overrides.plan.clone(),
                default_rule(&material),
            )
        } else {
            (
                state
                    .history
                    .overrides
                    .designs
                    .get(&i64::from(entry))
                    .cloned()
                    .unwrap_or_default(),
                state
                    .history
                    .overrides
                    .plan_rule(state.history.model.orientation.as_ref(), &material),
            )
        }
    });
    let presets = with_state(|state| state.axis.presets.presets(&material));
    let design = entry >= 0;
    let model = ui.global::<RoughPlanModel>();
    let mut refused = None;
    // A refusal is told where it was typed: at the plan's rule or at the design's.
    match apply_field(&setting, field, text, &presets, base) {
        Ok(next) => {
            let held =
                slot_of(field).filter(|&slot| rule_text(&model, design, slot) == text);
            with_state(|state| {
                if let Some(slot) = held {
                    let texts = if design {
                        &mut state.texts.design_rule
                    } else {
                        &mut state.texts.plan_rule
                    };
                    texts[slot].accept(text);
                }
                state.history.edit_overrides(|overrides| {
                    if entry < 0 {
                        overrides.set_plan(next);
                    } else {
                        overrides.set_design(i64::from(entry), next);
                    }
                });
                state.after_history();
                if design {
                    state.axis.design_rule_error = None;
                } else {
                    state.axis.note = None;
                }
            });
        }
        Err(message) => {
            with_state(|state| {
                if design {
                    state.axis.design_rule_error = Some((i64::from(entry), message.clone()));
                } else {
                    state.axis.note = Some((message.clone(), 3));
                }
            });
            refused = Some(message);
        }
    }
    push_history_flags(&ui);
    sync(ctx, &ui);
    view::redraw_now(ctx);
    let ids = if design { DESIGN_IDS } else { PLAN_IDS };
    let marked = slot_of(field)
        .map(|slot| ids[slot])
        .filter(|id| !id.is_empty());
    if let (Some(message), Some(id)) = (refused, marked) {
        settle::refuse(&model, id, &message);
    }
}
