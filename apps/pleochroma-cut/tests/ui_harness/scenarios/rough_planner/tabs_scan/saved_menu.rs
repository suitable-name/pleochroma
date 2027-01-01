//! The "..." menu of a saved plan and its delete question, also while the list changes.

use super::super::super::planner_held_drag::{press, release};
use super::super::{
    EXPORT_SUFFIX, PLAN_FORMAT_LINE, open_planner, plan_block, steps::on_screen,
};
use crate::support::{
    Ctx, SecondaryWindow, WindowView, app::pump, driving, effects::Credit, library_designs,
};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow, harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::{fs, time::Duration};

/// Presses the planner's control labelled `label` the way a click does; a finding when there is
/// none.
fn press_in_planner(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    let control = Control::named(label).in_window(SecondaryWindow::RoughPlanner);
    match driving::press(ctx.app, control) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            None
        }
    }
}

/// Opens the menu of the saved plan `name` and presses `entry`; the entry's press is returned
/// for the check of its effect.
fn press_saved_entry(ctx: &mut Ctx<'_>, name: &str, entry: &str) -> Option<Credit> {
    press_in_planner(ctx, &format!("Menu of {name}"))?.reached();
    press_in_planner(ctx, entry)
}

/// Records the effect of a menu entry and of the callback with the plan's id that it drives.
fn judge_entry(press: Credit, callback: &str, seen: bool) {
    press.judge(seen);
    Credit::callback(callback).judge(seen);
}

/// Rename, Export, Open and Delete from the "..." menu of the first saved plan.
pub fn use_the_saved_plan_menu(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    let Some(row) = model.get_saved_plans().row_data(0) else {
        ctx.expect(false, "saved-menu-open", "there is no saved plan");
        return;
    };
    let name = row.name.to_string();

    let plans = model.get_saved_plans().row_count();
    if let Some(press) = press_saved_entry(ctx, &name, "Rename") {
        let seen = on_screen(window, &format!("New Name of {name}"))
            && model.get_saved_plans().row_count() == plans
            && model.get_error_text().is_empty();
        ctx.expect(
            seen,
            "saved-menu-rename",
            "Rename should open the name field of the card and change nothing",
        );
        press.judge(seen);
        // While the field is open the card has no "..." button.
        if let Some(cancel) = press_in_planner(ctx, "Cancel") {
            cancel.reached();
        }
    }

    let path = ctx.scratch_file(&format!("menu{EXPORT_SUFFIX}"));
    harness_support::queue_picker_path(&path);
    if let Some(press) = press_saved_entry(ctx, &name, "Export") {
        let written = ctx.wait_for(
            "the menu's Export writes the plan file",
            Duration::from_secs(15),
            || path.exists(),
        );
        if written {
            let text = fs::read_to_string(&path).unwrap_or_default();
            ctx.expect(
                text.lines()
                    .take(8)
                    .any(|line| line.trim() == PLAN_FORMAT_LINE),
                "saved-menu-export-header",
                format!("the file written by the menu has no {PLAN_FORMAT_LINE} header line"),
            );
        }
        judge_entry(press, "RoughPlanModel.export_saved", written);
    }

    if let Some(press) = press_saved_entry(ctx, &name, "Open") {
        let opened = ctx.wait_for(
            "the menu's Open opens the plan",
            Duration::from_secs(15),
            || !model.get_loaded_banner().is_empty(),
        );
        if opened {
            ctx.expect(
                model.get_results_tab() == 0,
                "saved-menu-open-shows-layouts",
                format!(
                    "an opened plan should bring the Layouts tab back, the window shows tab {}",
                    model.get_results_tab()
                ),
            );
        }
        judge_entry(press, "RoughPlanModel.open_saved", opened);
    }

    model.set_results_tab(1);
    pump(250);
    let before_delete = model.get_saved_plans().row_count();
    if let Some(press) = press_saved_entry(ctx, &name, "Delete") {
        press.reached();
        if let Some(confirm) = press_in_planner(ctx, "Yes, Delete") {
            let deleted = ctx.wait_for(
                "the menu's Delete drops the plan",
                Duration::from_secs(15),
                || model.get_saved_plans().row_count() < before_delete,
            );
            judge_entry(confirm, "RoughPlanModel.delete_saved", deleted);
        }
    }
}

/// Saves every result as `name`, answering Replace when a saved plan has that name, and waits
/// until the list holds it. `false` when it did not.
pub fn save_as(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>, name: &str) -> bool {
    model.invoke_begin_save(false);
    pump(150);
    model.set_save_name(name.into());
    model.invoke_confirm_save();
    let listed = || {
        !model.get_save_name_open()
            && model
                .get_saved_plans()
                .iter()
                .any(|row| row.name.as_str() == name)
    };
    if !ctx.wait_for(
        "the save is listed or asks to replace",
        Duration::from_secs(15),
        || listed() || model.get_confirm_overwrite_open(),
    ) {
        return false;
    }
    if model.get_confirm_overwrite_open() {
        model.invoke_confirm_overwrite(true);
    }
    ctx.wait_for("the saved plan is listed", Duration::from_secs(15), listed)
}

