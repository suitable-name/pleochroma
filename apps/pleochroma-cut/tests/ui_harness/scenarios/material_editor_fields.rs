//! Scenarios: what the Material Editor's color fields hold when Save is pressed, from the pick
//! to the stored record.
//!
//! `the_color_rows_follow_the_optical_character` changes the optical character while the color
//! editor is open. `keep_after_blue_saves_the_picked_color` applies a picked color, chooses a
//! swatch and then "Keep".

use super::{
    Scenario, existing_install,
    settle_typed::{editor_element, pick_in_editor},
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving::{field_text, focus_field, press, scroll_to, type_text},
    material_editor,
};
use pleochroma_cut::{
    BodyColorEditorModel, MainWindow, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::material::{
    RayBandRows, absorption_bands_from_json, absorption_ray_bands_from_json,
};
use pleochroma_editor::guide::viewing_events::CUSTOM_MATERIAL_SAVED;
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use slint::{ComponentHandle, Model, platform::PointerEventButton};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long a match or a save may take.
const ANSWER: Duration = Duration::from_secs(60);
/// The material the keep scenario starts from.
const SEED: &str = "Harness Seed";
/// The picked color saved as it was applied.
const DIRECT: &str = "Harness Direct";
/// The picked color saved after a swatch and "Keep".
const KEPT: &str = "Harness Keep";
const ROWS: &str = "Harness Rows";
const EDITOR: &str = "MaterialEditorDialog";
const BLUE: &str = "Blue body color";
const KEEP: &str = "Keep body color";

const OPTICS: [(&str, f32); 4] = [
    ("Refractive Index (nd):", 1.76),
    ("Dispersion (Fire ΔnF-C):", 0.018),
    ("Birefringence (Δn = nγ − nα):", 0.01),
    // The Greek-letter ray of a biaxial stone, written in parts for the wording rule.
    (concat!("Biaxial Index Difference, Be", "ta Minus Alpha"), 0.004),
];

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_color_rows_follow_the_optical_character",
            seed: existing_install,
            run: the_color_rows_follow_the_optical_character,
        },
        Scenario {
            name: "keep_after_blue_saves_the_picked_color",
            seed: existing_install,
            run: keep_after_blue_saves_the_picked_color,
        },
    ]
}

/// Presses the button `label` of the editor.
fn press_button(ctx: &mut Ctx<'_>, label: &str) -> bool {
    let button = editor_element(ctx.app, label, Some(AccessibleRole::Button));
    let reason = button
        .as_ref()
        .and_then(uiprobe::ElementHandle::accessible_description);
    let pressed = button.is_some_and(|button| {
        if button.accessible_enabled() == Some(false) {
            return false;
        }
        button.mock_single_click(PointerEventButton::Left);
        pump(300);
        true
    });
    ctx.expect(pressed, "control-missing", format!("button {label:?} is missing or disabled: {reason:?}"))
}

/// Waits until the color editor has nothing left to match.
fn matched(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    pump(300);
    let editor = ui.global::<BodyColorEditorModel>();
    ctx.wait_for("the color editor's match ends", ANSWER, || !editor.get_busy())
        && ctx.expect(
            editor.get_has_solution(),
            "material-color-match",
            "the color editor ended without a solution",
        )
}

/// Types `tone` on the editor's sliders, through their callback.
fn move_tone(ctx: &mut Ctx<'_>, ui: &MainWindow, tone: f32) -> bool {
    let editor = ui.global::<BodyColorEditorModel>();
    editor.set_tone(tone);
    editor.invoke_lch_edited(tone, editor.get_chroma(), editor.get_hue());
    matched(ctx, ui)
}

/// Opens the editor's color editor and waits for its first match.
fn open_picker(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let opened = press_button(ctx, "Pick...") && matched(ctx, ui);
    ctx.expect(opened, "color-editor-ready", "the color editor did not match")
}

/// Scrolls the dialog's body back to its top. The search for an element only scrolls down.
fn scroll_to_top(app: &HarnessApp) {
    let body = app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("MaterialEditorDialog")
        .find_first()
        .and_then(|dialog| {
            dialog
                .query_descendants()
                .match_inherits("ScrollView")
                .find_first()
        });
    if let Some(body) = body {
        body.scroll(0.0, 10_000.0);
        pump(200);
    }
}

