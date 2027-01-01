//! Scenarios: the Material Editor and the metadata editor keep their keys after a question and
//! save on Enter in the wired window.

use std::time::Duration;

use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::guide::viewing_events::CUSTOM_MATERIAL_SAVED;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

use super::super::{Scenario, existing_install};
use crate::support::{Ctx, app::pump, driving::{focus_field, type_text}, library_designs, material_editor};

const NEW_TITLE: &str = "Enter Probe Title";
const NEW_MATERIAL: &str = "Enter Probe";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_editors_keep_their_keys_after_a_question",
            seed: existing_install,
            run: the_editors_keep_their_keys_after_a_question,
        },
        Scenario {
            name: "the_form_dialogs_save_on_enter_in_the_app",
            seed: existing_install,
            run: the_form_dialogs_save_on_enter_in_the_app,
        },
    ]
}

/// Clicks the text field named `label` and selects what it holds.
fn select_field(ctx: &mut Ctx<'_>, label: &str) -> bool {
    let scope = if label == "Material Name" { "MaterialEditorDialog" } else { "MetadataEditorDialog" };
    let field = Control::named(label).role(AccessibleRole::TextInput).inside_component(scope);
    if let Err(why) = focus_field(ctx.app, field) {
        return ctx.expect(false, "form-field", format!("{label}: {why}"));
    }
    ctx.press("Ctrl+A");
    true
}

/// The seeded library with its first design selected, the metadata editor open on it; the window
/// and the design's id.
fn open_metadata(ctx: &mut Ctx<'_>) -> Option<(MainWindow, i32)> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for(
        "the seeded library lists a design",
        Duration::from_secs(20),
        || library.get_diagram_list().row_count() > 0,
    ) {
        return None;
    }
    let first = library.get_diagram_list().row_data(0)?;
    ctx.app.set_size(1600, 800);
    library.invoke_select_diagram(first.id);
    if !ctx.wait_for(
        "the local design is the committed selection and has opened for editing",
        Duration::from_secs(30),
        || library.get_current_detail().id == first.id
            && library.get_selected_entry_id() == first.id
            && library.get_current_detail().is_local
            && editor_shows_row(&ui, first.id),
    ) {
        return None;
    }
    library.invoke_open_metadata_editor();
    ctx.wait_for(
        "the metadata editor opens",
        Duration::from_secs(15),
        || library.get_metadata_editor_open() && library.get_metadata_editor_seed().id == first.id,
    )
    .then(|| (ui.clone_strong(), first.id))
}

fn editor_shows_row(ui: &MainWindow, id: i32) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.get_has_design()
        && !editor.get_solve_running()
        && ui.global::<ViewportModel>().get_shows_editor_design()
        && harness_support::editor_source_entry_id() == Some(i64::from(id))
}

/// Escape asks, Escape cancels the question, and the next Escape asks again: the dialog stays.
fn expect_question_cycle(ctx: &mut Ctx<'_>, dialog: &str) {
    for (step, asked) in [("asks", true), ("cancels", false), ("asks again", true)] {
        ctx.press("Escape");
        pump(200);
        ctx.expect(
            ctx.app.main_view().has("Discard") == asked,
            "question-cycle",
            format!("{dialog}: Escape {step}"),
        );
    }
}

/// The Material Editor, edited, over the question cycle. Its handle on the window goes before
/// the next part relaunches the app.
fn material_editor_keeps_its_keys(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.expect(
        material_editor::open_on(&ui, ""),
        "material-editor-opens",
        "the Material Editor did not open on a new custom material",
    ) {
        return;
    }
    if select_field(ctx, "Material Name") {
        type_text(ui.window(), "x");
        pump(200);
        expect_question_cycle(ctx, "Material Editor");
    }
    viewport.set_material_editor_open(false);
    pump(200);
}

