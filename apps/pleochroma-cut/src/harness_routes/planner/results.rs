//! The Rough Planner's layouts: picking a result and a design, saved plans, and opening a
//! planned stone in the editor.

use super::{PLANNER, button, in_planner, planner, radio, wait_shown};
use crate::{
    LibraryModel, RoughPlanModel,
    harness_effects::route_rules::{CardClick, card_click, ignored_click},
    harness_kit::said,
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        receipt::wait_reported,
        scroll::{self, Area},
        table::Step,
    },
    harness_support,
};
use pleochroma_editor::guide::viewing_events::ROUGH_STONE_OPENED;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The scroll area of the Layouts list.
pub(super) const LIST: Area<'static> = Area::Element("::results_scroll");

/// Clicks the figures of the first design card of the Layouts list.
pub(super) fn click_design_card(op: &mut dyn Operator) -> Result<(), String> {
    let card = scroll::reveal(
        op,
        Control::component("DesignCard").in_window(PLANNER),
        LIST,
    )?
    .rect;
    // The figure lines of the card carry no control of their own.
    op.click_at(
        Some(PLANNER),
        (card.w.mul_add(0.5, card.x), card.h.mul_add(0.6, card.y)),
    )
}

/// Selects a layout with a press on its header: the second one, or the only one.
pub(super) fn result_selected(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let count = model.get_results().row_count();
    let wanted = usize::from(count >= 2 && model.get_selected_result() != 1);
    // The only layout is selected already: looking at the rough first makes the press show it.
    if count == 1 {
        op.press(radio("Rough"))?;
    }
    let rank = model
        .get_results()
        .row_data(wanted)
        .ok_or("there is no layout to select")?
        .rank;
    let head = format!("Layout {rank}:");
    scroll::press(
        op,
        Control::starting(&head)
            .role(AccessibleRole::ListItem)
            .in_window(PLANNER),
        LIST,
    )?;
    let wanted = i32::try_from(wanted).map_err(|e| format!("layout {wanted}: {e}"))?;
    op.wait_for("the press on a layout did not show it", &mut || {
        model.get_selected_result() == wanted && model.get_view_mode() == 1
    })?;
    op.credit("RoughPlanModel.select_result");
    op.pause(Pause::Result)
}

/// Opens the table of all figures of the selected layout and folds it again.
pub(in crate::harness_routes) fn show_all_figures(
    op: &mut dyn Operator,
    step: Step<'_>,
) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    if model.get_selected_result() < 0 {
        result_selected(op, step)?;
    }
    scroll::press(op, button("All figures"), LIST)?;
    wait_shown(
        op,
        button("Hide figures"),
        true,
        "All figures did not open the table",
    )?;
    op.pause(Pause::Result)?;
    scroll::press(op, button("Hide figures"), LIST)?;
    wait_shown(
        op,
        button("All figures"),
        true,
        "Hide figures did not fold the table",
    )
}

/// Selects a design of the selected layout with a press on the figures of its card.
pub(super) fn design_selected(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    if model.get_selected_result() < 0 {
        result_selected(op, step)?;
    }
    // A click on the selected design clears it; only then a second one is needed.
    for _ in 0..2 {
        let before = model.get_selected_group();
        click_design_card(op)?;
        let timeout = op.timeout();
        op.wait(timeout, &mut || model.get_selected_group() != before);
        match card_click(before, model.get_selected_group()) {
            CardClick::Selected => {
                op.credit("RoughPlanModel.select_group");
                return op.pause(Pause::Result);
            }
            CardClick::Cleared => {}
            CardClick::Ignored => return Err(ignored_click(before)),
        }
    }
    Err("the press on a design card did not select it".to_owned())
}

/// Folds the Cut Plan of the selected layout open.
pub(super) fn cut_plan_opened(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    scroll::press(op, button("Cut Plan"), LIST)?;
    op.wait_for("Cut Plan did not fold open", &mut || {
        model.get_expanded_index() >= 0
    })?;
    op.credit("RoughPlanModel.cut_plan_toggled");
    op.pause(Pause::Result)
}

/// Shows every design of the layouts in the library list.
pub(super) fn shown_in_library(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    op.press(button("Show in Library: All Layouts"))?;
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    op.wait_for(
        "Show in Library: All Layouts put no banner over the library list",
        &mut || !library.get_id_filter_label().is_empty(),
    )?;
    op.credit("RoughPlanModel.show_all_in_library");
    op.pause(Pause::Result)
}

