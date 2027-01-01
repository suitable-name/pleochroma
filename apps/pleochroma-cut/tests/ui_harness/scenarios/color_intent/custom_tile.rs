//! The Custom tile is lit by the design and by the open editor: after Apply Color it is the
//! design's own, after Undo and after Cancel it is not, and Cancel changes nothing. The
//! "Choose Color..." button of a design on a custom color keeps its name while another color
//! editor matches.

use super::{
    Ctx, EditorModel, MainWindow, Scenario, press_any, press_role, reveal_in_sidebar, stone_tab,
};
use crate::support::{HarnessApp, app::pump, app::wait_until};
use pleochroma_cut::{BodyColorEditorModel, Zoning, harness_support};
use pleochroma_editor::material::BODY_COLOR_CUSTOM_LABEL;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

const DEFAULT: &str = "Material Default";

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "apply_in_the_color_editor_lights_custom",
            seed: super::existing_install,
            run: apply_in_the_color_editor_lights_custom,
        },
        Scenario {
            name: "another_editors_match_does_not_rename_the_stone_tabs_button",
            seed: super::existing_install,
            run: another_editors_match_does_not_rename_the_stone_tabs_button,
        },
    ]
}

/// Whether the tile called `label` says it is checked.
fn checked(app: &HarnessApp, label: &str) -> Option<bool> {
    reveal_in_sidebar(app, label);
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::RadioButton))
        .and_then(|e| e.accessible_checked())
}

/// Presses the Custom tile and waits for the editor's first solve.
fn open_custom(ctx: &Ctx<'_>, ui: &MainWindow) -> bool {
    let opened = reveal_in_sidebar(ctx.app, BODY_COLOR_CUSTOM_LABEL)
        && press_any(ctx.app, BODY_COLOR_CUSTOM_LABEL);
    let picker = ui.global::<BodyColorEditorModel>();
    opened
        && wait_until(Duration::from_secs(120), || {
            picker.get_has_solution() && !picker.get_busy()
        })
}

/// Puts a sapphire design on a custom color through the Custom tile, a darker tone and
/// Apply Color; `false` when a step failed (the failure is already reported).
fn apply_a_custom_color(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let answer = editor.invoke_apply_named_material("Sapphire".into(), 0.0);
    let solved = wait_until(Duration::from_secs(30), || !editor.get_solve_running());
    pump(300);
    let opened = answer == 0 && solved && open_custom(ctx, ui);
    if !ctx.expect(
        opened,
        "editor-opens",
        "the Custom tile did not open the color editor on a sapphire",
    ) {
        return false;
    }
    let picker = ui.global::<BodyColorEditorModel>();
    let (tone, chroma, hue) = (picker.get_tone() * 0.5, picker.get_chroma(), picker.get_hue());
    picker.set_tone(tone);
    picker.invoke_lch_edited(tone, chroma, hue);
    let matched = wait_until(Duration::from_secs(120), || {
        picker.get_has_solution() && !picker.get_busy()
    });
    let applied = matched
        && reveal_in_sidebar(ctx.app, "Apply Color")
        && press_role(ctx.app, "Apply Color", AccessibleRole::Button);
    let last = i32::try_from(editor.get_body_color_options().row_count()).unwrap_or(1) - 1;
    let on_custom = wait_until(Duration::from_secs(30), || {
        editor.get_body_color_index() == last
    });
    ctx.expect(
        applied && on_custom && checked(ctx.app, BODY_COLOR_CUSTOM_LABEL) == Some(true),
        "custom-after-apply",
        format!("applied {applied}, on custom {on_custom}"),
    )
}

fn apply_in_the_color_editor_lights_custom(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    // A failed expectation inside is reported; the steps below then report their own.
    apply_a_custom_color(ctx, &ui);
    let editor = ui.global::<EditorModel>();

    editor.invoke_undo();
    let undone = wait_until(Duration::from_secs(30), || {
        editor.get_body_color_index() == 0 && !editor.get_solve_running()
    });
    ctx.expect(
        undone && checked(ctx.app, DEFAULT) == Some(true),
        "default-after-undo",
        format!("row {} after Undo", editor.get_body_color_index()),
    );

    let before = harness_support::editor_design_dump();
    let opened = open_custom(ctx, &ui);
    let cancelled = opened
        && reveal_in_sidebar(ctx.app, "Cancel")
        && press_role(ctx.app, "Cancel", AccessibleRole::Button);
    ctx.expect(
        cancelled && checked(ctx.app, DEFAULT) == Some(true),
        "default-after-cancel",
        format!("opened {opened}, cancelled {cancelled}"),
    );
    ctx.expect(
        harness_support::editor_design_dump() == before,
        "cancel-changes-nothing",
        "Cancel changed the design",
    );
    ctx.check_health("the custom tile after Apply, Undo and Cancel");
}

/// The button of the Stone tab is shown only while the tab's own editor is closed, so a
/// running match is never its own.
fn another_editors_match_does_not_rename_the_stone_tabs_button(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    if !apply_a_custom_color(ctx, &ui) {
        return;
    }
    let cancelled = open_custom(ctx, &ui)
        && reveal_in_sidebar(ctx.app, "Cancel")
        && press_role(ctx.app, "Cancel", AccessibleRole::Button);
    let zoning = ui.global::<Zoning>();
    let zoning_idle = wait_until(Duration::from_secs(60), || !zoning.get_typical_pattern_busy());
    if !ctx.expect(
        cancelled && zoning_idle,
        "editor-cancelled",
        format!("cancelled {cancelled}, zoning card idle {zoning_idle}"),
    ) {
        return;
    }
    let picker = ui.global::<BodyColorEditorModel>();
    let was_busy = picker.get_busy();
    picker.set_busy(true);
    pump(200);
    let named = reveal_in_sidebar(ctx.app, "Choose Color...");
    let renamed = ctx.app.main_view().has("Matching...");
    picker.set_busy(was_busy);
    ctx.expect(
        named && !renamed,
        "button-keeps-its-name",
        format!("Choose Color... shown {named}, Matching... shown {renamed}"),
    );
    ctx.check_health("the Stone tab's button while another editor matches");
}
