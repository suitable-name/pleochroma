//! The rule editor of the planner window: the plan's rule and the rule of one design.
//!
//! The rule is the way stones are oriented to the crystal axis ("Table Across", "In the Table
//! Plane", a custom angle, a color-named frame), how far a stone may be off (the tolerance) and
//! how hard the rule holds (Preferred, with a weight per degree, or Required). The plan's rule
//! is the material's default until the cutter changes it; a design may follow the plan, ignore
//! the axis or have a rule of its own. Each edit, with its optional Reason, is one undo step
//! (`ModelHistory::edit_overrides`).
//!
//! The pure half (the form and how a typed field changes a setting) is tested here; the window
//! half pushes the settings into the `RoughPlanModel` fields and reads the edits back.

use super::material;
use crate::{
    RoughPlanModel,
    gui::{
        model_sync,
        rough_plan::{
            editing,
            format::{design_name, group_order},
            host::{Host, on_idle_host},
            settle::{self, settle_or_answer, show_text},
        },
    },
};
use pleochroma_cut_core::crystal_axis::default_rule;
use pleochroma_editor::rough_planner::{
    axis::rules::{
        FIELD_TOLERANCE, RuleForm, apply_field, edit_targets_selection, form_of, kind_names,
        rule_line_text,
    },
    typed::ShownText,
};
use slint::{ComponentHandle, SharedString};
use std::rc::Rc;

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

/// The design the selected design row names: its entry id as planned and its title.
fn selected_design(host: &Host) -> Option<(i64, String)> {
    let model = host.window.global::<RoughPlanModel>();
    let result = usize::try_from(model.get_selected_result()).ok()?;
    let group = usize::try_from(model.get_selected_group()).ok()?;
    let session = host.session.borrow();
    let layout = session.run.shown.layouts.get(result)?;
    let (entry_id, _) = *group_order(layout).get(group)?;
    Some((entry_id, design_name(&session.run.shown.titles, entry_id)))
}

/// Registers the rule editor's callback.
pub(super) fn setup(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_rule_edit(|entry, field, text| {
        on_idle_host(|host| rule_edit(host, entry, field, &text));
    });
}

/// An edit of the rule editor of the plan (`entry < 0`) or of design `entry`.
pub(in crate::gui::rough_plan) fn rule_edit(host: &Rc<Host>, entry: i32, field: i32, text: &str) {
    // A press (the choice, the kind, Preferred or Required) first applies what is typed; a typed
    // field applies its own text alone.
    if field < FIELD_TOLERANCE && !settle_or_answer(host) {
        return;
    }
    // An edit during a drag acts on the stone as it is shown.
    super::finish_turn(host);
    // An edit of a design's rule must name the design that is selected now: the editor may
    // still show the previous group's rule.
    if !edit_targets_selection(entry, selected_design(host).map(|(id, _)| id)) {
        super::sync(host);
        return;
    }
    match apply_rule(host, entry, field, text) {
        Ok(()) => accept_applied(host, entry >= 0, field, text),
        Err(message) => {
            note_refusal(host, entry, &message);
            if let Some(id) = field_id(entry >= 0, field) {
                settle::refuse(host, id, &message);
            }
        }
    }
    editing::push_history_flags(host);
    super::sync(host);
}

/// The place of rule field `field` among the five texts; `None` for a segment or the kind.
fn slot_of(field: i32) -> Option<usize> {
    usize::try_from(field - FIELD_TOLERANCE)
        .ok()
        .filter(|&slot| slot < PLAN_IDS.len())
}

/// The id of rule field `field`, when it can be refused.
fn field_id(design: bool, field: i32) -> Option<&'static str> {
    let ids = if design { DESIGN_IDS } else { PLAN_IDS };
    slot_of(field)
        .map(|slot| ids[slot])
        .filter(|id| !id.is_empty())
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

/// The text of field `field` was applied: when the field holds it, it counts as shown.
fn accept_applied(host: &Host, design: bool, field: i32, text: &str) {
    let Some(slot) = slot_of(field) else {
        return;
    };
    let model = host.window.global::<RoughPlanModel>();
    if rule_text(&model, design, slot) != text {
        return;
    }
    let mut session = host.session.borrow_mut();
    let texts = if design {
        &mut session.texts.fields.design_rule
    } else {
        &mut session.texts.fields.plan_rule
    };
    texts[slot].accept(text);
}

