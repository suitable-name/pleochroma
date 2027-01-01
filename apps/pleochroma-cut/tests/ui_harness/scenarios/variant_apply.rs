//! Scenario: "Use This Color" of the Material Reference window changes the design only when it
//! can.
//!
//! It is refused once while the color is being resolved (a color that is not listed) and once by
//! the design's own edit (`harness_support::refuse_next_material_apply`); neither may change the
//! design, the history, the render or the library view. The same click then goes through as one
//! undoable edit.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx, WindowView,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    EditorModel, MainWindow, MaterialReferenceModel, MaterialReferenceWindow, ViewportModel,
    harness_support,
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::variants::{VariantTensorRows, built_in_variants},
};
use pleochroma_cut_core::{Edit, History};
use pleochroma_vault::{db::sqlite::Database, model::zoning::MaterialColorVariantRow};
use slint::{ComponentHandle, Model as _};
use std::time::Duration;

/// A material with built-in color variants.
const MATERIAL: &str = "Sapphire";
/// The key of a color the list does not have.
const UNLISTED: &str = "no.such.color";
/// What the app says about [`UNLISTED`].
const UNLISTED_SAID: &str = "The selected color is no longer listed";

/// The key of the first color after the material's default.
fn variant_key() -> String {
    built_in_variants(MATERIAL)[1].key.clone()
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "material_reference_refused_color_changes_nothing",
            seed: existing_install,
            run: refused_color_changes_nothing,
        },
        Scenario {
            name: "a_saved_color_is_used_while_the_library_is_held",
            seed: existing_install,
            run: saved_color_while_held,
        },
    ]
}

/// The label of the saved color the scenario stores.
const SAVED_LABEL: &str = "Held";

/// Stores a saved color of [`MATERIAL`], as another window would.
fn store_saved_color() -> Result<(), String> {
    let db = Database::new(harness_support::database_path().to_str())
        .map_err(|error| format!("{error:#}"))?;
    let absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(420.0, 40.0, 0.1)],
        vec![AbsorptionBand::new(480.0, 40.0, 0.1)],
    );
    let row = MaterialColorVariantRow {
        key: "user.held".into(),
        material_name: MATERIAL.into(),
        label: SAVED_LABEL.into(),
        version: 1,
        variant_json: serde_json::json!({
            "unit": "per_mm", "reference_path_mm": 7.0,
            "absorption": VariantTensorRows::from_tensor(&absorption),
        })
        .to_string(),
        created_utc: String::new(),
        updated_utc: String::new(),
    };
    db.save_color_variant(&row)
        .map_err(|error| format!("{error:#}"))
}

/// "Use for Design" on a saved color does not wait for a writer of the library.
fn saved_color_while_held(ctx: &mut Ctx<'_>) {
    let stored = store_saved_color();
    if !ctx.expect(stored.is_ok(), "saved-color-stored", format!("{stored:?}")) {
        return;
    }
    let Some((_ui, window)) = open_details(ctx) else {
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    let listed = model
        .get_variant_rows()
        .iter()
        .find(|row| row.label == SAVED_LABEL)
        .map(|row| row.key);
    let Some(key) = listed else {
        ctx.expect(false, "saved-color-listed", "the saved color is not listed");
        return;
    };
    model.invoke_variant_selected(key.clone());
    pump(300);
    let Some(hold) = harness_support::hold_design_library(Duration::from_secs(20)) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    let mark = harness_support::message_mark();
    model.invoke_use_variant(key);
    let applied = wait_until(Duration::from_secs(10), || {
        harness_support::editor_design()
            .is_some_and(|design| design.material.color_variant_override.is_some())
    });
    let busy = harness_support::messages_since(mark)
        .iter()
        .any(|message| message.text.contains("busy"));
    ctx.expect(
        applied && !busy,
        "saved-color-applies-while-held",
        format!("applied {applied}, busy said {busy}"),
    );
    drop(hold);
    let _ = window.hide();
    pump(200);
    ctx.check_health("saved color used while the library is held");
}

/// What a refused color must leave as it was.
#[derive(Debug, PartialEq)]
struct Kept {
    design: Option<String>,
    revision: Option<(u64, u64)>,
    can_undo: bool,
    render: Option<String>,
    selected_material: i32,
}

fn kept(ui: &MainWindow) -> Kept {
    Kept {
        design: harness_support::editor_design_dump(),
        revision: harness_support::design_revision(),
        can_undo: ui.global::<EditorModel>().get_can_undo(),
        render: harness_support::render_material(),
        selected_material: ui.global::<ViewportModel>().get_selected_material_index(),
    }
}

/// A template design with the Material Reference window on [`MATERIAL`]'s details page.
fn open_details(ctx: &mut Ctx<'_>) -> Option<(MainWindow, MaterialReferenceWindow)> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let ready = wait_until(Duration::from_secs(30), || {
        !editor.get_solve_running() && viewport.get_shows_editor_design()
    });
    editor.invoke_open_material_reference(MATERIAL.into());
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::material_reference_window().is_some()
    });
    let window = harness_support::material_reference_window();
    if !ctx.expect(
        ready && opened && window.is_some(),
        "color-window-opens",
        format!("editor ready = {ready}, window opened = {opened}"),
    ) {
        return None;
    }
    let window = window?;
    pump(300);
    let model = window.global::<MaterialReferenceModel>();
    model.invoke_row_opened(model.get_selected());
    // The page is built off the window thread.
    wait_until(Duration::from_secs(10), || model.get_page() == 1);
    pump(400);
    model.invoke_variant_selected(variant_key().into());
    pump(300);
    ctx.expect(
        model.get_page() == 1,
        "color-details-page",
        "the details page of the material did not open",
    )
    .then_some((ui, window))
}