fn the_editors_keep_their_keys_after_a_question(ctx: &mut Ctx<'_>) {
    material_editor_keeps_its_keys(ctx);

    let Some((ui, _)) = open_metadata(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    if select_field(ctx, "Title:") {
        type_text(ui.window(), "x");
        pump(100);
        expect_question_cycle(ctx, "Edit Metadata");
    }
    ctx.expect(
        library.get_metadata_editor_open(),
        "metadata-stays-open",
        "the dialog closed without an answer",
    );
    library.set_metadata_editor_open(false);
    pump(200);
    ctx.check_health("editors after a question");
}

fn the_form_dialogs_save_on_enter_in_the_app(ctx: &mut Ctx<'_>) {
    let Some((ui, id)) = open_metadata(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    if !select_field(ctx, "Title:") {
        return;
    }
    type_text(ui.window(), NEW_TITLE);
    ctx.press("Return");
    if !ctx.wait_for(
        "Enter saves the metadata",
        Duration::from_secs(15),
        || {
            !library.get_metadata_editor_open()
                && library.get_current_detail().id == id
                && library.get_current_detail().title.as_str() == NEW_TITLE
                && editor_shows_row(&ui, id)
        },
    ) {
        return;
    }
    let stored = Database::new(harness_support::database_path().to_str())
        .and_then(|db| db.get_diagram_full(i64::from(id)));
    ctx.expect(
        stored
            .as_ref()
            .is_ok_and(|row| row.as_ref().is_some_and(|row| row.title == NEW_TITLE)),
        "title-stored",
        "the new title is not stored",
    );

    save_material_on_enter(ctx, &ui, id);
    ctx.check_health("form dialogs save on Enter");
}

/// Stores the material and checks the entire already-loaded design through the save.
fn save_material_on_enter(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) {
    let viewport = ui.global::<ViewportModel>();
    let Some(design) = harness_support::editor_design() else {
        ctx.expect(false, "material-save-fixture", "the library design is not open in the editor");
        return;
    };
    let revision = harness_support::design_revision();
    let shown_material = viewport.get_traced_material_name();
    if !ctx.expect(
        revision.is_some() && editor_shows_row(ui, id) && shown_material != NEW_MATERIAL,
        "material-save-fixture",
        format!("row {id}, revision {revision:?}, traced material {shown_material:?}"),
    ) {
        return;
    }
    if !ctx.expect(
        material_editor::open_on(ui, ""),
        "material-editor-opens",
        "the Material Editor did not open on a new custom material",
    ) {
        return;
    }
    if !select_field(ctx, "Material Name") {
        return;
    }
    type_text(ui.window(), NEW_MATERIAL);
    let saves = harness_support::tutorial_event_count(CUSTOM_MATERIAL_SAVED);
    let expected_done = viewport.get_material_editor_done().wrapping_add(1);
    ctx.press("Return");
    if !ctx.wait_for(
        "Enter saves the material",
        Duration::from_secs(20),
        || {
            !viewport.get_material_editor_open()
                && !viewport.get_material_saving()
                && viewport.get_material_editor_done() == expected_done
                && harness_support::tutorial_event_count(CUSTOM_MATERIAL_SAVED) == saves + 1
                && viewport
                    .get_material_options()
                    .iter()
                    .any(|option| option.as_str() == NEW_MATERIAL)
        },
    ) {
        return;
    }
    let stored = Database::new(harness_support::database_path().to_str())
        .and_then(|db| db.get_custom_material(NEW_MATERIAL));
    ctx.expect(
        stored.as_ref().is_ok_and(|row| row.as_ref().is_some_and(|row| row.name == NEW_MATERIAL)),
        "new-material-stored",
        format!("the newly saved material row is {stored:?}"),
    );
    let after = harness_support::editor_design();
    ctx.expect(
        editor_shows_row(ui, id)
            && harness_support::design_revision() == revision
            && after.as_ref() == Some(&design)
            && viewport.get_traced_material_name() == shown_material,
        "design-material-unchanged",
        format!("expected row {id}, material {:?} and picture {shown_material:?}; row {:?}, material {:?}, picture {:?}, revision {:?}",
            design.material.name, harness_support::editor_source_entry_id(),
            after.as_ref().and_then(|design| design.material.name.as_deref()),
            viewport.get_traced_material_name(), harness_support::design_revision()),
    );
}