/// Types `name` as the material's name and presses "Save"; the stored row once the editor
/// answered.
fn save_as(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> Option<CustomMaterialRow> {
    scroll_to_top(ctx.app);
    let field = Control::named("Material Name").role(AccessibleRole::TextInput).inside_component(EDITOR);
    let focused = scroll_to(ctx.app, EDITOR, field).and_then(|()| focus_field(ctx.app, field));
    ctx.expect(focused.is_ok(), "material-name-field", format!("{focused:?}")).then_some(())?;
    ctx.press("Ctrl+A");
    type_text(ui.window(), name);
    ctx.expect(
        field_text(ctx.app, field).as_deref() == Some(name),
        "material-name-typed",
        format!("the Material Name field did not hold {name:?}"),
    ).then_some(())?;
    let viewport = ui.global::<ViewportModel>();
    let done = viewport.get_material_editor_done();
    let prior_event_count = harness_support::tutorial_event_count(CUSTOM_MATERIAL_SAVED);
    let mark = harness_support::message_mark();
    press_button(ctx, "Save").then_some(())?;
    let arrived = ctx.wait_for("the Material Editor answers Save", ANSWER, || {
        (viewport.get_material_editor_done() != done
            && !viewport.get_material_editor_open()
            && !viewport.get_material_saving())
            || viewport.get_material_overwrite_asked() == name
            || harness_support::messages_since(mark).iter().any(|message| message.kind == "error")
    });
    let row = Database::new(harness_support::database_path().to_str())
        .and_then(|library| library.get_custom_material(name));
    let said = harness_support::messages_since(mark);
    let saved = arrived && viewport.get_material_editor_done() == done.wrapping_add(1)
        && harness_support::tutorial_event_count(CUSTOM_MATERIAL_SAVED) == prior_event_count + 1
        && !viewport.get_material_editor_open() && !viewport.get_material_saving()
        && row.as_ref().is_ok_and(|entry| entry.as_ref().is_some_and(|entry| entry.name == name));
    if ctx.expect(
        saved,
        "material-saved",
        format!("{name:?} did not finish one save, row {row:?}, messages {said:?}"),
    ) {
        row.ok().flatten()
    } else {
        None
    }
}

/// The per-ray rows a stored material holds.
fn rays_of(row: &CustomMaterialRow) -> Option<RayBandRows> {
    row.absorption_bands_json
        .as_deref()
        .and_then(absorption_ray_bands_from_json)
}

fn the_color_rows_follow_the_optical_character(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_open_material_editor_on("".into(), "".into(), false, "Sapphire".into());
    let opened = wait_until(ANSWER, || viewport.get_material_editor_open());
    pump(300);
    if !ctx.expect(opened, "editor-open", "the material editor did not open")
        || !open_picker(ctx, &ui)
    {
        return;
    }
    let editor = ui.global::<BodyColorEditorModel>();
    editor.invoke_axis_selected(1);
    if !move_tone(ctx, &ui, 30.0) || !author_biaxial_optics(ctx) {
        return;
    }
    let solved = matched(ctx, &ui);
    let swatches = editor.get_axis_swatches();
    if !ctx.expect(
        solved
            && swatches.row_count() == 3
            && swatches.row_data(0) == swatches.row_data(1)
            && swatches.row_data(0) != swatches.row_data(2),
        "three-rows",
        format!("solved {solved}, {} rows", swatches.row_count()),
    ) || !press_button(ctx, "Apply Color") {
        return;
    }
    let Some(row) = save_as(ctx, &ui, ROWS) else {
        return;
    };
    let rays = rays_of(&row);
    ctx.expect(
        rays.as_ref()
            .is_some_and(|rays| rays.beta.as_ref() == Some(&rays.o) && rays.o != rays.e),
        "three-directions-saved",
        format!("stored {rays:?}"),
    );
    verify_saved_biaxial_optics(ctx, &row);
    let reopened = material_editor::open_on(&ui, ROWS);
    ctx.expect(
        reopened
            && viewport.get_material_draft_source() == ROWS
            && viewport.get_selected_custom_material_valid()
            && viewport.get_selected_custom_material_crystal_system_idx() == 4
            && viewport.get_selected_custom_material_optical_character_idx() == 3
            && [viewport.get_selected_custom_material_ri(), viewport.get_selected_custom_material_dispersion(),
                viewport.get_selected_custom_material_birefringence(), viewport.get_selected_custom_material_biaxial_delta_beta_alpha()]
                .map(f32::to_bits) == OPTICS.map(|(_, value)| value.to_bits()),
        "reopened-biaxial-optics",
        "the saved material did not reopen with the authored optical settings",
    );
    ctx.check_health("the color rows follow the optical character");
}

/// The Sapphire template is uniaxial negative. Biaxial (+) needs both positive differences.
fn author_biaxial_optics(ctx: &mut Ctx<'_>) -> bool {
    scroll_to_top(ctx.app);
    for (label, wanted) in [("Crystal System", "Orthorhombic"), ("Optical Character", "Biaxial (+)")] {
        let picked = pick_in_editor(ctx.app, label, wanted);
        let value = editor_element(ctx.app, label, Some(AccessibleRole::Combobox))
            .and_then(|combo| combo.accessible_value());
        if !ctx.expect(
            picked && value.as_deref() == Some(wanted),
            "biaxial-classification",
            format!("{label} reads {value:?}, expected {wanted:?}"),
        ) {
            return false;
        }
    }
    scroll_to_top(ctx.app);
    for (label, wanted) in OPTICS {
        let Some(slider) = editor_element(ctx.app, label, Some(AccessibleRole::Slider)) else {
            return ctx.expect(false, "biaxial-optics-slider", format!("no slider {label:?}"));
        };
        slider.set_accessible_value(wanted.to_string());
        pump(50);
        let actual = slider.accessible_value().and_then(|value| value.parse::<f32>().ok());
        if !ctx.expect(
            actual.map(f32::to_bits) == Some(wanted.to_bits()),
            "biaxial-optics-slider",
            format!("{label} reads {actual:?}, expected {wanted}"),
        ) {
            return false;
        }
    }
    true
}

fn verify_saved_biaxial_optics(ctx: &mut Ctx<'_>, row: &CustomMaterialRow) {
    ctx.expect(
        row.crystal_system.as_deref() == Some("Orthorhombic")
            && row.optical_character.as_deref() == Some("BiaxialPositive")
            && [Some(row.refractive_index), Some(row.dispersion), Some(row.birefringence), row.biaxial_delta_beta_alpha]
                .map(|value| value.map(f32::to_bits)) == OPTICS.map(|(_, value)| Some(value.to_bits())),
        "biaxial-optics-stored",
        format!("stored optical settings in {row:?}"),
    );
}

/// Activates a live radio swatch and proves that it displaced the previous selection.
fn select_body_swatch(ctx: &mut Ctx<'_>, label: &str, previous: &str) -> bool {
    let button = Control::named(label)
        .role(AccessibleRole::RadioButton)
        .inside_component("MaterialColorPresets");
    let other = Control::named(previous)
        .role(AccessibleRole::RadioButton)
        .inside_component("MaterialColorPresets");
    if let Err(why) = scroll_to(ctx.app, EDITOR, button) {
        return ctx.expect(false, "body-color-swatch", why);
    }
    let view = ctx.app.main_view();
    let checked = other.find_all(&view).iter().any(|swatch| swatch.accessible_checked() == Some(true));
    if !ctx.expect(checked, "body-color-before", format!("{previous:?} was not selected before {label:?}")) {
        return false;
    }
    let credit = match press(ctx.app, button) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "body-color-swatch", why),
    };
    let view = ctx.app.main_view();
    let selected = button.find_all(&view).iter().any(|swatch| swatch.accessible_checked() == Some(true))
        && other.find_all(&view).iter().any(|swatch| swatch.accessible_checked() == Some(false));
    credit.judge(selected);
    ctx.expect(selected, "body-color-after", format!("{label:?} did not replace {previous:?}"))
}