/// Stars the first two layouts (or the only one), saves them and confirms the name.
pub(super) fn plan_saved(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    let wanted = model.get_results().row_count().min(2);
    let mut starred = false;
    for index in 0..wanted {
        let row = model
            .get_results()
            .row_data(index)
            .ok_or("a layout left the list")?;
        if row.keep {
            continue;
        }
        let label = format!("Star Layout {}", row.rank);
        scroll::press(op, in_planner(&label, AccessibleRole::Checkbox), LIST)?;
        starred = true;
    }
    let kept = model.get_keep_count();
    if kept <= 0 {
        return Err("starring a layout ticked nothing".to_owned());
    }
    if starred {
        op.credit("RoughPlanModel.toggle_keep");
    }
    let save = if kept == 1 {
        "Save 1 Starred Layout".to_owned()
    } else {
        format!("Save {kept} Starred Layouts")
    };
    op.press(button(&save))?;
    op.wait_for("Save did not open the name row", &mut || {
        model.get_save_name_open()
    })?;
    op.credit("RoughPlanModel.begin_save");
    op.pause(Pause::Menu)?;
    op.press(button("Save"))?;
    op.wait_for("the plan was not saved", &mut || {
        !model.get_save_name_open() && model.get_saved_plans().row_count() >= 1
    })?;
    op.credit("RoughPlanModel.confirm_save");
    op.pause(Pause::Result)
}

/// Shows the Saved Plans tab of the right column.
fn show_saved_plans(op: &mut dyn Operator) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    op.press(radio("Saved Plans"))?;
    op.wait_for("Saved Plans did not show the list", &mut || {
        model.get_results_tab() == 1
    })?;
    op.pause(Pause::Menu)
}

/// Presses `item` in the menu of the first saved plan.
fn saved_plan_menu(op: &mut dyn Operator, item: &str) -> Result<(), String> {
    let window = planner()?;
    let name = window
        .global::<RoughPlanModel>()
        .get_saved_plans()
        .row_data(0)
        .ok_or("there is no saved plan")?
        .name;
    let menu = format!("Menu of {name}");
    op.press(button(&menu))?;
    op.pause(Pause::Menu)?;
    op.press(button(item))
}

/// Opens the first saved plan, replacing the layouts on screen where the planner asks.
pub(super) fn saved_plan_opened(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    show_saved_plans(op)?;
    saved_plan_menu(op, "Open")?;
    op.wait_for("Open neither loaded the plan nor asked", &mut || {
        model.get_confirm_replace_open() || !model.get_loaded_banner().is_empty()
    })?;
    if model.get_confirm_replace_open() {
        op.pause(Pause::Menu)?;
        op.press(button("Replace"))?;
    }
    // The banner and the Layouts tab wait for the rows of the opened plan.
    op.wait_for("the saved plan did not open", &mut || {
        !model.get_loaded_banner().is_empty() && model.get_results_tab() == 0
    })?;
    op.credit("RoughPlanModel.open_saved");
    op.pause(Pause::Result)
}

/// Exports the first saved plan to a file.
pub(super) fn plan_exported(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let path = op.output_file("plan.psrd")?;
    if path.exists() {
        return Err(format!(
            "the exported plan already exists before the click: {}",
            op.redact(&path.display().to_string(), "the written path")
        ));
    }
    show_saved_plans(op)?;
    op.answer_picker(&path);
    saved_plan_menu(op, "Export")?;
    op.wait_for("Export did not write the plan", &mut || {
        path.is_file() && harness_support::pending_picker_answers() == 0
    })?;
    op.credit("RoughPlanModel.export_saved");
    op.pause(Pause::Result)
}

/// Opens the first design of the selected layout in the editor through its menu.
pub(super) fn stone_opened(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    let window = planner()?;
    let model = window.global::<RoughPlanModel>();
    if model.get_selected_result() < 0 {
        result_selected(op, step)?;
    }
    let selected = usize::try_from(model.get_selected_result()).unwrap_or(0);
    let name = model
        .get_results()
        .row_data(selected)
        .and_then(|result| result.groups.row_data(0))
        .map(|group| group.name)
        .ok_or("the selected layout lists no design")?;
    let ui = op.ui();
    let menu = format!("Menu of {name}");
    scroll::press(op, button(&menu), LIST)?;
    op.pause(Pause::Menu)?;
    let entry = format!("Open in Editor: {name}");
    let mark = harness_support::message_mark();
    let before = harness_support::tutorial_event_count(ROUGH_STONE_OPENED);
    op.press(button(&entry))?;
    let editor = ui.global::<crate::EditorModel>();
    op.wait_for("Open in Editor did nothing", &mut || {
        editor.get_unsaved_dialog_open()
            || harness_support::tutorial_event_count(ROUGH_STONE_OPENED) > before
            || said::refusal(mark).is_some()
    })?;
    if editor.get_unsaved_dialog_open() {
        op.press(Control::named("Discard"))?;
    }
    wait_reported(
        op,
        ROUGH_STONE_OPENED,
        before,
        "Open in Editor",
        &mut || said::refusal(mark),
    )?;
    op.credit("RoughPlanModel.open_in_editor");
    op.pause(Pause::Result)
}