/// Shows why a text of the plan's rule (`entry < 0`) or of design `entry` was refused.
fn note_refusal(host: &Host, entry: i32, message: &str) {
    let mut session = host.session.borrow_mut();
    if entry < 0 {
        session.axis.note = Some((message.to_string(), 3));
    } else {
        session.axis.design_rule_error = Some((i64::from(entry), message.to_string()));
    }
}

/// Applies `text` of field `field` to the plan's rule (`entry < 0`) or to the rule of design
/// `entry`, as one undo step when the rule changes. Without a known material it does nothing.
///
/// # Errors
///
/// The message for a text the field cannot take.
fn apply_rule(host: &Rc<Host>, entry: i32, field: i32, text: &str) -> Result<(), String> {
    let Some(name) = material::picked_name(host) else {
        return Ok(());
    };
    let Some(material) = material::known_material(host, &name) else {
        return Ok(());
    };
    let (setting, base) = {
        let session = host.session.borrow();
        if entry < 0 {
            (
                session.history.overrides.plan.clone(),
                default_rule(&material),
            )
        } else {
            (
                session
                    .history
                    .overrides
                    .designs
                    .get(&i64::from(entry))
                    .cloned()
                    .unwrap_or_default(),
                session
                    .history
                    .overrides
                    .plan_rule(session.history.model.orientation.as_ref(), &material),
            )
        }
    };
    let presets = host.color_presets.presets(&material);
    let next = apply_field(&setting, field, text, &presets, base)?;
    let mut session = host.session.borrow_mut();
    if next != setting {
        session.history.edit_overrides(|overrides| {
            if entry < 0 {
                overrides.set_plan(next);
            } else {
                overrides.set_design(i64::from(entry), next);
            }
        });
        session.after_history();
    }
    if entry < 0 {
        session.axis.note = None;
    } else {
        session.axis.design_rule_error = None;
    }
    Ok(())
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
fn push_texts(
    model: &RoughPlanModel<'_>,
    texts: &mut [ShownText; 5],
    design: bool,
    form: &RuleForm,
) {
    let ids = if design { DESIGN_IDS } else { PLAN_IDS };
    for (slot, kept) in texts.iter_mut().enumerate() {
        let field = rule_text(model, design, slot);
        let Some(text) = show_text(model, kept, ids[slot], &field, form_text(form, slot)) else {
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
fn push_plan_form(model: &RoughPlanModel<'_>, texts: &mut [ShownText; 5], form: &RuleForm) {
    model.set_plan_rule_choice(form.choice);
    model.set_plan_rule_kind(form.kind);
    model.set_plan_rule_hold(form.hold);
    push_texts(model, texts, false, form);
}

/// Shows `form` in the design's rule editor.
fn push_design_form(model: &RoughPlanModel<'_>, texts: &mut [ShownText; 5], form: &RuleForm) {
    model.set_design_rule_choice(form.choice);
    model.set_design_rule_kind(form.kind);
    model.set_design_rule_hold(form.hold);
    push_texts(model, texts, true, form);
}

/// Mirrors the plan's rule, the rule of the selected design, the kind list and the visible line
/// into the window.
pub(super) fn push(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    let design = selected_design(host);
    let refusal = design.as_ref().and_then(|(entry_id, _)| {
        let session = host.session.borrow();
        session
            .axis
            .design_rule_error
            .as_ref()
            .filter(|(entry, _)| entry == entry_id)
            .map(|(_, message)| message.clone())
    });
    model.set_design_rule_error(refusal.unwrap_or_default().into());
    let known = material::picked_name(host).and_then(|name| material::known_material(host, &name));
    let Some(material) = known else {
        model.set_rule_line("".into());
        model.set_design_rule_entry(-1);
        host.session.borrow_mut().texts.fields.design = None;
        return;
    };
    let presets = host.color_presets.presets(&material);
    let names: Vec<SharedString> = kind_names(&presets)
        .into_iter()
        .map(SharedString::from)
        .collect();
    model_sync::set_options(&model.get_rule_kind_names(), &names, |list| {
        model.set_rule_kind_names(list);
    });

    // The session is read in place and left before any property is set.
    let (plan_form, line, design_form) = {
        let session = host.session.borrow();
        let rules = &session.history.overrides;
        let rough = session.history.model.orientation;
        let plan_form = form_of(&rules.plan, &presets, default_rule(&material));
        let line = rules
            .rule_line(rough.as_ref(), &material)
            .map(|line| line.text);
        let line = rule_line_text(line, rough.is_some());
        let design_form = design
            .filter(|_| rough.is_some())
            .map(|(entry_id, title)| {
                let setting = rules.designs.get(&entry_id).cloned().unwrap_or_default();
                let base = rules.plan_rule(rough.as_ref(), &material);
                (entry_id, title, form_of(&setting, &presets, base))
            });
        (plan_form, line, design_form)
    };
    push_plan_form(
        &model,
        &mut host.session.borrow_mut().texts.fields.plan_rule,
        &plan_form,
    );
    model.set_rule_line(line.into());

    if let Some((entry_id, title, form)) = design_form {
        {
            let mut session = host.session.borrow_mut();
            let texts = &mut session.texts.fields;
            // Another design: what stands in the fields belongs to the one before.
            if texts.design != Some(entry_id) {
                for (slot, kept) in texts.design_rule.iter_mut().enumerate() {
                    kept.accept(&rule_text(&model, true, slot));
                }
                texts.design = Some(entry_id);
            }
            push_design_form(&model, &mut texts.design_rule, &form);
        }
        model.set_design_rule_title(format!("Rule for {title}").into());
        model.set_design_rule_entry(i32::try_from(entry_id).unwrap_or(-1));
    } else {
        model.set_design_rule_entry(-1);
        host.session.borrow_mut().texts.fields.design = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
        saved::fixtures::sample_layout,
        test_host,
    };
    use pleochroma_cut_core::{
        CrystalOrientation,
        rough_plan::orientation::{RuleChoice, RuleSetting, StoneChoice},
    };
    use pleochroma_editor::rough_planner::{
        axis::rules::{FIELD_CHOICE, FIELD_TOLERANCE},
        inputs::{built_in_choices, listed_built_in},
    };
    use slint::Model;
    use std::collections::BTreeMap;

    const BAD_TOLERANCE: &str = "Tolerance must be a number in degrees.";

    /// The place and the name of the built-in material called `part` in the material list.
    fn choice_of(host: &Host, part: &str) -> (i32, String) {
        let session = host.session.borrow();
        session
            .choices
            .iter()
            .enumerate()
            .find(|(_, choice)| choice.name.contains(part))
            .and_then(|(index, choice)| Some((i32::try_from(index).ok()?, choice.name.clone())))
            .expect("the material is built in")
    }

    /// A planner with Sapphire, a block and the axis at 10 / 0.
    fn planner() -> (crate::MainWindow, Rc<Host>) {
        let (main, host) = host_for_test(&memory_db());
        test_host::sapphire(&host);
        test_host::block(&host, ["40", "30", "25"]);
        test_host::axis(&host, 10.0, 0.0);
        (main, host)
    }

    #[test]
    fn a_typed_tolerance_survives_the_press_on_required() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = planner();
            let model = host.window.global::<RoughPlanModel>();
            let tolerance = || model.get_plan_rule_tolerance().to_string();
            model.invoke_rule_edit(-1, 0, "2".into());
            model.set_plan_rule_tolerance("5".into());
            model.invoke_rule_edit(-1, 2, "1".into());
            assert_eq!(tolerance(), "5");
            assert_eq!(model.get_plan_rule_hold(), 1);

            model.invoke_undo_shape();
            assert_eq!(model.get_plan_rule_hold(), 0);
            assert_eq!(tolerance(), "5");
            model.invoke_undo_shape();
            assert_eq!(tolerance(), "15");

            model.set_plan_rule_tolerance("abc".into());
            model.invoke_rule_edit(-1, 2, "0".into());
            assert_eq!(model.get_plan_rule_hold(), 0);
            assert_eq!(tolerance(), "abc");
            assert_eq!(model.get_refused_field().as_str(), "plan-tolerance");
            assert_eq!(model.get_axis_note().as_str(), BAD_TOLERANCE);
            assert_eq!(model.get_axis_note_level(), 3);
            close_planner_window();
        });
    }

    #[test]
    fn the_typed_rule_of_a_design_goes_to_that_design() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = planner();
            test_host::layout(&host);
            let model = host.window.global::<RoughPlanModel>();
            model.invoke_rule_edit(1, 0, "2".into());
            model.set_design_rule_tolerance("5".into());
            model.invoke_select_group(0, 1);
            {
                let session = host.session.borrow();
                let RuleChoice::Set(rule) = session.history.overrides.designs[&1].choice else {
                    panic!("design 1 has a rule of its own");
                };
                assert!((rule.tolerance_deg - 5.0).abs() < 1e-9);
            }
            assert_eq!(model.get_design_rule_entry(), 2);
            assert_eq!(model.get_design_rule_tolerance().as_str(), "15");

            model.invoke_rule_edit(2, 0, "2".into());
            model.set_design_rule_tolerance("abc".into());
            model.invoke_select_group(0, 0);
            assert_eq!(model.get_selected_group(), 1);
            assert_eq!(model.get_refused_field().as_str(), "design-tolerance");
            assert_eq!(model.get_design_rule_error().as_str(), BAD_TOLERANCE);
            close_planner_window();
        });
    }

    #[test]
    fn a_tolerance_typed_before_done_is_in_the_rule() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = planner();
            test_host::layout(&host);
            let model = host.window.global::<RoughPlanModel>();
            model.invoke_rule_edit(1, 0, "2".into());
            model.set_design_rule_tolerance("7".into());
            assert!(model.invoke_settle_fields());
            {
                let session = host.session.borrow();
                let RuleChoice::Set(rule) = session.history.overrides.designs[&1].choice else {
                    panic!("design 1 has a rule of its own");
                };
                assert!((rule.tolerance_deg - 7.0).abs() < 1e-9);
            }

            model.set_design_rule_tolerance("abc".into());
            assert!(!model.invoke_settle_fields());
            assert_eq!(model.get_design_rule_tolerance().as_str(), "abc");
            assert_eq!(model.get_refused_field().as_str(), "design-tolerance");
            close_planner_window();
        });
    }

    #[test]
    fn an_unchanged_kind_list_keeps_its_model() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            {
                let mut session = host.session.borrow_mut();
                session.choices = built_in_choices();
                session.history.model.orientation =
                    Some(CrystalOrientation::from_angles(0.0, 0.0, None));
            }
            let model = host.window.global::<RoughPlanModel>();
            model.set_material_index(choice_of(&host, "Sapphire").0);
            push(&host);
            let before = model.get_rule_kind_names();

            push(&host);
            assert_eq!(model.get_rule_kind_names(), before);
            host.session
                .borrow_mut()
                .history
                .edit_overrides(|overrides| {
                    overrides.stones.insert(
                        (0, 0),
                        StoneChoice {
                            locked: true,
                            ..StoneChoice::default()
                        },
                    );
                });
            push(&host);
            assert_eq!(model.get_rule_kind_names(), before);

            let (tanzanite, name) = choice_of(&host, "Tanzanite");
            model.set_material_index(tanzanite);
            push(&host);
            let after = model.get_rule_kind_names();
            assert_ne!(after, before);
            let material = listed_built_in(&name).expect("a built-in material");
            let rows: Vec<String> = after.iter().map(|row| row.as_str().to_owned()).collect();
            assert_eq!(rows, kind_names(&host.color_presets.presets(&material)));
            close_planner_window();
        });
    }

    #[test]
    fn the_two_rule_forms_come_from_the_session() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            {
                let mut session = host.session.borrow_mut();
                session.choices = built_in_choices();
                session.run.shown.layouts = vec![sample_layout()];
                session.run.shown.titles = BTreeMap::from([(1, "Oval".to_string())]);
            }
            let model = host.window.global::<RoughPlanModel>();
            model.set_selected_result(0);
            model.set_selected_group(0);

            model.set_material_index(-1);
            model.set_rule_line("old".into());
            model.set_design_rule_entry(5);
            push(&host);
            assert_eq!(model.get_rule_line().as_str(), "");
            assert_eq!(model.get_design_rule_entry(), -1);

            model.set_material_index(choice_of(&host, "Sapphire").0);
            model.set_design_rule_entry(5);
            push(&host);
            assert_eq!(model.get_design_rule_entry(), -1);
            assert_eq!(
                model.get_rule_line().as_str(),
                rule_line_text(None, false).as_str()
            );

            host.session.borrow_mut().history.model.orientation =
                Some(CrystalOrientation::from_angles(0.0, 0.0, None));
            model.set_selected_group(-1);
            model.set_design_rule_entry(5);
            push(&host);
            assert_eq!(model.get_design_rule_entry(), -1);

            model.set_selected_group(0);
            push(&host);
            assert_eq!(model.get_design_rule_entry(), 1);
            assert_eq!(model.get_design_rule_title().as_str(), "Rule for Oval");
            assert_eq!(model.get_design_rule_choice(), 0);

            let ignore = || RuleSetting {
                choice: RuleChoice::Ignore,
                ..RuleSetting::default()
            };
            host.session
                .borrow_mut()
                .history
                .overrides
                .set_design(1, ignore());
            push(&host);
            assert_eq!(model.get_design_rule_choice(), 1);

            host.session
                .borrow_mut()
                .history
                .overrides
                .set_plan(ignore());
            push(&host);
            assert_eq!(model.get_plan_rule_choice(), 1);
            close_planner_window();
        });
    }

    #[test]
    fn a_refused_design_rule_is_named_at_the_design() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            let choices = built_in_choices();
            let sapphire = choices
                .iter()
                .position(|choice| choice.name.contains("Sapphire"))
                .and_then(|index| i32::try_from(index).ok())
                .expect("Sapphire is built in");
            {
                let mut session = host.session.borrow_mut();
                session.choices = choices;
                session.history.model.orientation =
                    Some(CrystalOrientation::from_angles(0.0, 0.0, None));
                session.run.shown.layouts = vec![sample_layout()];
            }
            let model = host.window.global::<RoughPlanModel>();
            model.set_material_index(sapphire);
            model.set_selected_result(0);
            model.set_selected_group(0);
            let stored = || host.session.borrow().axis.design_rule_error.clone();
            let axis_note = || host.session.borrow().axis.note.clone();

            rule_edit(&host, 1, FIELD_CHOICE, "2");
            rule_edit(&host, 1, FIELD_TOLERANCE, "abc");
            assert_eq!(stored(), Some((1, BAD_TOLERANCE.to_string())));
            assert_eq!(model.get_design_rule_error().as_str(), BAD_TOLERANCE);
            assert_eq!(axis_note(), None);

            model.set_selected_group(1);
            push(&host);
            assert_eq!(model.get_design_rule_error().as_str(), "");
            assert!(stored().is_some());

            model.set_selected_group(0);
            push(&host);
            assert_eq!(model.get_design_rule_error().as_str(), BAD_TOLERANCE);
            rule_edit(&host, 1, FIELD_TOLERANCE, "5");
            assert_eq!(stored(), None);
            assert_eq!(model.get_design_rule_error().as_str(), "");

            rule_edit(&host, -1, FIELD_CHOICE, "7");
            assert_eq!(
                axis_note(),
                Some(("Pick one of the three rule choices.".to_string(), 3))
            );
            assert_eq!(stored(), None);

            let overrides = host.session.borrow().history.overrides.clone();
            rule_edit(&host, 2, FIELD_CHOICE, "1");
            model.set_material_index(-1);
            rule_edit(&host, 1, FIELD_CHOICE, "1");
            assert_eq!(host.session.borrow().history.overrides, overrides);
            assert_eq!(stored(), None);
            close_planner_window();
        });
    }
}
