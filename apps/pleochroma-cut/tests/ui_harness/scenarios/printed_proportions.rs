//! Scenarios: the printed proportions of the Design sheet, a file and the history.

use super::{
    Scenario,
    design_helpers::{advanced_mode, raise_inspector, text_field, type_into},
    editor::{Card, expect_template_replacement, show_edit_tab, template_design},
    existing_install,
    files::save_as,
};
use crate::support::{Ctx, ElementHandle, app::pump, driving};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, harness_routes::control::Control, harness_support,
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::ComponentHandle;
use std::{path::Path, time::Duration};
use uiprobe::AccessibleRole;

const APPLIED: [&str; 5] = ["1.3", "1.05", "0.15", "0.43", "0.6"];
const RETYPED: [&str; 5] = ["1.3", "1.31", "0.15", "0.43", "0.6"];
const LENGTH_FIELD: &str = "Printed Length over Width";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_printed_chips_show_what_the_design_has",
        seed: existing_install,
        run: the_printed_chips_show_what_the_design_has,
    }]
}

/// The five chip texts of the window.
fn texts(ui: &MainWindow) -> [String; 5] {
    let model = ui.global::<EditorModel>();
    [
        model.get_printed_vol_w3_text(),
        model.get_printed_lw_text(),
        model.get_printed_cw_text(),
        model.get_printed_pw_text(),
        model.get_printed_hw_text(),
    ]
    .map(|text| text.to_string())
}

/// Commits the five figures one by one, as leaving their fields would.
fn commit_figures(editor: &EditorModel<'_>, figures: [&str; 5]) {
    for (key, text) in ["vol-w3", "lw", "cw", "pw", "hw"].into_iter().zip(figures) {
        editor.invoke_commit_printed_proportion(key.into(), text.into());
    }
}

/// Records a finding named `step` unless the chips show `wanted`.
fn expect_texts(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: [&str; 5], step: &'static str) {
    let shown = texts(ui);
    ctx.expect(
        shown == wanted,
        step,
        format!("the chips show {shown:?}, wanted {wanted:?}"),
    );
}

/// Replaces the design with another template and opens `path` again.
fn reopen(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path) {
    let editor = ui.global::<EditorModel>();
    if !expect_template_replacement(ctx, Card::Last, "template-design") {
        return;
    }
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    ctx.wait_for(
        "Open restores the printed proportions",
        Duration::from_secs(15),
        || texts(ui)[0] == "1.3",
    );
    pump(300);
}

/// The Design sheet on screen.
fn shown_sheet(ctx: &Ctx<'_>) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .by_label("Design Sheet")
        .into_iter()
        .find(|e| e.size().height > 0.0)
}

/// Opens the sheet, types `text` into the L/W field and closes the sheet, which applies it.
fn type_length(ctx: &mut Ctx<'_>, text: &str) {
    let credit = match driving::press(ctx.app, Control::named("Edit Design Settings")) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "design-sheet-opens", why);
            return;
        }
    };
    pump(300);
    let sheet = shown_sheet(ctx);
    credit.judge(sheet.is_some());
    let area = sheet.and_then(|sheet| {
        sheet
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
    });
    if let Some(area) = &area {
        area.scroll(0.0, -4000.0);
        pump(300);
    }
    let shown = ctx
        .app
        .main_view()
        .by_label(LENGTH_FIELD)
        .into_iter()
        .any(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    ctx.expect(shown, "length-field", "the L/W field was not found");
    type_into(ctx, text_field(LENGTH_FIELD), text);
    // The close button is at the head of the sheet.
    if let Some(area) = &area {
        area.scroll(0.0, 4000.0);
        pump(300);
    }
    match driving::press(ctx.app, Control::named("Close Design Settings")) {
        Ok(credit) => {
            pump(300);
            credit.judge(shown_sheet(ctx).is_none());
        }
        Err(why) => {
            ctx.expect(false, "design-sheet-closes", why);
        }
    }
}

/// Waits for both the published history and the chips to describe the same step.
fn history_shows(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    expected: (i32, i32, [&str; 5]),
    step: &str,
) -> bool {
    let history = ui.global::<HistoryModel>();
    let shown = || {
        (
            history.get_current_position(),
            history.get_step_count(),
            texts(ui),
        )
    };
    let (position, count, chips) = expected;
    let app = &*ctx.app;
    let result = crate::support::reach(step, Duration::from_secs(10), || {
        let (current, total, figures) = shown();
        app.main_view().has("History Steps")
            && current == position
            && total == count
            && figures == chips
    });
    ctx.expect(
        result.is_ok(),
        step,
        format!(
            "history position, steps and chips read {:?}. Expected {expected:?}",
            shown()
        ),
    )
}

fn press_history_step(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    control: Control<'_>,
    expected: (i32, i32, [&str; 5]),
    step: &str,
) -> bool {
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, step, why),
    };
    let arrived = history_shows(ctx, ui, expected, step);
    credit.judge(arrived);
    arrived
}

fn check_printed_history(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    raise_inspector(ctx.app);
    let tab = Control::named("History").role(AccessibleRole::Tab);
    if !press_history_step(ctx, ui, tab, (0, 0, RETYPED), "history-opens-at-the-file") {
        return;
    }
    let undo = Control::named("Undo").inside_component("UndoRedoGroup");
    let redo = Control::named("Redo").inside_component("UndoRedoGroup");
    // Only the L/W figure differs from the reopened file, so these commits add one step.
    commit_figures(&ui.global::<EditorModel>(), APPLIED);
    if !history_shows(ctx, ui, (1, 1, APPLIED), "committed-one-step")
        || !press_history_step(ctx, ui, undo, (0, 1, RETYPED), "undone")
        || !press_history_step(ctx, ui, redo, (1, 1, APPLIED), "redone")
        || !press_history_step(ctx, ui, undo, (0, 1, RETYPED), "undo-before-typing")
    {
        return;
    }
    type_length(ctx, "1.05");
    if !history_shows(ctx, ui, (1, 1, APPLIED), "typed-one-step")
        || !press_history_step(ctx, ui, undo, (0, 1, RETYPED), "typed-undone")
        || !press_history_step(ctx, ui, redo, (1, 1, APPLIED), "typed-redone")
    {
        return;
    }
    let start = Control::starting("Start,")
        .role(AccessibleRole::ListItem)
        .inside_component("HistorySteps");
    press_history_step(ctx, ui, start, (0, 1, RETYPED), "jumped-to-the-file");
}

fn the_printed_chips_show_what_the_design_has(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    advanced_mode(&ui);
    let editor = ui.global::<EditorModel>();
    commit_figures(&editor, APPLIED);
    pump(300);
    let Some(first) = save_as(ctx, &format!("printed.{DESIGN_EXTENSION}")) else {
        return;
    };
    reopen(ctx, &ui, &first);
    expect_texts(ctx, &ui, APPLIED, "reopened");

    type_length(ctx, "1.31");
    expect_texts(ctx, &ui, RETYPED, "typed");
    let Some(second) = save_as(ctx, &format!("printed-2.{DESIGN_EXTENSION}")) else {
        return;
    };
    reopen(ctx, &ui, &second);
    expect_texts(ctx, &ui, RETYPED, "typed-reopened");

    check_printed_history(ctx, &ui);

    if !expect_template_replacement(ctx, Card::First, "new-design") {
        return;
    }
    ctx.wait_for("the new design is open", Duration::from_secs(15), || {
        texts(&ui)[0].is_empty()
    });
    expect_texts(ctx, &ui, [""; 5], "new-design-texts");
    ctx.check_health("printed proportions");
}
