//! The typed index of the Stone tab is settled before a pick: it is a step of its own, and a text
//! that cannot be read stops the pick.

use super::{
    Scenario, advanced_mode, field_reads, focus_field, reveal_in_sidebar, stone_tab, text_field,
    type_into,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{EditorModel, MainWindow, harness_support};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

const RI_FIELD: &str = "Refractive Index Override";

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_typed_index_and_a_color_are_two_steps",
            seed: super::existing_install,
            run: a_typed_index_and_a_color_are_two_steps,
        },
        Scenario {
            name: "a_refused_index_leaves_the_material_as_it_was",
            seed: super::existing_install,
            run: a_refused_index_leaves_the_material_as_it_was,
        },
    ]
}

/// A sapphire with the RI override row open; `None` when the setup failed (already reported).
fn sapphire_with_ri_row(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = stone_tab(ctx)?;
    advanced_mode(&ui);
    let editor = ui.global::<EditorModel>();
    let answer = editor.invoke_apply_named_material("Sapphire".into(), 0.0);
    let solved = wait_until(Duration::from_secs(30), || !editor.get_solve_running());
    pump(300);
    let chip = format!("Effective Refractive Index {}", editor.get_effective_ri_text());
    let opened = reveal_in_sidebar(ctx.app, &chip) && press_button(ctx.app, &chip);
    ctx.expect(
        answer == 0 && solved && opened && reveal_in_sidebar(ctx.app, RI_FIELD),
        "ri-row",
        format!("material answer {answer}, the chip {chip:?} pressed {opened}"),
    )
    .then_some(ui)
}

fn press_button(app: &HarnessApp, label: &str) -> bool {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .is_some_and(|button| {
            button.invoke_accessible_default_action();
            pump(300);
            true
        })
}

/// The design's typed index, material name and whether it has a color variant.
fn design_row() -> Option<(Option<f64>, Option<String>, bool)> {
    harness_support::editor_design().map(|design| {
        let material = design.material;
        (
            material.refractive_index_override,
            material.name,
            material.color_variant_override.is_some(),
        )
    })
}

fn a_typed_index_and_a_color_are_two_steps(ctx: &mut Ctx<'_>) {
    let Some(ui) = sapphire_with_ri_row(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let Some(color) = editor
        .get_body_color_options()
        .row_data(1)
        .map(|label| label.to_string())
    else {
        ctx.expect(false, "color-tiles", "the sapphire lists no color tile");
        return;
    };
    let typed = focus_field(ctx.app, RI_FIELD) && type_into(ctx, text_field(RI_FIELD), "1.9");
    let pressed = reveal_in_sidebar(ctx.app, &color)
        && super::super::color_intent::press_any(ctx.app, &color);
    pump(400);
    ctx.expect(
        typed && pressed && design_row() == Some((Some(1.9), Some("Sapphire".to_owned()), true)),
        "index-then-color",
        format!("typed {typed}, pressed {pressed}, the design has {:?}", design_row()),
    );
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        design_row() == Some((Some(1.9), Some("Sapphire".to_owned()), false)),
        "undo-takes-the-color",
        format!("after one Undo the design has {:?}", design_row()),
    );
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        design_row() == Some((None, Some("Sapphire".to_owned()), false)),
        "undo-takes-the-index",
        format!("after two Undos the design has {:?}", design_row()),
    );
    ctx.check_health("a typed index and a color");
}

fn a_refused_index_leaves_the_material_as_it_was(ctx: &mut Ctx<'_>) {
    let Some(ui) = sapphire_with_ri_row(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let Some(ruby) = editor
        .get_material_combo_options()
        .iter()
        .position(|option| option.as_str() == "Ruby")
        .and_then(|row| i32::try_from(row).ok())
    else {
        ctx.expect(false, "ruby", "the Material list has no Ruby");
        return;
    };
    let before = design_row();
    let typed = focus_field(ctx.app, RI_FIELD) && type_into(ctx, text_field(RI_FIELD), "abc");
    let mark = harness_support::message_mark();
    editor.invoke_material_picked(ruby);
    pump(400);
    ctx.expect_message(mark, "error", "Refractive index 'abc' is not a number.");
    let listed = ctx
        .app
        .main_view()
        .by_label("Material")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Combobox))
        .and_then(|combo| combo.accessible_value())
        .map(|value| value.to_string());
    ctx.expect(
        typed && design_row() == before && listed.as_deref() == Some("Sapphire"),
        "pick-stopped",
        format!("typed {typed}, the list reads {listed:?}, the design {:?}", design_row()),
    );

    let focused = focus_field(ctx.app, RI_FIELD);
    driving::stroke(ui.window(), Key::Escape);
    let shown = field_reads(ctx.app, RI_FIELD).map(|(text, _)| text);
    editor.invoke_material_picked(ruby);
    pump(400);
    ctx.expect(
        focused
            && shown.as_deref() == Some("")
            && design_row().and_then(|row| row.1).as_deref() == Some("Ruby"),
        "pick-after-escape",
        format!("the field read {shown:?}, the design {:?}", design_row()),
    );
    ctx.check_health("a refused index and a pick");
}
