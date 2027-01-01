//! Scenario: the color editor's hosts. The Stone tab's editor waits while the material editor
//! picks a color and comes back with its own.

use super::{
    super::{
        Scenario,
        editor::{Card, expect_template_replacement},
        existing_install,
    },
    matched, move_tone, open_color_editor, open_editor_with_name_row, press_role,
    reveal_in_sidebar,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    BodyColorEditorModel, ColorEditorHost, EditorModel, ViewportModel, harness_support,
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// What Apply says for rows matched on another material.
const MATERIAL_CHANGED: &str =
    "The material changed since this color was matched. Open the color editor again.";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_stone_tab_keeps_its_color_while_the_material_editor_picks_one",
        seed: existing_install,
        run: the_stone_tab_keeps_its_color_while_the_material_editor_picks_one,
    }]
}

/// The Stone tab's editor waits while the material editor picks a color and comes back with its
/// own; a refused press keeps it open; another design takes it away.
fn the_stone_tab_keeps_its_color_while_the_material_editor_picks_one(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_color_editor(ctx) else {
        return;
    };
    let colour = ui.global::<BodyColorEditorModel>();
    let editor = ui.global::<EditorModel>();
    move_tone(&colour, 30.0);
    matched(&colour);

    colour.invoke_open_requested(ColorEditorHost::MaterialDialog);
    move_tone(&colour, 70.0);
    matched(&colour);
    colour.invoke_close_requested(ColorEditorHost::MaterialDialog);
    ui.global::<ViewportModel>().invoke_material_editor_closed();
    let solved = matched(&colour);
    ctx.expect(
        solved
            && colour.get_open_host() == ColorEditorHost::StoneTab
            && (colour.get_tone() - 30.0).abs() < 0.5
            && colour.get_target() == 0,
        "stone-tab-color-comes-back",
        format!(
            "solved {solved}, host {:?}, tone {}, target {}",
            colour.get_open_host(),
            colour.get_tone(),
            colour.get_target()
        ),
    );

    let before = harness_support::editor_design_dump();
    let pressed = reveal_in_sidebar(ctx.app, "Apply Color")
        && press_role(ctx.app, "Apply Color", AccessibleRole::Button);
    pump(500);
    let applied = harness_support::editor_design_dump();
    editor.invoke_undo();
    pump(500);
    ctx.expect(
        pressed && applied != before && harness_support::editor_design_dump() == before,
        "apply-color-is-one-undo-step",
        format!("pressed {pressed}, design changed {}", applied != before),
    );

    if !open_editor_with_name_row(ctx, &ui) {
        return;
    }
    let answer = editor.invoke_apply_named_material("Ruby".into(), 0.0);
    if !ctx.wait_for("the Ruby solve ends", Duration::from_secs(30), || {
        !editor.get_solve_running()
    }) {
        return;
    }
    pump(300);
    let mark = harness_support::message_mark();
    colour.invoke_apply_requested(ColorEditorHost::StoneTab);
    pump(500);
    let refusal = harness_support::message_after(mark, "error", MATERIAL_CHANGED);
    let exact = refusal
        .as_ref()
        .is_some_and(|message| message.window == "MainWindow" && message.text == MATERIAL_CHANGED);
    let claimed = exact && ctx.expect_message(mark, "error", MATERIAL_CHANGED);
    ctx.expect(
        answer == 0 && claimed && colour.get_open_host() == ColorEditorHost::StoneTab,
        "foreign-press-keeps-the-editor",
        format!(
            "material answer {answer}, host {:?}, refusal {refusal:?}",
            colour.get_open_host()
        ),
    );

    if !expect_template_replacement(ctx, Card::Last, "another-design-closes-the-editor") {
        return;
    }
    pump(500);
    ctx.expect(
        colour.get_open_host() == ColorEditorHost::None,
        "another-design-closes-the-editor",
        format!(
            "the color editor is still hosted by {:?}",
            colour.get_open_host()
        ),
    );
    ctx.check_health("the stone tab keeps its color");
}