/// Uses color `key` and checks that it is answered once with `said` and changes nothing.
fn expect_refused(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    window: &MaterialReferenceWindow,
    key: &str,
    expected: (&str, &str, &str),
    step: &str,
) {
    let (owner, kind, said) = expected;
    let before = kept(ui);
    let mark = harness_support::message_mark();
    window
        .global::<MaterialReferenceModel>()
        .invoke_use_variant(key.into());
    wait_until(Duration::from_secs(10), || {
        !harness_support::messages_since(mark).is_empty()
    });
    pump(500);
    let messages = harness_support::messages_since(mark);
    let matches = |message: &harness_support::LoggedMessage| {
        message.window == owner && message.kind == kind && message.text == said
    };
    let shown = if owner == "MaterialReferenceWindow" {
        WindowView::of(owner, window).has(&format!("Warning: {said}"))
    } else {
        ui.get_toast_visible() && ui.get_toast_type() == kind && ui.get_toast_message() == said
    };
    ctx.expect(
        shown && matches!(messages.as_slice(), [only] if matches(only)),
        "refused-color-says-it-once",
        format!("{step}: expected one displayed {kind} in {owner} saying {said:?}; logged {messages:?}"),
    );
    let after = kept(ui);
    ctx.expect(
        after == before,
        "refused-color-changes-nothing",
        format!("{step}: before {before:?}, after {after:?}"),
    );
    if matches!(messages.as_slice(), [only] if matches(only)) {
        ctx.expect_message(mark, kind, said);
    }
}

/// The sentence the design answers the refused edit with, asked of the core on a copy of it.
fn design_refusal() -> Option<String> {
    let mut design = harness_support::editor_design()?;
    History::new()
        .apply(
            &mut design,
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(f64::NAN),
            },
        )
        .err()
        .map(|error| error.to_string())
}

/// The control: the listed color goes through as one undoable edit.
fn expect_applied(ctx: &mut Ctx<'_>, ui: &MainWindow, window: &MaterialReferenceWindow) {
    let before = kept(ui);
    window
        .global::<MaterialReferenceModel>()
        .invoke_use_variant(variant_key().into());
    wait_until(Duration::from_secs(10), || {
        harness_support::editor_design()
            .is_some_and(|design| design.material.color_variant_override.is_some())
    });
    pump(500);
    let design = harness_support::editor_design();
    let applied = design.as_ref().is_some_and(|design| {
        design.material.name.as_deref() == Some(MATERIAL)
            && design.material.color_variant_override.is_some()
    });
    let after = kept(ui);
    ctx.expect(
        applied && after.can_undo && after.render != before.render,
        "color-applies",
        format!(
            "design material {:?}, can undo {}, render changed {}",
            design.map(|design| design.material.name),
            after.can_undo,
            after.render != before.render
        ),
    );
    ui.global::<EditorModel>().invoke_undo();
    pump(500);
    ctx.expect(
        harness_support::editor_design_dump() == before.design,
        "color-is-one-undo-step",
        "one Undo did not restore the design from before the color",
    );
}

/// Fails when a refused color changes the design, the history or the
/// render, when it is reported other than once, or when the accepted color is not one edit.
fn refused_color_changes_nothing(ctx: &mut Ctx<'_>) {
    let Some((ui, window)) = open_details(ctx) else {
        return;
    };
    expect_refused(
        ctx,
        &ui,
        &window,
        UNLISTED,
        ("MaterialReferenceWindow", "warning", UNLISTED_SAID),
        "color not listed",
    );
    let Some(said) = design_refusal() else {
        ctx.expect(
            false,
            "refusal-sentence",
            "the core accepted a girdle width that is no number",
        );
        return;
    };
    let fault = harness_support::refuse_next_material_apply();
    expect_refused(
        ctx,
        &ui,
        &window,
        &variant_key(),
        ("MainWindow", "error", &said),
        "design edit refused",
    );
    drop(fault);
    expect_applied(ctx, &ui, &window);
    let _ = window.hide();
    pump(200);
    ctx.check_health("color used from the Material Reference");
}