/// Two quick clicks on the card of the saved plan called `name`; `false` when there is no card.
fn double_click_card(window: &RoughPlannerWindow, name: &str) -> bool {
    // The card holds a text of the same name: the card is the taller of the two.
    let card = WindowView::of("RoughPlannerWindow", window)
        .by_label(name)
        .into_iter()
        .max_by(|a, b| a.size().height.total_cmp(&b.size().height));
    let Some(card) = card else {
        return false;
    };
    let origin = card.absolute_position();
    let at = LogicalPosition::new(origin.x + 30.0, origin.y + 20.0);
    press(window, at);
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: at,
            button: PointerEventButton::Left,
        });
    pump(50);
    press(window, at);
    release(window, at);
    true
}

/// The menu of a saved plan stays open while another plan is saved above it: its Export still
/// writes the plan it was opened for. A double-click on that plan's card opens it.
pub fn the_menu_of_a_saved_plan_keeps_its_plan_when_the_list_changes(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    if !save_as(ctx, &model, "First") {
        return;
    }
    model.set_results_tab(1);
    pump(250);
    let Some(menu) = press_in_planner(ctx, "Menu of First") else {
        return;
    };
    menu.judge(on_screen(&window, "Export"));
    if !save_as(ctx, &model, "Second") {
        return;
    }
    let second_on_top = model
        .get_saved_plans()
        .row_data(0)
        .is_some_and(|row| row.name.as_str() == "Second");
    ctx.expect(
        second_on_top && model.get_saved_plans().row_count() >= 2,
        "saved-menu-list-changed",
        "Second should have come in above First",
    );
    model.set_results_tab(1);
    pump(250);
    let path = ctx.scratch_file(&format!("kept{EXPORT_SUFFIX}"));
    harness_support::queue_picker_path(&path);
    let Some(export) = press_in_planner(ctx, "Export") else {
        return;
    };
    let written = ctx.wait_for(
        "the menu's Export writes the plan file",
        Duration::from_secs(15),
        || fs::read_to_string(&path).is_ok_and(|text| text.contains("name = ")),
    );
    export.drives("RoughPlanModel.export_saved").judge(written);
    if written {
        let text = fs::read_to_string(&path).unwrap_or_default();
        ctx.expect(
            text.lines().any(|line| line.trim() == "name = \"First\""),
            "saved-menu-export-plan",
            "Export wrote another plan than the one the menu was opened for",
        );
    }
    pump(500);
    let open = Credit::callback("RoughPlanModel.open_saved");
    let opened_its_plan = ctx.expect(
        double_click_card(&window, "First"),
        "saved-card",
        "the Saved Plans tab shows no card of First",
    ) && ctx.wait_for(
        "the double-click opens the plan",
        Duration::from_secs(15),
        || !model.get_loaded_banner().is_empty(),
    ) && ctx.expect(
        model.get_loaded_banner().contains("First"),
        "saved-card-opens-its-plan",
        format!("the banner reads {:?}", model.get_loaded_banner()),
    );
    open.judge(opened_its_plan);
    ctx.check_health("planner saved menu under a changing list");
}

/// The delete question of a saved plan stays with that plan while another plan is saved above it.
pub fn an_open_delete_question_stays_with_its_plan_in_the_window(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    if !save_as(ctx, &model, "A") {
        return;
    }
    model.set_results_tab(1);
    pump(250);
    let menu = press_in_planner(ctx, "Menu of A");
    let delete = if menu.is_some() {
        press_in_planner(ctx, "Delete")
    } else {
        None
    };
    let asked = delete.is_some();
    if let Some(menu) = menu {
        menu.judge(asked);
    }
    if let Some(delete) = delete {
        delete.judge(on_screen(&window, "Delete \"A\"? This cannot be undone."));
    }
    if !ctx.expect(asked, "saved-menu-delete", "the card of A offers no Delete") {
        return;
    }
    if !save_as(ctx, &model, "B") {
        return;
    }
    model.set_results_tab(1);
    pump(250);
    ctx.expect(
        on_screen(&window, "Delete \"A\"? This cannot be undone."),
        "saved-question-plan",
        "the delete question should still name A",
    );
    let Some(yes) = press_in_planner(ctx, "Yes, Delete") else {
        return;
    };
    let kept_b = ctx.wait_for("one plan is left", Duration::from_secs(15), || {
        model.get_saved_plans().row_count() == 1
    }) && ctx.expect(
        model
            .get_saved_plans()
            .row_data(0)
            .is_some_and(|row| row.name.as_str() == "B"),
        "saved-question-deleted-plan",
        "the plan that is left should be B",
    );
    yes.judge(kept_b);
    ctx.check_health("planner delete question under a changing list");
}