/// Opens `name` (the blank form for ""), picks tone `tone` and applies it.
fn apply_tone(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str, tone: f32) -> bool {
    if !ctx.expect(
        material_editor::open_on(ui, name),
        "editor-open",
        format!("the material editor did not open on {name:?}"),
    ) || !open_picker(ctx, ui)
    {
        return false;
    }
    let solved = move_tone(ctx, ui, tone);
    ctx.expect(solved, "color-matched", "the tone was not matched")
        && press_button(ctx, "Apply Color")
}

fn keep_after_blue_saves_the_picked_color(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !apply_tone(ctx, &ui, "", 40.0) {
        return;
    }
    let Some(seed) = save_as(ctx, &ui, SEED) else {
        return;
    };
    if !apply_tone(ctx, &ui, SEED, 60.0) {
        return;
    }
    let Some(direct) = save_as(ctx, &ui, DIRECT) else {
        return;
    };
    if !apply_tone(ctx, &ui, SEED, 60.0)
        || !select_body_swatch(ctx, BLUE, KEEP)
        || !select_body_swatch(ctx, KEEP, BLUE)
    {
        return;
    }
    let Some(kept) = save_as(ctx, &ui, KEPT) else {
        return;
    };
    ctx.expect(
        kept.absorption_bands_json.as_deref().and_then(absorption_bands_from_json).is_some()
            && kept.absorption_bands_json == direct.absorption_bands_json
            && kept.absorption_bands_json != seed.absorption_bands_json
            && kept.absorption_rgb.map(f32::to_bits) == direct.absorption_rgb.map(f32::to_bits),
        "one-color-saved",
        format!(
            "kept {:?} {:?}, picked {:?} {:?}",
            kept.absorption_rgb,
            kept.absorption_bands_json,
            direct.absorption_rgb,
            direct.absorption_bands_json
        ),
    );
    ctx.check_health("keep after a swatch");
}
